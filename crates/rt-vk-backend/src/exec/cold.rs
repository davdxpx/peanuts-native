// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold diagnostics, reports, and queue/bookkeeping helpers moved out of `vka_exec.c`.
//!
//! All state kept here is strictly leaf (atomics or a leaf [`Mutex`] that never calls back into
//! C while held), so none of these helpers can ever invert against `V.qmu` or hot-path locks.

use crate::skip_warn::{PN_VKB_SKIP_MESH, PN_VKB_SKIP_WINDOW};
use core::ffi::{CStr, c_char, c_int};
use core::fmt::Write as _;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use rt_rendergraph::replay::PnReplayStats;
use rt_rendergraph::shadow::PnRgShadowSwitches;
use rt_rendergraph::stats::{pn_rg_format_hang_sub, pn_rg_format_swbcn_line};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};

/// Flag bits returned by [`pn_vkb_exec_frame_stats`].
/// A 300-frame statistics window rolled over (per-window provider lines should print).
pub const PN_VKB_STATS_WINDOW: u32 = 1;
/// `out` contains the formatted `"replay up to frame ..."` summary line.
pub const PN_VKB_STATS_LINE: u32 = 2;
/// The 1,800-frame display census interval elapsed.
pub const PN_VKB_STATS_CENSUS: u32 = 4;

const STATS_INTERVAL: u64 = 300;
const CENSUS_INTERVAL: u64 = 1800;
const SWBCN_COUNTERS: usize = 6;
const HANG_RING_LEN: u64 = 16;

/// Snapshot of cumulative replay counters for one frame stats window.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnVkbExecStats {
    pub frame: u64,
    pub draws: u64,
    pub rp: u64,
    pub bar: u64,
    pub sbar: u64,
    pub ub: u64,
    pub subs: u64,
    pub rec_ns: u64,
    pub ops: u64,
    pub pclear: u64,
    pub chunks: u64,
    pub gate: u64,
    pub fw: u64,
}

/// Entry layout matching `g_hrec` in `engine/gfx/vk_android/vka_exec.c`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnVkbHangRec {
    pub fence: u64,
    pub frame: u64,
    pub queue: u64,
    pub draws: u64,
    pub ops: u64,
    pub skipped: u64,
    pub t_ns: u64,
    pub sub_ns: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct StatsPrev {
    snap: PnVkbExecStats,
    census_frame: u64,
}

static STATS_PREV: Mutex<StatsPrev> = Mutex::new(StatsPrev {
    snap: PnVkbExecStats {
        frame: 0,
        draws: 0,
        rp: 0,
        bar: 0,
        sbar: 0,
        ub: 0,
        subs: 0,
        rec_ns: 0,
        ops: 0,
        pclear: 0,
        chunks: 0,
        gate: 0,
        fw: 0,
    },
    census_frame: 0,
});

static PROG_FORGET_COUNT: AtomicU32 = AtomicU32::new(0);

/// Copy UTF-8 `text` into `out[..cap]` with a trailing NUL, backtracking to a char boundary.
unsafe fn write_cstr(text: &str, out: *mut c_char, cap: usize) {
    if out.is_null() || cap == 0 {
        return;
    }
    let mut n = text.len().min(cap - 1);
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    // SAFETY: `out` is non-null with room for `cap > n` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), n);
        *out.add(n) = 0;
    }
}

