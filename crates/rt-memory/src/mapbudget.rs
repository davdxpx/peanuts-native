// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Process memory-maps budget and `/proc/self/maps` histogram (`vka_mem.c`).
//!
//! Linux caps a process at `vm.max_map_count` mappings (65,530 by default). Dirty-page write
//! protections split placed GPU driver mappings that never merge again in the kernel, so this
//! module coarsens tracker blocks as the count climbs, picks the most-fragmented placed segments
//! for compaction past the budget, and tracks outside-guest mappings in a fixed-size,
//! zero-allocation open-addressed histogram table.

use core::ffi::c_char;

/// Share of `vm.max_map_count` (%) where the tracker switches to base-sized blocks.
pub const PN_MEM_MB_FIRST_PCT: i32 = 40;
/// Percentage step between consecutive 4x block-size increases.
pub const PN_MEM_MB_STEP_PCT: i32 = 10;
/// Maximum number of 4x block-size steps above the base size.
pub const PN_MEM_MB_STEPS: i32 = 3;
/// Default share of `vm.max_map_count` (%) where compaction begins.
pub const PN_MEM_MB_BUDGET_PCT: i32 = 75;
/// Share of `vm.max_map_count` (%) that compaction aims to bring the count down to.
pub const PN_MEM_MB_TARGET_PCT: i32 = 55;
/// Minimum pieces a segment must have before compaction is worthwhile.
pub const PN_MEM_MB_MIN_PIECES: i32 = 16;

/// Buffer length (including trailing NUL) for a normalized mapping name.
pub const PN_MEM_MB_NAME: usize = 64;
/// Fixed slot capacity of [`PnMemMbHist`] (no heap allocation near the map limit).
pub const PN_MEM_MB_HCAP: usize = 1024;
/// Number of mapping size buckets.
pub const PN_MEM_MB_NBUCKET: usize = 6;

const FNV_OFFSET_BASIS: u32 = 2_166_136_261;
const FNV_PRIME: u32 = 16_777_619;

const BUCKET_NAMES: [&core::ffi::CStr; PN_MEM_MB_NBUCKET] =
    [c"<=4K", c"<=64K", c"<=1M", c"<=16M", c"<=256M", c">256M"];

/// One fixed-size group entry in [`PnMemMbHist`].
#[repr(C)]
#[derive(Copy, Clone)]
pub struct PnMemMbHent {
    pub name: [c_char; PN_MEM_MB_NAME],
    pub perms: [c_char; 5],
    pub bucket: u8,
    pub used: u8,
    pub n: i64,
    pub bytes: u64,
}

/// Fixed-size, zero-allocation histogram of `/proc/self/maps` lines outside the guest block.
///
/// Kept entirely inline so diagnostics never allocate when the process is close to
/// `vm.max_map_count`.
#[repr(C)]
pub struct PnMemMbHist {
    pub e: [PnMemMbHent; PN_MEM_MB_HCAP],
    pub lines: i64,
    pub dropped: i64,
    pub bytes: u64,
}

#[inline]
fn hex_digit(b: u8) -> Option<u64> {
    match b {
        b'0'..=b'9' => Some(u64::from(b - b'0')),
        b'a'..=b'f' => Some(u64::from(b - b'a' + 10)),
        b'A'..=b'F' => Some(u64::from(b - b'A' + 10)),
        _ => None,
    }
}

#[inline]
fn parse_hex(bytes: &[u8], pos: &mut usize) -> Option<u64> {
    let start = *pos;
    let mut val = 0u64;
    while *pos < bytes.len() {
        let Some(d) = hex_digit(bytes[*pos]) else {
            break;
        };
        val = val.wrapping_shl(4) | d;
        *pos += 1;
    }
    if *pos == start { None } else { Some(val) }
}

