// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Single-producer / single-consumer command encoder rings, futex wait/publish protocol,
//! lane scheduling state, and frame statistics migrated from `engine/gfx/vk_android/vka_enc.c`.

use crate::diag::PnVkbEncStats;
use core::ffi::{c_int, c_void};
use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ptr::null_mut;

/// Usable byte capacity of each encoder lane ring.
pub const PN_VKB_ENC_RING: usize = 8 << 20;
/// Zeroed room past the ring's end that no record uses.
///
/// Qualcomm's driver reads past the end of a call's arrays (`vkCmdBindVertexBuffers2`), so a
/// record ending at `PN_VKB_ENC_RING` previously read the allocator guard page and faulted.
pub const PN_VKB_ENC_RING_ROOM: usize = 4096;
const E_WRAP: u32 = 0;
const E_SUBMIT: u32 = 2;
const E_RESET: u32 = 3;

/// Record header at the start of every entry in the encoder ring.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PnVkbEncHdr {
    pub id: u32,
    pub size: u32,
}

#[repr(C, align(64))]
struct Line<T>(T);

#[repr(C)]
struct EncLane {
    ring: AtomicPtr<u8>,
    up: AtomicI32,
    tid: AtomicI32,
    ph: Line<AtomicU64>,
    pub_pos: AtomicU64,
    tail_cache: AtomicU64,
    head: Line<AtomicU64>,
    tail: AtomicU64,
    pwant: AtomicU64,
    csleep: AtomicI32,
    pwait: AtomicI32,
    cseq: AtomicU32,
    pseq: AtomicU32,
    running: Line<AtomicI32>,
}

fn rec_size_ok(n: usize) -> bool {
    n >= core::mem::size_of::<PnVkbEncHdr>() && n <= PN_VKB_ENC_RING && n % 8 == 0
}

impl EncLane {
    const fn new() -> Self {
        Self {
            ring: AtomicPtr::new(null_mut()),
            up: AtomicI32::new(0),
            tid: AtomicI32::new(0),
            ph: Line(AtomicU64::new(0)),
            pub_pos: AtomicU64::new(0),
            tail_cache: AtomicU64::new(0),
            head: Line(AtomicU64::new(0)),
            tail: AtomicU64::new(0),
            pwant: AtomicU64::new(0),
            csleep: AtomicI32::new(0),
            pwait: AtomicI32::new(0),
            cseq: AtomicU32::new(0),
            pseq: AtomicU32::new(0),
            running: Line(AtomicI32::new(0)),
        }
    }

    fn alloc_ring(&self) -> bool {
        if !self.ring.load(Acquire).is_null() {
            return true;
        }
        let Ok(layout) = Layout::from_size_align(PN_VKB_ENC_RING + PN_VKB_ENC_RING_ROOM, 64) else {
            return false;
        };
        // SAFETY: `layout` has non-zero size and power-of-two alignment.
        let ptr = unsafe { alloc_zeroed(layout) };
        if ptr.is_null() {
            return false;
        }
        match self.ring.compare_exchange(null_mut(), ptr, AcqRel, Acquire) {
            Ok(_) => true,
            Err(_) => {
                // SAFETY: `ptr` was allocated with `layout` and never published.
                unsafe { dealloc(ptr, layout) };
                true
            }
        }
    }

    fn publish(&self) {
        self.head.0.store(self.ph.0.load(Relaxed), SeqCst);
        core::sync::atomic::fence(SeqCst);
        if self.csleep.load(SeqCst) != 0 && self.csleep.swap(0, SeqCst) != 0 {
            self.cseq.fetch_add(1, SeqCst);
            fwake(&self.cseq);
        }
    }

    fn flush_pub(&self) {
        let ph = self.ph.0.load(Relaxed);
        if self.pub_pos.load(Relaxed) != ph {
            self.pub_pos.store(ph, Relaxed);
            self.publish();
        }
    }

    fn flush_and_wait(&self) {
        self.flush_pub();
        let ph = self.ph.0.load(Relaxed);
        if ph != self.tail.load(Acquire) {
            self.wait_tail(ph, true);
        }
    }

