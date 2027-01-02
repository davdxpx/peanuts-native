// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! GPU clock floor transport migrated from `engine/gfx/vk_android/vka_dev.c`: KGSL context
//! discovery/power constraint ioctls, `VK_QCOM_queue_perf_hint` dispatch under `V.qmu`,
//! `DM_VK_GPU_FLOOR_AUTO=2` tail accounting, ADPF fallback check, and pace-line state queries.

use super::super::kgsl_policy::{
    KG_CTX, KG_FDS, KG_IDS, KG_OWN_BYTES, KGSL_CONSTRAINT_NONE, KGSL_CONSTRAINT_PWRLEVEL,
    KGSL_PROP_PWR_CONSTRAINT, OwnBitmap, bitmap_set, diff_new_contexts, encode_pwr_constraint,
    encode_qcom_perf_hint, floor_adpf_level, floor_effective_level, floor_level_kind,
    floor_mode_resolve, floor_needs_refresh, floor_set_should_skip, floor_state_label,
    floor_via_allowed, format_context_ids, is_kgsl_dev_path, parse_proc_fd,
};
use super::replay::{now_ns, vka_frame, vka_replay_device, vka_rt_cfg, vka_rt_live};
use super::{lock, red, say};
use rt_config::PnGpuFloorPolicy;
use rt_gpu_hal::live::pn_hal_floor_top;
use rt_scheduler::gpu_floor::pn_sched_gpu_floor_beat;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::sync::Mutex;
use std::sync::atomic::Ordering::{Acquire, Relaxed};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64};

const VK_SUCCESS: c_int = 0;
const VK_ERROR_UNKNOWN: c_int = -13;
const VK_STRUCTURE_TYPE_QUEUE_PERF_HINT_QCOM: c_int = 1_000_302_000;

unsafe extern "C" {
    // vka_dev.c
    safe fn vka_qhold_add(k: c_int, ns: u64);
    safe fn vka_fn_perf_hint() -> *const c_void;
    safe fn vka_floor_auto_step(top: c_int, frame: u64) -> c_int;
}

#[repr(C)]
struct KgslDeviceConstraint {
    typ: c_uint,
    context_id: c_uint,
    data: *mut c_void,
    size: usize,
}

#[repr(C)]
struct KgslGetProperty {
    typ: c_uint,
    value: *mut c_void,
    sizebytes: usize,
}

#[repr(C)]
struct QueuePerfHintInfo {
    s_type: c_int,
    p_next: *mut c_void,
    typ: u32,
    scale: u32,
}

type PerfHintFn = unsafe extern "C" fn(*mut c_void, *const QueuePerfHintInfo) -> c_int;

const KGSL_IOCTL_SETPROPERTY: libc::Ioctl = libc::_IOW::<KgslGetProperty>(0x09, 0x32);

struct KgslState {
    tried: bool,
    before: Vec<OwnBitmap>,
    ctxs: Vec<(i32, u32)>,
    err_logged: u32,
}

impl KgslState {
    const fn new() -> Self {
        Self {
            tried: false,
            before: Vec::new(),
            ctxs: Vec::new(),
            err_logged: 0,
        }
    }
}

static KGSL: Mutex<KgslState> = Mutex::new(KgslState::new());
static HAS_KGSL: AtomicBool = AtomicBool::new(false);
static KG_HOST: AtomicBool = AtomicBool::new(false);
static TAIL_N: AtomicI32 = AtomicI32::new(0);
static FLOOR_CUR: AtomicI32 = AtomicI32::new(-1);
static FLOOR_RES: AtomicI32 = AtomicI32::new(0);
static SENT_F: AtomicU64 = AtomicU64::new(0);

fn kg_set(fd: i32, id: u32, typ: u32, level: u32) -> i32 {
    let mut lv: c_uint = level;
    let mut c = KgslDeviceConstraint {
        typ,
        context_id: id,
        data: (&raw mut lv).cast(),
        size: size_of::<c_uint>(),
    };
    let mut g = KgslGetProperty {
        typ: KGSL_PROP_PWR_CONSTRAINT,
        value: (&raw mut c).cast(),
        sizebytes: size_of::<KgslDeviceConstraint>(),
    };
    loop {
        // SAFETY: `g` and `c` match KGSL's `KGSL_PROP_PWR_CONSTRAINT` ioctl layout and outlive the call.
        let r = unsafe { libc::ioctl(fd, KGSL_IOCTL_SETPROPERTY, &raw mut g) };
        if r >= 0 {
            return 0;
        }
        let err = std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::EIO);
        if err != libc::EINTR && err != libc::EAGAIN {
            return -err;
        }
    }
}

