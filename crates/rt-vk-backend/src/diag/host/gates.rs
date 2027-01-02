// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! GPU-to-CPU event gates migrated from `engine/gfx/vk_android/vka_dev.c`.
//! Pure timing, predicate, ban-list, and drain rules live in [`super::super::gate_policy`].

use super::super::gate_policy::{
    GatePollAction, GateTiming, NGATE, ban_list_insert, drain_remaining, evaluate_gate,
    parse_gate_cpu_ns,
};
use super::replay::{now_ns, vka_after, vka_hung, vka_replay_device, vka_rt_cfg};
use super::vk::vka_fn;
use super::{lock, red};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicI32, AtomicU64};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

const VK_SUCCESS: c_int = 0;
const S_TYPE_SEMAPHORE_CREATE_INFO: c_int = 9;
const S_TYPE_EVENT_CREATE_INFO: c_int = 10;
const S_TYPE_SEMAPHORE_TYPE_CREATE_INFO: c_int = 1_000_207_002;
const S_TYPE_SEMAPHORE_SIGNAL_INFO: c_int = 1_000_207_005;
const SEMAPHORE_TYPE_TIMELINE: c_int = 1;

#[repr(C)]
struct SemaphoreTypeInfo {
    s_type: c_int,
    p_next: *const c_void,
    sem_type: c_int,
    initial_value: u64,
}

#[repr(C)]
struct SemaphoreInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
}

#[repr(C)]
struct EventInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
}

#[repr(C)]
struct SemaphoreSignalInfo {
    s_type: c_int,
    p_next: *const c_void,
    semaphore: u64,
    value: u64,
}

unsafe extern "C" {
    // vka_dev.c
    fn vka_fp_host(who: *const c_char) -> u64;
    safe fn vka_fp_restore(was: u64);
    fn vka_done() -> u64;
    fn vka_fence_queued() -> u64;
    safe fn vka_gate_cw_get() -> u64;
    // vka_present.c
    safe fn vka_present_settle();
}

unsafe fn lookup<F: Copy>(name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: `vka_fn` returns the current dispatch entry matching `name`, or null.
    unsafe {
        let p = vka_fn(name.as_ptr());
        (!p.is_null()).then(|| core::mem::transmute_copy(&p))
    }
}

#[derive(Clone, Copy)]
struct GateSlot {
    word: *const u32,
    timing: GateTiming,
    g: u64,
    ev: u64,
}

// SAFETY: `word` points to guest memory polled atomically by the gate thread; `ev` is a VkEvent.
unsafe impl Send for GateSlot {}

impl GateSlot {
    const fn empty() -> Self {
        Self {
            word: null(),
            timing: GateTiming {
                mode: 0,
                target: 0,
                fence: 0,
                t0: 0,
                park_ns: 0,
                pre: 0,
                t_idle: 0,
                t_cpu: 0,
            },
            g: 0,
            ev: 0,
        }
    }
}

struct GateState {
    slots: [GateSlot; NGATE],
    gate_in: u64,
    gate_out: u64,
    gate_val: u64,
    sem: u64,
    up: i32,
    bans: Vec<usize>,
    ev_on: i32,
}

impl GateState {
    const fn new() -> Self {
        Self {
            slots: [GateSlot::empty(); NGATE],
            gate_in: 0,
            gate_out: 0,
            gate_val: 0,
            sem: 0,
            up: 0,
            bans: Vec::new(),
            ev_on: -1,
        }
    }
}

static GATES: Mutex<GateState> = Mutex::new(GateState::new());
static GATE_CV: Condvar = Condvar::new();
static GATE_IDLE_CV: Condvar = Condvar::new();

static GATE_UP: AtomicI32 = AtomicI32::new(0);
static GATE_SEM: AtomicU64 = AtomicU64::new(0);
static GATE_PEND: AtomicI32 = AtomicI32::new(0);
static GATE_HOLD: AtomicI32 = AtomicI32::new(0);
static GATE_NW: AtomicU64 = AtomicU64::new(0);
static GATE_NC: AtomicU64 = AtomicU64::new(0);
static GATE_NT: AtomicU64 = AtomicU64::new(0);
static GATE_NS: AtomicU64 = AtomicU64::new(0);

fn gate_cpu_ns() -> u64 {
    static INIT: AtomicI32 = AtomicI32::new(0);
    static NS: AtomicU64 = AtomicU64::new(0);
    if INIT.load(Acquire) == 0 {
        // SAFETY: static NUL-terminated env key.
        let p = unsafe { rt_config::env_store::pn_rt_env_get(c"DM_VK_GATE_CPU_MS".as_ptr()) };
        let val = if p.is_null() {
            None
        } else {
            // SAFETY: `pn_rt_env_get` returns null or a NUL-terminated C string.
            Some(unsafe { CStr::from_ptr(p) }.to_bytes())
        };
        NS.store(parse_gate_cpu_ns(val), Relaxed);
        INIT.store(1, Release);
    }
    NS.load(Relaxed)
}