    fn wait_tail(&self, want: u64, log_stall: bool) {
        self.flush_pub();
        let c0 = enc_cnt();
        loop {
            let t = self.tail.load(Acquire);
            if t >= want {
                return;
            }
            if spin_over(c0) {
                break;
            }
            wait_change(&self.tail, t);
        }
        N_WAITS.fetch_add(1, Relaxed);
        let t0 = mono_ns();
        self.pwant.store(want, SeqCst);
        let mut logged = 0u32;
        loop {
            let s = self.pseq.load(SeqCst);
            self.pwait.store(1, SeqCst);
            core::sync::atomic::fence(SeqCst);
            if self.tail.load(SeqCst) >= want {
                break;
            }
            let _ = fwait_checked(&self.pseq, s);
            let el = mono_ns().saturating_sub(t0);
            if log_stall && el > 500_000_000 && logged < 8 {
                static STALL_LOGS: AtomicI32 = AtomicI32::new(0);
                logged += 1;
                if STALL_LOGS.fetch_add(1, Relaxed) < 8 {
                    let state = if self.csleep.load(Relaxed) != 0 {
                        "asleep"
                    } else {
                        "awake"
                    };
                    rt_config::log::log(format_args!(
                        "[RED] vk: command encoder: the replay thread has waited {:.1} s for the encoder (tail {}, want {}, head {}, encoder {state}, in record {})",
                        el as f64 / 1e9,
                        self.tail.load(Relaxed),
                        want,
                        self.head.0.load(Relaxed),
                        self.running.0.load(Relaxed),
                    ));
                }
            }
        }
        self.pwait.store(0, SeqCst);
        let w = mono_ns().saturating_sub(t0);
        WAIT_NS.fetch_add(w, Relaxed);
        WAIT_ALL.fetch_add(w, Relaxed);
    }

    fn rec_alloc(&self, id: u32, n: usize, log_stall: bool) -> *mut PnVkbEncHdr {
        if !rec_size_ok(n) {
            debug_assert!(false, "invalid encoder record size {n}");
            return null_mut();
        }
        let base = self.ring.load(Relaxed);
        if base.is_null() {
            return null_mut();
        }
        let n64 = n as u64;
        let ring = PN_VKB_ENC_RING as u64;
        let mut ph = self.ph.0.load(Relaxed);
        let mut tc = self.tail_cache.load(Relaxed);
        let mut pos = ph % ring;
        // Wrap strictly modulo PN_VKB_ENC_RING so records never enter the zeroed trailing room.
        if pos + n64 > ring {
            let rest = ring - pos;
            if ph + rest - tc > ring {
                tc = self.tail.load(Acquire);
                if ph + rest - tc > ring {
                    self.wait_tail(ph + rest - ring, log_stall);
                    tc = self.tail.load(Acquire);
                }
                self.tail_cache.store(tc, Relaxed);
            }
            // SAFETY: `pos < ring` and `rest >= size_of::<PnVkbEncHdr>()`.
            unsafe {
                let wrap = base.add(pos as usize).cast::<PnVkbEncHdr>();
                wrap.write(PnVkbEncHdr {
                    id: E_WRAP,
                    size: rest as u32,
                });
            }
            ph += rest;
            self.ph.0.store(ph, Relaxed);
            pos = 0;
        }
        if ph + n64 - tc > ring {
            tc = self.tail.load(Acquire);
            if ph + n64 - tc > ring {
                self.wait_tail(ph + n64 - ring, log_stall);
                tc = self.tail.load(Acquire);
            }
            self.tail_cache.store(tc, Relaxed);
        }
        // SAFETY: `pos + n <= ring` inside the allocated buffer.
        unsafe {
            let hdr = base.add(pos as usize).cast::<PnVkbEncHdr>();
            hdr.write(PnVkbEncHdr { id, size: n as u32 });
            hdr
        }
    }

    #[inline]
    fn rec_done(&self, n: usize) {
        let ph = self.ph.0.load(Relaxed) + n as u64;
        self.ph.0.store(ph, Relaxed);
        N_CALLS
            .0
            .store(N_CALLS.0.load(Relaxed).wrapping_add(1), Relaxed);
        let batch = u64::from(BATCH.load(Relaxed));
        if ph - self.pub_pos.load(Relaxed) >= batch {
            self.pub_pos.store(ph, Relaxed);
            self.publish();
        }
    }