#[inline]
fn c_bytes_eq_nul(a: &[c_char; PN_MEM_MB_NAME], b: &[u8; PN_MEM_MB_NAME]) -> bool {
    for i in 0..PN_MEM_MB_NAME {
        let ac = a[i] as u8;
        let bc = b[i];
        if ac != bc {
            return false;
        }
        if ac == 0 {
            return true;
        }
    }
    true
}

/// Normalized mapping name written into `out` (zero-padded, NUL-terminated).
pub fn norm_name(src: &[u8], out: &mut [u8; PN_MEM_MB_NAME]) {
    out.fill(0);
    if src.is_empty() {
        let anon = b"(anonymous)";
        out[..anon.len()].copy_from_slice(anon);
        return;
    }
    let mut o = 0usize;
    let limit = PN_MEM_MB_NAME - 1;
    for &b in src {
        if o >= limit {
            break;
        }
        if b.is_ascii_digit() {
            if o == 0 || out[o - 1] != b'#' {
                out[o] = b'#';
                o += 1;
            }
        } else {
            out[o] = b;
            o += 1;
        }
    }
    out[o] = 0;
}

/// Parses one `/proc/self/maps` line (without trailing newline) into `(lo, hi, perms, name)`.
pub fn parse_fields(ln: &[u8]) -> Option<(u64, u64, [u8; 5], &[u8])> {
    let mut i = 0usize;
    let lo = parse_hex(ln, &mut i)?;
    if i >= ln.len() || ln[i] != b'-' {
        return None;
    }
    i += 1;
    let hi = parse_hex(ln, &mut i)?;
    if i >= ln.len() || ln[i] != b' ' {
        return None;
    }
    i += 1;
    if i + 4 > ln.len() {
        return None;
    }
    let mut perms = [0u8; 5];
    perms[..4].copy_from_slice(&ln[i..i + 4]);
    perms[4] = 0;
    i += 4;
    for _ in 0..3 {
        while i < ln.len() && ln[i] == b' ' {
            i += 1;
        }
        while i < ln.len() && ln[i] != b' ' {
            i += 1;
        }
    }
    while i < ln.len() && ln[i] == b' ' {
        i += 1;
    }
    let mut end = ln.len();
    while end > i && (ln[end - 1] == b' ' || ln[end - 1] == b'\r') {
        end -= 1;
    }
    Some((lo, hi, perms, &ln[i..end]))
}

/// Parses one `/proc/self/maps` line into `(start, is_kgsl)`.
pub fn parse_line(ln: &[u8]) -> Option<(u64, bool)> {
    let mut i = 0usize;
    let start = parse_hex(ln, &mut i)?;
    if i >= ln.len() || ln[i] != b'-' {
        return None;
    }
    let kgsl = ln[i..].windows(4).any(|w| w == b"kgsl");
    Some((start, kgsl))
}

/// Tracker block size at `count` maps of `max` (`base`: first block size, 64 KiB on Android).
///
/// Returns `0` when below [`PN_MEM_MB_FIRST_PCT`] or when inputs are unknown/invalid.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_mb_block(count: i64, max: i64, base: usize) -> usize {
    if max <= 0 || count < 0 || base == 0 {
        return 0;
    }
    let c100 = i128::from(count) * 100;
    let m = i128::from(max);
    if c100 < i128::from(PN_MEM_MB_FIRST_PCT) * m {
        return 0;
    }
    let mut b = base;
    for s in 1..=PN_MEM_MB_STEPS {
        let thresh = i128::from(PN_MEM_MB_FIRST_PCT + s * PN_MEM_MB_STEP_PCT) * m;
        if c100 < thresh {
            break;
        }
        b = b.saturating_mul(4);
    }
    b
}

/// Maps to shed by compaction down to `target_pct` of `max` once at `budget_pct` or over.
///
/// Returns `0` when under the budget or when `max <= 0`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_mb_shed(count: i64, max: i64, budget_pct: i32, target_pct: i32) -> i64 {
    if max <= 0 || i128::from(count) * 100 < i128::from(budget_pct) * i128::from(max) {
        return 0;
    }
    let t = (i128::from(max) * i128::from(target_pct) / 100) as i64;
    if count > t { count - t } else { 0 }
}

