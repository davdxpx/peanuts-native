// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold present-path diagnostics and deadline helpers moved from `vka_present.c`.
//!
//! Under `diag::host` (`/// cbindgen:ignore`): no `pn_vk_backend.h` regeneration needed
//! and zero FFI overhead on normal frame presents.

use super::replay::vka_rt_cfg;
use super::{red, say};
use crate::present::{
    PnVkbGuestWindow, PnVkbPanelLineInput, PnVkbScalerPlan, pn_vkb_guest_window_enter,
    pn_vkb_guest_window_invalidate, pn_vkb_present_fps_target, pn_vkb_present_panel_line,
};
use core::ffi::{c_char, c_int, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use rt_config::env_store::pn_rt_env_get;
use rt_scheduler::PN_ACQ_TIMEOUTS;

unsafe extern "C" {
    fn pn_sched_panel_spread(iv_ms: *const f64, n: u32, refresh_ms: f64, out: *mut u32);
    fn pn_sched_acq_wait_text(b: *mut c_char, n: usize);
    fn vka_fp_host(who: *const c_char) -> u64;
    fn vka_rt_selftest_frames() -> c_int;
    fn nxhost_vk_selftest(window: *mut c_void, frames: c_int) -> c_int;
}

const NS_PER_SEC: i64 = 1_000_000_000;
const SETTLE_SLACK_MS: f64 = 50.0;
const ERR_LOG_CAP: u32 = 8;
const WAIT_CLAMP_LOG_CAP: u32 = 4;

const ERR_ACQ_TIMEOUT: c_int = 0;
const ERR_ACQ: c_int = 1;
const ERR_SUBMIT: c_int = 2;
const ERR_PRESENT: c_int = 3;

static WARN_FSR_TOLD: AtomicBool = AtomicBool::new(false);
static WARN_FSR_NO_VIEW_TOLD: AtomicBool = AtomicBool::new(false);
static WARN_CRT_TOLD: AtomicBool = AtomicBool::new(false);
static WARN_SGSR_TOLD: AtomicBool = AtomicBool::new(false);
static WAIT_CLAMP_LOGS: AtomicU32 = AtomicU32::new(0);
static GATE_AFTER_PRESENT: AtomicI32 = AtomicI32::new(-1);
static FPS_TARGET_CACHE: AtomicI32 = AtomicI32::new(-1);
static FIRST_WINDOW: AtomicBool = AtomicBool::new(true);
static GUEST_WIN: std::sync::Mutex<PnVkbGuestWindow> = std::sync::Mutex::new(PnVkbGuestWindow {
    epoch: 0,
    users: 0,
    available: false,
});
static ERR_COUNTS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// Shared window-handoff slots owned by `vka_present.c` (accessed strictly under `pmu`).
#[repr(C)]
pub struct WindowCtx {
    pub pmu: *mut c_void,
    pub pcv: *mut c_void,
    pub win_new: *mut *mut c_void,
    pub win_gen: *mut u64,
    pub win_ack: *const u64,
    pub thread_up: *const c_int,
    pub acquire: Option<unsafe extern "C" fn(*mut c_void)>,
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
}

fn guest_win() -> std::sync::MutexGuard<'static, PnVkbGuestWindow> {
    GUEST_WIN.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn_selftest(frames: c_int) {
    let _ = std::thread::Builder::new()
        .name("vk-selftest".to_owned())
        .spawn(move || {
            // SAFETY: static NUL-terminated thread label.
            unsafe {
                vka_fp_host(c"vk-selftest".as_ptr());
            }
            // SAFETY: null window runs headless selftest.
            let r = unsafe { nxhost_vk_selftest(null_mut(), frames) };
            let status = if r != 0 { "FAILED" } else { "passed" };
            say!("selftest (NXHOST_VK_SELFTEST) ended: {status}");
        });
}

fn should_start_selftest(first: &AtomicBool, has_win: bool, frames: c_int) -> bool {
    if !has_win {
        return false;
    }
    first.swap(false, Relaxed) && frames > 0
}

/// Replaces the pending `ANativeWindow` handed off from the UI thread to the present thread.
///
/// # Safety
/// `ctx` must point to live window-handoff slots; `acquire`/`release` must match `ANativeWindow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_pres_set_window(ctx: *const WindowCtx, w: *mut c_void) {
    // SAFETY: per contract.
    let c = unsafe { &*ctx };
    if !w.is_null() {
        if let Some(acq) = c.acquire {
            // SAFETY: per contract.
            unsafe { acq(w) };
        }
    }
    let pmu = c.pmu.cast::<libc::pthread_mutex_t>();
    let pcv = c.pcv.cast::<libc::pthread_cond_t>();
    // SAFETY: `pmu` protects `win_new`, `win_gen`, `win_ack`, `thread_up`, and `GUEST_WIN`.
    unsafe {
        libc::pthread_mutex_lock(pmu);
        if w != *c.win_new {
            let mut gw = guest_win();
            pn_vkb_guest_window_invalidate(&mut gw);
            while gw.users != 0 {
                drop(gw);
                libc::pthread_cond_wait(pcv, pmu);
                gw = guest_win();
            }
            gw.available = !w.is_null();
        }
        if !(*c.win_new).is_null() {
            if let Some(rel) = c.release {
                rel(*c.win_new);
            }
        }
        *c.win_new = w;
        *c.win_gen = (*c.win_gen).wrapping_add(1);
        let target_gen = *c.win_gen;
        libc::pthread_cond_broadcast(pcv);
        if w.is_null() && *c.thread_up != 0 {
            let mut dl = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            libc::clock_gettime(libc::CLOCK_REALTIME, &mut dl);
            dl.tv_sec += 2;
            while *c.win_ack < target_gen {
                if libc::pthread_cond_timedwait(pcv, pmu, &dl) != 0 {
                    red!("the present thread did not let the window go within 2 s");
                    break;
                }
            }
        }
        libc::pthread_mutex_unlock(pmu);
    }
    let suffix = if w.is_null() {
        " (none: presents are dropped)"
    } else {
        ""
    };
    say!("window {w:p}{suffix}");
    if !w.is_null() && FIRST_WINDOW.load(Relaxed) {
        // SAFETY: plain config query.
        let frames = unsafe { vka_rt_selftest_frames() };
        if should_start_selftest(&FIRST_WINDOW, true, frames) {
            spawn_selftest(frames);
        }
    }
}