fn format_frame_stats(prev: &mut StatsPrev, cur: &PnVkbExecStats) -> (u32, String) {
    if cur.frame.wrapping_sub(prev.snap.frame) < STATS_INTERVAL {
        return (0, String::new());
    }
    let mut flags = PN_VKB_STATS_WINDOW;
    let mut line = String::new();
    if prev.snap.frame != 0 {
        let p = &prev.snap;
        let n = cur.frame.wrapping_sub(p.frame) as f64;
        let draws_d = cur.draws.wrapping_sub(p.draws);
        let rp_d = cur.rp.wrapping_sub(p.rp);
        let ops_d = cur.ops.wrapping_sub(p.ops);
        let pclear_d = cur.pclear.wrapping_sub(p.pclear);
        let bar_d = cur.bar.wrapping_sub(p.bar);
        let sbar_d = cur.sbar.wrapping_sub(p.sbar);
        let bar_tot = cur
            .bar
            .wrapping_add(cur.sbar)
            .wrapping_sub(p.bar)
            .wrapping_sub(p.sbar);
        let ub_d = cur.ub.wrapping_sub(p.ub);
        let subs_d = cur.subs.wrapping_sub(p.subs);
        let chunks_d = cur.chunks.wrapping_sub(p.chunks);
        let gate_d = cur.gate.wrapping_sub(p.gate);
        let fw_d = cur.fw.wrapping_sub(p.fw);
        let rec_d = cur.rec_ns.wrapping_sub(p.rec_ns);
        let us_per_draw = if cur.draws > p.draws {
            rec_d as f64 / 1e3 / draws_d as f64
        } else {
            0.0
        };
        let _ = write!(
            line,
            "replay up to frame {}: per frame {:.0} draws, {:.0} render passes, \
             {:.0} clears / copies ({:.0} in a pass), {:.0} barriers ({:.0} full, \
             {:.0} scoped), {:.0} inline uniform updates, {:.1} submissions ({:.1} parts; \
             switches {:.2} chunk, {:.2} gate, {:.2} flush wait); recording {:.2} ms a frame \
             ({:.2} us a draw)",
            cur.frame,
            draws_d as f64 / n,
            rp_d as f64 / n,
            ops_d as f64 / n,
            pclear_d as f64 / n,
            bar_tot as f64 / n,
            bar_d as f64 / n,
            sbar_d as f64 / n,
            ub_d as f64 / n,
            subs_d as f64 / n,
            subs_d.wrapping_add(chunks_d) as f64 / n,
            chunks_d.wrapping_sub(gate_d) as f64 / n,
            gate_d as f64 / n,
            fw_d as f64 / n,
            rec_d as f64 / n / 1e6,
            us_per_draw,
        );
        flags |= PN_VKB_STATS_LINE;
    }
    if cur.frame.wrapping_sub(prev.census_frame) >= CENSUS_INTERVAL {
        prev.census_frame = cur.frame;
        flags |= PN_VKB_STATS_CENSUS;
    }
    prev.snap = *cur;
    (flags, line)
}

/// Evaluates the 300-frame replay statistics window in `gpb_set_frame`.
///
/// Returns a bitmask of `PN_VKB_STATS_*` flags (`0` when disabled or before the interval). When
/// `PN_VKB_STATS_WINDOW` is set, writes the frame delta and draw delta into `out_frames` and
/// `out_draws` when non-null.
///
/// # Safety
/// `cur` must be null or point to a valid [`PnVkbExecStats`]; `out` must be null or hold `cap`
/// writable bytes; `out_frames` and `out_draws` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_frame_stats(
    enabled: bool,
    cur: *const PnVkbExecStats,
    out: *mut c_char,
    cap: usize,
    out_frames: *mut f64,
    out_draws: *mut f64,
) -> u32 {
    if !out.is_null() && cap > 0 {
        // SAFETY: `out` is non-null with room for at least 1 byte.
        unsafe { *out = 0 };
    }
    if !enabled || cur.is_null() {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: caller guarantees `cur` points to a valid snapshot.
        let snap = unsafe { *cur };
        let mut prev = STATS_PREV.lock().unwrap_or_else(PoisonError::into_inner);
        let prev_frame = prev.snap.frame;
        let prev_draws = prev.snap.draws;
        let (flags, line) = format_frame_stats(&mut prev, &snap);
        drop(prev);
        if (flags & PN_VKB_STATS_WINDOW) != 0 {
            if !out_frames.is_null() {
                // SAFETY: caller guarantees writable pointer.
                unsafe { *out_frames = snap.frame.wrapping_sub(prev_frame) as f64 };
            }
            if !out_draws.is_null() {
                // SAFETY: caller guarantees writable pointer.
                unsafe { *out_draws = snap.draws.wrapping_sub(prev_draws) as f64 };
            }
        }
        if (flags & PN_VKB_STATS_LINE) != 0 {
            // SAFETY: `out` is null or holds `cap` bytes.
            unsafe { write_cstr(&line, out, cap) };
        }
        flags
    }))
    .unwrap_or(0)
}