    fn consumer_poll(&self, tail: u64, prev_id: u32) -> u64 {
        loop {
            let mut h = self.head.0.load(Acquire);
            if h != tail {
                return h;
            }
            let c0 = enc_cnt();
            loop {
                h = self.head.0.load(Acquire);
                if h != tail {
                    return h;
                }
                if (TWO.load(Relaxed) != 0 && (prev_id == E_SUBMIT || prev_id == E_RESET))
                    || spin_over(c0)
                {
                    break;
                }
                wait_change(&self.head.0, tail);
            }
            let s = self.cseq.load(SeqCst);
            self.csleep.store(1, SeqCst);
            core::sync::atomic::fence(SeqCst);
            if self.head.0.load(SeqCst) == tail {
                let (rc, err) = fwait_checked(&self.cseq, s);
                if rc != 0 && err == ETIMEDOUT_VAL && self.head.0.load(SeqCst) != tail {
                    static WAKE_LOGS: AtomicI32 = AtomicI32::new(0);
                    if WAKE_LOGS.fetch_add(1, Relaxed) < 8 {
                        rt_config::log::log(format_args!(
                            "[RED] vk: command encoder: woke by its timeout with calls waiting (head {}, tail {tail}, sleep flag {})",
                            self.head.0.load(Relaxed),
                            self.csleep.load(Relaxed),
                        ));
                    }
                }
            }
            self.csleep.store(0, SeqCst);
        }
    }

    fn consumer_advance(&self, tail: u64, tpub: &mut u64, head: u64) -> u64 {
        let every = u64::from(TAIL_EVERY.load(Relaxed));
        if tail == head || tail.wrapping_sub(*tpub) >= every || self.pwait.load(Relaxed) != 0 {
            *tpub = tail;
            self.tail.store(tail, SeqCst);
            core::sync::atomic::fence(SeqCst);
            if self.pwait.load(SeqCst) != 0 && tail >= self.pwant.load(SeqCst) {
                self.pseq.fetch_add(1, SeqCst);
                fwake(&self.pseq);
            }
            if tail == head {
                return self.head.0.load(Acquire);
            }
        }
        head
    }
}

static LANES: [EncLane; 2] = [EncLane::new(), EncLane::new()];
static ACTIVE_LANE: AtomicUsize = AtomicUsize::new(0);
static TWO: AtomicI32 = AtomicI32::new(0);
static PARTS: AtomicU32 = AtomicU32::new(0);
static TURN: AtomicU32 = AtomicU32::new(0);
static BATCH: AtomicU32 = AtomicU32::new(4096);
static TAIL_EVERY: AtomicU32 = AtomicU32::new(16384);
static SPIN_CNT: AtomicU64 = AtomicU64::new(0);
static N_CALLS: Line<AtomicU64> = Line(AtomicU64::new(0));
static N_DIRECT: AtomicU64 = AtomicU64::new(0);
static N_WAITS: AtomicU64 = AtomicU64::new(0);
static WAIT_NS: AtomicU64 = AtomicU64::new(0);
static BUSY_NS: AtomicU64 = AtomicU64::new(0);
static TURN_NS: AtomicU64 = AtomicU64::new(0);
static WAIT_ALL: AtomicU64 = AtomicU64::new(0);
static LOST_WAKES: AtomicU64 = AtomicU64::new(0);

#[cfg(any(target_os = "linux", target_os = "android"))]
const ETIMEDOUT_VAL: i32 = libc::ETIMEDOUT;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const ETIMEDOUT_VAL: i32 = 110;

fn lane_of(idx: u32) -> &'static EncLane {
    &LANES[(idx as usize) & 1]
}

#[inline]
fn active_lane() -> &'static EncLane {
    &LANES[ACTIVE_LANE.load(Relaxed) & 1]
}

#[inline]
pub(crate) fn rec_alloc_fast(id: u32, n: usize) -> *mut PnVkbEncHdr {
    active_lane().rec_alloc(id, n, true)
}

