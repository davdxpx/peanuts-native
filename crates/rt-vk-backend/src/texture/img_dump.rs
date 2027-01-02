// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold diagnostic helpers moved out of `vka_tex.c`:
//! - `DM_VK_IMG_DUMP` spec parsing, layout planning, and raw file writes
//! - `DM_VK_NANSCAN` dispatch watch ring, `/proc/self/maps` lookup, hex diff,
//!   `gview`/`ptest` reports, and `nan-now-<serial>.blk` dumps
//! - `vka_tex_follow_line` delta tracking and formatting
//! - `soft_line` / `soft_note` formatting

use super::write_text;
use std::ffi::{CStr, c_char};
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

const IMG_DUMP_MAX_IMAGES: usize = 24;
const IMG_DUMP_MAX_BYTES: u64 = 64 << 20;
const WD_N: usize = 4096;
const FOLLOW_MAX_COUNTS: usize = 16;

/// One planned `DM_VK_IMG_DUMP` image entry.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnVkbImgDumpEntry {
    pub serial: u64,
    pub w: u32,
    pub h: u32,
    pub vkf: i32,
    pub off: u64,
    pub len: u64,
}

#[derive(Default)]
struct WatchState {
    ring: Vec<(u64, u64)>,
    nwd: u64,
}

#[derive(Default)]
struct FollowState {
    prev_frame: u64,
    prev_counts: [u64; FOLLOW_MAX_COUNTS],
    prev_stats: [u64; 7],
}

static WATCH: Mutex<WatchState> = Mutex::new(WatchState {
    ring: Vec::new(),
    nwd: 0,
});
static FOLLOW: Mutex<FollowState> = Mutex::new(FollowState {
    prev_frame: 0,
    prev_counts: [0; FOLLOW_MAX_COUNTS],
    prev_stats: [0; 7],
});
struct DeclTriedState {
    entries: Vec<(u64, i32)>,
    next: usize,
}

static DECL_TRIED: Mutex<DeclTriedState> = Mutex::new(DeclTriedState {
    entries: Vec::new(),
    next: 0,
});
static BIG_LOGS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static BIG_SHARE_LOGS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn parse_dump_spec(spec: &str) -> Option<(u32, u32, i32)> {
    let s = spec.trim_start();
    let (w_str, rest) = s.split_once('x')?;
    let w: u32 = w_str.parse().ok()?;
    let (h_str, fmt_str) = match rest.split_once(',') {
        Some((h, f)) => (h, Some(f)),
        None => (rest, None),
    };
    let h_digits: String = h_str.chars().take_while(|c| c.is_ascii_digit()).collect();
    if h_digits.is_empty() {
        return None;
    }
    let h: u32 = h_digits.parse().ok()?;
    let fmt = match fmt_str {
        Some(f) => {
            let trimmed = f.trim_start();
            let mut end = 0;
            for (i, ch) in trimmed.char_indices() {
                if (i == 0 && (ch == '-' || ch == '+')) || ch.is_ascii_digit() {
                    end = i + ch.len_utf8();
                } else {
                    break;
                }
            }
            if end == 0 {
                0
            } else {
                trimmed[..end].parse().unwrap_or(0)
            }
        }
        None => 0,
    };
    Some((w, h, fmt))
}

/// Parses `DM_VK_IMG_DUMP=<w>x<h>[,<VkFormat>]`.
///
/// # Safety
///
/// `spec` must be a valid NUL-terminated string when non-null, and output
/// pointers must be writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_img_dump_parse(
    spec: *const c_char,
    w_out: *mut u32,
    h_out: *mut u32,
    fmt_out: *mut i32,
) -> bool {
    if spec.is_null() || w_out.is_null() || h_out.is_null() || fmt_out.is_null() {
        return false;
    }
    // SAFETY: caller guarantees NUL-terminated `spec`.
    let text = unsafe { CStr::from_ptr(spec) }.to_string_lossy();
    let Some((w, h, fmt)) = parse_dump_spec(&text) else {
        return false;
    };
    // SAFETY: caller guarantees writable outputs.
    unsafe {
        *w_out = w;
        *h_out = h;
        *fmt_out = fmt;
    }
    true
}

