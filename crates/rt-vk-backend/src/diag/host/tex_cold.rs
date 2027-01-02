// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold-path host wrappers for `engine/gfx/vk_android/vka_tex.c`, living under
//! `diag::host` (`/// cbindgen:ignore`) so `engine/include/pn_vk_backend.h` stays untouched.
//!
//! No Rust mutex in this module is ever held across a C callback.

use super::{lock, say};
use crate::texture::cold_policy::{
    CSA_CACHE_SLOTS, CsaCandidates, CsaProbeInput, FollowSnap, PrepareScanClocks, TF_N,
    compute_csa_candidates, csa_image_flags, csa_view_usable, format_follow_line,
    format_gw_nan_summary, gw_entry_kind_name, plan_prepare_urgent, prepare_alias_drain_needed,
    should_run_prepare_scan,
};
use core::ffi::{c_int, c_void};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use rt_texture::storage_alias::{PnCsaKey, pn_tex_csa_slot_find, pn_tex_csa_slot_pick};
use rt_texture::texfollow::pn_tex_tf_key;
use rt_texture::texown::pn_tex_retire_fence;
use std::sync::Mutex;

const EMPTY_CSA_KEY: PnCsaKey = PnCsaKey {
    img_f: 0,
    view_f: 0,
    vt: 0,
    w: 0,
    h: 0,
    layers: 0,
    last_use: 0,
    valid: false,
};

struct CsaCache {
    keys: [PnCsaKey; CSA_CACHE_SLOTS],
    seq: u64,
}

impl CsaCache {
    const fn new() -> Self {
        Self {
            keys: [EMPTY_CSA_KEY; CSA_CACHE_SLOTS],
            seq: 0,
        }
    }
}

/// Callback table supplied by `vka_tex.c` for `vka_tex_alias_copy`.
/// Each slot index `< CSA_CACHE_SLOTS` refers to the caller's `g_csa_r[slot]`.
#[repr(C)]
pub struct PnVkbTexCsaOps {
    pub ctx: *mut c_void,
    /// Creates a scratch image/view for `slot` with `cflags`, retiring any previous occupant at
    /// `retire_fence` (0 if none). Returns non-zero on success and writes the view handle.
    pub replace_scratch: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            slot: u32,
            img_f: u32,
            view_f: u32,
            vt: i32,
            w: u32,
            h: u32,
            layers: u32,
            cflags: u32,
            retire_fence: u64,
        ) -> c_int,
    >,
    /// Records the transfer barrier, `vkCmdCopyImage`, and compute barrier into `slot`,
    /// returning the slot's `VkImageView` handle.
    pub copy_slot: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            slot: u32,
            src_img: u64,
            l0: u32,
            a0: u32,
            na: u32,
            w: u32,
            h: u32,
        ) -> u64,
    >,
}

/// Urgent trim output struct returned by [`pn_vkb_tex_cold_prepare_urgent_plan`].
#[repr(C)]
pub struct PnVkbTexUrgentOut {
    pub do_trim: c_int,
    pub aggressive: c_int,
    pub scratch_budget: u64,
}

struct NanLogState {
    nprep: u64,
    kinds: [u64; 4],
}

static FOLLOW_PREV: Mutex<FollowSnap> = Mutex::new(FollowSnap {
    frame: 0,
    counts: [0; TF_N],
    faults: 0,
    mprotect_calls: 0,
    mprotect_pages: 0,
    mprotect_ns: 0,
    upload_bytes: 0,
    flush_marked: 0,
});
static CSA_CACHE: Mutex<CsaCache> = Mutex::new(CsaCache::new());
static LAST_DRAIN_DONE: AtomicU64 = AtomicU64::new(0);
static NAN_LOG: Mutex<NanLogState> = Mutex::new(NanLogState {
    nprep: 0,
    kinds: [0; 4],
});
static SCAN_GATE: Mutex<PrepareScanClocks> = Mutex::new(PrepareScanClocks {
    dirty_now: 0,
    sparse_gen: 0,
    video_writes: 0,
    video_epoch: 0,
});