fn format_skip_warn_line(pct: c_int, largest: c_int, causes: &str) -> String {
    let reason = if largest == PN_VKB_SKIP_MESH as c_int {
        "this GPU has no mesh shading, so some models are missing"
    } else {
        "the GPU driver may not suit this game"
    };
    format!(
        "{pct} % of draws skipped over the last {PN_VKB_SKIP_WINDOW} frames \
         (causes: {causes}): {reason}"
    )
}

/// Formats the one-shot `[RED]` line emitted when `pn_vkb_skip_warn` fires.
///
/// # Safety
/// `causes` must be null or a valid NUL-terminated string; `out` must be null or hold `cap`
/// writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_skip_warn_line(
    pct: c_int,
    largest: c_int,
    causes: *const c_char,
    out: *mut c_char,
    cap: usize,
) {
    let causes_str = if causes.is_null() {
        ""
    } else {
        // SAFETY: caller guarantees `causes` is a valid NUL-terminated C string.
        unsafe { CStr::from_ptr(causes) }.to_str().unwrap_or("")
    };
    let line = format_skip_warn_line(pct, largest, causes_str);
    // SAFETY: `out` is null or holds `cap` bytes.
    unsafe { write_cstr(&line, out, cap) };
}

/// Read a `u64` field from element `i` of a strided C array.
///
/// # Safety
/// `base` must point to `len` elements of `stride` bytes (`stride >= 16`), each containing a
/// `u64` `serial` at offset `0` and a `u64` `used` at offset `8`.
unsafe fn qslot_u64(base: *const u8, stride: usize, index: usize, offset: usize) -> u64 {
    // SAFETY: caller guarantees bounds and alignment via `_Static_assert` on `qstate`.
    unsafe { core::ptr::read_unaligned(base.add(index * stride + offset).cast::<u64>()) }
}

fn qslot_activate(
    base: *const u8,
    stride: usize,
    len: usize,
    cur_idx: usize,
    serial: u64,
) -> (usize, bool) {
    if len == 0 || stride < 16 {
        return (0, false);
    }
    let cur = cur_idx.min(len - 1);
    let cur_serial = unsafe { qslot_u64(base, stride, cur, 0) };
    if cur_serial == serial {
        return (cur, false);
    }
    for i in 0..len {
        if unsafe { qslot_u64(base, stride, i, 0) } == serial {
            return (i, false);
        }
    }
    if cur_serial == 0 {
        return (cur, false);
    }
    let mut best: Option<usize> = None;
    for i in 0..len {
        if i == cur {
            continue;
        }
        let s_i = unsafe { qslot_u64(base, stride, i, 0) };
        let u_i = unsafe { qslot_u64(base, stride, i, 8) };
        let take = match best {
            None => true,
            Some(b) => {
                let s_b = unsafe { qslot_u64(base, stride, b, 0) };
                let u_b = unsafe { qslot_u64(base, stride, b, 8) };
                s_b != 0 && (s_i == 0 || u_i < u_b)
            }
        };
        if take {
            best = Some(i);
        }
    }
    match best {
        Some(slot) => (slot, true),
        None => (cur, false),
    }
}

