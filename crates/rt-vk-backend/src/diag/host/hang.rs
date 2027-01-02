// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! GPU hang declaration, lost-device fault reporting, save-commit wait, and restart callback
//! migrated from `engine/gfx/vk_android/vka_dev.c`.

use super::super::dev_cold_policy::{copy_cstr_trunc, format_stuck_reason, hang_ns_from_bits};
use super::super::fault::pn_vkb_fault_report;
use super::super::lost::{pn_vkb_lost, pn_vkb_lost_may_restart};
use super::replay::{now_ns, vka_frame, vka_replay_device, vka_rt_cfg, vka_rt_live};
use super::vk::vka_fn;
use super::{lock, red, say};
use crate::no_memory::pn_vkb_no_memory_lost;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::Ordering::{Acquire, SeqCst};
use std::sync::atomic::{AtomicI32, AtomicPtr};
use std::time::Duration;

type LostCb = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type GetDeviceProcAddr = unsafe extern "C" fn(*mut c_void, *const c_char) -> *const c_void;

static G_HUNG: AtomicI32 = AtomicI32::new(0);
static G_FAULT_REPORTED: AtomicI32 = AtomicI32::new(0);
static G_LOST_CB: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static G_LOST_CTX: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static G_LOST_WHY: Mutex<[u8; 96]> = Mutex::new([0u8; 96]);

unsafe extern "C" {
    // vka_dev.c
    fn vka_done() -> u64;
    fn vka_fence_queued() -> u64;
    safe fn vka_fence_last() -> u64;
    safe fn vka_dev_fault_on() -> c_int;
    safe fn vka_fs_save_busy() -> c_int;
    fn vka_hang_declare_cb(want: u64, at: u64, s: f64, what: *const c_char);
    // rt-horizon / host
    fn dm_host_shutdown(why: *const c_char);
}

fn live_hang_exit() -> bool {
    // SAFETY: `vka_rt_live` returns either null or the process-wide `PnLiveControls`.
    let live = unsafe { vka_rt_live() };
    if live.is_null() {
        return true;
    }
    // SAFETY: checked non-null above.
    unsafe { (*live).hang_exit.load(Acquire) }
}

unsafe fn str_or_empty(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: caller provides a valid NUL-terminated C string or null.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

/// Returns non-zero once a GPU hang or lost device has been declared.
#[unsafe(no_mangle)]
pub extern "C" fn vka_hung() -> c_int {
    G_HUNG.load(Acquire)
}

/// Returns the hang timeout in nanoseconds (`DM_VK_HANG_S`, default 6 s).
#[unsafe(no_mangle)]
pub extern "C" fn vka_hang_ns() -> u64 {
    // SAFETY: `vka_rt_live` returns either null or the process-wide `PnLiveControls`.
    let live = unsafe { vka_rt_live() };
    let bits = if live.is_null() {
        6.0f32.to_bits()
    } else {
        // SAFETY: checked non-null above.
        unsafe { (*live).hang_s_bits.load(Acquire) }
    };
    hang_ns_from_bits(bits)
}

/// Registers the launcher callback invoked after a GPU loss to decide whether to restart.
///
/// # Safety
///
/// `cb`, if present, must remain valid for the process lifetime and be safe to call on `vk-hang`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nxhost_gpu_lost_callback(cb: Option<LostCb>, ctx: *mut c_void) {
    G_LOST_CTX.store(ctx, SeqCst);
    let ptr = cb.map_or(null_mut(), |f| f as *mut c_void);
    G_LOST_CB.store(ptr, SeqCst);
}

/// Reports driver fault info once after a lost device (`VK_EXT_device_fault`).
#[unsafe(no_mangle)]
pub extern "C" fn vka_hang_fault_report(fault_on: c_int) {
    // SAFETY: `vka_rt_cfg` returns either null or the process-wide config.
    let cfg = unsafe { vka_rt_cfg() };
    let off = if cfg.is_null() {
        false
    } else {
        // SAFETY: checked non-null above.
        unsafe { (*cfg).dev.device_fault_env_set && !(*cfg).dev.device_fault }
    };
    let dev = vka_replay_device();
    let get = if fault_on != 0 {
        // SAFETY: `vka_fn` returns the loaded `vkGetDeviceProcAddr` dispatch pointer or null.
        let p = unsafe { vka_fn(c"vkGetDeviceProcAddr".as_ptr()) };
        if p.is_null() {
            null()
        } else {
            const { assert!(size_of::<GetDeviceProcAddr>() == size_of::<*mut c_void>()) };
            // SAFETY: pointer matches `PFN_vkGetDeviceProcAddr`.
            let get_proc: GetDeviceProcAddr = unsafe { core::mem::transmute_copy(&p) };
            // SAFETY: valid device handle and static ASCII proc name.
            unsafe { get_proc(dev.device, c"vkGetDeviceFaultInfoEXT".as_ptr()) }
        }
    } else {
        null()
    };
    let why = if fault_on != 0 {
        c"without its function"
    } else if off {
        c"off: DM_VK_DEVICE_FAULT=0"
    } else {
        c"not on this device"
    };
    // SAFETY: `dev.device` is the active Vulkan device and `why` is static ASCII.
    unsafe { pn_vkb_fault_report(dev.device, get, why.as_ptr()) };
}

