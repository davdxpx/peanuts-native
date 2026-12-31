// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Encoder worker thread loop, active command-buffer state, call/part/reset-ahead record
//! submission, and per-kind timing table migrated from `engine/gfx/vk_android/vka_enc.c`.

use crate::diag::PnVkbEncKind;
use crate::diag::pn_vkb_enc_pace;
use crate::enc::{
    PN_VKB_ENC_RING, PnVkbEncHdr, pn_vkb_enc_cnt, pn_vkb_enc_consumer_advance,
    pn_vkb_enc_consumer_poll, pn_vkb_enc_flush_pub, pn_vkb_enc_lane_set_active,
    pn_vkb_enc_lane_set_running, pn_vkb_enc_lane_set_tid, pn_vkb_enc_lane_set_up,
    pn_vkb_enc_lane_toggle_active, pn_vkb_enc_lane_up, pn_vkb_enc_mono_ns, pn_vkb_enc_next_part,
    pn_vkb_enc_note_busy, pn_vkb_enc_ring_alloc, pn_vkb_enc_ring_ptr, pn_vkb_enc_sync_lanes,
    pn_vkb_enc_two, rec_alloc_fast, rec_done_fast,
};
use core::ffi::{c_char, c_int, c_void};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering::*};
use std::ptr::null_mut;
use std::thread;

const E_WRAP: u32 = 0;
const E_CALL: u32 = 1;
const E_SUBMIT: u32 = 2;
const E_RESET: u32 = 3;
const MAX_KINDS: usize = 128;

const fn checked_align8(n: usize) -> Option<usize> {
    match n.checked_add(7) {
        Some(v) => Some(v & !7),
        None => None,
    }
}

/// C-ABI `r_call` record header (`engine/gfx/vk_android/vka_enc.c`).
#[repr(C)]
struct CallRec {
    h: PnVkbEncHdr,
    cb: *mut c_void,
    fn_ptr: Option<unsafe extern "C" fn(*const c_void)>,
    turn: u32,
}

/// C-ABI `r_val` record header (`engine/gfx/vk_android/vka_enc.c`).
#[repr(C)]
struct ValRec {
    h: PnVkbEncHdr,
    cb: *mut c_void,
    v: [u32; 5],
    f: [f32; 4],
}

const _: () = {
    assert!(core::mem::size_of::<CallRec>() == 32);
    assert!(core::mem::offset_of!(CallRec, cb) == 8);
    assert!(core::mem::offset_of!(CallRec, fn_ptr) == 16);
    assert!(core::mem::offset_of!(CallRec, turn) == 24);
    assert!(core::mem::size_of::<ValRec>() == 56);
};

type SetupFn = unsafe extern "C" fn(lane: u32);
type RunFn = unsafe extern "C" fn(hdr: *const PnVkbEncHdr);

static ECB: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static NUM_KINDS: AtomicU32 = AtomicU32::new(0);
static KINDS: [[PnVkbEncKind; MAX_KINDS]; 2] = [
    [const {
        PnVkbEncKind {
            n: core::sync::atomic::AtomicU64::new(0),
            ticks: core::sync::atomic::AtomicU64::new(0),
            timed: core::sync::atomic::AtomicU64::new(0),
        }
    }; MAX_KINDS],
    [const {
        PnVkbEncKind {
            n: core::sync::atomic::AtomicU64::new(0),
            ticks: core::sync::atomic::AtomicU64::new(0),
            timed: core::sync::atomic::AtomicU64::new(0),
        }
    }; MAX_KINDS],
];