/// Computes the tightly-packed level-0 byte size for one `DM_VK_IMG_DUMP` image
/// and checks the 24-image and 64 MiB limits.
///
/// # Safety
///
/// `tot` and `out_off`/`out_len` must be valid writable pointers when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_img_dump_fit(
    count: u32,
    w: u32,
    h: u32,
    bw: u32,
    bh: u32,
    bpb: u32,
    tot: *mut u64,
    out_off: *mut u64,
    out_len: *mut u64,
) -> bool {
    if count as usize >= IMG_DUMP_MAX_IMAGES
        || bw == 0
        || bh == 0
        || bpb == 0
        || tot.is_null()
        || out_off.is_null()
        || out_len.is_null()
    {
        return false;
    }
    let bx = u64::from(w.div_ceil(bw));
    let by = u64::from(h.div_ceil(bh));
    let Some(len) = bx
        .checked_mul(by)
        .and_then(|v| v.checked_mul(u64::from(bpb)))
    else {
        return false;
    };
    // SAFETY: caller guarantees writable pointers.
    let cur = unsafe { *tot };
    let Some(next) = cur.checked_add(len) else {
        return false;
    };
    if next > IMG_DUMP_MAX_BYTES {
        return false;
    }
    // SAFETY: caller guarantees writable pointers.
    unsafe {
        *out_off = cur;
        *out_len = len;
        *tot = next;
    }
    true
}

fn write_img_dumps(
    dir: &str,
    entries: &[PnVkbImgDumpEntry],
    data: &[u8],
    mut log_fn: impl FnMut(String),
) {
    for e in entries {
        let path = format!("{dir}/imgdump-{}-{}x{}-vk{}.bin", e.serial, e.w, e.h, e.vkf);
        let ok = usize::try_from(e.off)
            .ok()
            .zip(usize::try_from(e.len).ok())
            .and_then(|(off, len)| off.checked_add(len).and_then(|end| data.get(off..end)))
            .is_some_and(|slice| fs::write(&path, slice).is_ok());
        if ok {
            log_fn(format!(
                "[vk] ctl: img dump: image serial {} {}x{} VkFormat {}, {} bytes -> {path}",
                e.serial, e.w, e.h, e.vkf, e.len
            ));
        } else {
            log_fn(format!("[vk] ctl: img dump: cannot write {path}"));
        }
    }
}

/// Writes all planned `DM_VK_IMG_DUMP` buffers to `dir/imgdump-*.bin`.
///
/// # Safety
///
/// `dir`, `entries[..count]`, and `data[..total]` must be valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_img_dump_write_all(
    dir: *const c_char,
    entries: *const PnVkbImgDumpEntry,
    count: usize,
    data: *const u8,
    total: usize,
) {
    if dir.is_null() || entries.is_null() || data.is_null() || count == 0 {
        return;
    }
    // SAFETY: caller guarantees valid C string and slices.
    let dir_str = unsafe { CStr::from_ptr(dir) }.to_string_lossy();
    let list = unsafe { std::slice::from_raw_parts(entries, count) };
    let buf = unsafe { std::slice::from_raw_parts(data, total) };
    write_img_dumps(&dir_str, list, buf, |msg| {
        rt_config::log::log(format_args!("{msg}"))
    });
}

/// Records a compute dispatch key into the `DM_VK_NANSCAN` watch ring buffer.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_watch_dispatch_add(fence: u64, key: u64) {
    let mut st = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    if st.ring.len() < WD_N {
        st.ring.resize(WD_N, (0, 0));
    }
    let start = st.nwd.saturating_sub(64);
    for i in start..st.nwd {
        let entry = st.ring[(i as usize) % WD_N];
        if entry == (fence, key) {
            return;
        }
    }
    let idx = (st.nwd as usize) % WD_N;
    st.ring[idx] = (fence, key);
    st.nwd = st.nwd.saturating_add(1);
}

/// Formats up to 12 dispatch keys recorded at or after `up_fence`.
///
/// # Safety
///
/// `out` must point to `out_len` writable bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_watch_dispatches_since(
    up_fence: u64,
    out: *mut c_char,
    out_len: usize,
) {
    if out.is_null() || out_len == 0 {
        return;
    }
    let mut text = String::new();
    let st = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    if !st.ring.is_empty() {
        let start = st.nwd.saturating_sub(WD_N as u64);
        let mut nk = 0usize;
        for j in start..st.nwd {
            if nk >= 12 {
                break;
            }
            let (fence, key) = st.ring[(j as usize) % WD_N];
            if fence >= up_fence {
                let _ = write!(text, " {key:016x}@{fence}");
                nk += 1;
            }
        }
    }
    drop(st);
    // SAFETY: caller guarantees `out_len` writable bytes.
    unsafe { write_text(&text, out, out_len) };
}