#[inline]
pub(crate) fn rec_done_fast(n: usize) {
    active_lane().rec_done(n);
}

fn spin_over(c0: u64) -> bool {
    enc_cnt().wrapping_sub(c0) >= SPIN_CNT.load(Relaxed)
}

#[cfg(unix)]
fn mono_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid writable local timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec as u64)
        .wrapping_mul(1_000_000_000)
        .wrapping_add(ts.tv_nsec as u64)
}

#[cfg(not(unix))]
fn mono_ns() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

#[cfg(target_arch = "aarch64")]
fn enc_cnt() -> u64 {
    let v: u64;
    // SAFETY: reading virtual counter register is unprivileged on ARM64 Linux/Android.
    unsafe { core::arch::asm!("mrs {}, cntvct_el0", out(reg) v, options(nostack, nomem)) };
    v
}

#[cfg(not(target_arch = "aarch64"))]
fn enc_cnt() -> u64 {
    mono_ns()
}

#[cfg(target_arch = "aarch64")]
fn enc_hz() -> u64 {
    let f: u64;
    // SAFETY: reading counter frequency register is unprivileged on ARM64 Linux/Android.
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) f, options(nostack, nomem)) };
    f
}

#[cfg(not(target_arch = "aarch64"))]
fn enc_hz() -> u64 {
    1_000_000_000
}

#[cfg(target_arch = "aarch64")]
fn wait_change(a: &AtomicU64, old: u64) -> u64 {
    let v: u64;
    // SAFETY: exclusive monitor load on `a` followed by WFE when unchanged.
    unsafe {
        core::arch::asm!(
            "ldaxr {v}, [{p}]",
            "cmp {v}, {old}",
            "b.ne 1f",
            "wfe",
            "1:",
            v = out(reg) v,
            p = in(reg) a.as_ptr(),
            old = in(reg) old,
            options(nostack),
        );
    }
    v
}

#[cfg(not(target_arch = "aarch64"))]
fn wait_change(a: &AtomicU64, old: u64) -> u64 {
    let v = a.load(Acquire);
    if v == old {
        core::hint::spin_loop();
    }
    v
}

#[cfg(any(target_os = "linux", target_os = "android"))]
const FUTEX_WAIT_PRIVATE: i32 = libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG;
#[cfg(any(target_os = "linux", target_os = "android"))]
const FUTEX_WAKE_PRIVATE: i32 = libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG;

#[cfg(target_os = "android")]
unsafe fn errno_ptr() -> *mut c_int {
    // SAFETY: returns this thread's errno slot on Android Bionic.
    unsafe { libc::__errno() }
}

#[cfg(target_os = "linux")]
unsafe fn errno_ptr() -> *mut c_int {
    // SAFETY: returns this thread's errno slot on Linux glibc/musl.
    unsafe { libc::__errno_location() }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn fwait_errno(a: &AtomicU32, v: u32) -> (libc::c_long, i32) {
    let ts = libc::timespec {
        tv_sec: 1,
        tv_nsec: 0,
    };
    // SAFETY: Linux private futex wait with 1-second bounded timeout.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_futex,
            a.as_ptr(),
            FUTEX_WAIT_PRIVATE,
            v,
            &ts as *const libc::timespec,
            null_mut::<u32>(),
            0u32,
        )
    };
    let err = if rc != 0 {
        // SAFETY: reads thread-local errno immediately after syscall.
        unsafe { *errno_ptr() }
    } else {
        0
    };
    (rc, err)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn fwait_errno(_a: &AtomicU32, _v: u32) -> (libc::c_long, i32) {
    std::thread::yield_now();
    (0, 0)
}

fn fwait_checked(a: &AtomicU32, v: u32) -> (libc::c_long, i32) {
    let (rc, err) = fwait_errno(a, v);
    if rc != 0 && err == ETIMEDOUT_VAL && a.load(SeqCst) != v {
        LOST_WAKES.fetch_add(1, Release);
    }
    (rc, err)
}