/// Borrows the pending window for guest WSI while NVN does not own presentation.
///
/// # Safety
/// `ctx` and `epoch` must be valid writable/readable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_pres_guest_acquire(
    ctx: *const WindowCtx,
    epoch: *mut u64,
) -> *mut c_void {
    // SAFETY: per contract.
    let c = unsafe { &*ctx };
    let pmu = c.pmu.cast::<libc::pthread_mutex_t>();
    // SAFETY: `pmu` serializes access to `win_new`, `thread_up`, and `GUEST_WIN`.
    unsafe {
        libc::pthread_mutex_lock(pmu);
        let mut gw = guest_win();
        *epoch = gw.epoch;
        let w = if *c.thread_up == 0
            && !(*c.win_new).is_null()
            && pn_vkb_guest_window_enter(&mut gw, *epoch)
        {
            *c.win_new
        } else {
            null_mut()
        };
        drop(gw);
        if !w.is_null() {
            if let Some(acq) = c.acquire {
                acq(w);
            }
        }
        libc::pthread_mutex_unlock(pmu);
        w
    }
}

/// Enters a guest WSI borrow section for `epoch`.
///
/// # Safety
/// `ctx` must point to live window-handoff slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_pres_guest_begin(ctx: *const WindowCtx, epoch: u64) -> *mut c_void {
    // SAFETY: per contract.
    let c = unsafe { &*ctx };
    let pmu = c.pmu.cast::<libc::pthread_mutex_t>();
    // SAFETY: `pmu` serializes access to `win_new`, `thread_up`, and `GUEST_WIN`.
    unsafe {
        libc::pthread_mutex_lock(pmu);
        let mut gw = guest_win();
        let w = if *c.thread_up == 0 && pn_vkb_guest_window_enter(&mut gw, epoch) {
            *c.win_new
        } else {
            null_mut()
        };
        drop(gw);
        libc::pthread_mutex_unlock(pmu);
        w
    }
}