/// Selects the queue-state slot for `serial` directly from the `qstate` ring and bumps
/// `*use_counter`.
///
/// Sets `*reset_out` to `true` when an inactive slot is evicted and must be zeroed before setting
/// its `serial`.
///
/// # Safety
/// `base` must be null or point to `len` entries of `stride` bytes (`stride >= 16`) with `u64`
/// `serial` at offset `0` and `u64` `used` at offset `8`; `use_counter` and `reset_out` may be
/// null or valid writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_qslot_activate(
    base: *const core::ffi::c_void,
    stride: usize,
    len: usize,
    cur_idx: u32,
    serial: u64,
    use_counter: *mut u64,
    reset_out: *mut bool,
) -> u32 {
    if base.is_null() || len == 0 || stride < 16 {
        if !reset_out.is_null() {
            // SAFETY: non-null writable pointer.
            unsafe { *reset_out = false };
        }
        return cur_idx;
    }
    let (slot, reset) = qslot_activate(base.cast::<u8>(), stride, len, cur_idx as usize, serial);
    if !reset_out.is_null() {
        // SAFETY: non-null writable pointer.
        unsafe { *reset_out = reset };
    }
    if !use_counter.is_null() {
        // SAFETY: non-null writable pointer.
        unsafe { *use_counter = (*use_counter).wrapping_add(1) };
    }
    slot as u32
}

/// Zeroes the matching entry in the strided `qstate` ring (`base[0..len]`), returning its index
/// or `-1` when absent.
///
/// # Safety
/// `base` must be null or point to `len` writable entries of `stride` bytes (`stride >= 8`) with
/// `u64` `serial` at offset `0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_qslot_forget(
    base: *mut core::ffi::c_void,
    stride: usize,
    len: usize,
    serial: u64,
) -> c_int {
    if base.is_null() || len == 0 || stride < 8 {
        return -1;
    }
    let ptr = base.cast::<u8>();
    for i in 0..len {
        // SAFETY: caller guarantees `len` writable strided entries with `u64` `serial` at 0.
        if unsafe { qslot_u64(ptr, stride, i, 0) } == serial {
            unsafe { core::ptr::write_bytes(ptr.add(i * stride), 0, stride) };
            return i as c_int;
        }
    }
    -1
}

fn pow2_log_gate(counter: &AtomicU32) -> u32 {
    let prev = counter.fetch_add(1, Ordering::Relaxed);
    let now = prev.wrapping_add(1);
    if prev == 0 || (prev & prev.wrapping_sub(1)) == 0 {
        now
    } else {
        0
    }
}

/// Power-of-two diagnostic log gate for `vka_rp_prog_forget`.
///
/// Returns the occurrence count (`1, 2, 3, 5, 9, ...`) when a log line should be emitted, or `0`
/// when suppressed. Matches C's `if (!n++ || !(n & (n - 1)))` post-increment print value.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_exec_prog_forget_log() -> u32 {
    pow2_log_gate(&PROG_FORGET_COUNT)
}

/// Walks the hang-record ring from `fence` through `fence + NHREC - 1` and emits one formatted
/// line per matching entry via `emit`.
///
/// # Safety
/// `recs` must be null or hold `len` entries; `emit` must be safe to call with a NUL-terminated
/// stack buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_hang_dump(
    recs: *const PnVkbHangRec,
    len: usize,
    fence: u64,
    now_ns: u64,
    emit: Option<unsafe extern "C" fn(*const c_char)>,
) {
    let Some(emit) = emit else {
        return;
    };
    if recs.is_null() || len == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: caller guarantees `recs` holds `len` entries.
        let slice = unsafe { core::slice::from_raw_parts(recs, len) };
        let span = HANG_RING_LEN.min(len as u64);
        for offset in 0..span {
            let f = fence.wrapping_add(offset);
            let i = (f as usize) % len;
            let rec = slice[i];
            if rec.fence != f {
                continue;
            }
            let mut line = [0 as c_char; 256];
            // SAFETY: `line` is writable for 256 bytes.
            unsafe {
                pn_rg_format_hang_sub(
                    rec.fence,
                    rec.frame,
                    rec.queue,
                    rec.draws,
                    rec.ops,
                    rec.skipped,
                    rec.t_ns,
                    rec.sub_ns,
                    now_ns,
                    line.as_mut_ptr(),
                    line.len(),
                );
                emit(line.as_ptr());
            }
        }
    }));
}