/// Picks segments to compact, most pieces first, until `shed` maps are covered or `maxpick` taken.
///
/// Segments below [`PN_MEM_MB_MIN_PIECES`] or marked non-zero in `skip` (may be null) are ignored.
/// Returns the number of segment indexes written to `idx`, and stores the total shed count in
/// `*covered` if non-null.
///
/// # Safety
/// When `n > 0` and `maxpick > 0`, `pieces` must point to `n` readable `i32`s, `skip` must be
/// null or point to `n` readable `i32`s, and `idx` must point to `maxpick` writable `i32`s.
/// `covered` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_pick(
    pieces: *const i32,
    skip: *const i32,
    n: i32,
    shed: i64,
    idx: *mut i32,
    maxpick: i32,
    covered: *mut i64,
) -> i32 {
    if pieces.is_null() || idx.is_null() || n <= 0 || maxpick <= 0 || shed <= 0 {
        if !covered.is_null() {
            unsafe { *covered = 0 };
        }
        return 0;
    }
    let mut k = 0i32;
    let mut got = 0i64;
    while k < maxpick && got < shed {
        let mut best = -1i32;
        let mut best_pieces = 0i32;
        for i in 0..n {
            let p = unsafe { *pieces.add(i as usize) };
            if p < PN_MEM_MB_MIN_PIECES {
                continue;
            }
            if !skip.is_null() && unsafe { *skip.add(i as usize) } != 0 {
                continue;
            }
            let mut taken = false;
            for j in 0..k {
                if unsafe { *idx.add(j as usize) } == i {
                    taken = true;
                    break;
                }
            }
            if !taken && (best < 0 || p > best_pieces) {
                best = i;
                best_pieces = p;
            }
        }
        if best < 0 {
            break;
        }
        unsafe { *idx.add(k as usize) = best };
        k += 1;
        got += i64::from(best_pieces - 1);
    }
    if !covered.is_null() {
        unsafe { *covered = got };
    }
    k
}

/// Parses one `/proc/self/maps` line (without newline) for its start address and `kgsl` marker.
///
/// Returns `1` on a valid line, `0` otherwise.
///
/// # Safety
/// `ln` must be null or readable for `len` bytes. `start` and `kgsl` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_line(
    ln: *const c_char,
    len: usize,
    start: *mut u64,
    kgsl: *mut i32,
) -> i32 {
    if ln.is_null() || len == 0 {
        return 0;
    }
    let bytes = unsafe { core::slice::from_raw_parts(ln.cast::<u8>(), len) };
    let Some((addr, is_kgsl)) = parse_line(bytes) else {
        return 0;
    };
    if !start.is_null() {
        unsafe { *start = addr };
    }
    if !kgsl.is_null() {
        unsafe { *kgsl = i32::from(is_kgsl) };
    }
    1
}

/// Returns the index of the sorted disjoint segment `[lo[i], hi[i])` holding `a`, or `-1`.
///
/// # Safety
/// When `n > 0`, `lo` and `hi` must each point to `n` readable `u64`s sorted by ascending `lo`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_seg(lo: *const u64, hi: *const u64, n: i32, a: u64) -> i32 {
    if lo.is_null() || hi.is_null() || n <= 0 {
        return -1;
    }
    let mut l = 0i32;
    let mut h = n - 1;
    let mut hit = -1i32;
    while l <= h {
        let m = l + (h - l) / 2;
        if unsafe { *lo.add(m as usize) } <= a {
            hit = m;
            l = m + 1;
        } else {
            h = m - 1;
        }
    }
    if hit >= 0 && a < unsafe { *hi.add(hit as usize) } {
        hit
    } else {
        -1
    }
}