/// Ends a guest WSI borrow section and wakes `vka_pres_set_window` when drained.
///
/// # Safety
/// `ctx` must point to live window-handoff slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_pres_guest_end(ctx: *const WindowCtx) {
    // SAFETY: per contract.
    let c = unsafe { &*ctx };
    let pmu = c.pmu.cast::<libc::pthread_mutex_t>();
    let pcv = c.pcv.cast::<libc::pthread_cond_t>();
    // SAFETY: `pmu` serializes access to `GUEST_WIN`.
    unsafe {
        libc::pthread_mutex_lock(pmu);
        let mut gw = guest_win();
        gw.users = gw.users.saturating_sub(1);
        let wake = gw.users == 0 && !gw.available;
        drop(gw);
        if wake {
            libc::pthread_cond_broadcast(pcv);
        }
        libc::pthread_mutex_unlock(pmu);
    }
}

/// Returns the acquisition fence for a presented ticket (identity on Android).
#[unsafe(no_mangle)]
pub extern "C" fn gpb_acquire_fence(presented: u64) -> u64 {
    presented
}

/// No-op on Android (no external video window texture hook).
#[unsafe(no_mangle)]
pub extern "C" fn gpb_xv_window_tex(_serial: u64) {}

/// Display link is absent on Android.
#[unsafe(no_mangle)]
pub extern "C" fn gpb_link_active() -> c_int {
    0
}

/// Display link is absent on Android.
#[unsafe(no_mangle)]
pub extern "C" fn gpb_link_rate() -> c_int {
    0
}

/// Display link is absent on Android.
#[unsafe(no_mangle)]
pub extern "C" fn gpb_link_stalled() -> c_int {
    0
}

/// Display link is absent on Android; zeroes optional output pointers.
///
/// # Safety
/// Non-null output pointers must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpb_link_tick(
    _n: u64,
    target: *mut f64,
    lead_ms: *mut f64,
    ticks: *mut c_int,
    gap_ms: *mut f64,
) -> c_int {
    // SAFETY: each optional non-null pointer is writable per contract.
    unsafe {
        if !target.is_null() {
            *target = 0.0;
        }
        if !lead_ms.is_null() {
            *lead_ms = 0.0;
        }
        if !ticks.is_null() {
            *ticks = 0;
        }
        if !gap_ms.is_null() {
            *gap_ms = 0.0;
        }
    }
    0
}

/// Display link is absent on Android.
#[unsafe(no_mangle)]
pub extern "C" fn gpb_link_wait_tick(_vsyncs: c_int, _timeout_ns: u64) -> c_int {
    0
}

/// Display link is absent on Android.
#[unsafe(no_mangle)]
pub extern "C" fn gpb_link_wait_ticks(_ticks: c_int, _timeout_ns: u64) -> c_int {
    0
}

/// Returns the cached target frame rate from runtime config (defaults to `60`).
#[unsafe(no_mangle)]
pub extern "C" fn gpb_fps_target() -> c_int {
    let cached = FPS_TARGET_CACHE.load(Relaxed);
    if cached >= 0 {
        return cached;
    }
    // SAFETY: `vka_rt_cfg` returns null or the process config pointer.
    let cfg = unsafe { vka_rt_cfg() };
    if cfg.is_null() {
        return 60;
    }
    // SAFETY: `cfg` is non-null and valid.
    let val = unsafe { pn_vkb_present_fps_target(cfg) };
    FPS_TARGET_CACHE.store(val, Relaxed);
    val
}

fn panel_ref_ms(panel_ns: u64, seed_ns: u64) -> f64 {
    if panel_ns != 0 {
        panel_ns as f64 / 1e6
    } else if seed_ns != 0 {
        seed_ns as f64 / 1e6
    } else {
        1000.0 / 60.0
    }
}