fn add_relaxed(a: &core::sync::atomic::AtomicU64, v: u64) {
    a.store(a.load(Relaxed).wrapping_add(v), Relaxed);
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn current_tid() -> c_int {
    // SAFETY: Linux/Android `gettid` syscall takes no arguments and cannot fail.
    unsafe { libc::syscall(libc::SYS_gettid) as c_int }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn current_tid() -> c_int {
    0
}

fn worker_loop(lane: u32, setup: Option<SetupFn>, run: RunFn) {
    if let Some(s) = setup {
        // SAFETY: registered process-lifetime thread setup callback.
        unsafe { s(lane) };
    }
    pn_vkb_enc_lane_set_tid(lane, current_tid());
    let ring = pn_vkb_enc_ring_ptr(lane);
    if ring.is_null() {
        return;
    }
    let lane_idx = (lane as usize) & 1;
    let ring_len = PN_VKB_ENC_RING as u64;
    let mut tail = 0u64;
    let mut tpub = 0u64;
    let mut samp = 0u32;
    let mut prev_id = 0u32;
    loop {
        let mut head = pn_vkb_enc_consumer_poll(lane, tail, prev_id);
        let b0 = pn_vkb_enc_mono_ns();
        while tail != head {
            let offset = (tail % ring_len) as usize;
            // SAFETY: producer writes complete headers strictly inside `PN_VKB_ENC_RING`.
            let hdr_ptr = unsafe { ring.add(offset).cast::<PnVkbEncHdr>() };
            let hdr = unsafe { hdr_ptr.read() };
            if hdr.id != E_WRAP {
                let n_kinds = NUM_KINDS.load(Relaxed) as usize;
                let id = if (hdr.id as usize) < n_kinds && (hdr.id as usize) < MAX_KINDS {
                    hdr.id
                } else {
                    0
                };
                prev_id = id;
                let kind = &KINDS[lane_idx][id as usize];
                add_relaxed(&kind.n, 1);
                pn_vkb_enc_lane_set_running(lane, hdr.id as c_int);
                samp += 1;
                if samp >= 16 {
                    samp = 0;
                    let c0 = pn_vkb_enc_cnt();
                    // SAFETY: `hdr_ptr` points to a complete record until `tail` advances.
                    unsafe { run(hdr_ptr) };
                    add_relaxed(&kind.ticks, pn_vkb_enc_cnt().wrapping_sub(c0));
                    add_relaxed(&kind.timed, 1);
                } else {
                    // SAFETY: `hdr_ptr` points to a complete record until `tail` advances.
                    unsafe { run(hdr_ptr) };
                }
                pn_vkb_enc_lane_set_running(lane, 0);
            }
            tail += u64::from(hdr.size);
            // SAFETY: `tpub` is a valid local mutable pointer.
            head = unsafe { pn_vkb_enc_consumer_advance(lane, tail, &mut tpub, head) };
        }
        pn_vkb_enc_note_busy(pn_vkb_enc_mono_ns().saturating_sub(b0));
    }
}

/// Ensures the encoder worker thread for `lane` (0 or 1) is allocated and running.
///
/// Returns `1` if the worker is up, else `0`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_worker_up(
    lane: u32,
    num_kinds: u32,
    setup: Option<unsafe extern "C" fn(u32)>,
    run: Option<unsafe extern "C" fn(*const PnVkbEncHdr)>,
) -> c_int {
    let st = pn_vkb_enc_lane_up(lane);
    if st != 0 {
        return c_int::from(st > 0);
    }
    let Some(run) = run else {
        return 0;
    };
    NUM_KINDS.store(num_kinds.min(MAX_KINDS as u32), Relaxed);
    if pn_vkb_enc_ring_alloc(lane) == 0 {
        pn_vkb_enc_lane_set_up(lane, -1);
        return 0;
    }
    let name = if (lane & 1) == 0 { "vk-enc" } else { "vk-enc2" };
    let res = thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || worker_loop(lane & 1, setup, run));
    match res {
        Ok(_handle) => {
            pn_vkb_enc_lane_set_up(lane, 1);
            1
        }
        Err(_) => {
            pn_vkb_enc_lane_set_up(lane, -1);
            0
        }
    }
}

#[inline]
pub(crate) fn ecb_get() -> *mut c_void {
    ECB.load(Relaxed)
}