/// Formats the software-BCn summary line from `_Atomic uint64_t` counters (`VKA_SWBCN_*`).
///
/// # Safety
/// `counts` must be null or hold `len` atomic `u64` values; `out` must be null or hold `cap`
/// writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_swbcn_line(
    frame: u64,
    counts: *const AtomicU64,
    len: usize,
    out: *mut c_char,
    cap: usize,
) -> bool {
    if counts.is_null() || len < SWBCN_COUNTERS {
        return false;
    }
    // SAFETY: caller guarantees `counts` holds at least `SWBCN_COUNTERS` atomic `u64` entries.
    let slice = unsafe { core::slice::from_raw_parts(counts, SWBCN_COUNTERS) };
    let mut vals = [0u64; SWBCN_COUNTERS];
    for (dst, src) in vals.iter_mut().zip(slice.iter()) {
        *dst = src.load(Ordering::SeqCst);
    }
    // SAFETY: `vals` has 6 elements; `out` is null or holds `cap` bytes.
    unsafe { pn_rg_format_swbcn_line(frame, vals.as_ptr(), out, cap) }
}

/// Populates [`PnRgShadowSwitches`] for `vka_rg_switches`, resolving `DM_VK_CHUNK_PASS` override
/// against `chunk_pass_default`. Returns `has_cb`.
///
/// # Safety
/// `out` must be null or point to a writable [`PnRgShadowSwitches`].
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_vkb_exec_rg_switches(
    out: *mut PnRgShadowSwitches,
    has_cb: bool,
    chunk_draws: u32,
    chunk_first_draws: u32,
    chunk_pass_set: c_int,
    chunk_pass_default: c_int,
    max_parts: u32,
    pass_keep: bool,
    bar_keep: bool,
    pass_clears: bool,
    mdi_plain: bool,
    mdi_indexed: bool,
    mdi_max_draws: u32,
    tf_pass: bool,
) -> bool {
    if !out.is_null() {
        let pass_eff = if chunk_pass_set >= 0 {
            chunk_pass_set
        } else {
            chunk_pass_default
        };
        let mdi_kinds = u32::from(mdi_plain) | (u32::from(mdi_indexed) << 1);
        // SAFETY: `out` is non-null and writable.
        unsafe {
            *out = PnRgShadowSwitches {
                chunk_draws,
                chunk_pass_draws: pass_eff as u32,
                max_parts,
                pass_keep,
                bar_keep,
                pass_clears,
                mdi_kinds,
                mdi_max_draws,
                chunk_first_draws,
                tf_pass,
            };
        }
    }
    has_cb
}

/// Resolves the one-shot lazy `g_rcl` line budget for `rcl_op` and returns whether logging is on.
///
/// # Safety
/// `init` and `remaining` must be null or valid writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_rcl_gate(
    init: *mut c_int,
    remaining: *mut c_int,
    cfg_lines: c_int,
) -> bool {
    if init.is_null() || remaining.is_null() {
        return false;
    }
    // SAFETY: caller guarantees `init` and `remaining` are non-null writable pointers.
    unsafe {
        if *init == 0 {
            *init = 1;
            *remaining = cfg_lines;
        }
        if *remaining <= 0 {
            *remaining = 0;
            return false;
        }
        true
    }
}

/// Checks whether an indirect-mesh fallback address resolved and is 4-byte aligned.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_exec_mdx_aligned(resolved: bool, offset: u64) -> bool {
    resolved && (offset & 3) == 0
}