fn find_proc_maps_line(maps_text: &str, addr: u64, max_len: usize) -> (String, u32) {
    let mut found = String::new();
    let mut count = 0u32;
    for line in maps_text.lines() {
        count = count.saturating_add(1);
        if !found.is_empty() {
            continue;
        }
        if let Some((range, _)) = line.split_once(' ') {
            if let Some((lo_s, hi_s)) = range.split_once('-') {
                let lo = u64::from_str_radix(lo_s, 16);
                let hi = u64::from_str_radix(hi_s, 16);
                if let (Ok(lo), Ok(hi)) = (lo, hi) {
                    if addr >= lo && addr < hi {
                        let mut cut = line.len().min(max_len);
                        while cut > 0 && !line.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        found.push_str(&line[..cut]);
                    }
                }
            }
        }
    }
    (found, count)
}

fn read_maps_line_for(addr: u64, max_len: usize) -> (String, u32) {
    match fs::read_to_string("/proc/self/maps") {
        Ok(text) => find_proc_maps_line(&text, addr, max_len),
        Err(_) => (String::new(), 0),
    }
}

/// Finds the `/proc/self/maps` line containing `addr` and optionally returns the
/// total mapping count.
///
/// # Safety
///
/// `out` must have `out_len` writable bytes; `count_out` must be writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_proc_maps_line(
    addr: u64,
    max_len: usize,
    out: *mut c_char,
    out_len: usize,
    count_out: *mut u32,
) {
    let (line, count) = read_maps_line_for(addr, max_len);
    if !count_out.is_null() {
        // SAFETY: caller guarantees writable pointer.
        unsafe { *count_out = count };
    }
    if !out.is_null() && out_len > 0 {
        // SAFETY: caller guarantees `out_len` writable bytes.
        unsafe { write_text(&line, out, out_len) };
    }
}

fn format_hex_diff(snap: &[u8], mem: &[u8]) -> String {
    let n = snap.len().min(mem.len()).min(256);
    let mut k = 0usize;
    while k < n && snap[k] == mem[k] {
        k += 1;
    }
    k &= !15usize;
    let end = (k + 16).min(n);
    let mut out = format!("first change at +{k:#x}: ");
    for &b in &snap[k..end] {
        let _ = write!(out, "{b:02x}");
    }
    out.push_str(" -> ");
    for &b in &mem[k..end] {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Formats the first 16-byte aligned difference between `snap[..len]` and
/// `mem[..len]` (capped at 256 bytes).
///
/// # Safety
///
/// `snap` and `mem` must be readable for `len` bytes; `out` writable for `out_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_hex_diff_line(
    snap: *const u8,
    mem: *const u8,
    len: usize,
    out: *mut c_char,
    out_len: usize,
) {
    if out.is_null() || out_len == 0 {
        return;
    }
    if snap.is_null() || mem.is_null() || len == 0 {
        // SAFETY: caller guarantees writable buffer.
        unsafe { *out = 0 };
        return;
    }
    // SAFETY: caller guarantees `len` readable bytes in both buffers.
    let s = unsafe { std::slice::from_raw_parts(snap, len) };
    let m = unsafe { std::slice::from_raw_parts(mem, len) };
    let line = format_hex_diff(s, m);
    // SAFETY: caller guarantees `out_len` writable bytes.
    unsafe { write_text(&line, out, out_len) };
}

/// Reports the `DM_VK_NANSCAN` placed-memory vs `mprotect` comparison for 6 pages.
///
/// # Safety
///
/// `cpu` and `gpu` must each point to at least `6 * 4096` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_ptest_report(cpu: *const u8, gpu: *const u8) {
    if cpu.is_null() || gpu.is_null() {
        return;
    }
    const WHAT: [&str; 6] = [
        "written, untouched",
        "written, then read-only, then read-write",
        "written, then read-only (still read-only)",
        "read-only then read-write, then written",
        "written, read-only, read-write, written again",
        "written, read-only and back 64 times",
    ];
    // SAFETY: caller guarantees 6 * 4096 readable bytes in both slices.
    let cb = unsafe { std::slice::from_raw_parts(cpu, 6 * 4096) };
    let gb = unsafe { std::slice::from_raw_parts(gpu, 6 * 4096) };
    for (p, label) in WHAT.iter().enumerate() {
        let c = &cb[p * 4096..(p + 1) * 4096];
        let g = &gb[p * 4096..(p + 1) * 4096];
        let diff = c.iter().zip(g.iter()).filter(|(a, b)| a != b).count();
        rt_config::log::log(format_args!(
            "[vk] NaN scan: placed memory test: page {p} ({label}): {diff} of 4096 bytes differ between the CPU ({:02x}{:02x}{:02x}{:02x}) and the GPU ({:02x}{:02x}{:02x}{:02x})",
            c[0], c[1], c[2], c[3], g[0], g[1], g[2], g[3]
        ));
    }
}