/// Returns the active command buffer being deferred, or null if encoding is off.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_ecb_get() -> *mut c_void {
    ecb_get()
}

/// Sets the active command buffer being deferred (null disables deferral).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_ecb_set(cb: *mut c_void) {
    ECB.store(cb, Release);
}

/// Returns `1` if `cb` matches the active deferred command buffer, else `0`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_on() -> c_int {
    c_int::from(!ECB.load(Relaxed).is_null())
}

/// Stops deferring calls after draining both encoder lanes.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_enc_stop_worker() {
    if ECB.load(Relaxed).is_null() {
        return;
    }
    pn_vkb_enc_sync_lanes();
    ECB.store(null_mut(), Release);
}

/// Enqueues a replay callback `fn_ptr(arg_copy)` in order on the active encoder lane.
///
/// Returns `1` if queued, or `0` if the encoder is off or the record did not fit.
///
/// # Safety
///
/// `arg` must be null (when `n == 0`) or readable for `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_enc_call_rec(
    fn_ptr: Option<unsafe extern "C" fn(*const c_void)>,
    arg: *const c_void,
    n: usize,
) -> c_int {
    let cb = ECB.load(Relaxed);
    if cb.is_null() {
        return 0;
    }
    let Some(head_size) = checked_align8(core::mem::size_of::<CallRec>()) else {
        return 0;
    };
    let Some(arg_size) = checked_align8(n) else {
        return 0;
    };
    let Some(total) = head_size.checked_add(arg_size) else {
        return 0;
    };
    let ptr = rec_alloc_fast(E_CALL, total);
    if ptr.is_null() {
        return 0;
    }
    // SAFETY: `rec_alloc_fast` returned `total` writable bytes starting with `CallRec`.
    unsafe {
        let rec = ptr.cast::<CallRec>();
        rec.write(CallRec {
            h: PnVkbEncHdr {
                id: E_CALL,
                size: total as u32,
            },
            cb,
            fn_ptr,
            turn: 0,
        });
        if n != 0 && !arg.is_null() {
            core::ptr::copy_nonoverlapping(arg.cast::<u8>(), ptr.cast::<u8>().add(head_size), n);
        }
    }
    rec_done_fast(total);
    1
}

/// Ends the current command-buffer part with `submit(a)`, optionally toggles lanes, and queues
/// `begin(b)` on `next`.
///
/// Returns `1` if queued, or `0` when the encoder is off.
///
/// # Safety
///
/// `a` and `b` must be null (when `n == 0`) or readable for `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_enc_part_rec(
    next: *mut c_void,
    submit: Option<unsafe extern "C" fn(*const c_void)>,
    a: *const c_void,
    begin: Option<unsafe extern "C" fn(*const c_void)>,
    b: *const c_void,
    n: usize,
) -> c_int {
    let cb = ECB.load(Relaxed);
    if cb.is_null() {
        return 0;
    }
    let Some(head_size) = checked_align8(core::mem::size_of::<CallRec>()) else {
        return 0;
    };
    let Some(arg_size) = checked_align8(n) else {
        return 0;
    };
    let Some(total) = head_size.checked_add(arg_size) else {
        return 0;
    };
    let ptr = rec_alloc_fast(E_SUBMIT, total);
    if ptr.is_null() {
        return 0;
    }
    let turn = pn_vkb_enc_next_part();
    // SAFETY: `rec_alloc_fast` returned `total` writable bytes starting with `CallRec`.
    unsafe {
        let rec = ptr.cast::<CallRec>();
        rec.write(CallRec {
            h: PnVkbEncHdr {
                id: E_SUBMIT,
                size: total as u32,
            },
            cb,
            fn_ptr: submit,
            turn,
        });
        if n != 0 && !a.is_null() {
            core::ptr::copy_nonoverlapping(a.cast::<u8>(), ptr.cast::<u8>().add(head_size), n);
        }
    }
    rec_done_fast(total);
    if pn_vkb_enc_two() != 0 {
        pn_vkb_enc_flush_pub();
        pn_vkb_enc_lane_toggle_active();
    }
    // SAFETY: forwarded under the same contract.
    let ok = unsafe { pn_vkb_enc_call_rec(begin, b, n) };
    if ok == 0 {
        // E_SUBMIT is already queued; drain both lanes so `begin` runs after it and
        // return 1 so the caller never double-submits the previous part.
        pn_vkb_enc_sync_lanes();
        if let Some(f) = begin {
            // SAFETY: `b` remains valid for the duration of this call.
            unsafe { f(b) };
        }
        ECB.store(next, Release);
        return 1;
    }
    // Publish `begin` strictly before waiting so single-lane mode cannot deadlock.
    crate::enc::wait_active_lane();
    ECB.store(next, Release);
    1
}