fn fwait(a: &AtomicU32, v: u32) {
    let _ = fwait_checked(a, v);
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn fwake(a: &AtomicU32) {
    // SAFETY: Linux private futex wake for one waiter.
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            a.as_ptr(),
            FUTEX_WAKE_PRIVATE,
            1i32,
            null_mut::<libc::timespec>(),
            null_mut::<u32>(),
            0u32,
        );
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn fwake(_a: &AtomicU32) {}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_ring_alloc(lane: u32) -> c_int {
    c_int::from(lane_of(lane).alloc_ring())
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_ring_ptr(lane: u32) -> *mut u8 {
    lane_of(lane).ring.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_set_up(lane: u32, up: c_int) {
    lane_of(lane).up.store(up, Release);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_up(lane: u32) -> c_int {
    lane_of(lane).up.load(Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_set_tid(lane: u32, tid: c_int) {
    lane_of(lane).tid.store(tid, Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_tid(lane: u32) -> c_int {
    lane_of(lane).tid.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_set_running(lane: u32, id: c_int) {
    lane_of(lane).running.0.store(id, Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_set_active(lane: u32) {
    ACTIVE_LANE.store((lane as usize) & 1, Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_toggle_active() {
    ACTIVE_LANE.store(1 - (ACTIVE_LANE.load(Relaxed) & 1), Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_active() -> u32 {
    (ACTIVE_LANE.load(Relaxed) & 1) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lane_ph(lane: u32) -> u64 {
    lane_of(lane).ph.0.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_config(two: c_int, batch: u32, spin_us: u32, tail_every: u32) {
    TWO.store(c_int::from(two != 0), Relaxed);
    BATCH.store(batch.min(1 << 20), Relaxed);
    let us = u64::from(spin_us.min(100_000));
    SPIN_CNT.store(us.saturating_mul(enc_hz()) / 1_000_000, Relaxed);
    TAIL_EVERY.store(tail_every.min(1 << 20), Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_two() -> c_int {
    TWO.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_next_part() -> u32 {
    PARTS.fetch_add(1, Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_turn_wait(turn: u32) {
    let mut t0 = 0u64;
    loop {
        let cur = TURN.load(SeqCst);
        if cur == turn {
            break;
        }
        if t0 == 0 {
            t0 = mono_ns();
        }
        fwait(&TURN, cur);
    }
    if t0 != 0 {
        TURN_NS.fetch_add(mono_ns().saturating_sub(t0), Relaxed);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_turn_done(turn: u32) {
    TURN.store(turn.wrapping_add(1), SeqCst);
    fwake(&TURN);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_rec_alloc(id: u32, n: usize) -> *mut c_void {
    rec_alloc_fast(id, n).cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_rec_done(n: usize) {
    rec_done_fast(n);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_flush_pub() {
    active_lane().flush_pub();
}

pub(crate) fn wait_active_lane() {
    active_lane().flush_and_wait();
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_sync_lanes() {
    active_lane().flush_pub();
    for lane in &LANES {
        let ph = lane.ph.0.load(Relaxed);
        if ph != lane.tail.load(Acquire) {
            lane.wait_tail(ph, true);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_note_direct() {
    N_DIRECT.fetch_add(1, Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_note_busy(ns: u64) {
    BUSY_NS.fetch_add(ns, Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_waits() -> u64 {
    WAIT_ALL.load(Relaxed)
}

/// Count of futex timeouts where the waited word had already changed (must stay 0).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_lost_wakes() -> u64 {
    LOST_WAKES.load(Acquire)
}

/// Fills `*out` with the encoder statistics since the last call and resets the per-interval sums.
///
/// # Safety
///
/// `out` must be null or writable for one `PnVkbEncStats`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_enc_stats_take(out: *mut PnVkbEncStats) {
    if out.is_null() {
        return;
    }
    let stats = PnVkbEncStats {
        calls: N_CALLS.0.swap(0, Relaxed),
        direct: N_DIRECT.swap(0, Relaxed),
        waits: N_WAITS.swap(0, Relaxed),
        wait_ns: WAIT_NS.swap(0, Relaxed),
        busy_ns: BUSY_NS.swap(0, Relaxed),
        turn_ns: TURN_NS.swap(0, Relaxed),
        two: TWO.load(Relaxed) != 0,
    };
    // SAFETY: valid writable pointer per contract.
    unsafe { out.write(stats) };
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_consumer_poll(lane: u32, tail: u64, prev_id: u32) -> u64 {
    lane_of(lane).consumer_poll(tail, prev_id)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_consumer_head(lane: u32) -> u64 {
    lane_of(lane).head.0.load(Acquire)
}

/// Advances the consumer tail for `lane`, waking the producer when needed.
///
/// # Safety
///
/// `tpub` must be a valid writable pointer to the consumer's last-published tail position.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_enc_consumer_advance(
    lane: u32,
    tail: u64,
    tpub: *mut u64,
    head: u64,
) -> u64 {
    if tpub.is_null() {
        return head;
    }
    // SAFETY: valid writable pointer per contract.
    unsafe { lane_of(lane).consumer_advance(tail, &mut *tpub, head) }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_consumer_sleeping(lane: u32) -> c_int {
    lane_of(lane).csleep.load(Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_mono_ns() -> u64 {
    mono_ns()
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_cnt() -> u64 {
    enc_cnt()
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_hz() -> u64 {
    enc_hz()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn ring_allocation_zeroes_trailing_room_and_wraps() {
        let lane = EncLane::new();
        assert!(lane.alloc_ring());
        let base = lane.ring.load(Acquire);
        assert!(!base.is_null());
        // SAFETY: `base` owns `PN_VKB_ENC_RING + PN_VKB_ENC_RING_ROOM` zeroed bytes.
        let tail_room =
            unsafe { core::slice::from_raw_parts(base.add(PN_VKB_ENC_RING), PN_VKB_ENC_RING_ROOM) };
        assert!(tail_room.iter().all(|&b| b == 0));

        // Fill near the end so the next allocation must insert an E_WRAP record.
        let step = PN_VKB_ENC_RING - 16;
        let first = lane.rec_alloc(42, step, false);
        assert!(!first.is_null());
        lane.rec_done(step);
        // Simulate consumer having drained the first record so the wrapped allocation has room.
        lane.tail.store(step as u64, Release);
        let wrapped = lane.rec_alloc(7, 64, false);
        assert_eq!(wrapped.cast::<u8>(), base);
        // SAFETY: wrap header was written at offset `step`.
        let wrap_hdr = unsafe { base.add(step).cast::<PnVkbEncHdr>().read() };
        assert_eq!((wrap_hdr.id, wrap_hdr.size), (E_WRAP, 16));
        lane.rec_done(64);
        lane.flush_pub();
        assert_eq!(lane.ph.0.load(Relaxed), PN_VKB_ENC_RING as u64 + 64);

        let layout = Layout::from_size_align(PN_VKB_ENC_RING + PN_VKB_ENC_RING_ROOM, 64).unwrap();
        // SAFETY: `base` was allocated with `layout` and is exclusively owned here.
        unsafe { dealloc(base, layout) };
    }

    #[test]
    fn spsc_lane_handles_wrap_and_full_ring_without_lost_wake() {
        let lane = Arc::new(EncLane::new());
        assert!(lane.alloc_ring());
        let cons = Arc::clone(&lane);
        let count = 600u32;
        let payload = 32_768usize;
        let rec_size = 8 + payload;
        let worker = thread::spawn(move || {
            let base = cons.ring.load(Acquire);
            let mut tail = 0u64;
            let mut tpub = 0u64;
            let mut seen = 0u32;
            while seen < count {
                let mut head = cons.consumer_poll(tail, 0);
                while tail != head {
                    let pos = (tail % PN_VKB_ENC_RING as u64) as usize;
                    // SAFETY: producer wrote complete records strictly inside `PN_VKB_ENC_RING`.
                    let hdr = unsafe { base.add(pos).cast::<PnVkbEncHdr>().read() };
                    if hdr.id != E_WRAP {
                        assert_eq!(hdr.id, 100 + seen);
                        assert_eq!(hdr.size as usize, rec_size);
                        seen += 1;
                    }
                    tail += u64::from(hdr.size);
                    head = cons.consumer_advance(tail, &mut tpub, head);
                }
            }
        });
        for i in 0..count {
            let ptr = lane.rec_alloc(100 + i, rec_size, false);
            assert!(!ptr.is_null());
            lane.rec_done(rec_size);
        }
        lane.flush_pub();
        lane.wait_tail(lane.ph.0.load(Relaxed), false);
        worker.join().unwrap();
        assert!(lane.ph.0.load(Relaxed) > 2 * PN_VKB_ENC_RING as u64);

        let base = lane.ring.load(Acquire);
        let layout = Layout::from_size_align(PN_VKB_ENC_RING + PN_VKB_ENC_RING_ROOM, 64).unwrap();
        // SAFETY: worker joined; exclusive ownership.
        unsafe { dealloc(base, layout) };
        assert_eq!(pn_vkb_enc_lost_wakes(), 0);
    }

    #[test]
    fn rec_alloc_rejects_oversized_or_unaligned_size() {
        assert!(!rec_size_ok(0));
        assert!(!rec_size_ok(4));
        assert!(!rec_size_ok(12));
        assert!(!rec_size_ok(PN_VKB_ENC_RING + 8));
        assert!(rec_size_ok(8));
        assert!(rec_size_ok(PN_VKB_ENC_RING));
        let lane = EncLane::new();
        assert!(lane.alloc_ring());
        assert!(!lane.rec_alloc(1, 8, false).is_null());
        let base = lane.ring.load(Acquire);
        let layout = Layout::from_size_align(PN_VKB_ENC_RING + PN_VKB_ENC_RING_ROOM, 64).unwrap();
        // SAFETY: exclusive ownership.
        unsafe { dealloc(base, layout) };
    }

    #[test]
    fn tail_cache_stays_conservative_and_advances_after_consumer() {
        let lane = EncLane::new();
        assert!(lane.alloc_ring());
        let chunk = PN_VKB_ENC_RING / 2;
        assert!(!lane.rec_alloc(1, chunk, false).is_null());
        lane.rec_done(chunk);
        assert!(!lane.rec_alloc(2, chunk, false).is_null());
        lane.rec_done(chunk);
        // Cached tail starts at 0 and must refresh from consumer `tail` once full.
        assert_eq!(lane.tail_cache.load(Relaxed), 0);
        lane.tail.store(chunk as u64, Release);
        assert!(!lane.rec_alloc(3, chunk, false).is_null());
        assert_eq!(lane.tail_cache.load(Relaxed), chunk as u64);
        lane.rec_done(chunk);
        let base = lane.ring.load(Relaxed);
        let layout = Layout::from_size_align(PN_VKB_ENC_RING + PN_VKB_ENC_RING_ROOM, 64).unwrap();
        // SAFETY: exclusive ownership.
        unsafe { dealloc(base, layout) };
    }

    #[test]
    fn flush_and_wait_publishes_small_record_before_waiting() {
        let lane = Arc::new(EncLane::new());
        assert!(lane.alloc_ring());
        let cons = Arc::clone(&lane);
        let ran = Arc::new(core::sync::atomic::AtomicBool::new(false));
        let ran_w = Arc::clone(&ran);
        let worker = thread::spawn(move || {
            let base = cons.ring.load(Relaxed);
            let mut tail = 0u64;
            let mut tpub = 0u64;
            let mut head = cons.consumer_poll(tail, 0);
            while tail != head {
                let pos = (tail % PN_VKB_ENC_RING as u64) as usize;
                // SAFETY: producer wrote a complete 8-byte header inside the ring.
                let hdr = unsafe { base.add(pos).cast::<PnVkbEncHdr>().read() };
                if hdr.id == 77 {
                    ran_w.store(true, Release);
                }
                tail += u64::from(hdr.size);
                head = cons.consumer_advance(tail, &mut tpub, head);
            }
        });
        // Small record stays below BATCH (4096); flush_and_wait must publish it before waiting.
        assert!(!lane.rec_alloc(77, 16, false).is_null());
        lane.rec_done(16);
        lane.flush_and_wait();
        assert!(ran.load(Acquire));
        worker.join().unwrap();
        let base = lane.ring.load(Relaxed);
        let layout = Layout::from_size_align(PN_VKB_ENC_RING + PN_VKB_ENC_RING_ROOM, 64).unwrap();
        // SAFETY: worker joined; exclusive ownership.
        unsafe { dealloc(base, layout) };
    }
}