/// Logs the `DM_VK_NANSCAN` GPU-vs-CPU comparison report for 256 bytes.
///
/// # Safety
///
/// `gpu_bytes` and `cpu_bytes` must each point to at least 256 readable bytes;
/// `desc` must be a valid NUL-terminated string when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_gview_report(
    mem: u64,
    serial: u64,
    gpu_bytes: *const u8,
    cpu_bytes: *const u8,
    desc: *const c_char,
) {
    if gpu_bytes.is_null() || cpu_bytes.is_null() {
        return;
    }
    // SAFETY: caller guarantees 256 readable bytes in both slices.
    let g = unsafe { std::slice::from_raw_parts(gpu_bytes, 256) };
    let c = unsafe { std::slice::from_raw_parts(cpu_bytes, 256) };
    let mut a = String::with_capacity(32);
    let mut b = String::with_capacity(32);
    for &byte in &g[..16] {
        let _ = write!(a, "{byte:02x}");
    }
    for &byte in &c[..16] {
        let _ = write!(b, "{byte:02x}");
    }
    let sd = if desc.is_null() {
        String::new()
    } else {
        // SAFETY: caller guarantees NUL-terminated string.
        unsafe { CStr::from_ptr(desc) }
            .to_string_lossy()
            .into_owned()
    };
    let (mp, _) = read_maps_line_for(mem, 120);
    let verdict = if g != c {
        "DIFFERENT memory"
    } else {
        "the same"
    };
    rt_config::log::log(format_args!(
        "[vk] NaN scan: watch: serial {serial} at {mem:#x}: the GPU reads {a}, the CPU reads {b} ({verdict}); {sd}; maps {mp}"
    ));
}

/// Writes `nan-now-<serial>.blk` into `temp_dir` and returns the full path in `out_path`.
///
/// # Safety
///
/// `temp_dir` must be a valid NUL-terminated string, `data` readable for `len` bytes,
/// and `out_path` writable for `out_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_tex_dump_blk(
    temp_dir: *const c_char,
    serial: u64,
    data: *const u8,
    len: usize,
    out_path: *mut c_char,
    out_len: usize,
) -> bool {
    if temp_dir.is_null() || data.is_null() || len == 0 {
        return false;
    }
    // SAFETY: caller guarantees valid C string and readable buffer.
    let dir = unsafe { CStr::from_ptr(temp_dir) }.to_string_lossy();
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    let path = PathBuf::from(dir.as_ref()).join(format!("nan-now-{serial}.blk"));
    if fs::write(&path, bytes).is_err() {
        return false;
    }
    if !out_path.is_null() && out_len > 0 {
        let s = path.to_string_lossy();
        // SAFETY: caller guarantees writable output buffer.
        unsafe { write_text(&s, out_path, out_len) };
    }
    true
}