/// Maps a byte size to its histogram bucket index (`0..PN_MEM_MB_NBUCKET`).
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_mb_bucket(n: u64) -> i32 {
    if n <= 4096 {
        0
    } else if n <= 65_536 {
        1
    } else if n <= (1 << 20) {
        2
    } else if n <= (16 << 20) {
        3
    } else if n <= (256 << 20) {
        4
    } else {
        5
    }
}

/// Returns the static display label for a size bucket index (`0..PN_MEM_MB_NBUCKET`).
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_mb_bucket_name(bucket: i32) -> *const c_char {
    if (0..PN_MEM_MB_NBUCKET as i32).contains(&bucket) {
        BUCKET_NAMES[bucket as usize].as_ptr()
    } else {
        c"?".as_ptr()
    }
}

/// Parses one `/proc/self/maps` line into `lo`, `hi`, NUL-terminated `perms[5]`, and name slice.
///
/// Returns `1` on a valid line, `0` otherwise.
///
/// # Safety
/// `ln` must be null or readable for `len` bytes. Non-null output pointers must be writable
/// (`perms` must have room for 5 bytes).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_fields(
    ln: *const c_char,
    len: usize,
    lo: *mut u64,
    hi: *mut u64,
    perms: *mut c_char,
    name: *mut *const c_char,
    nlen: *mut usize,
) -> i32 {
    if ln.is_null() || len == 0 {
        return 0;
    }
    let bytes = unsafe { core::slice::from_raw_parts(ln.cast::<u8>(), len) };
    let Some((v_lo, v_hi, p, nm)) = parse_fields(bytes) else {
        return 0;
    };
    if !lo.is_null() {
        unsafe { *lo = v_lo };
    }
    if !hi.is_null() {
        unsafe { *hi = v_hi };
    }
    if !perms.is_null() {
        unsafe {
            core::ptr::copy_nonoverlapping(p.as_ptr().cast::<c_char>(), perms, 5);
        }
    }
    if !name.is_null() {
        unsafe { *name = nm.as_ptr().cast::<c_char>() };
    }
    if !nlen.is_null() {
        unsafe { *nlen = nm.len() };
    }
    1
}

/// Clears a [`PnMemMbHist`] table in place with zero heap or stack-copy overhead.
///
/// # Safety
/// `h` must be null or point to a valid writable [`PnMemMbHist`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_hist_reset(h: *mut PnMemMbHist) {
    if !h.is_null() {
        unsafe { core::ptr::write_bytes(h, 0, 1) };
    }
}

/// Folds ASCII digit runs in `s[..n]` into a single `'#'`, truncates to `PN_MEM_MB_NAME - 1`,
/// and writes a NUL-terminated string (or `"(anonymous)"` if empty) into `out`.
///
/// # Safety
/// `s` must be null or readable for `n` bytes. `out` must be null or writable for
/// [`PN_MEM_MB_NAME`] bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_norm(s: *const c_char, n: usize, out: *mut c_char) {
    if out.is_null() {
        return;
    }
    let src = if s.is_null() || n == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(s.cast::<u8>(), n) }
    };
    let mut buf = [0u8; PN_MEM_MB_NAME];
    norm_name(src, &mut buf);
    unsafe {
        core::ptr::copy_nonoverlapping(buf.as_ptr().cast::<c_char>(), out, PN_MEM_MB_NAME);
    }
}