/// Formats and logs one panel statistics line for the game thread summary window.
///
/// # Safety
/// `iv_ms` must cover `n` readable entries when `n > 0`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_pres_panel_line(
    frame: u64,
    iv_ms: *const f64,
    n: u32,
    nominal_ns: u64,
    tick_ns: u64,
    panel_ns: u64,
    seed_ns: u64,
    pace_panel: c_int,
    local_play: c_int,
    grid_on: c_int,
    grid_timed: u32,
    grid_presents: u32,
    grid_late: u32,
    comp_state: c_int,
    comp_polls: u32,
) {
    let ref_ms = panel_ref_ms(panel_ns, seed_ns);
    let mut hist = [0u32; 6];
    let mut acq = [0 as c_char; 160];
    let mut line = [0 as c_char; 512];
    // SAFETY: `iv_ms` covers `n` items; stack buffers hold exact capacities.
    unsafe {
        pn_sched_panel_spread(iv_ms, n, ref_ms, hist.as_mut_ptr());
        pn_sched_acq_wait_text(acq.as_mut_ptr(), acq.len());
    }
    let input = PnVkbPanelLineInput {
        frame,
        panel_ns,
        seed_ns,
        nominal_ns,
        tick_ns,
        pace_panel: pace_panel != 0,
        local_play: local_play != 0,
        grid_on: grid_on != 0,
        grid_timed,
        grid_presents,
        grid_late,
        hist,
        comp_state,
        comp_polls,
    };
    // SAFETY: `input`, `acq`, and `line` are valid for the call.
    unsafe {
        pn_vkb_present_panel_line(&input, acq.as_ptr(), line.as_mut_ptr(), line.len());
        say!("{}", super::text(line.as_ptr()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScalerLogKind {
    Fsr,
    FsrNoView,
    Crt,
    Sgsr,
}

#[allow(clippy::too_many_arguments)]
fn scaler_warn_messages(
    sp: &PnVkbScalerPlan,
    idx: u32,
    cw: c_int,
    ch: c_int,
    dw: c_int,
    dh: c_int,
    usage: u32,
    has_view: bool,
) -> Vec<(ScalerLogKind, String)> {
    let mut out = Vec::new();
    let lin = c_int::from(sp.linear);
    if sp.warn_fsr {
        out.push((
            ScalerLogKind::Fsr,
            format!(
                "FSR wanted but not used: blit {}, picture {cw}x{ch} -> {dw}x{dh}, \
                 usage {usage:#x}, linear filter {lin}",
                sp.blit
            ),
        ));
    }
    if !sp.fsr_needs_renew && sp.warn_fsr_no_view {
        out.push((
            ScalerLogKind::FsrNoView,
            format!("FSR: swapchain image {idx} has no attachment view: blitted"),
        ));
    }
    if sp.warn_crt {
        out.push((
            ScalerLogKind::Crt,
            format!(
                "CRT wanted but not used: usage {usage:#x}, linear filter {lin}, \
                 attachment view {}",
                c_int::from(has_view)
            ),
        ));
    }
    if sp.warn_sgsr {
        out.push((
            ScalerLogKind::Sgsr,
            format!(
                "SGSR 1 wanted but not used: picture {cw}x{ch} -> {dw}x{dh}, \
                 usage {usage:#x}, linear filter {lin}, attachment view {}",
                c_int::from(has_view)
            ),
        ));
    }
    out
}

/// Logs one-shot scaler fallback warnings decided by `pn_vkb_present_scaler_decide`.
///
/// # Safety
/// `sp` must be null or point to a valid `PnVkbScalerPlan`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_pres_scaler_warn_log(
    sp: *const PnVkbScalerPlan,
    idx: u32,
    cw: c_int,
    ch: c_int,
    dw: c_int,
    dh: c_int,
    usage: u32,
    has_view: c_int,
) {
    // SAFETY: caller passes null or a valid `PnVkbScalerPlan`.
    let Some(plan) = (unsafe { sp.as_ref() }) else {
        return;
    };
    for (kind, msg) in scaler_warn_messages(plan, idx, cw, ch, dw, dh, usage, has_view != 0) {
        match kind {
            ScalerLogKind::Fsr => {
                if !WARN_FSR_TOLD.swap(true, Relaxed) {
                    say!("{msg}");
                }
            }
            ScalerLogKind::FsrNoView => {
                if !WARN_FSR_NO_VIEW_TOLD.swap(true, Relaxed) {
                    red!("{msg}");
                }
            }
            ScalerLogKind::Crt => {
                if !WARN_CRT_TOLD.swap(true, Relaxed) {
                    say!("{msg}");
                }
            }
            ScalerLogKind::Sgsr => {
                if !WARN_SGSR_TOLD.swap(true, Relaxed) {
                    say!("{msg}");
                }
            }
        }
    }
}

fn clamp_wait_fence(want: u64, tl_queued: u64) -> (u64, bool) {
    if want > tl_queued {
        (tl_queued, true)
    } else {
        (want, false)
    }
}

/// Clamps a present submission's wait fence to `tl_queued` to prevent wait-before-signal deadlocks.
#[unsafe(no_mangle)]
pub extern "C" fn vka_pres_clamp_wait_fence(ticket: u64, want: u64, tl_queued: u64) -> u64 {
    let (clamped, did_clamp) = clamp_wait_fence(want, tl_queued);
    if did_clamp && WAIT_CLAMP_LOGS.fetch_add(1, Relaxed) < WAIT_CLAMP_LOG_CAP {
        red!(
            "present ticket {ticket} waited for fence {want}, {tl_queued} is the last \
             handed to the queue: waits for that"
        );
    }
    clamped
}

fn format_err_msg(kind: c_int, code: c_int) -> Option<String> {
    match kind {
        ERR_ACQ_TIMEOUT => Some(format!(
            "vkAcquireNextImageKHR timed out {PN_ACQ_TIMEOUTS} times in a row: a new swapchain"
        )),
        ERR_ACQ => Some(format!("vkAcquireNextImageKHR {code}")),
        ERR_SUBMIT => Some(format!("present submission {code}")),
        ERR_PRESENT => Some(format!("vkQueuePresentKHR {code}")),
        _ => None,
    }
}

fn take_err_slot(counter: &AtomicU32) -> bool {
    counter.fetch_add(1, Relaxed) < ERR_LOG_CAP
}

/// Logs a capped present-path error line (`8` messages maximum per error kind).
#[unsafe(no_mangle)]
pub extern "C" fn vka_pres_err_log(kind: c_int, code: c_int) {
    let Ok(slot) = usize::try_from(kind) else {
        return;
    };
    let Some(counter) = ERR_COUNTS.get(slot) else {
        return;
    };
    if let Some(msg) = format_err_msg(kind, code) {
        if take_err_slot(counter) {
            red!("{msg}");
        }
    }
}

fn gate_after_present_enabled() -> bool {
    let cached = GATE_AFTER_PRESENT.load(Relaxed);
    if cached >= 0 {
        return cached != 0;
    }
    // SAFETY: static NUL-terminated env var name.
    let val = unsafe { pn_rt_env_get(c"DM_VK_GATE_AFTER_PRESENT".as_ptr()) };
    let on = if val.is_null() {
        false
    } else {
        // SAFETY: `pn_rt_env_get` returns null or a valid C string.
        unsafe { *val.cast::<u8>() == b'1' }
    };
    GATE_AFTER_PRESENT.store(c_int::from(on), Relaxed);
    on
}

fn add_settle_deadline(ms: f64, now_sec: i64, now_nsec: i64) -> Option<(i64, i64)> {
    if !(ms > 0.0) || !ms.is_finite() {
        return None;
    }
    let ns = ((ms + SETTLE_SLACK_MS) * 1e6) as i64;
    let total_ns = now_nsec.saturating_add(ns % NS_PER_SEC);
    let carry = total_ns / NS_PER_SEC;
    let rem_ns = total_ns % NS_PER_SEC;
    Some((
        now_sec.saturating_add(ns / NS_PER_SEC).saturating_add(carry),
        rem_ns,
    ))
}

/// Checks `DM_VK_GATE_AFTER_PRESENT` (latched once) and computes the absolute settle deadline.
///
/// # Safety
/// `out_sec` and `out_nsec` must be valid writable pointers when returning `1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_pres_settle_deadline(
    ms: f64,
    hung: c_int,
    now_sec: i64,
    now_nsec: i64,
    out_sec: *mut i64,
    out_nsec: *mut i64,
) -> c_int {
    if hung != 0 || !gate_after_present_enabled() || out_sec.is_null() || out_nsec.is_null() {
        return 0;
    }
    let Some((sec, nsec)) = add_settle_deadline(ms, now_sec, now_nsec) else {
        return 0;
    };
    // SAFETY: caller guarantees valid writable output pointers.
    unsafe {
        *out_sec = sec;
        *out_nsec = nsec;
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaler_warn_messages_respect_renew_and_exact_text() {
        let sp = PnVkbScalerPlan {
            blit: 1,
            linear: true,
            fsr_needs_renew: true,
            warn_fsr: true,
            warn_fsr_no_view: true,
            warn_crt: true,
            warn_sgsr: true,
            ..Default::default()
        };
        let msgs = scaler_warn_messages(&sp, 2, 1280, 720, 1920, 1080, 0x15, false);
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0].0, ScalerLogKind::Fsr);
        assert!(msgs[0].1.contains("blit 1, picture 1280x720 -> 1920x1080"));
        assert!(msgs[0].1.contains("usage 0x15, linear filter 1"));
        assert_eq!(msgs[1].0, ScalerLogKind::Crt);
        assert!(msgs[1].1.contains("attachment view 0"));
        assert_eq!(msgs[2].0, ScalerLogKind::Sgsr);
        assert!(msgs[2].1.contains("1280x720 -> 1920x1080"));

        let no_renew = PnVkbScalerPlan {
            fsr_needs_renew: false,
            warn_fsr_no_view: true,
            ..Default::default()
        };
        let view_msgs = scaler_warn_messages(&no_renew, 3, 640, 360, 1280, 720, 0, true);
        assert_eq!(
            view_msgs,
            vec![(
                ScalerLogKind::FsrNoView,
                "FSR: swapchain image 3 has no attachment view: blitted".to_string()
            )]
        );
    }

    #[test]
    fn clamp_wait_fence_caps_to_queued_and_preserves_valid() {
        assert_eq!(clamp_wait_fence(10, 10), (10, false));
        assert_eq!(clamp_wait_fence(8, 10), (8, false));
        assert_eq!(clamp_wait_fence(15, 10), (10, true));
        assert_eq!(clamp_wait_fence(1, 0), (0, true));
    }

    #[test]
    fn settle_deadline_carries_nanoseconds_and_handles_invalid_ms() {
        assert_eq!(add_settle_deadline(0.0, 10, 500), None);
        assert_eq!(add_settle_deadline(-1.0, 10, 500), None);
        assert_eq!(add_settle_deadline(f64::NAN, 10, 500), None);
        assert_eq!(add_settle_deadline(f64::INFINITY, 10, 500), None);
        assert_eq!(
            add_settle_deadline(30.0, 100, 950_000_000),
            Some((101, 30_000_000))
        );
        assert_eq!(
            add_settle_deadline(1200.0, 10, 100_000_000),
            Some((11, 350_000_000))
        );
    }

    #[test]
    fn err_log_caps_at_eight_messages_per_kind() {
        let counter = AtomicU32::new(0);
        let fired = (0..12).filter(|_| take_err_slot(&counter)).count();
        assert_eq!(fired, ERR_LOG_CAP as usize);
        assert_eq!(
            format_err_msg(ERR_ACQ_TIMEOUT, 0).as_deref(),
            Some("vkAcquireNextImageKHR timed out 3 times in a row: a new swapchain")
        );
        assert_eq!(
            format_err_msg(ERR_ACQ, -1000001004).as_deref(),
            Some("vkAcquireNextImageKHR -1000001004")
        );
        assert_eq!(
            format_err_msg(ERR_SUBMIT, -4).as_deref(),
            Some("present submission -4")
        );
        assert_eq!(
            format_err_msg(ERR_PRESENT, -3).as_deref(),
            Some("vkQueuePresentKHR -3")
        );
        assert_eq!(format_err_msg(99, 0), None);
    }

    #[test]
    fn link_stubs_acquire_fence_selftest_and_panel_ref_ms() {
        assert_eq!(gpb_acquire_fence(42), 42);
        assert_eq!(gpb_link_active(), 0);
        assert_eq!(gpb_link_rate(), 0);
        assert_eq!(gpb_link_stalled(), 0);
        assert_eq!(gpb_link_wait_tick(1, 100), 0);
        assert_eq!(gpb_link_wait_ticks(2, 100), 0);
        let (mut t, mut l, mut k, mut g) = (9.0, 9.0, 9, 9.0);
        unsafe {
            assert_eq!(gpb_link_tick(1, &mut t, &mut l, &mut k, &mut g), 0);
        }
        assert_eq!((t, l, k, g), (0.0, 0.0, 0, 0.0));

        let first = AtomicBool::new(true);
        assert!(!should_start_selftest(&first, false, 10));
        assert!(first.load(Relaxed));
        assert!(should_start_selftest(&first, true, 10));
        assert!(!should_start_selftest(&first, true, 10));

        assert!((panel_ref_ms(8_333_333, 16_666_667) - 8.333333).abs() < 1e-5);
        assert!((panel_ref_ms(0, 16_666_667) - 16.666667).abs() < 1e-5);
        assert!((panel_ref_ms(0, 0) - 1000.0 / 60.0).abs() < 1e-9);
    }
}