/// Computes per-frame deltas and emits the `texture follow` summary line.
///
/// # Safety
///
/// `counts` must hold `n_counts` entries; `stats` must hold at least 10 entries:
/// `[fa, pr, mc, mp, mn, ub, fl, fm, ntrk, ntf, ngw]` (`11` entries).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_tex_follow_log(
    frame: u64,
    mode: i32,
    kf: i32,
    kd: i32,
    key_f: i32,
    key_d: i32,
    counts: *const u64,
    n_counts: usize,
    stats: *const u64,
    n_stats: usize,
) {
    if counts.is_null() || stats.is_null() || n_stats < 11 {
        return;
    }
    let n = n_counts.min(FOLLOW_MAX_COUNTS);
    // SAFETY: caller guarantees valid slices of `n` and `11` entries.
    let c = unsafe { std::slice::from_raw_parts(counts, n) };
    let s = unsafe { std::slice::from_raw_parts(stats, 11) };
    let cur_stats = [s[0], s[2], s[3], s[4], s[5], s[7], 0];
    let mut st = FOLLOW.lock().unwrap_or_else(|e| e.into_inner());
    if st.prev_frame != 0 && frame > st.prev_frame && n >= 8 {
        let nf = (frame - st.prev_frame) as f64;
        let d = |idx: usize| (c[idx].wrapping_sub(st.prev_counts[idx])) as f64 / nf;
        let ds = |idx: usize| (cur_stats[idx].wrapping_sub(st.prev_stats[idx])) as f64 / nf;
        rt_config::log::log(format_args!(
            "[vk] texture follow up to frame {frame}: mode {mode} (profile keys flush {kf} dirty {kd}, in force {key_f} / {key_d}); per frame: first uses tracked {:.2} by a key, {:.2} by the rule ({:.2} empty), declined over GPU content {:.2}; flushes marked {:.2} (registered {}; rule: before first use {:.2}, after {:.2}, declined {:.2}); rule re-uploads {:.2}, declined after a GPU write {:.2}; write faults {:.1}, mprotect calls {:.1} pages {:.1} ms {:.3}; uploads {:.2} MB; tracked images {} ({} by the rule), GPU-written ranges {}",
            d(0),
            d(1),
            d(2),
            d(3),
            ds(5),
            s[6],
            d(4),
            d(5),
            d(6),
            d(7),
            if n > 8 { d(8) } else { 0.0 },
            ds(0),
            ds(1),
            ds(2),
            ds(3) / 1e6,
            ds(4) / 1_048_576.0,
            s[8],
            s[9],
            s[10],
        ));
    }
    st.prev_counts[..n].copy_from_slice(c);
    st.prev_stats = cur_stats;
    st.prev_frame = frame;
}

/// Formats the `soft textures` summary line.
///
/// # Safety
///
/// `out` must point to `out_len` writable bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_tex_soft_fmt(
    soft_n: u64,
    soft_bytes: u64,
    made: u64,
    whole: u64,
    out: *mut c_char,
    out_len: usize,
) {
    if out.is_null() || out_len == 0 {
        return;
    }
    let text = format!(
        "soft textures: {soft_n} now without their finest level, {:.1} MiB of storage left out of their images ({made} made, {whole} made whole again: the game copied from them)",
        soft_bytes as f64 / 1_048_576.0
    );
    // SAFETY: caller guarantees `out_len` writable bytes.
    unsafe { write_text(&text, out, out_len) };
}

/// Logs a newly created soft texture at milestones (first 4 and powers of 2 / every 1024).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn pn_vkb_tex_soft_note(
    serial: u64,
    w: u32,
    h: u32,
    layers: u32,
    levels: u32,
    format: u32,
    base: u32,
    saved: u64,
    soft_n: u64,
    soft_bytes: u64,
    made: u64,
    whole: u64,
) {
    if made <= 4 {
        let last_lv = levels.saturating_sub(1);
        rt_config::log::log(format_args!(
            "[vk] soft texture serial {serial} {w}x{h} layers {layers} levels {levels} format {format:#x}: an image of its levels {base}-{last_lv} ({:.1} MiB of storage left out)",
            saved as f64 / 1_048_576.0
        ));
    }
    if made != 0 && ((made & (made - 1)) == 0 || made % 1024 == 0) {
        rt_config::log::log(format_args!(
            "[vk] soft textures: {soft_n} now without their finest level, {:.1} MiB of storage left out of their images ({made} made, {whole} made whole again: the game copied from them)",
            soft_bytes as f64 / 1_048_576.0
        ));
    }
}

/// Summary row for a large GPU-unwritten image (`vka_tex_big_stats`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PnVkbBigImgRow {
    pub serial: u64,
    pub mem_size: u64,
    pub w: u32,
    pub h: u32,
    pub format: u32,
    pub zero_shared: u8,
    pub nsamp: u32,
    pub refs: i32,
    pub novl: u32,
    pub ovl_serial: [u64; 4],
    /// Per overlap entry: `0` unknown (`?`), `1` same (`=`), `2` GPU-written (`W`), `3` other (`-`).
    pub ovl_kind: [u8; 4],
}