/// Inserts one `/proc/self/maps` line into the fixed-size histogram (zero allocation).
///
/// # Safety
/// `h` must be null or point to a valid writable [`PnMemMbHist`]. `ln` must be null or readable
/// for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_hist_add(h: *mut PnMemMbHist, ln: *const c_char, len: usize) {
    if h.is_null() || ln.is_null() || len == 0 {
        return;
    }
    let bytes = unsafe { core::slice::from_raw_parts(ln.cast::<u8>(), len) };
    let Some((lo, hi, perms, nm)) = parse_fields(bytes) else {
        return;
    };
    if hi < lo {
        return;
    }
    let mut key = [0u8; PN_MEM_MB_NAME];
    norm_name(nm, &mut key);
    let sz = hi - lo;
    let b = pn_mem_mb_bucket(sz) as u8;

    let mut x = FNV_OFFSET_BASIS;
    for &c in &key {
        if c == 0 {
            break;
        }
        x = (x ^ u32::from(c)).wrapping_mul(FNV_PRIME);
    }
    for &c in &perms[..4] {
        x = (x ^ u32::from(c)).wrapping_mul(FNV_PRIME);
    }
    x = (x ^ u32::from(b)).wrapping_mul(FNV_PRIME);

    let hist = unsafe { &mut *h };
    hist.lines += 1;
    hist.bytes = hist.bytes.wrapping_add(sz);
    for k in 0..PN_MEM_MB_HCAP {
        let slot = (x.wrapping_add(k as u32) as usize) % PN_MEM_MB_HCAP;
        let e = &mut hist.e[slot];
        if e.used == 0 {
            e.used = 1;
            for i in 0..PN_MEM_MB_NAME {
                e.name[i] = key[i] as c_char;
            }
            for i in 0..5 {
                e.perms[i] = perms[i] as c_char;
            }
            e.bucket = b;
            e.n = 1;
            e.bytes = sz;
            return;
        } else if e.bucket == b
            && e.perms[0] as u8 == perms[0]
            && e.perms[1] as u8 == perms[1]
            && e.perms[2] as u8 == perms[2]
            && e.perms[3] as u8 == perms[3]
            && c_bytes_eq_nul(&e.name, &key)
        {
            e.n += 1;
            e.bytes = e.bytes.wrapping_add(sz);
            return;
        }
    }
    hist.dropped += 1;
}

/// Writes the indexes of up to `k` largest histogram groups by mapping count, largest first.
///
/// Zero allocation. Returns how many indexes were written (`0..=k`).
///
/// # Safety
/// `h` must be null or point to a valid [`PnMemMbHist`]. When `k > 0`, `idx` must be null or
/// writable for `k` `i32`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_hist_top(h: *const PnMemMbHist, idx: *mut i32, k: i32) -> i32 {
    if h.is_null() || idx.is_null() || k <= 0 {
        return 0;
    }
    let hist = unsafe { &*h };
    let mut n = 0i32;
    for i in 0..PN_MEM_MB_HCAP {
        if hist.e[i].used == 0 {
            continue;
        }
        let ei_n = hist.e[i].n;
        let mut j;
        if n < k {
            j = n;
            n += 1;
            unsafe { *idx.add(j as usize) = i as i32 };
        } else if ei_n > hist.e[unsafe { *idx.add((k - 1) as usize) } as usize].n {
            j = k - 1;
            unsafe { *idx.add(j as usize) = i as i32 };
        } else {
            continue;
        }
        while j > 0 {
            let prev = unsafe { *idx.add((j - 1) as usize) };
            let cur = unsafe { *idx.add(j as usize) };
            if hist.e[prev as usize].n < hist.e[cur as usize].n {
                unsafe {
                    *idx.add((j - 1) as usize) = cur;
                    *idx.add(j as usize) = prev;
                }
                j -= 1;
            } else {
                break;
            }
        }
    }
    n
}

/// Counts collected by one streaming pass over `/proc/self/maps`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnMemMbScan {
    pub total: i64,
    pub guest: i64,
    pub placed: i64,
    pub out_kgsl: i64,
}

const SCAN_BUF_LEN: usize = 131_072;
static SCAN_BUF: std::sync::Mutex<[u8; SCAN_BUF_LEN]> = std::sync::Mutex::new([0u8; SCAN_BUF_LEN]);