/// Replaces the delta computation and log formatting of `vka_tex_follow_line`.
///
/// # Safety
/// `counts` must be non-null and point to `TF_N` (`PN_TF_N`) readable `u64` values.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_vkb_tex_cold_follow_line(
    frame: u64,
    mode: c_int,
    kf: c_int,
    kd: c_int,
    counts: *const u64,
    faults: u64,
    mprotect_calls: u64,
    mprotect_pages: u64,
    mprotect_ns: u64,
    upload_bytes: u64,
    fl_reg: u64,
    flush_marked: u64,
    ntrk: c_int,
    ntf: c_int,
    ngw: c_int,
) {
    if counts.is_null() {
        return;
    }
    let mut arr = [0u64; TF_N];
    // SAFETY: caller promises `counts` points to `TF_N` readable `u64` values.
    let src = unsafe { core::slice::from_raw_parts(counts, TF_N) };
    arr.copy_from_slice(src);
    let cur = FollowSnap {
        frame,
        counts: arr,
        faults,
        mprotect_calls,
        mprotect_pages,
        mprotect_ns,
        upload_bytes,
        flush_marked,
    };
    let prev = {
        let mut guard = lock(&FOLLOW_PREV);
        let old = *guard;
        *guard = cur;
        old
    };
    let tf_f = pn_tex_tf_key(mode, kf);
    let tf_d = pn_tex_tf_key(mode, kd);
    if let Some(line) = format_follow_line(
        &prev, &cur, mode, kf, kd, tf_f, tf_d, fl_reg, ntrk, ntf, ngw,
    ) {
        say!("{line}");
    }
}

/// Replaces the aliasing matrix of `vka_tex_csa_probe`.
///
/// # Safety
/// `inputs` must be non-null when `nb > 0` and point to `nb` readable `CsaProbeInput` items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_tex_cold_csa_candidates(
    inputs: *const CsaProbeInput,
    nb: c_int,
) -> CsaCandidates {
    if inputs.is_null() || nb <= 0 {
        return CsaCandidates::default();
    }
    // SAFETY: caller guarantees `nb` readable items at `inputs`.
    let slice = unsafe { core::slice::from_raw_parts(inputs, nb as usize) };
    compute_csa_candidates(slice)
}

/// Replaces the scratch-image cache management, LRU tracking, and retirement flow of
/// `vka_tex_alias_copy`. Called strictly without `g_tmu` held; `CSA_CACHE` is never held
/// across any C callback.
///
/// # Safety
/// `ops` must be non-null with valid callback pointers when set. `used_slots` and `actual_out`
/// may be null.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_vkb_tex_cold_csa_alias_copy(
    ops: *const PnVkbTexCsaOps,
    src_img: u64,
    img_f: u32,
    view_f: u32,
    img_feats: u32,
    view_feats: u32,
    vt: i32,
    l0: u32,
    a0: u32,
    na: u32,
    w: u32,
    h: u32,
    retire_cur: u64,
    fence_last: u64,
    used_slots: *mut u32,
    actual_out: *mut u32,
) -> u64 {
    if ops.is_null() || !csa_view_usable(view_f, view_feats, src_img) {
        return 0;
    }
    // SAFETY: caller guarantees `ops` is valid for the duration of the call.
    let ops = unsafe { &*ops };
    let (Some(replace_fn), Some(copy_fn)) = (ops.replace_scratch, ops.copy_slot) else {
        return 0;
    };
    let want = PnCsaKey {
        img_f,
        view_f,
        vt: vt as u32,
        w,
        h,
        layers: na,
        last_use: 0,
        valid: true,
    };
    // SAFETY: `used_slots` is either null or a valid `u32` pointer.
    let used = if used_slots.is_null() {
        0
    } else {
        unsafe { *used_slots }
    };
    let (hit_slot, pick_slot) = {
        let g = lock(&CSA_CACHE);
        // SAFETY: `g.keys` has `CSA_CACHE_SLOTS` initialized entries.
        let hit =
            unsafe { pn_tex_csa_slot_find(g.keys.as_ptr(), CSA_CACHE_SLOTS as c_int, &want, used) };
        if hit >= 0 {
            (hit, -1)
        } else {
            // SAFETY: `g.keys` has `CSA_CACHE_SLOTS` initialized entries.
            let pick =
                unsafe { pn_tex_csa_slot_pick(g.keys.as_ptr(), CSA_CACHE_SLOTS as c_int, used) };
            (-1, pick)
        }
    };
    let slot = if hit_slot >= 0 {
        let idx = hit_slot as usize;
        if idx >= CSA_CACHE_SLOTS {
            return 0;
        }
        idx
    } else if pick_slot >= 0 {
        let idx = pick_slot as usize;
        if idx >= CSA_CACHE_SLOTS {
            return 0;
        }
        let cflags = csa_image_flags(img_f, view_f, vt, img_feats);
        let fence = pn_tex_retire_fence(retire_cur, fence_last);
        // SAFETY: callback operates on caller's Vulkan slot without `CSA_CACHE` locked.
        let ok = unsafe {
            replace_fn(
                ops.ctx, idx as u32, img_f, view_f, vt, w, h, na, cflags, fence,
            )
        };
        if ok == 0 {
            return 0;
        }
        let mut g = lock(&CSA_CACHE);
        g.keys[idx] = want;
        idx
    } else {
        return 0;
    };
    {
        let mut g = lock(&CSA_CACHE);
        g.seq = g.seq.wrapping_add(1);
        g.keys[slot].last_use = g.seq;
    }
    if !used_slots.is_null() {
        // SAFETY: caller guarantees `used_slots` is writable when non-null.
        unsafe { *used_slots |= 1u32 << slot };
    }
    // SAFETY: records transfer barrier + `vkCmdCopyImage` + compute barrier on replay cb.
    let dst_view = unsafe { copy_fn(ops.ctx, slot as u32, src_img, l0, a0, na, w, h) };
    if !actual_out.is_null() && dst_view != 0 {
        // SAFETY: caller guarantees `actual_out` is writable when non-null.
        unsafe { *actual_out = view_f };
    }
    dst_view
}