unsafe extern "C" fn gate_ev_free(p: *mut c_void) {
    type DestroyEvent = unsafe extern "C" fn(*mut c_void, u64, *const c_void);
    let ev = p.addr() as u64;
    if ev == 0 {
        return;
    }
    // SAFETY: dispatch lookup after device creation.
    if let Some(destroy_ev) = unsafe { lookup::<DestroyEvent>(c"vkDestroyEvent") } {
        // SAFETY: `ev` is idle (destroyed via `vka_after` past the gated submission fence).
        unsafe { destroy_ev(vka_replay_device().device, ev, null()) };
    }
}

fn gate_open_locked(st: &mut GateState, action: GatePollAction) {
    type SetEvent = unsafe extern "C" fn(*mut c_void, u64) -> c_int;
    type SignalSem = unsafe extern "C" fn(*mut c_void, *const SemaphoreSignalInfo) -> c_int;
    static EV_ERR: AtomicI32 = AtomicI32::new(0);
    static SEM_ERR: AtomicI32 = AtomicI32::new(0);

    let idx = (st.gate_out as usize) % NGATE;
    let slot = st.slots[idx];
    let dev = vka_replay_device().device;
    let hung = vka_hung() != 0;

    if slot.ev != 0 && !hung {
        // SAFETY: dispatch lookup after device creation.
        if let Some(set_ev) = unsafe { lookup::<SetEvent>(c"vkSetEvent") } {
            // SAFETY: valid device and event handle.
            let re = unsafe { set_ev(dev, slot.ev) };
            if re != VK_SUCCESS && EV_ERR.fetch_add(1, Relaxed) == 0 {
                red!("gate event set {}: {re}", slot.g);
            }
        }
    }
    if !hung {
        // SAFETY: dispatch lookup after device creation.
        if let Some(signal_sem) = unsafe { lookup::<SignalSem>(c"vkSignalSemaphore") } {
            let si = SemaphoreSignalInfo {
                s_type: S_TYPE_SEMAPHORE_SIGNAL_INFO,
                p_next: null(),
                semaphore: st.sem,
                value: slot.g,
            };
            // SAFETY: valid device and timeline semaphore handle.
            let r = unsafe { signal_sem(dev, &si) };
            if r != VK_SUCCESS && SEM_ERR.fetch_add(1, Relaxed) == 0 {
                red!("gate semaphore signal {}: {r}", slot.g);
            }
        }
    }
    let t = now_ns();
    if t > slot.timing.t0 {
        GATE_NS.fetch_add(t - slot.timing.t0, Relaxed);
    }
    match action {
        GatePollAction::OpenWord => {
            GATE_NW.fetch_add(1, Relaxed);
        }
        GatePollAction::OpenCpu => {
            GATE_NC.fetch_add(1, Relaxed);
        }
        GatePollAction::OpenTime => {
            GATE_NT.fetch_add(1, Relaxed);
            ban_list_insert(&mut st.bans, slot.word.addr());
        }
        GatePollAction::Hold => {}
    }
    st.gate_out += 1;
    GATE_PEND.fetch_sub(1, Relaxed);
    GATE_IDLE_CV.notify_all();
}

fn gate_poll_locked(st: &mut GateState) {
    let cpu_ns = gate_cpu_ns();
    while st.gate_out < st.gate_in {
        let idx = (st.gate_out as usize) % NGATE;
        let word_ptr = st.slots[idx].word;
        // SAFETY: `word_ptr` references a live guest synchronization word.
        let cur = unsafe { word_ptr.read_volatile() };
        let now = now_ns();
        let done = unsafe { vka_done() };
        let cw = vka_gate_cw_get();
        let hold = GATE_HOLD.load(Relaxed);
        let action = evaluate_gate(&mut st.slots[idx].timing, cur, now, done, cw, cpu_ns, hold);
        match action {
            GatePollAction::Hold => break,
            GatePollAction::OpenTime => {
                let s = st.slots[idx];
                let cmp = if s.timing.mode != 0 { ">=" } else { "==" };
                red!(
                    "a GPU wait for the CPU (event {:p}: wants {cmp} {}, holds {}; submission {}) waited {:.0} ms with the GPU idle ({:.0} ms in all): opened, and its event parks the replay from now on",
                    s.word,
                    s.timing.target,
                    cur,
                    s.timing.fence,
                    now.saturating_sub(s.timing.t_idle) as f64 / 1e6,
                    now.saturating_sub(s.timing.t0) as f64 / 1e6
                );
                gate_open_locked(st, action);
            }
            GatePollAction::OpenWord | GatePollAction::OpenCpu => {
                gate_open_locked(st, action);
            }
        }
    }
}