/// Streams `reader` through the fixed scratch buffer `buf`, populating `out`, per-segment piece
/// counts `seg_pc`, and optional outside-guest histogram `hist`. Returns `false` if a single line
/// exceeds `buf.len()` or reading fails.
#[allow(clippy::too_many_arguments)]
pub fn scan_maps_reader(
    mut reader: impl std::io::Read,
    buf: &mut [u8],
    out: &mut PnMemMbScan,
    seg_lo: &[u64],
    seg_hi: &[u64],
    seg_pc: &mut [i32],
    glo: u64,
    ghi: u64,
    mut hist: Option<&mut PnMemMbHist>,
) -> bool {
    *out = PnMemMbScan::default();
    seg_pc.fill(0);
    if let Some(h) = hist.as_deref_mut() {
        unsafe { pn_mem_mb_hist_reset(h) };
    }
    let nseg = seg_lo.len().min(seg_hi.len()).min(seg_pc.len()) as i32;
    let mut have = 0usize;
    loop {
        if have == buf.len() {
            return false;
        }
        let k = match reader.read(&mut buf[have..]) {
            Ok(0) => return true,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        };
        have += k;
        let mut s = 0usize;
        let mut i = 0usize;
        while i < have {
            if buf[i] == b'\n' {
                let line_ptr = buf[s..i].as_ptr().cast::<c_char>();
                let line_len = i - s;
                let mut a = 0u64;
                let mut kg = 0i32;
                let ok = unsafe { pn_mem_mb_line(line_ptr, line_len, &mut a, &mut kg) };
                if ok != 0 {
                    out.total += 1;
                    if a >= glo && a < ghi {
                        out.guest += 1;
                        let g = unsafe { pn_mem_mb_seg(seg_lo.as_ptr(), seg_hi.as_ptr(), nseg, a) };
                        if g >= 0 {
                            out.placed += 1;
                            seg_pc[g as usize] += 1;
                        }
                    } else {
                        out.out_kgsl += i64::from(kg);
                        if let Some(h) = hist.as_deref_mut() {
                            unsafe { pn_mem_mb_hist_add(h, line_ptr, line_len) };
                        }
                    }
                }
                s = i + 1;
            }
            i += 1;
        }
        if s > 0 {
            buf.copy_within(s..have, 0);
            have -= s;
        }
    }
}

/// Scans `/proc/self/maps` without heap allocation using a static 128 KiB buffer.
///
/// # Safety
/// - `out` must be writable.
/// - When `nseg > 0`, `seg_lo`, `seg_hi`, and `seg_pc` must cover `nseg` elements.
/// - `hist` must be null or point to a valid [`PnMemMbHist`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_scan(
    out: *mut PnMemMbScan,
    seg_lo: *const u64,
    seg_hi: *const u64,
    seg_pc: *mut i32,
    nseg: i32,
    glo: u64,
    ghi: u64,
    hist: *mut PnMemMbHist,
) -> bool {
    if out.is_null() {
        return false;
    }
    let Ok(file) = std::fs::File::open("/proc/self/maps") else {
        unsafe { *out = PnMemMbScan::default() };
        return false;
    };
    let Ok(mut buf) = SCAN_BUF.lock() else {
        return false;
    };
    let n = if nseg > 0 && !seg_lo.is_null() && !seg_hi.is_null() && !seg_pc.is_null() {
        nseg as usize
    } else {
        0
    };
    let lo_s = if n > 0 {
        unsafe { core::slice::from_raw_parts(seg_lo, n) }
    } else {
        &[]
    };
    let hi_s = if n > 0 {
        unsafe { core::slice::from_raw_parts(seg_hi, n) }
    } else {
        &[]
    };
    let pc_s = if n > 0 {
        unsafe { core::slice::from_raw_parts_mut(seg_pc, n) }
    } else {
        &mut []
    };
    let hist_opt = if hist.is_null() {
        None
    } else {
        Some(unsafe { &mut *hist })
    };
    scan_maps_reader(
        file,
        &mut *buf,
        unsafe { &mut *out },
        lo_s,
        hi_s,
        pc_s,
        glo,
        ghi,
        hist_opt,
    )
}