fn kg_scan() -> Vec<OwnBitmap> {
    let mut fds = Vec::with_capacity(KG_FDS);
    // SAFETY: standard POSIX directory walk over `/proc/self/fd`.
    unsafe {
        let d = libc::opendir(c"/proc/self/fd".as_ptr());
        if d.is_null() {
            return Vec::new();
        }
        let mut path = [0u8; 64];
        let mut target = [0u8; 64];
        while fds.len() < KG_FDS {
            let de = libc::readdir(d);
            if de.is_null() {
                break;
            }
            let name = CStr::from_ptr((*de).d_name.as_ptr()).to_bytes();
            let Some(fd) = parse_proc_fd(name) else {
                continue;
            };
            let prefix = b"/proc/self/fd/";
            let total = prefix.len() + name.len() + 1;
            if total > path.len() {
                continue;
            }
            path[..prefix.len()].copy_from_slice(prefix);
            path[prefix.len()..prefix.len() + name.len()].copy_from_slice(name);
            path[prefix.len() + name.len()] = 0;
            let n = libc::readlink(
                path.as_ptr().cast(),
                target.as_mut_ptr().cast(),
                target.len() - 1,
            );
            if n <= 0 {
                continue;
            }
            if is_kgsl_dev_path(&target[..(n as usize)]) {
                fds.push(fd);
            }
        }
        libc::closedir(d);
    }
    let mut out = Vec::with_capacity(fds.len());
    for fd in fds {
        let mut own = [0u8; KG_OWN_BYTES];
        for id in 1..(KG_IDS as u32) {
            if kg_set(fd, id, KGSL_CONSTRAINT_NONE, 0) == 0 {
                bitmap_set(&mut own, id);
            }
        }
        out.push((fd, own));
    }
    out
}

fn live_via_mode() -> u32 {
    // SAFETY: live controls have static storage and atomic fields once published.
    unsafe { vka_rt_live().as_ref() }.map_or(0, |l| l.gpu_floor_via.load(Acquire))
}

fn live_log_level() -> u32 {
    // SAFETY: as above.
    unsafe { vka_rt_live().as_ref() }.map_or(0, |l| l.gpu_floor_log.load(Acquire))
}

fn floor_mode() -> i32 {
    let has_perf_hint = vka_replay_device().perf_hint != 0;
    let has_kgsl = HAS_KGSL.load(Relaxed);
    // SAFETY: as above.
    let live_auto =
        unsafe { vka_rt_live().as_ref() }.map_or(-1, |l| l.gpu_floor_auto.load(Acquire));
    floor_mode_resolve(has_perf_hint, has_kgsl, live_auto, KG_HOST.load(Relaxed))
}

fn floor_top() -> i32 {
    // SAFETY: as above.
    let pct = unsafe { vka_rt_live().as_ref() }.map_or(100, |l| l.gpu_floor_pct.load(Acquire));
    pn_hal_floor_top(pct, KG_HOST.load(Relaxed))
}

fn kg_apply(s: i32) -> c_int {
    let (typ, level) = encode_pwr_constraint(s, KG_HOST.load(Relaxed));
    let mut st = lock(&KGSL);
    let mut bad = 0;
    let mut err_logged = st.err_logged;
    for &(fd, id) in &st.ctxs {
        let r = kg_set(fd, id, typ, level);
        if r != 0 {
            bad = r;
            if err_logged < 3 {
                err_logged += 1;
                red!("KGSL power constraint {s} % on context {id}: {r}");
            }
        }
    }
    st.err_logged = err_logged;
    if bad != 0 {
        VK_ERROR_UNKNOWN
    } else {
        VK_SUCCESS
    }
}