/// Queues `E_RESET` commands on alternating encoder lanes for a completed submission.
///
/// # Safety
///
/// `more` must be null or readable for `n` command buffer pointers when `n > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_enc_reset_ahead_rec(
    mut cb: *mut c_void,
    more: *const *mut c_void,
    n: c_int,
) {
    if pn_vkb_enc_two() == 0 {
        return;
    }
    let Some(total) = checked_align8(core::mem::size_of::<ValRec>()) else {
        return;
    };
    let mut i = 0i32;
    while i <= n && !cb.is_null() {
        pn_vkb_enc_lane_set_active((i & 1) as u32);
        let ptr = rec_alloc_fast(E_RESET, total);
        if !ptr.is_null() {
            // SAFETY: `rec_alloc_fast` returned `total` writable bytes starting with `ValRec`.
            unsafe {
                ptr.cast::<ValRec>().write(ValRec {
                    h: PnVkbEncHdr {
                        id: E_RESET,
                        size: total as u32,
                    },
                    cb,
                    v: [0; 5],
                    f: [0.0; 4],
                });
            }
            rec_done_fast(total);
            pn_vkb_enc_flush_pub();
        }
        cb = if i < n && !more.is_null() {
            // SAFETY: within `more[0..n]` per contract.
            unsafe { *more.add(i as usize) }
        } else {
            null_mut()
        };
        i += 1;
    }
}

/// Formats the per-frame encoder pace summary using the worker's timing tables.
///
/// # Safety
///
/// `names` must be readable for `kinds` C string pointers; `to` must be writable for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_enc_pace_fmt(
    names: *const *const c_char,
    kinds: usize,
    frames: f64,
    to: *mut c_char,
    size: usize,
) {
    let clamped = kinds.min(MAX_KINDS);
    // SAFETY: forwarded under the same contract; `KINDS` has `MAX_KINDS` entries per lane.
    unsafe {
        pn_vkb_enc_pace(
            names,
            KINDS[0].as_ptr(),
            KINDS[1].as_ptr(),
            clamped,
            frames,
            to,
            size,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align8_and_record_headers_match_c_abi() {
        assert_eq!(checked_align8(0), Some(0));
        assert_eq!(checked_align8(1), Some(8));
        assert_eq!(checked_align8(8), Some(8));
        assert_eq!(checked_align8(9), Some(16));
        assert_eq!(checked_align8(usize::MAX), None);
        assert_eq!(core::mem::size_of::<CallRec>(), 32);
        assert_eq!(core::mem::size_of::<ValRec>(), 56);
    }

    #[test]
    fn ecb_toggle_and_on_flag() {
        pn_vkb_enc_ecb_set(null_mut());
        assert_eq!(pn_vkb_enc_on(), 0);
        let dummy = 0x1000usize as *mut c_void;
        pn_vkb_enc_ecb_set(dummy);
        assert_eq!(pn_vkb_enc_on(), 1);
        assert_eq!(pn_vkb_enc_ecb_get(), dummy);
        pn_vkb_enc_ecb_set(null_mut());
        assert_eq!(pn_vkb_enc_on(), 0);
    }
}