/// Emits the outside-guest maps histogram report through `emit` when due.
/// Returns `true` when lines were emitted.
///
/// # Safety
/// `h` and `scan` must be null or valid pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_hist_emit(
    h: *const PnMemMbHist,
    scan: *const PnMemMbScan,
    pct: i32,
    step: i32,
    hist_pct: i32,
    now_ns: u64,
    emit: Option<extern "C" fn(*const c_char)>,
) -> bool {
    if h.is_null() || scan.is_null() {
        return false;
    }
    if !crate::stats::pn_mem_maps_hist_due(pct, step, hist_pct, now_ns) {
        return false;
    }
    let Some(cb) = emit else {
        return true;
    };
    let hist = unsafe { &*h };
    let sc = unsafe { &*scan };
    let mut idx = [0i32; 10];
    let n = unsafe { pn_mem_mb_hist_top(hist, idx.as_mut_ptr(), 10) };
    let mut groups = 0i32;
    for entry in hist.e.iter().take(PN_MEM_MB_HCAP) {
        groups += i32::from(entry.used);
    }
    let mut msg = [0 as c_char; 512];
    unsafe {
        crate::stats::pn_mem_format_maps_hist_hdr(
            sc.total - sc.guest,
            sc.total,
            pct,
            hist.bytes,
            groups,
            hist.dropped,
            msg.as_mut_ptr(),
            msg.len(),
        );
    }
    cb(msg.as_ptr());
    for j in 0..(n.max(0) as usize) {
        let e = &hist.e[idx[j] as usize];
        let bname = pn_mem_mb_bucket_name(i32::from(e.bucket));
        unsafe {
            crate::stats::pn_mem_format_maps_hist_row(
                (j as i32) + 1,
                e.n,
                hist.lines,
                e.bytes,
                e.perms.as_ptr(),
                bname,
                e.name.as_ptr(),
                msg.as_mut_ptr(),
                msg.len(),
            );
        }
        cb(msg.as_ptr());
    }
    if hist.dropped > 0 {
        let drop_line = format!(
            "  maps outside: {} maps not sorted (more than {} groups)",
            hist.dropped, PN_MEM_MB_HCAP
        );
        if let Ok(cs) = std::ffi::CString::new(drop_line) {
            cb(cs.as_ptr());
        }
    }
    true
}

static COMPACT_COVER_REDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Counts how many segments are split into more than one mapping and their extra mapping count.
///
/// # Safety
/// When `nseg > 0`, `pc` must be readable for `nseg` entries; outputs must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_count_pieced(
    pc: *const i32,
    nseg: i32,
    npieced_out: *mut i32,
    inseg_out: *mut i64,
) {
    let mut npieced = 0i32;
    let mut inseg = 0i64;
    if !pc.is_null() && nseg > 0 {
        let slice = unsafe { core::slice::from_raw_parts(pc, nseg as usize) };
        for &count in slice {
            if count > 1 {
                npieced += 1;
                inseg += i64::from(count - 1);
            }
        }
    }
    if let Some(o) = unsafe { npieced_out.as_mut() } {
        *o = npieced;
    }
    if let Some(o) = unsafe { inseg_out.as_mut() } {
        *o = inseg;
    }
}