/// Formats the `large images the GPU has not written` ctl statistics line.
///
/// # Safety
///
/// `top[..ntop]` must be valid when `ntop > 0`, and `out` writable for `out_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_tex_big_stats_fmt(
    all_count: u32,
    top: *const PnVkbBigImgRow,
    ntop: usize,
    out: *mut c_char,
    out_len: usize,
) {
    if out.is_null() || out_len == 0 {
        return;
    }
    let mut text = format!("large images the GPU has not written: {all_count}");
    if !top.is_null() && ntop > 0 {
        // SAFETY: caller guarantees `ntop` readable rows.
        let rows = unsafe { std::slice::from_raw_parts(top, ntop) };
        for im in rows {
            let zs = if im.zero_shared != 0 {
                " zero-shared"
            } else {
                ""
            };
            let _ = write!(
                text,
                "; serial {} {}x{} format {:#x} {:.0} MiB{zs}, sampled by {} draws, {} refs, {} other textures over its storage",
                im.serial,
                im.w,
                im.h,
                im.format,
                im.mem_size as f64 / 1_048_576.0,
                im.nsamp,
                im.refs,
                im.novl
            );
            let kmax = (im.novl as usize).min(4);
            for k in 0..kmax {
                let tag = match im.ovl_kind[k] {
                    1 => "=",
                    2 => "W",
                    3 => "-",
                    _ => "?",
                };
                let sep = if k == 0 { " (" } else { " " };
                let _ = write!(text, "{sep}{}{tag}", im.ovl_serial[k]);
            }
            if im.novl != 0 {
                text.push(')');
            }
        }
    }
    // SAFETY: caller guarantees `out_len` writable bytes.
    unsafe { write_text(&text, out, out_len) };
}

/// Logs an overlap against a large image (capped at 32 lines per process).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn pn_vkb_tex_big_overlap_log(
    big_serial: u64,
    big_w: u32,
    big_h: u32,
    big_fmt: u32,
    big_mem: u64,
    big_size: u64,
    tex_serial: u64,
    tex_w: u32,
    tex_h: u32,
    tex_d: u32,
    tex_layers: u32,
    tex_fmt: u32,
    tex_flags: u32,
    tex_target: i32,
    tex_mem: u64,
    tex_size: u64,
    zero_shared: bool,
) {
    if BIG_LOGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 32 {
        return;
    }
    let zs = if zero_shared { " (zero-shared)" } else { "" };
    rt_config::log::log(format_args!(
        "[vk] large image serial {big_serial} ({big_w}x{big_h} format {big_fmt:#x}, storage {big_mem:#x}+{big_size:#x}): texture serial {tex_serial} {tex_w}x{tex_h}x{tex_d} layers {tex_layers} format {tex_fmt:#x} flags {tex_flags:#x} target {tex_target} over its storage ({tex_mem:#x}+{tex_size:#x}), an image of its own{zs}"
    ));
}

/// Logs a large image created over an existing texture (capped at 32 lines total with overlaps).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn pn_vkb_tex_big_made_log(
    big_serial: u64,
    big_w: u32,
    big_h: u32,
    big_fmt: u32,
    big_mem: u64,
    big_size: u64,
    other_serial: u64,
    other_w: u32,
    other_h: u32,
    other_fmt: u32,
    other_flags: u32,
    other_mem: u64,
    other_size: u64,
    other_gpu: bool,
) {
    if BIG_LOGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 32 {
        return;
    }
    let who = if other_gpu {
        "GPU-written"
    } else {
        "not GPU-written"
    };
    rt_config::log::log(format_args!(
        "[vk] large image serial {big_serial} ({big_w}x{big_h} format {big_fmt:#x}, storage {big_mem:#x}+{big_size:#x}): made over the storage of texture serial {other_serial} {other_w}x{other_h} format {other_fmt:#x} flags {other_flags:#x} ({other_mem:#x}+{other_size:#x}, {who})"
    ));
}

/// Logs when a texture shares an existing large image (capped at 16 lines).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_tex_big_share_log(
    big_serial: u64,
    big_w: u32,
    big_h: u32,
    big_fmt: u32,
    tex_serial: u64,
    tex_fmt: u32,
) {
    if BIG_SHARE_LOGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 16 {
        return;
    }
    rt_config::log::log(format_args!(
        "[vk] large image serial {big_serial} ({big_w}x{big_h} format {big_fmt:#x}): texture serial {tex_serial} (format {tex_fmt:#x}) of the same storage and shape shares it"
    ));
}