fn floor_set(mut s: i32, tail: bool, again: bool) {
    if floor_set_should_skip(tail, again, FLOOR_CUR.load(Relaxed), s) {
        return;
    }
    let dev = vka_replay_device();
    let qmu = dev.queue_lock.cast::<libc::pthread_mutex_t>();
    if qmu.is_null() {
        return;
    }
    // SAFETY: `dev.queue_lock` is `V.qmu`, valid for the lifetime of the device.
    unsafe { libc::pthread_mutex_lock(qmu) };
    let th = now_ns();
    s = floor_effective_level(tail, TAIL_N.load(Relaxed), s);
    let prev = FLOOR_CUR.load(Relaxed);
    if !again && prev == s {
        // SAFETY: paired with lock above.
        unsafe { libc::pthread_mutex_unlock(qmu) };
        return;
    }
    let has_hint = dev.perf_hint != 0;
    let r = if has_hint {
        let (typ, scale) = encode_qcom_perf_hint(s);
        let h = QueuePerfHintInfo {
            s_type: VK_STRUCTURE_TYPE_QUEUE_PERF_HINT_QCOM,
            p_next: std::ptr::null_mut(),
            typ,
            scale,
        };
        let fp = vka_fn_perf_hint();
        if fp.is_null() {
            VK_ERROR_UNKNOWN
        } else {
            // SAFETY: `fp` is `PFN_vkQueueSetPerfHintQCOM` matching `PerfHintFn`.
            let f: PerfHintFn = unsafe { std::mem::transmute(fp) };
            // SAFETY: `dev.queue` is `V.q` and `qmu` is held.
            unsafe { f(dev.queue, &h) }
        }
    } else {
        kg_apply(s)
    };
    let was = FLOOR_CUR.swap(s, Relaxed);
    FLOOR_RES.store(r, Relaxed);
    vka_qhold_add(2, now_ns().wrapping_sub(th));
    // SAFETY: paired with lock above.
    unsafe { libc::pthread_mutex_unlock(qmu) };
    if was < 0 || (was != s && live_log_level() > 1) {
        let suffix = if has_hint { "" } else { " (KGSL)" };
        say!(
            "GPU clock floor{suffix}: {s} % ({}): {r}",
            floor_level_kind(s)
        );
    }
}

/// Captures `/dev/kgsl-3d*` contexts owned before `vkCreateDevice` (`vka_dev.c`).
#[unsafe(no_mangle)]
pub extern "C" fn vka_kgsl_before(has_ext: c_int) {
    // SAFETY: config is immutable after init.
    let kgsl_on = unsafe { vka_rt_cfg().as_ref() }.is_none_or(|c| c.dev.gpu_floor_kgsl);
    let tried = has_ext == 0 && kgsl_on && floor_via_allowed(live_via_mode(), true);
    let before = if tried { kg_scan() } else { Vec::new() };
    let mut st = lock(&KGSL);
    st.tried = tried;
    st.before = before;
    st.ctxs.clear();
    HAS_KGSL.store(false, Relaxed);
    KG_HOST.store(false, Relaxed);
}

/// Diffs KGSL contexts created by `vkCreateDevice` and probes GMU vs host DCVS.
/// Returns `1` for host DCVS (highest clock only), `0` otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn vka_kgsl_after(has_hint: c_int, has_present_queue: c_int) -> c_int {
    if has_hint != 0 {
        return 0;
    }
    let tried = lock(&KGSL).tried;
    if !tried {
        say!(
            "GPU clock floor through KGSL: off (DM_VK_GPU_FLOOR_VIA=adpf or off, or the queue hint's extension without its feature)"
        );
        return 0;
    }
    let after = kg_scan();
    let nfd = after.len();
    let (ctxs, host_dcvs) = {
        let mut st = lock(&KGSL);
        let found = diff_new_contexts(&st.before, &after, has_present_queue != 0);
        let host = if let Some(&(fd, id)) = found.first() {
            let r = kg_set(fd, id, KGSL_CONSTRAINT_PWRLEVEL, 50);
            kg_set(fd, id, KGSL_CONSTRAINT_NONE, 0);
            r == -libc::EINVAL
        } else {
            false
        };
        st.ctxs = found;
        st.before.clear();
        debug_assert!(st.ctxs.len() <= KG_CTX);
        (st.ctxs.clone(), host)
    };
    HAS_KGSL.store(!ctxs.is_empty(), Relaxed);
    KG_HOST.store(host_dcvs, Relaxed);
    if !ctxs.is_empty() {
        let ids: Vec<u32> = ctxs.iter().map(|&(_, id)| id).collect();
        let list = format_context_ids(&ids);
        let plural_ctx = if ctxs.len() > 1 { "s" } else { "" };
        let plural_fd = if nfd == 1 { "" } else { "s" };
        let mode = if host_dcvs {
            "host DCVS: highest clock only, in force with PN_GPU_FLOOR_BEAT=1"
        } else {
            "GMU DCVS: floor in % of the highest clock"
        };
        say!(
            "GPU clock floor through KGSL: the queue's kernel context{plural_ctx} {list} ({nfd} descriptor{plural_fd} on /dev/kgsl-3d0; {mode}), DM_VK_GPU_FLOOR (DM_VK_GPU_FLOOR_VIA)"
        );
    } else if nfd != 0 {
        say!(
            "GPU clock floor through KGSL: no kernel context of the device's own (the ADPF floor)"
        );
    } else {
        say!(
            "GPU clock floor through KGSL: no /dev/kgsl-3d0 descriptor (not an Adreno with KGSL; the ADPF floor)"
        );
    }
    i32::from(host_dcvs)
}