fn gate_main() {
    // SAFETY: static NUL-terminated thread name.
    unsafe { vka_fp_host(c"vk-gate".as_ptr()) };
    let mut st = lock(&GATES);
    loop {
        while st.gate_out == st.gate_in {
            st = GATE_CV.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        gate_poll_locked(&mut st);
        if st.gate_out == st.gate_in {
            continue;
        }
        st = GATE_CV
            .wait_timeout(st, Duration::from_millis(1))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// Returns the gate timeline semaphore handle, or null if gates are inactive.
#[unsafe(no_mangle)]
pub extern "C" fn vka_gate_sem() -> *mut c_void {
    if GATE_UP.load(Acquire) > 0 {
        core::ptr::with_exposed_provenance_mut(GATE_SEM.load(Relaxed) as usize)
    } else {
        null_mut()
    }
}

/// Returns `1` if guest event word `w` was banned after a timeout.
#[unsafe(no_mangle)]
pub extern "C" fn vka_gate_banned(w: *const u32) -> c_int {
    let st = lock(&GATES);
    i32::from(st.bans.contains(&w.addr()))
}

/// Marks a host-side stall on the present path (`1` start, `0` end).
#[unsafe(no_mangle)]
pub extern "C" fn vka_gate_host_stall(on: c_int) {
    if on != 0 {
        GATE_HOLD.fetch_add(1, Relaxed);
    } else {
        GATE_HOLD.fetch_sub(1, Relaxed);
    }
}

/// Adds a pending gate for guest event word `w` (`0` = banned, full, or unavailable).
///
/// # Safety
///
/// `w` must point to live guest memory until the gate opens; `ev` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_gate_add(
    w: *const u32,
    mode: u32,
    value: u32,
    fence: u64,
    park_ns: u64,
    ev: *mut *mut c_void,
) -> u64 {
    type CreateSem =
        unsafe extern "C" fn(*mut c_void, *const SemaphoreInfo, *const c_void, *mut u64) -> c_int;
    type DestroySem = unsafe extern "C" fn(*mut c_void, u64, *const c_void);
    type CreateEvent =
        unsafe extern "C" fn(*mut c_void, *const EventInfo, *const c_void, *mut u64) -> c_int;
    static EV_MAKE_ERR: AtomicI32 = AtomicI32::new(0);

    if !ev.is_null() {
        // SAFETY: caller guarantees null or writable.
        unsafe { *ev = null_mut() };
    }
    vka_present_settle();

    let mut st = lock(&GATES);
    if st.ev_on < 0 {
        // SAFETY: config is immutable after init.
        let (gate_ev, ew) = match unsafe { vka_rt_cfg().as_ref() } {
            Some(c) => (c.dev.gate_event, c.dev.event_wait),
            None => (true, 1),
        };
        // SAFETY: dispatch availability check only.
        let has_fns = unsafe {
            !vka_fn(c"vkCreateEvent".as_ptr()).is_null()
                && !vka_fn(c"vkSetEvent".as_ptr()).is_null()
                && !vka_fn(c"vkCmdWaitEvents".as_ptr()).is_null()
                && !vka_fn(c"vkDestroyEvent".as_ptr()).is_null()
        };
        st.ev_on = i32::from(gate_ev && ew != 3 && has_fns);
    }

    if st.up == 0 {
        st.up = -1;
        GATE_UP.store(-1, Release);
        let dev = vka_replay_device().device;
        let st_info = SemaphoreTypeInfo {
            s_type: S_TYPE_SEMAPHORE_TYPE_CREATE_INFO,
            p_next: null(),
            sem_type: SEMAPHORE_TYPE_TIMELINE,
            initial_value: 0,
        };
        let sci = SemaphoreInfo {
            s_type: S_TYPE_SEMAPHORE_CREATE_INFO,
            p_next: (&raw const st_info).cast(),
            flags: 0,
        };
        let mut sem = 0u64;
        // SAFETY: dispatch lookup after device creation.
        let made = unsafe {
            lookup::<CreateSem>(c"vkCreateSemaphore")
                .is_some_and(|f| f(dev, &sci, null(), &mut sem) == VK_SUCCESS)
        };
        if !made {
            red!("gate semaphore not made: GPU waits for the CPU park the replay");
        } else {
            let spawned = std::thread::Builder::new()
                .name("vk-gate".to_owned())
                .spawn(gate_main);
            match spawned {
                Ok(_) => {
                    st.sem = sem;
                    st.up = 1;
                    GATE_SEM.store(sem, Relaxed);
                    GATE_UP.store(1, Release);
                }
                Err(_) => {
                    red!("cannot start the gate thread: GPU waits for the CPU park the replay");
                    // SAFETY: dispatch lookup after device creation.
                    if let Some(ds) = unsafe { lookup::<DestroySem>(c"vkDestroySemaphore") } {
                        // SAFETY: semaphore not published anywhere.
                        unsafe { ds(dev, sem, null()) };
                    }
                }
            }
        }
    }

    if st.bans.contains(&w.addr()) {
        return 0;
    }
    if st.up <= 0 || st.gate_in - st.gate_out >= NGATE as u64 {
        return 0;
    }
    st.gate_val += 1;
    let g = st.gate_val;
    let mut e = 0u64;
    if st.ev_on != 0 && !ev.is_null() && fence > unsafe { vka_done() } {
        let ei = EventInfo {
            s_type: S_TYPE_EVENT_CREATE_INFO,
            p_next: null(),
            flags: 0,
        };
        // SAFETY: dispatch lookup after device creation.
        let ok = unsafe {
            lookup::<CreateEvent>(c"vkCreateEvent")
                .is_some_and(|f| f(vka_replay_device().device, &ei, null(), &mut e) == VK_SUCCESS)
        };
        if !ok {
            e = 0;
            if EV_MAKE_ERR.fetch_add(1, Relaxed) == 0 {
                red!(
                    "gate event not made: the host's writes before a gate opens are not ordered for the GPU"
                );
            }
        } else {
            let ptr = core::ptr::with_exposed_provenance_mut(e as usize);
            // SAFETY: caller guarantees `ev` is writable.
            unsafe { *ev = ptr };
            // SAFETY: event is destroyed after the gated submission fence completes.
            unsafe { vka_after(fence, gate_ev_free, ptr) };
        }
    }
    let idx = (st.gate_in as usize) % NGATE;
    st.slots[idx] = GateSlot {
        word: w,
        timing: GateTiming {
            mode,
            target: value,
            fence,
            t0: now_ns(),
            park_ns,
            pre: unsafe { vka_fence_queued() },
            t_idle: 0,
            t_cpu: 0,
        },
        g,
        ev: e,
    };
    st.gate_in += 1;
    GATE_PEND.fetch_add(1, Relaxed);
    GATE_CV.notify_all();
    g
}

/// Polls pending gates immediately if any are open.
#[unsafe(no_mangle)]
pub extern "C" fn vka_gate_poll() {
    if GATE_UP.load(Acquire) <= 0 || GATE_PEND.load(Relaxed) == 0 {
        return;
    }
    let mut st = lock(&GATES);
    if st.gate_out < st.gate_in {
        // SAFETY: plain FP env save/restore.
        let f = unsafe { vka_fp_host(null()) };
        gate_poll_locked(&mut st);
        vka_fp_restore(f);
    }
}

/// Wakes the gate thread because a CPU thread is waiting on a submission fence.
#[unsafe(no_mangle)]
pub extern "C" fn vka_gate_cpu_wait(_fence: u64) {
    if GATE_UP.load(Acquire) <= 0 {
        return;
    }
    let _st = lock(&GATES);
    GATE_CV.notify_all();
}

/// Reports cumulative gate open counters and armed wait duration.
///
/// # Safety
///
/// All non-null output pointers must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_gate_stats(
    n_word: *mut u64,
    n_cpu: *mut u64,
    n_time: *mut u64,
    wait_ns: *mut u64,
) {
    // SAFETY: caller guarantees valid writable pointers.
    unsafe {
        if !n_word.is_null() {
            *n_word = GATE_NW.load(Relaxed);
        }
        if !n_cpu.is_null() {
            *n_cpu = GATE_NC.load(Relaxed);
        }
        if !n_time.is_null() {
            *n_time = GATE_NT.load(Relaxed);
        }
        if !wait_ns.is_null() {
            *wait_ns = GATE_NS.load(Relaxed);
        }
    }
}

/// Returns the number of gates added and not yet opened.
#[unsafe(no_mangle)]
pub extern "C" fn vka_gate_pending() -> c_int {
    if GATE_UP.load(Acquire) > 0 {
        GATE_PEND.load(Relaxed)
    } else {
        0
    }
}

/// Waits until no gate is pending or `deadline_ns` passes; returns gates still pending.
#[unsafe(no_mangle)]
pub extern "C" fn vka_gate_drain_until(deadline_ns: u64) -> c_int {
    if GATE_UP.load(Acquire) <= 0 {
        return 0;
    }
    let mut st = lock(&GATES);
    while st.gate_out < st.gate_in && now_ns() < deadline_ns {
        st = GATE_IDLE_CV
            .wait_timeout(st, Duration::from_micros(500))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    drain_remaining(st.gate_in, st.gate_out)
}