/// Computes the pairwise candidate bitmask of read-only and written compute
/// storage bindings that may alias each other.
///
/// # Safety
///
/// All array pointers must hold at least `nb` elements when `nb > 0`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_vkb_csa_cand_mask(
    nb: usize,
    live: *const u8,
    rws: *const u8,
    has_map: *const u8,
    owner: *const u64,
    ser: *const u64,
    mlo: *const u64,
    mhi: *const u64,
) -> u32 {
    let n = nb.min(32);
    if n == 0
        || live.is_null()
        || rws.is_null()
        || has_map.is_null()
        || owner.is_null()
        || ser.is_null()
        || mlo.is_null()
        || mhi.is_null()
    {
        return 0;
    }
    // SAFETY: caller guarantees `nb` readable entries in each parallel array.
    let (live, rws, has_map, owner, ser, mlo, mhi) = unsafe {
        (
            std::slice::from_raw_parts(live, n),
            std::slice::from_raw_parts(rws, n),
            std::slice::from_raw_parts(has_map, n),
            std::slice::from_raw_parts(owner, n),
            std::slice::from_raw_parts(ser, n),
            std::slice::from_raw_parts(mlo, n),
            std::slice::from_raw_parts(mhi, n),
        )
    };
    let mut cand = 0u32;
    for i in 0..n {
        if rws[i] != 0 || live[i] == 0 {
            continue;
        }
        for j in 0..n {
            if j == i || rws[j] == 0 || live[j] == 0 {
                continue;
            }
            let may = if has_map[i] != 0 && has_map[j] != 0 {
                owner[i] != 0 && owner[i] == owner[j]
            } else if (has_map[i] != 0 && owner[i] == 0) || (has_map[j] != 0 && owner[j] == 0) {
                false
            } else {
                ser[i] == ser[j]
                    || (mlo[i] != 0 && mlo[j] != 0 && mlo[i] < mhi[j] && mlo[j] < mhi[i])
            };
            if may {
                cand |= (1u32 << i) | (1u32 << j);
            }
        }
    }
    cand
}