/// Counts `OP_TILED_CACHE` and `OP_DISCARD` replay hints in [`PnReplayStats`].
///
/// # Safety
/// `stats` must be null or point to a writable [`PnReplayStats`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_exec_hint_count(
    stats: *mut PnReplayStats,
    is_tiled: bool,
    action: c_int,
    is_discard_ds: bool,
    discard_index: c_int,
    pass_open: bool,
) {
    if stats.is_null() {
        return;
    }
    // SAFETY: caller guarantees `stats` is non-null and writable.
    let s = unsafe { &mut *stats };
    if is_tiled {
        let slot = if (1..=6).contains(&action) {
            action as usize
        } else {
            0
        };
        s.tiled[slot] = s.tiled[slot].wrapping_add(1);
        return;
    }
    let k = if is_discard_ds {
        8
    } else if (0..8).contains(&discard_index) {
        discard_index as usize
    } else {
        return;
    };
    s.discard[k] = s.discard[k].wrapping_add(1);
    if pass_open {
        s.in_pass = s.in_pass.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn write_cstr_backtracks_on_utf8_boundary_and_handles_null() {
        unsafe {
            write_cstr("abc", core::ptr::null_mut(), 8);
            write_cstr("abc", [0 as c_char; 4].as_mut_ptr(), 0);
            let mut buf = [0x7f as c_char; 5];
            // "a\u{00e9}b" is 4 bytes: 'a' (0), 0xc3 (1), 0xa9 (2), 'b' (3).
            // With cap=3, at most 2 bytes fit, so it must backtrack past 0xc3 to "a\0".
            write_cstr("a\u{00e9}b", buf.as_mut_ptr(), 3);
            assert_eq!(buf[0] as u8, b'a');
            assert_eq!(buf[1], 0);
        }
    }

    #[test]
    fn frame_stats_window_first_roll_line_and_census() {
        let mut prev = StatsPrev::default();
        let early = PnVkbExecStats {
            frame: 299,
            ..PnVkbExecStats::default()
        };
        let (flags, line) = format_frame_stats(&mut prev, &early);
        assert_eq!(flags, 0);
        assert!(line.is_empty());

        let first = PnVkbExecStats {
            frame: 300,
            draws: 1000,
            rp: 100,
            bar: 20,
            sbar: 30,
            ub: 40,
            subs: 10,
            rec_ns: 5_000_000,
            ops: 50,
            pclear: 5,
            chunks: 6,
            gate: 2,
            fw: 1,
        };
        let (flags, line) = format_frame_stats(&mut prev, &first);
        assert_eq!(flags, PN_VKB_STATS_WINDOW);
        assert!(line.is_empty());

        let second = PnVkbExecStats {
            frame: 600,
            draws: 4000,
            rp: 400,
            bar: 320,
            sbar: 630,
            ub: 340,
            subs: 310,
            rec_ns: 305_000_000,
            ops: 650,
            pclear: 305,
            chunks: 306,
            gate: 152,
            fw: 76,
        };
        let (flags, line) = format_frame_stats(&mut prev, &second);
        assert_eq!(flags, PN_VKB_STATS_WINDOW | PN_VKB_STATS_LINE);
        assert!(line.contains("replay up to frame 600:"));
        assert!(line.contains("10 draws, 1 render passes, 2 clears / copies (1 in a pass)"));
        assert!(line.contains("3 barriers (1 full, 2 scoped), 1 inline uniform updates"));
        assert!(line.contains("1.0 submissions (2.0 parts; switches 0.50 chunk, 0.50 gate"));
        assert!(line.contains("0.25 flush wait); recording 1.00 ms a frame (100.00 us a draw)"));

        // Zero draws delta must report 0.00 us a draw, and crossing 1800 triggers census.
        let census = PnVkbExecStats {
            frame: 1800,
            ..second
        };
        let (flags, line) = format_frame_stats(&mut prev, &census);
        assert_eq!(
            flags,
            PN_VKB_STATS_WINDOW | PN_VKB_STATS_LINE | PN_VKB_STATS_CENSUS
        );
        assert!(line.contains("(0.00 us a draw)"));
        assert_eq!(prev.census_frame, 1800);
    }

    #[test]
    fn skip_warn_line_distinguishes_mesh_and_driver() {
        let mesh = format_skip_warn_line(30, PN_VKB_SKIP_MESH as c_int, "mesh 900");
        assert!(mesh.contains("30 % of draws skipped over the last 300 frames"));
        assert!(mesh.contains("this GPU has no mesh shading, so some models are missing"));

        let drv = format_skip_warn_line(12, 2, "pipelines not made 480");
        assert!(drv.contains("the GPU driver may not suit this game"));
    }

    #[test]
    fn qslot_activate_hit_cache_empty_and_lru() {
        #[repr(C)]
        #[derive(Clone, Copy, Default)]
        struct Slot {
            serial: u64,
            used: u64,
            _pad: u64,
        }
        let stride = core::mem::size_of::<Slot>();
        let make = |pairs: [(u64, u64); 8]| -> [Slot; 8] {
            let mut arr = [Slot::default(); 8];
            for (d, (s, u)) in arr.iter_mut().zip(pairs.iter()) {
                d.serial = *s;
                d.used = *u;
            }
            arr
        };

        // Initial empty active slot takes serial without reset.
        let slots = make([(0, 0); 8]);
        assert_eq!(
            qslot_activate(slots.as_ptr().cast(), stride, 8, 0, 10),
            (0, false)
        );

        // Exact active hit keeps slot.
        let slots = make([
            (10, 50),
            (20, 20),
            (30, 10),
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
        ]);
        assert_eq!(
            qslot_activate(slots.as_ptr().cast(), stride, 8, 0, 10),
            (0, false)
        );

        // Inactive cache hit switches without reset.
        assert_eq!(
            qslot_activate(slots.as_ptr().cast(), stride, 8, 0, 30),
            (2, false)
        );

        // Miss picks first empty inactive slot and requests reset.
        assert_eq!(
            qslot_activate(slots.as_ptr().cast(), stride, 8, 0, 99),
            (3, true)
        );

        // Full ring evicts lowest `used` slot, never the active slot.
        let full = make([
            (10, 1),
            (20, 90),
            (30, 80),
            (40, 5),
            (50, 70),
            (60, 60),
            (70, 50),
            (80, 40),
        ]);
        assert_eq!(
            qslot_activate(full.as_ptr().cast(), stride, 8, 0, 999),
            (3, true)
        );

        // Forget helper zeroes the matching slot and returns -1 on miss or null.
        let mut copy = full;
        unsafe {
            assert_eq!(
                pn_vkb_exec_qslot_forget(copy.as_mut_ptr().cast(), stride, 8, 50),
                4
            );
            assert_eq!(copy[4].serial, 0);
            assert_eq!(copy[4].used, 0);
            assert_eq!(
                pn_vkb_exec_qslot_forget(copy.as_mut_ptr().cast(), stride, 8, 777),
                -1
            );
            assert_eq!(
                pn_vkb_exec_qslot_forget(core::ptr::null_mut(), stride, 8, 10),
                -1
            );
        }
    }

    #[test]
    fn prog_forget_log_gate_powers_of_two() {
        let counter = AtomicU32::new(0);
        let got: Vec<u32> = (0..10).map(|_| pow2_log_gate(&counter)).collect();
        // Post-increment value of `!prev || !(prev & (prev - 1))`:
        // prev = 0,1,2,4,8 -> returns 1,2,3,5,9.
        assert_eq!(got, vec![1, 2, 3, 0, 5, 0, 0, 0, 9, 0]);
    }

    thread_local! {
        static HANG_LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn capture_line(s: *const c_char) {
        let text = unsafe { CStr::from_ptr(s) }.to_str().unwrap().to_owned();
        HANG_LINES.with(|v| v.borrow_mut().push(text));
    }

    #[test]
    fn hang_dump_walks_ring_and_skips_stale_slots() {
        HANG_LINES.with(|v| v.borrow_mut().clear());
        let mut recs = [PnVkbHangRec::default(); 16];
        recs[3] = PnVkbHangRec {
            fence: 19,
            frame: 42,
            queue: 7,
            draws: 120,
            ops: 9,
            skipped: 2,
            t_ns: 1_000_000,
            sub_ns: 0,
        };
        recs[4] = PnVkbHangRec {
            fence: 4, // stale older wrap, must be skipped when querying from fence 18
            ..PnVkbHangRec::default()
        };
        recs[5] = PnVkbHangRec {
            fence: 21,
            frame: 43,
            queue: 7,
            draws: 30,
            ops: 1,
            skipped: 0,
            t_ns: 500_000,
            sub_ns: 2_000_000_000,
        };
        unsafe {
            pn_vkb_exec_hang_dump(
                recs.as_ptr(),
                recs.len(),
                18,
                3_000_000_000,
                Some(capture_line),
            );
        }
        HANG_LINES.with(|v| {
            let lines = v.borrow();
            assert_eq!(lines.len(), 2);
            assert!(lines[0].contains("submission 19"));
            assert!(lines[1].contains("submission 21"));
        });
    }

    #[test]
    fn rg_switches_resolves_override_and_preserves_fields() {
        let mut sw = PnRgShadowSwitches::default();
        let has_cb = unsafe {
            pn_vkb_exec_rg_switches(
                &mut sw, true, 150, 24, -1, 300, 32, true, false, true, true, true, 99, true,
            )
        };
        assert!(has_cb);
        assert_eq!(sw.chunk_draws, 150);
        assert_eq!(sw.chunk_first_draws, 24);
        assert_eq!(sw.chunk_pass_draws, 300);
        assert_eq!(sw.max_parts, 32);
        assert!(sw.pass_keep && !sw.bar_keep && sw.pass_clears && sw.tf_pass);
        assert_eq!((sw.mdi_kinds, sw.mdi_max_draws), (3, 99));

        let has_cb = unsafe {
            pn_vkb_exec_rg_switches(
                &mut sw, false, 0, 0, 0, 300, 32, false, true, false, false, true, 0, false,
            )
        };
        assert!(!has_cb);
        assert_eq!(sw.chunk_pass_draws, 0);
        assert_eq!(sw.mdi_kinds, 2);
    }

    #[test]
    fn swbcn_line_handles_short_and_valid_buffers() {
        let counters = [
            AtomicU64::new(10),
            AtomicU64::new(2),
            AtomicU64::new(1),
            AtomicU64::new(3),
            AtomicU64::new(4),
            AtomicU64::new(5),
        ];
        let mut buf = [0 as c_char; 320];
        unsafe {
            assert!(!pn_vkb_exec_swbcn_line(
                10,
                core::ptr::null(),
                6,
                buf.as_mut_ptr(),
                320
            ));
            assert!(!pn_vkb_exec_swbcn_line(
                10,
                counters.as_ptr(),
                5,
                buf.as_mut_ptr(),
                320
            ));
            assert!(pn_vkb_exec_swbcn_line(
                10,
                counters.as_ptr(),
                6,
                buf.as_mut_ptr(),
                320
            ));
            let s = CStr::from_ptr(buf.as_ptr()).to_str().unwrap();
            assert!(s.contains("software BCn copies up to frame 10:"));
        }
    }

    #[test]
    fn rcl_gate_mdx_and_hints_behave_as_specified() {
        let (mut init, mut rem) = (0, -1);
        unsafe {
            assert!(!pn_vkb_exec_rcl_gate(&mut init, &mut rem, -5));
            assert_eq!((init, rem), (1, 0));
            assert!(!pn_vkb_exec_rcl_gate(&mut init, &mut rem, 99));
            let (mut init2, mut rem2) = (0, -1);
            assert!(pn_vkb_exec_rcl_gate(&mut init2, &mut rem2, 7));
            assert_eq!((init2, rem2), (1, 7));
        }

        assert!(pn_vkb_exec_mdx_aligned(true, 16));
        assert!(!pn_vkb_exec_mdx_aligned(true, 18));
        assert!(!pn_vkb_exec_mdx_aligned(false, 16));

        let mut stats = PnReplayStats::default();
        unsafe {
            pn_vkb_exec_hint_count(&mut stats, true, 3, false, 0, false);
            pn_vkb_exec_hint_count(&mut stats, true, 99, false, 0, false);
            pn_vkb_exec_hint_count(&mut stats, false, 0, true, 0, true);
            pn_vkb_exec_hint_count(&mut stats, false, 0, false, 2, false);
            pn_vkb_exec_hint_count(&mut stats, false, 0, false, 9, true);
        }
        assert_eq!((stats.tiled[3], stats.tiled[0]), (1, 1));
        assert_eq!(
            (stats.discard[8], stats.discard[2], stats.in_pass),
            (1, 1, 1)
        );
    }
}