/// Logs compaction progress/shortfall diagnostics and returns `true` when the caller should call
/// `nvn_dirty_release_all()` to merge excess guest anonymous maps.
///
/// # Safety
/// `log_cb` may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_mb_compact_report(
    total: i64,
    mx: i32,
    pct: i32,
    done: i32,
    bytes: u64,
    shed_done: i64,
    dt_ns: u64,
    shed: i64,
    covered: i64,
    placed: i64,
    guest: i64,
    log_cb: Option<extern "C" fn(i32, *const c_char)>,
) -> bool {
    let emit = |lvl: i32, msg: &str| {
        if let Some(cb) = log_cb {
            if let Ok(cs) = std::ffi::CString::new(msg) {
                cb(lvl, cs.as_ptr());
            }
        }
    };
    emit(
        1,
        &format!(
            "memory maps: {total} of {mx} ({pct} %), over the budget: {done} placed segments ({:.0} MiB) made one piece each again, about {shed_done} maps fewer, {:.1} ms (their textures upload again)",
            bytes as f64 / 1_048_576.0,
            dt_ns as f64 / 1e6
        ),
    );
    if covered < shed && COMPACT_COVER_REDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
        emit(
            2,
            &format!(
                "memory maps: {total} of {mx}, {shed} over the target: placed memory's pieces cover only {covered} of them ({placed} maps in placed memory, {} more in the guest block, {} outside it)",
                guest - placed,
                total - guest
            ),
        );
    }
    if covered < shed && (guest - placed) > 2000 {
        emit(
            1,
            &format!(
                "memory maps: released dirty tracking protections across all pools to merge {} guest anonymous maps",
                guest - placed
            ),
        );
        return true;
    }
    false
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    #[test]
    fn scan_maps_reader_counts_guest_placed_kgsl_and_hist() {
        let text = b"\
1000-2000 rw-p 00000000 00:00 0 [anon:guest]\n\
2000-3000 rw-p 00000000 00:00 0 [anon:guest]\n\
4000-5000 rw-p 00000000 00:00 0 [anon:guest]\n\
9000-b000 rw-s 00000000 00:00 0 /dev/kgsl-3d0\n\
c000-d000 r--p 00000000 00:00 0 /system/lib64/libc.so\n";
        let mut buf = [0u8; 256];
        let mut out = PnMemMbScan::default();
        let seg_lo = [0x1000u64, 0x6000u64];
        let seg_hi = [0x3000u64, 0x7000u64];
        let mut seg_pc = [0i32; 2];
        let mut hist = core::mem::MaybeUninit::<PnMemMbHist>::zeroed();
        let hist_ref = unsafe { hist.assume_init_mut() };
        assert!(scan_maps_reader(
            &text[..],
            &mut buf,
            &mut out,
            &seg_lo,
            &seg_hi,
            &mut seg_pc,
            0x1000,
            0x8000,
            Some(hist_ref),
        ));
        assert_eq!(out.total, 5);
        assert_eq!(out.guest, 3);
        assert_eq!(out.placed, 2);
        assert_eq!(out.out_kgsl, 1);
        assert_eq!(seg_pc, [2, 0]);
        assert_eq!(hist_ref.lines, 2);

        // Buffer smaller than one line fails cleanly.
        let mut tiny = [0u8; 16];
        assert!(!scan_maps_reader(
            &text[..],
            &mut tiny,
            &mut out,
            &seg_lo,
            &seg_hi,
            &mut seg_pc,
            0x1000,
            0x8000,
            None,
        ));
    }

    #[test]
    fn count_pieced_and_compact_report_signal_dirty_release() {
        let pc = [1, 4, 0, 17, 2];
        let mut np = 0;
        let mut extra = 0;
        unsafe { pn_mem_mb_count_pieced(pc.as_ptr(), pc.len() as i32, &mut np, &mut extra) };
        assert_eq!(np, 3);
        assert_eq!(extra, 20);

        let rel_no = unsafe {
            pn_mem_mb_compact_report(
                50000,
                65530,
                76,
                2,
                32 << 20,
                1000,
                5_000_000,
                5000,
                6000,
                7000,
                10000,
                None,
            )
        };
        assert!(!rel_no);
        let rel_yes = unsafe {
            pn_mem_mb_compact_report(
                50000,
                65530,
                76,
                2,
                32 << 20,
                1000,
                5_000_000,
                5000,
                1000,
                2000,
                5000,
                None,
            )
        };
        assert!(rel_yes);
    }
}