/// Checks whether `vka_tex_prepare` should drain `vka_after_drain`, returns urgent trim plan,
/// and reports whether queued BC alias copies from earlier submissions must drain (`L2963`).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_tex_cold_prepare_drain_check(cur_done: u64) -> c_int {
    if cur_done > LAST_DRAIN_DONE.load(Relaxed) {
        LAST_DRAIN_DONE.store(cur_done, Relaxed);
        1
    } else {
        0
    }
}

/// Computes the urgent OS memory-trim plan for `vka_tex_prepare`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_tex_cold_prepare_urgent_plan(
    urgent: c_int,
    level: c_int,
) -> PnVkbTexUrgentOut {
    match plan_prepare_urgent(urgent != 0, level) {
        Some(plan) => PnVkbTexUrgentOut {
            do_trim: 1,
            aggressive: c_int::from(plan.trim_aggressive),
            scratch_budget: plan.scratch_budget,
        },
        None => PnVkbTexUrgentOut {
            do_trim: 0,
            aggressive: 0,
            scratch_budget: 0,
        },
    }
}

/// Returns non-zero when queued BC alias copies from earlier submissions must drain (`L2963`).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_tex_cold_prepare_alias_drain(queued_copies: i64) -> c_int {
    c_int::from(prepare_alias_drain_needed(queued_copies))
}

/// Accumulates GPU-write kinds and logs the periodic NaN-scan summary every 600 calls.
/// Pass `advance = 1` only on the final chunk of a `vka_tex_prepare` call so `nprep` increments
/// exactly once per submission even when `n > 64`.
///
/// # Safety
/// `kinds_in` may be null when `n == 0`, otherwise must point to `n` readable `u32` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_tex_cold_prepare_nan_log(
    nan_on: c_int,
    advance: c_int,
    kinds_in: *const u32,
    n: usize,
    gml_pages: u64,
    gml_full: u64,
    gml_none: u64,
    gw_late: u64,
) {
    let summary = {
        let mut g = lock(&NAN_LOG);
        if advance != 0 {
            g.nprep = g.nprep.wrapping_add(1);
        }
        if nan_on == 0 {
            return;
        }
        if !kinds_in.is_null() && n > 0 {
            // SAFETY: caller guarantees `n` readable `u32` items.
            let slice = unsafe { core::slice::from_raw_parts(kinds_in, n) };
            for &k in slice {
                if (k as usize) < 4 {
                    g.kinds[k as usize] = g.kinds[k as usize].wrapping_add(1);
                }
            }
        }
        if advance != 0 && g.nprep % 600 == 0 {
            Some(format_gw_nan_summary(
                g.kinds, gml_pages, gml_full, gml_none, gw_late,
            ))
        } else {
            None
        }
    };
    if let Some(line) = summary {
        say!("{line}");
    }
}

/// Logs one of the first 8 late GPU-write texture re-uploads.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_tex_cold_gw_late_log(
    serial: u64,
    w: u32,
    h: u32,
    format: u32,
    kind: u32,
    lo: u64,
    hi: u64,
) {
    let label = gw_entry_kind_name(kind);
    let len = hi.saturating_sub(lo);
    say!(
        "texture serial {serial} {w}x{h} format {format:#x}: a GPU write into its storage ({label} {lo:#x}+{len:#x}) is done, re-uploaded"
    );
}

/// Evaluates `vka_tex_prepare`'s dirty/sparse/video clock gate and advances saved clocks when
/// scanning runs. Returns bit 0 = `should_scan`, bit 1 = `full_scan`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_tex_cold_prepare_scan_gate(
    dirty_now: u64,
    sparse_gen: u64,
    video_writes: u64,
    video_epoch: u64,
    wbf_wait: c_int,
    hot_active_count: usize,
) -> c_int {
    let cur = PrepareScanClocks {
        dirty_now,
        sparse_gen,
        video_writes,
        video_epoch,
    };
    let mut g = lock(&SCAN_GATE);
    let (run, full) = should_run_prepare_scan(&g, &cur, wbf_wait != 0, hot_active_count);
    if run {
        *g = cur;
    }
    c_int::from(run) | (c_int::from(full) << 1)
}