/// Returns `1` when the KGSL floor transport is active (no `VK_QCOM_queue_perf_hint`).
#[unsafe(no_mangle)]
pub extern "C" fn vka_floor_kgsl() -> c_int {
    i32::from(vka_replay_device().perf_hint == 0 && HAS_KGSL.load(Relaxed))
}

/// Returns the active GPU clock floor transport name and writes its last `%` and result code.
///
/// # Safety
///
/// `pct` and `res` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_floor_state(pct: *mut c_int, res: *mut c_int) -> *const c_char {
    // SAFETY: caller guarantees null or writable pointers.
    unsafe {
        if !pct.is_null() {
            *pct = FLOOR_CUR.load(Relaxed);
        }
        if !res.is_null() {
            *res = FLOOR_RES.load(Relaxed);
        }
    }
    let has_hint = vka_replay_device().perf_hint != 0;
    let has_kgsl = HAS_KGSL.load(Relaxed);
    let adpf = if !has_hint && !has_kgsl {
        vka_floor_adpf()
    } else {
        0
    };
    floor_state_label(has_hint, has_kgsl, adpf).as_ptr().cast()
}

/// Returns the ADPF fallback floor level (`0` when disabled or superseded).
#[unsafe(no_mangle)]
pub extern "C" fn vka_floor_adpf() -> c_int {
    let has_hint = vka_replay_device().perf_hint != 0;
    let has_kgsl = HAS_KGSL.load(Relaxed);
    // SAFETY: live controls have static storage and atomic fields once published.
    let adpf_on = unsafe { vka_rt_live().as_ref() }.is_none_or(|l| l.gpu_floor_adpf.load(Acquire));
    floor_adpf_level(has_hint, has_kgsl, adpf_on, live_via_mode(), floor_top())
}

/// Accounts a submission with draws under `DM_VK_GPU_FLOOR_AUTO=2` (`1` = counted).
#[unsafe(no_mangle)]
pub extern "C" fn vka_floor_tail_add() -> c_int {
    if floor_mode() != 2 {
        return 0;
    }
    TAIL_N.fetch_add(1, Relaxed);
    1
}

/// Raises the floor before handing a counted tail-mode submission to the queue.
#[unsafe(no_mangle)]
pub extern "C" fn vka_floor_commit(counted: c_int) {
    if counted != 0 {
        floor_set(floor_top(), true, false);
    }
}

/// Drops the counted tail-mode submission ref on completion and updates the floor if needed.
#[unsafe(no_mangle)]
pub extern "C" fn vka_floor_done(counted: c_int) {
    if counted == 0 {
        return;
    }
    TAIL_N.fetch_sub(1, Relaxed);
    if floor_mode() == 2 {
        floor_set(floor_top(), true, false);
    }
}

/// Applies the GPU clock floor at submission start (`gpb_sub_begin`).
#[unsafe(no_mangle)]
pub extern "C" fn vka_gpu_floor() {
    let mode = floor_mode();
    if mode < 0 || mode == 2 {
        return;
    }
    let mut s = floor_top();
    let f = vka_frame();
    if mode == 1 {
        s = vka_floor_auto_step(s, f);
    }
    let has_hint = vka_replay_device().perf_hint != 0;
    let again = floor_needs_refresh(has_hint, f, SENT_F.load(Relaxed));
    if again {
        SENT_F.store(f, Relaxed);
    }
    floor_set(s, false, again);
    if KG_HOST.load(Relaxed) && !has_hint {
        // SAFETY: live controls and config have static storage once published.
        let (beat_raw, beat_ms) = unsafe {
            match vka_rt_live().as_ref() {
                Some(l) => (
                    l.gpu_floor_beat.load(Acquire),
                    l.gpu_floor_beat_ms.load(Acquire),
                ),
                None => (-1, 8),
            }
        };
        let beat_default = unsafe { vka_rt_cfg().as_ref() }.is_some_and(|c| {
            c.power.gpu_floor == PnGpuFloorPolicy::FixedPct && c.power.gpu_floor_beat_ms > 0
        });
        let beat_on = if beat_raw >= 0 {
            beat_raw != 0
        } else {
            beat_default
        };
        if beat_on {
            pn_sched_gpu_floor_beat(s, beat_ms, beat_raw > 0);
        }
    }
}