/// Declares a GPU hang immediately when a driver call fails with `VK_ERROR_DEVICE_LOST` or stalls.
///
/// # Safety
///
/// `what` must be a valid NUL-terminated C string or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_gpu_stuck(r: c_int, what: *const c_char) {
    // SAFETY: caller provides a valid C string or null.
    let label = unsafe { str_or_empty(what) };
    let buf = format_stuck_reason(r, &label);
    #[cfg(not(test))]
    {
        // SAFETY: `buf` is NUL-terminated; delegates through C `hang_declare` for `crumb_report()`.
        unsafe {
            let d = vka_done();
            vka_hang_declare_cb(d.saturating_add(1), d, 0.0, buf.as_ptr().cast());
        }
    }
    #[cfg(test)]
    let _ = buf;
}

fn hang_save_wait(t0: u64) {
    if vka_fs_save_busy() == 0 {
        return;
    }
    while now_ns().wrapping_sub(t0) < 3_000_000_000 && vka_fs_save_busy() != 0 {
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = if vka_fs_save_busy() != 0 {
        "still not committed"
    } else {
        "committed"
    };
    say!(
        "GPU hang: a save was being written; {:.2} s later it is {state}",
        now_ns().wrapping_sub(t0) as f64 / 1e9
    );
}

fn hang_exit_late() {
    std::thread::sleep(Duration::from_secs(10));
    red!("GPU hang: the exit took 10 s: at once now");
    // SAFETY: last-resort exit matching C `_exit(0)` if shutdown hangs.
    unsafe { libc::_exit(0) };
}

fn hang_exit_main() {
    let _ = std::thread::Builder::new()
        .name("vk-hang-late".to_owned())
        .spawn(hang_exit_late);
    let t0 = now_ns();
    hang_save_wait(t0);
    let cb_ptr = G_LOST_CB.load(SeqCst);
    if !cb_ptr.is_null() && pn_vkb_lost_may_restart() {
        const { assert!(size_of::<LostCb>() == size_of::<*mut c_void>()) };
        // SAFETY: stored from a valid `LostCb` function pointer in `nxhost_gpu_lost_callback`.
        let cb: LostCb = unsafe { core::mem::transmute_copy(&cb_ptr) };
        let ctx = G_LOST_CTX.load(SeqCst);
        let why = *lock(&G_LOST_WHY);
        // SAFETY: `why` is NUL-terminated; `cb` contract guarantees thread-safe invocation.
        let again = unsafe { cb(ctx, why.as_ptr().cast()) };
        say!(
            "GPU hang: {}",
            if again != 0 {
                "the launcher starts the game again"
            } else {
                "the launcher does not start the game again"
            }
        );
    }
    hang_save_wait(t0);
    // SAFETY: static ASCII reason string.
    unsafe { dm_host_shutdown(c"GPU hang".as_ptr()) };
}

/// First phase of `hang_declare`: latches `g_hung`, records the loss, and logs the summary.
/// Returns `1` if this call won the latch and the caller should finish the report.
///
/// # Safety
///
/// `what` must be a valid NUL-terminated C string or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_hang_start(want: u64, at: u64, s: f64, what: *const c_char) -> c_int {
    if G_HUNG.swap(1, SeqCst) != 0 {
        return 0;
    }
    pn_vkb_no_memory_lost();
    let hang_exit = live_hang_exit();
    // SAFETY: caller provides a valid C string or null.
    let why = unsafe { str_or_empty(what) };
    let buf = {
        let mut guard = lock(&G_LOST_WHY);
        let _ = copy_cstr_trunc(&why, &mut guard);
        *guard
    };
    if hang_exit {
        // SAFETY: `buf` is NUL-terminated; called first before querying the lost driver.
        unsafe { pn_vkb_lost(vka_frame(), buf.as_ptr().cast()) };
    }
    red!(
        "GPU hang: {why}; fence {want} not reached in {s:.1} s (the timeline at {at}, {} handed to the queue, {} reserved): nothing more is submitted, every fence reads as done",
        unsafe { vka_fence_queued() },
        vka_fence_last()
    );
    1
}

/// Second phase of `hang_declare`: reports device fault info once and spawns `vk-hang`.
///
/// # Safety
///
/// `what` must be a valid NUL-terminated C string or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_hang_finish(what: *const c_char) {
    // SAFETY: caller provides a valid C string or null.
    let why = unsafe { str_or_empty(what) };
    if why.contains("-4") && G_FAULT_REPORTED.swap(1, SeqCst) == 0 {
        vka_hang_fault_report(vka_dev_fault_on());
    }
    if !live_hang_exit() {
        red!("GPU hang: DM_VK_HANG_EXIT=0, the game runs on without the GPU");
        return;
    }
    red!("GPU hang: the host exits (DM_VK_HANG_EXIT=0 runs on without the GPU)");
    let _ = std::thread::Builder::new()
        .name("vk-hang".to_owned())
        .spawn(hang_exit_main);
}