/// Checks whether `(serial, decl_fmt)` was already tried for a declared-format
/// remake (64-entry ring) and records it when `mark` is true.
/// Returns `true` if it has NOT been tried yet.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_decl_remake_check(serial: u64, decl_fmt: i32, mark: bool) -> bool {
    let mut state = DECL_TRIED.lock().unwrap_or_else(|e| e.into_inner());
    if state.entries.contains(&(serial, decl_fmt)) {
        return false;
    }
    if mark {
        if state.entries.len() < 64 {
            state.entries.push((serial, decl_fmt));
        } else {
            let idx = state.next % 64;
            state.entries[idx] = (serial, decl_fmt);
        }
        state.next = state.next.wrapping_add(1);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn img_dump_spec_parsing_and_fit_limits() {
        assert_eq!(parse_dump_spec("1280x720"), Some((1280, 720, 0)));
        assert_eq!(parse_dump_spec("256x256,37"), Some((256, 256, 37)));
        assert_eq!(parse_dump_spec("bad"), None);
        assert_eq!(parse_dump_spec("128x"), None);

        let mut tot = 0u64;
        let (mut off, mut len) = (0u64, 0u64);
        // SAFETY: local mutable outputs.
        unsafe {
            assert!(pn_vkb_img_dump_fit(
                0, 5, 5, 4, 4, 16, &mut tot, &mut off, &mut len
            ));
            assert_eq!((off, len, tot), (0, 64, 64));
            // 24th image limit.
            assert!(!pn_vkb_img_dump_fit(
                24, 4, 4, 4, 4, 16, &mut tot, &mut off, &mut len
            ));
            // 64 MiB cap.
            let mut near_cap = IMG_DUMP_MAX_BYTES - 16;
            assert!(pn_vkb_img_dump_fit(
                1,
                4,
                4,
                4,
                4,
                16,
                &mut near_cap,
                &mut off,
                &mut len
            ));
            assert!(!pn_vkb_img_dump_fit(
                2,
                4,
                4,
                4,
                4,
                16,
                &mut near_cap,
                &mut off,
                &mut len
            ));
        }
    }

    #[test]
    fn img_dump_writes_exact_raw_slices() {
        let dir = std::env::temp_dir().join(format!("pn_img_dump_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let entries = [
            PnVkbImgDumpEntry {
                serial: 42,
                w: 2,
                h: 2,
                vkf: 37,
                off: 0,
                len: 4,
            },
            PnVkbImgDumpEntry {
                serial: 99,
                w: 4,
                h: 4,
                vkf: 122,
                off: 4,
                len: 3,
            },
        ];
        let data = [1u8, 2, 3, 4, 10, 20, 30];
        let mut logs = Vec::new();
        write_img_dumps(&dir.to_string_lossy(), &entries, &data, |m| logs.push(m));
        let p0 = dir.join("imgdump-42-2x2-vk37.bin");
        let p1 = dir.join("imgdump-99-4x4-vk122.bin");
        assert_eq!(fs::read(&p0).expect("read p0"), vec![1, 2, 3, 4]);
        assert_eq!(fs::read(&p1).expect("read p1"), vec![10, 20, 30]);
        assert_eq!(logs.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn proc_maps_and_hex_diff_format_cleanly() {
        let maps =
            "1000-2000 rw-p 00000000 00:00 0 [heap]\n3000-4000 r--p 00000000 00:00 0 /lib/a.so\n";
        let (hit, count) = find_proc_maps_line(maps, 0x3500, 120);
        assert_eq!(count, 2);
        assert!(hit.starts_with("3000-4000 r--p"));
        let (miss, count2) = find_proc_maps_line(maps, 0x9000, 120);
        assert_eq!(count2, 2);
        assert!(miss.is_empty());

        let mut snap = [0u8; 32];
        let mut mem = [0u8; 32];
        mem[20] = 0xab;
        let diff = format_hex_diff(&snap, &mem);
        assert!(diff.starts_with("first change at +0x10: "));
        assert!(diff.contains("ab"));
        snap[20] = 0xab;
        let same = format_hex_diff(&snap, &mem);
        assert!(same.starts_with("first change at +0x20: "));
    }

    #[test]
    fn watch_ring_dedups_and_filters_by_fence() {
        {
            let mut st = WATCH.lock().unwrap_or_else(|e| e.into_inner());
            st.ring.clear();
            st.nwd = 0;
        }
        pn_vkb_watch_dispatch_add(5, 0x1111);
        pn_vkb_watch_dispatch_add(5, 0x1111);
        pn_vkb_watch_dispatch_add(8, 0x2222);
        let mut buf = [0 as c_char; 256];
        // SAFETY: local writable buffer.
        unsafe { pn_vkb_watch_dispatches_since(6, buf.as_mut_ptr(), buf.len()) };
        let text = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy();
        assert_eq!(text, " 0000000000002222@8");
    }

    #[test]
    fn csa_cand_mask_and_big_stats_fmt_work() {
        let live = [1u8, 1, 1];
        let rws = [0u8, 1, 1];
        let has_map = [1u8, 1, 1];
        let owner = [0x100u64, 0x100, 0x200];
        let ser = [1u64, 2, 3];
        let mlo = [0u64; 3];
        let mhi = [0u64; 3];
        // SAFETY: parallel arrays of length 3.
        let mask = unsafe {
            pn_vkb_csa_cand_mask(
                3,
                live.as_ptr(),
                rws.as_ptr(),
                has_map.as_ptr(),
                owner.as_ptr(),
                ser.as_ptr(),
                mlo.as_ptr(),
                mhi.as_ptr(),
            )
        };
        assert_eq!(mask, 0b011);

        let row = PnVkbBigImgRow {
            serial: 7,
            mem_size: 64 << 20,
            w: 4096,
            h: 4096,
            format: 0x25,
            zero_shared: 1,
            nsamp: 3,
            refs: 2,
            novl: 2,
            ovl_serial: [7, 9, 0, 0],
            ovl_kind: [1, 2, 0, 0],
        };
        let mut buf = [0 as c_char; 512];
        // SAFETY: valid single row and writable output buffer.
        unsafe { pn_vkb_tex_big_stats_fmt(5, &row, 1, buf.as_mut_ptr(), buf.len()) };
        let text = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy();
        assert!(text.contains("large images the GPU has not written: 5"));
        assert!(text.contains("serial 7 4096x4096 format 0x25 64 MiB zero-shared"));
        assert!(text.contains("(7= 9W)"));
    }

    #[test]
    fn decl_remake_check_dedups_only_when_marked() {
        assert!(pn_vkb_decl_remake_check(1001, 37, false));
        assert!(pn_vkb_decl_remake_check(1001, 37, true));
        assert!(!pn_vkb_decl_remake_check(1001, 37, true));
        assert!(pn_vkb_decl_remake_check(1001, 44, true));
    }
}
