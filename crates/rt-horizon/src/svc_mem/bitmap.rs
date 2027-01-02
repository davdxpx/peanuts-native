// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Alias commit/exposure bitmaps and unmapped-page read stepping for `hle_svc.c`.

use std::sync::atomic::{AtomicU64, Ordering};

/// Horizon logical page size (4 KiB).
pub const PN_SVC_PAGE_SIZE: u64 = 0x1000;
/// Log2 of [`PN_SVC_PAGE_SIZE`].
pub const PN_SVC_PAGE_SHIFT: u32 = 12;
/// Sub-page offset mask for a 4 KiB Horizon page.
pub const PN_SVC_PAGE_MASK: u64 = 0xfff;

/// Contiguous alias region run returned by [`pn_hz_svc_alias_query`].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnAliasRun {
    pub base: u64,
    pub size: u64,
    pub mapped: bool,
}

/// Inclusive bit indices of the first and last set bit in a range (`-1` when none).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnBitSpan {
    pub first: i64,
    pub last: i64,
}

/// Byte offset and length relative to a region base.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnSvcRange {
    pub start: u64,
    pub len: u64,
}

/// Host-page-aligned range `[lo, hi)` (empty when `hi <= lo`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnHostBounds {
    pub lo: u64,
    pub hi: u64,
}

/// One step of `dm_guest_read_mapped`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnSvcReadStep {
    pub len: u64,
    pub mapped: bool,
}

#[inline]
fn alias_mask(n: u32) -> u64 {
    if n == 64 { u64::MAX } else { (1u64 << n) - 1 }
}

#[inline]
fn bit_is_set(bits: &[AtomicU64], page: u64) -> bool {
    let idx = (page >> 6) as usize;
    (bits[idx].load(Ordering::SeqCst) >> (page & 63)) & 1 != 0
}

/// Word-at-a-time end of the run starting at `p` whose commit state equals `mapped`.
pub fn alias_run_end_slice(bits: &[AtomicU64], p: u64, end: u64, mapped: bool) -> u64 {
    let mut first = p + 1;
    while first < end {
        let shift = (first & 63) as u32;
        let rem = end - first;
        let max_k = 64 - shift;
        let n = if rem < u64::from(max_k) {
            rem as u32
        } else {
            max_k
        };
        let word = bits[(first >> 6) as usize].load(Ordering::SeqCst);
        let target = if mapped { !word } else { word };
        let different = target & (alias_mask(n) << shift);
        if different != 0 {
            return (first & !63u64) + u64::from(different.trailing_zeros());
        }
        first += u64::from(n);
    }
    end
}

/// Update commit bits for `[off, off + n)` (byte offset/size in the alias region).
/// Returns the signed count of 4 KiB pages whose state actually changed.
pub fn alias_pages_slice(bits: &[AtomicU64], off: u64, n: u64, map: bool) -> i64 {
    if n == 0 {
        return 0;
    }
    let mut ch = 0i64;
    let mut p = off >> PN_SVC_PAGE_SHIFT;
    let end = (off + n + PN_SVC_PAGE_MASK) >> PN_SVC_PAGE_SHIFT;
    while p < end {
        let sh = (p & 63) as u32;
        let rem = end - p;
        let max_k = 64 - sh;
        let k = if rem < u64::from(max_k) {
            rem as u32
        } else {
            max_k
        };
        let m = alias_mask(k) << sh;
        let word = &bits[(p >> 6) as usize];
        let old = if map {
            word.fetch_or(m, Ordering::SeqCst)
        } else {
            word.fetch_and(!m, Ordering::SeqCst)
        };
        let flipped = (if map { !old } else { old }) & m;
        ch += i64::from(flipped.count_ones());
        p += u64::from(k);
    }
    if map { ch } else { -ch }
}

/// Count unmapped 4 KiB pages in alias byte range `[off, off + n)` without modifying bits.
pub fn alias_unmapped_slice(bits: &[AtomicU64], off: u64, n: u64) -> i64 {
    if n == 0 {
        return 0;
    }
    let mut c = 0i64;
    let mut p = off >> PN_SVC_PAGE_SHIFT;
    let end = (off + n + PN_SVC_PAGE_MASK) >> PN_SVC_PAGE_SHIFT;
    while p < end {
        let sh = (p & 63) as u32;
        let rem = end - p;
        let max_k = 64 - sh;
        let k = if rem < u64::from(max_k) {
            rem as u32
        } else {
            max_k
        };
        let m = alias_mask(k) << sh;
        let word = bits[(p >> 6) as usize].load(Ordering::SeqCst);
        c += i64::from((!word & m).count_ones());
        p += u64::from(k);
    }
    c
}

/// Find the maximal contiguous run in the alias region containing `addr`.
pub fn alias_query_slice(
    bits: &[AtomicU64],
    alias_base: u64,
    alias_cap: u64,
    addr: u64,
) -> PnAliasRun {
    let p = (addr - alias_base) >> PN_SVC_PAGE_SHIFT;
    let mapped = bit_is_set(bits, p);
    let mut lo = p;
    while lo != 0 {
        let first = (lo - 1) & !63u64;
        let word = bits[(first >> 6) as usize].load(Ordering::SeqCst);
        let target = if mapped { !word } else { word };
        let different = target & alias_mask((lo - first) as u32);
        if different != 0 {
            lo = first + 64 - u64::from(different.leading_zeros());
            break;
        }
        lo = first;
    }
    let hi = alias_run_end_slice(bits, p, alias_cap >> PN_SVC_PAGE_SHIFT, mapped);
    PnAliasRun {
        base: alias_base + (lo << PN_SVC_PAGE_SHIFT),
        size: (hi - lo) << PN_SVC_PAGE_SHIFT,
        mapped,
    }
}

/// Count set bits in `[lo, hi)` word at a time.
pub fn bits_set_slice(bits: &[AtomicU64], mut lo: u64, hi: u64) -> u64 {
    let mut n = 0u64;
    while lo < hi && (lo & 63) != 0 {
        n += u64::from(bit_is_set(bits, lo));
        lo += 1;
    }
    while lo + 64 <= hi {
        n += u64::from(bits[(lo >> 6) as usize].load(Ordering::SeqCst).count_ones());
        lo += 64;
    }
    while lo < hi {
        n += u64::from(bit_is_set(bits, lo));
        lo += 1;
    }
    n
}

/// Find the first and last set bit indices in `[lo, hi)` (`-1` when none).
pub fn bits_span_slice(bits: &[u64], lo: u64, hi: u64) -> PnBitSpan {
    let mut first = -1i64;
    let mut last = -1i64;
    let mut i = lo;
    while i < hi {
        let w = bits[(i >> 6) as usize] >> (i & 63);
        if w == 0 {
            i = (i | 63) + 1;
            continue;
        }
        i += u64::from(w.trailing_zeros());
        if i >= hi {
            break;
        }
        if first < 0 {
            first = i as i64;
        }
        last = i as i64;
        i += 1;
    }
    PnBitSpan { first, last }
}

/// Return the next contiguous alias-relative byte range to zero before committing.
/// Uses the old commit bitmap and host exposure bitmap so untouched anonymous host
/// pages remain lazy while previously exposed sibling 4 KiB pages are cleared.
pub fn alias_init_next_clear(
    bits: &[AtomicU64],
    exposed: &[u64],
    host_pg: u64,
    cur: &mut u64,
    end: u64,
) -> Option<PnSvcRange> {
    let ratio = host_pg >> PN_SVC_PAGE_SHIFT;
    if ratio == 0 {
        return None;
    }
    let mut run_start: Option<u64> = None;
    let mut p = *cur;
    while p < end {
        let mapped = bit_is_set(bits, p);
        let next = alias_run_end_slice(bits, p, end, mapped);
        if mapped {
            if let Some(s) = run_start {
                *cur = p;
                return Some(PnSvcRange {
                    start: s << PN_SVC_PAGE_SHIFT,
                    len: (p - s) << PN_SVC_PAGE_SHIFT,
                });
            }
            p = next;
            continue;
        }
        let mut q = p;
        while q < next {
            let host = q / ratio;
            let stop = ((host + 1) * ratio).min(next);
            let is_exposed = (exposed[(host >> 6) as usize] >> (host & 63)) & 1 != 0;
            if is_exposed {
                if run_start.is_none() {
                    run_start = Some(q);
                }
            } else if let Some(s) = run_start {
                *cur = q;
                return Some(PnSvcRange {
                    start: s << PN_SVC_PAGE_SHIFT,
                    len: (q - s) << PN_SVC_PAGE_SHIFT,
                });
            }
            q = stop;
        }
        p = next;
    }
    *cur = end;
    run_start.map(|s| PnSvcRange {
        start: s << PN_SVC_PAGE_SHIFT,
        len: (end - s) << PN_SVC_PAGE_SHIFT,
    })
}

/// Mark every host page overlapping alias byte range `[off, off + size)` as exposed.
pub fn alias_mark_exposed_slice(exposed: &mut [u64], off: u64, size: u64, host_pg: u64) {
    if size == 0 || host_pg == 0 {
        return;
    }
    let mut h = off / host_pg;
    let last = (off + size - 1) / host_pg;
    while h <= last {
        exposed[(h >> 6) as usize] |= 1u64 << (h & 63);
        h += 1;
    }
}

/// Clear exposure bits for host pages `[lo, hi)` inside the alias region after a
/// successful `guest_release` replaced them with fresh zero pages.
pub fn alias_clear_exposed_slice(
    exposed: &mut [u64],
    alias_base: u64,
    lo: u64,
    hi: u64,
    host_pg: u64,
) {
    if hi <= lo || host_pg == 0 {
        return;
    }
    let mut h = (lo - alias_base) / host_pg;
    let last = (hi - 1 - alias_base) / host_pg;
    while h <= last {
        exposed[(h >> 6) as usize] &= !(1u64 << (h & 63));
        h += 1;
    }
}

/// Compute host-page-aligned release bounds for unmapping `[lo, lo + size)` in the
/// alias region, keeping an edge host page when a neighboring 4 KiB page stays mapped.
pub fn alias_unmap_host_bounds_slice(
    bits: &[AtomicU64],
    alias_base: u64,
    lo: u64,
    size: u64,
    host_pg: u64,
) -> PnHostBounds {
    let hi = lo + size;
    let mask = host_pg - 1;
    let mut mlo = lo & !mask;
    let mut mhi = (hi + mask) & !mask;
    let lead_pages = (lo - mlo) / PN_SVC_PAGE_SIZE;
    if lead_pages != alias_unmapped_slice(bits, mlo - alias_base, lo - mlo) as u64 {
        mlo += host_pg;
    }
    let trail_pages = (mhi - hi) / PN_SVC_PAGE_SIZE;
    if trail_pages != alias_unmapped_slice(bits, hi - alias_base, mhi - hi) as u64 {
        mhi -= host_pg;
    }
    PnHostBounds { lo: mlo, hi: mhi }
}

/// Check whether a page-aligned guest address is currently mapped.
#[inline]
pub fn guest_page_mapped_slice(
    p: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: &[AtomicU64],
    heap_base: u64,
    heap_cap: u64,
    heap_cur: u64,
) -> bool {
    if alias_base != 0 && p >= alias_base && p - alias_base < alias_cap {
        let i = (p - alias_base) >> PN_SVC_PAGE_SHIFT;
        return bit_is_set(alias_bits, i);
    }
    if heap_base != 0 && p >= heap_base && p - heap_base < heap_cap {
        return p - heap_base < heap_cur;
    }
    true
}

/// Count unmapped 4 KiB pages in `[a, a + n)`.
#[allow(clippy::too_many_arguments)]
pub fn guest_unmapped_count_slice(
    a: u64,
    n: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: &[AtomicU64],
    heap_base: u64,
    heap_cap: u64,
    heap_cur: u64,
) -> u64 {
    if n == 0 {
        return 0;
    }
    let end = a.saturating_add(n);
    let mut p = a & !PN_SVC_PAGE_MASK;
    let mut c = 0u64;
    while p < end {
        if !guest_page_mapped_slice(
            p, alias_base, alias_cap, alias_bits, heap_base, heap_cap, heap_cur,
        ) {
            c += 1;
        }
        match p.checked_add(PN_SVC_PAGE_SIZE) {
            Some(next) => p = next,
            None => break,
        }
    }
    c
}

/// Compute the next read/zero step at offset `pos` of `dm_guest_read_mapped(dst, a, n)`.
/// Unmapped steps are bounded to one 4 KiB page so the caller counts unmapped pages
/// identically; mapped steps coalesce contiguous mapped pages.
#[allow(clippy::too_many_arguments)]
pub fn guest_read_step_slice(
    a: u64,
    n: u64,
    pos: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: &[AtomicU64],
    heap_base: u64,
    heap_cap: u64,
    heap_cur: u64,
) -> Option<PnSvcReadStep> {
    if pos >= n {
        return None;
    }
    let end = a + n;
    let p = a + pos;
    let page_base = p & !PN_SVC_PAGE_MASK;
    let mut e = page_base.saturating_add(PN_SVC_PAGE_SIZE).min(end);
    if !guest_page_mapped_slice(
        page_base, alias_base, alias_cap, alias_bits, heap_base, heap_cap, heap_cur,
    ) {
        return Some(PnSvcReadStep {
            len: e - p,
            mapped: false,
        });
    }
    while e < end
        && guest_page_mapped_slice(
            e, alias_base, alias_cap, alias_bits, heap_base, heap_cap, heap_cur,
        )
    {
        e = e.saturating_add(PN_SVC_PAGE_SIZE).min(end);
    }
    Some(PnSvcReadStep {
        len: e - p,
        mapped: true,
    })
}

/// Round `addr` up to the next 4 KiB page boundary strictly above `addr`, clamped to `limit`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_page_ceil(addr: u64, limit: u64) -> u64 {
    (addr & !PN_SVC_PAGE_MASK)
        .saturating_add(PN_SVC_PAGE_SIZE)
        .min(limit)
}

/// Host-page plan returned by [`pn_hz_svc_phys_plan`].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnSvcPhysPlan {
    pub bounds: PnHostBounds,
    pub changed: i64,
}

/// Compute host-page protection/release bounds and changed byte count for
/// `MapPhysicalMemory` (`commit == true`) or `UnmapPhysicalMemory` (`commit == false`).
///
/// # Safety
/// `bits` must cover `alias_cap` bytes and `[addr, addr + size)` must lie inside the alias region.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_phys_plan(
    commit: bool,
    bits: *const u64,
    alias_base: u64,
    alias_cap: u64,
    addr: u64,
    size: u64,
    need_bytes: i64,
    host_pg: u64,
) -> PnSvcPhysPlan {
    let changed = if commit {
        need_bytes
    } else {
        (size as i64) - need_bytes
    };
    let bounds = if commit {
        let mask = host_pg - 1;
        PnHostBounds {
            lo: addr & !mask,
            hi: (addr + size + mask) & !mask,
        }
    } else {
        let b = unsafe { atomic_slice(bits, alias_cap) };
        alias_unmap_host_bounds_slice(b, alias_base, addr, size, host_pg)
    };
    PnSvcPhysPlan { bounds, changed }
}

#[inline]
pub(crate) fn atomic_words_len(alias_cap: u64) -> usize {
    ((alias_cap >> 18) + 1) as usize
}

#[inline]
fn exposed_words_len(alias_cap: u64, host_pg: u64) -> usize {
    alias_cap
        .checked_div(host_pg)
        .map(|n| (n / 64 + 1) as usize)
        .unwrap_or(0)
}

#[inline]
unsafe fn atomic_slice<'a>(bits: *const u64, alias_cap: u64) -> &'a [AtomicU64] {
    let len = atomic_words_len(alias_cap);
    unsafe { std::slice::from_raw_parts(bits.cast::<AtomicU64>(), len) }
}

/// # Safety
/// `bits` must point to at least `(alias_cap >> 18) + 1` `_Atomic uint64_t` words,
/// and `[off, off + n)` must lie inside `[0, alias_cap]`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_pages(
    bits: *mut u64,
    alias_cap: u64,
    off: u64,
    n: u64,
    map: bool,
) -> i64 {
    let slice = unsafe { atomic_slice(bits, alias_cap) };
    alias_pages_slice(slice, off, n, map)
}

/// # Safety
/// `bits` must point to at least `(alias_cap >> 18) + 1` `_Atomic uint64_t` words,
/// and `[off, off + n)` must lie inside `[0, alias_cap]`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_unmapped(
    bits: *const u64,
    alias_cap: u64,
    off: u64,
    n: u64,
) -> i64 {
    let slice = unsafe { atomic_slice(bits, alias_cap) };
    alias_unmapped_slice(slice, off, n)
}

/// # Safety
/// `bits` must point to at least `(alias_cap >> 18) + 1` `_Atomic uint64_t` words,
/// and `addr` must lie inside `[alias_base, alias_base + alias_cap)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_query(
    bits: *const u64,
    alias_base: u64,
    alias_cap: u64,
    addr: u64,
) -> PnAliasRun {
    let slice = unsafe { atomic_slice(bits, alias_cap) };
    alias_query_slice(slice, alias_base, alias_cap, addr)
}

/// # Safety
/// `bits` must cover bit indices `[0, hi)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_bits_set(bits: *const u64, lo: u64, hi: u64) -> u64 {
    if hi <= lo {
        return 0;
    }
    let words = (((hi - 1) >> 6) + 1) as usize;
    let slice = unsafe { std::slice::from_raw_parts(bits.cast::<AtomicU64>(), words) };
    bits_set_slice(slice, lo, hi)
}

/// # Safety
/// `bits` must cover bit indices `[0, hi)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_bits_span(bits: *const u64, lo: u64, hi: u64) -> PnBitSpan {
    if hi <= lo {
        return PnBitSpan {
            first: -1,
            last: -1,
        };
    }
    let words = (((hi - 1) >> 6) + 1) as usize;
    let slice = unsafe { std::slice::from_raw_parts(bits, words) };
    bits_span_slice(slice, lo, hi)
}

/// # Safety
/// `bits` and `exposed` must cover `alias_cap` bytes at `host_pg` granularity.
/// `cur` and `out` must be valid, non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_init_next(
    bits: *const u64,
    exposed: *const u64,
    alias_cap: u64,
    host_pg: u64,
    cur: *mut u64,
    end: u64,
    out: *mut PnSvcRange,
) -> bool {
    let b = unsafe { atomic_slice(bits, alias_cap) };
    let e = unsafe { std::slice::from_raw_parts(exposed, exposed_words_len(alias_cap, host_pg)) };
    let cur_ref = unsafe { &mut *cur };
    if let Some(range) = alias_init_next_clear(b, e, host_pg, cur_ref, end) {
        unsafe { *out = range };
        true
    } else {
        false
    }
}

/// # Safety
/// `exposed` must cover `alias_cap` bytes at `host_pg` granularity.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_mark_exposed(
    exposed: *mut u64,
    alias_cap: u64,
    off: u64,
    size: u64,
    host_pg: u64,
) {
    let e =
        unsafe { std::slice::from_raw_parts_mut(exposed, exposed_words_len(alias_cap, host_pg)) };
    alias_mark_exposed_slice(e, off, size, host_pg);
}

/// # Safety
/// `exposed` must cover `alias_cap` bytes at `host_pg` granularity.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_clear_exposed(
    exposed: *mut u64,
    alias_base: u64,
    alias_cap: u64,
    lo: u64,
    hi: u64,
    host_pg: u64,
) {
    let e =
        unsafe { std::slice::from_raw_parts_mut(exposed, exposed_words_len(alias_cap, host_pg)) };
    alias_clear_exposed_slice(e, alias_base, lo, hi, host_pg);
}

/// # Safety
/// `bits` must cover `alias_cap` bytes and `[lo, lo + size)` must lie inside the alias region.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_unmap_host_bounds(
    bits: *const u64,
    alias_base: u64,
    alias_cap: u64,
    lo: u64,
    size: u64,
    host_pg: u64,
) -> PnHostBounds {
    let b = unsafe { atomic_slice(bits, alias_cap) };
    alias_unmap_host_bounds_slice(b, alias_base, lo, size, host_pg)
}

/// # Safety
/// When `alias_base != 0`, `alias_bits` must cover `alias_cap` bytes.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_guest_unmapped(
    a: u64,
    n: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: *const u64,
    heap_base: u64,
    heap_cap: u64,
    heap_cur: u64,
) -> u64 {
    let b = if alias_base != 0 && !alias_bits.is_null() {
        unsafe { atomic_slice(alias_bits, alias_cap) }
    } else {
        &[]
    };
    guest_unmapped_count_slice(
        a, n, alias_base, alias_cap, b, heap_base, heap_cap, heap_cur,
    )
}

/// # Safety
/// When `alias_base != 0`, `alias_bits` must cover `alias_cap` bytes. `out` must be valid.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_read_step(
    a: u64,
    n: u64,
    pos: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: *const u64,
    heap_base: u64,
    heap_cap: u64,
    heap_cur: u64,
    out: *mut PnSvcReadStep,
) -> bool {
    let b = if alias_base != 0 && !alias_bits.is_null() {
        unsafe { atomic_slice(alias_bits, alias_cap) }
    } else {
        &[]
    };
    if let Some(step) = guest_read_step_slice(
        a, n, pos, alias_base, alias_cap, b, heap_base, heap_cap, heap_cur,
    ) {
        unsafe { *out = step };
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_atomic(n: usize) -> Vec<AtomicU64> {
        (0..n).map(|_| AtomicU64::new(0)).collect()
    }

    #[test]
    fn alias_pages_cross_word_and_query() {
        let cap = 256 * PN_SVC_PAGE_SIZE;
        let bits = zero_atomic(atomic_words_len(cap));
        let base = 0x1_0000_0000u64;
        assert_eq!(
            alias_pages_slice(&bits, 62 * PN_SVC_PAGE_SIZE, 5 * PN_SVC_PAGE_SIZE, true),
            5
        );
        assert_eq!(
            alias_pages_slice(&bits, 64 * PN_SVC_PAGE_SIZE, 4 * PN_SVC_PAGE_SIZE, true),
            1
        );
        assert_eq!(
            alias_unmapped_slice(&bits, 60 * PN_SVC_PAGE_SIZE, 10 * PN_SVC_PAGE_SIZE),
            4
        );
        let mapped = alias_query_slice(&bits, base, cap, base + 65 * PN_SVC_PAGE_SIZE);
        assert_eq!(
            mapped,
            PnAliasRun {
                base: base + 62 * PN_SVC_PAGE_SIZE,
                size: 6 * PN_SVC_PAGE_SIZE,
                mapped: true,
            }
        );
        let free_lo = alias_query_slice(&bits, base, cap, base + 10 * PN_SVC_PAGE_SIZE);
        assert_eq!(
            free_lo,
            PnAliasRun {
                base,
                size: 62 * PN_SVC_PAGE_SIZE,
                mapped: false,
            }
        );
        assert_eq!(
            alias_pages_slice(&bits, 63 * PN_SVC_PAGE_SIZE, 2 * PN_SVC_PAGE_SIZE, false),
            -2
        );
        assert_eq!(bits_set_slice(&bits, 0, 256), 4);
    }

    #[test]
    fn bits_span_handles_empty_and_multiword() {
        let bits = [0u64, 1u64 << 5, 1u64 << 63];
        assert_eq!(
            bits_span_slice(&bits, 0, 192),
            PnBitSpan {
                first: 69,
                last: 191
            }
        );
        assert_eq!(
            bits_span_slice(&bits, 70, 190),
            PnBitSpan {
                first: -1,
                last: -1
            }
        );
    }

    #[test]
    fn alias_init_respects_exposure_and_16k_siblings() {
        let cap = 16 * PN_SVC_PAGE_SIZE;
        let bits = zero_atomic(atomic_words_len(cap));
        let mut exposed = vec![0u64; 1];
        // Map logical page 0 on a 16 KiB host page, exposing siblings 1..3.
        alias_pages_slice(&bits, 0, PN_SVC_PAGE_SIZE, true);
        alias_mark_exposed_slice(&mut exposed, 0, PN_SVC_PAGE_SIZE, 0x4000);
        // Committing pages 0..8 should only clear exposed unmapped siblings 1..3.
        let mut cur = 0u64;
        let r = alias_init_next_clear(&bits, &exposed, 0x4000, &mut cur, 8);
        assert_eq!(
            r,
            Some(PnSvcRange {
                start: PN_SVC_PAGE_SIZE,
                len: 3 * PN_SVC_PAGE_SIZE,
            })
        );
        assert_eq!(
            alias_init_next_clear(&bits, &exposed, 0x4000, &mut cur, 8),
            None
        );
        // After releasing the host page, clearing its exposure skips zeroing.
        alias_clear_exposed_slice(&mut exposed, 0x2000_0000, 0x2000_0000, 0x2000_4000, 0x4000);
        let mut cur2 = 0u64;
        assert_eq!(
            alias_init_next_clear(&bits, &exposed, 0x4000, &mut cur2, 8),
            None
        );
    }

    #[test]
    fn alias_unmap_host_bounds_preserves_live_neighbors() {
        let cap = 16 * PN_SVC_PAGE_SIZE;
        let bits = zero_atomic(atomic_words_len(cap));
        let base = 0x5000_0000u64;
        alias_pages_slice(&bits, 0, 8 * PN_SVC_PAGE_SIZE, true);
        // Unmap pages 1..6: host page [0, 4) keeps page 0, host page [4, 8) keeps 6..7.
        let b = alias_unmap_host_bounds_slice(
            &bits,
            base,
            base + PN_SVC_PAGE_SIZE,
            5 * PN_SVC_PAGE_SIZE,
            0x4000,
        );
        assert_eq!(
            b,
            PnHostBounds {
                lo: base + 0x4000,
                hi: base + 0x4000
            }
        );
        // Unmap pages 0..4: whole first host page is now releasable.
        let b2 = alias_unmap_host_bounds_slice(&bits, base, base, 4 * PN_SVC_PAGE_SIZE, 0x4000);
        assert_eq!(
            b2,
            PnHostBounds {
                lo: base,
                hi: base + 0x4000
            }
        );
    }

    #[test]
    fn guest_read_step_coalesces_mapped_and_counts_unmapped_pages() {
        let cap = 16 * PN_SVC_PAGE_SIZE;
        let bits = zero_atomic(atomic_words_len(cap));
        let base = 0x4000_0000u64;
        alias_pages_slice(&bits, 0, 3 * PN_SVC_PAGE_SIZE, true);
        let s0 = guest_read_step_slice(
            base + 0x800,
            5 * PN_SVC_PAGE_SIZE - 0x800,
            0,
            base,
            cap,
            &bits,
            0,
            0,
            0,
        );
        assert_eq!(
            s0,
            Some(PnSvcReadStep {
                len: 3 * PN_SVC_PAGE_SIZE - 0x800,
                mapped: true
            })
        );
        let s1 = guest_read_step_slice(
            base + 0x800,
            5 * PN_SVC_PAGE_SIZE - 0x800,
            3 * PN_SVC_PAGE_SIZE - 0x800,
            base,
            cap,
            &bits,
            0,
            0,
            0,
        );
        assert_eq!(
            s1,
            Some(PnSvcReadStep {
                len: PN_SVC_PAGE_SIZE,
                mapped: false
            })
        );
        assert_eq!(
            guest_unmapped_count_slice(base, 5 * PN_SVC_PAGE_SIZE, base, cap, &bits, 0, 0, 0),
            2
        );
        assert_eq!(
            pn_hz_svc_page_ceil(base + 0x800, base + 0x2000),
            base + 0x1000
        );
        assert_eq!(pn_hz_svc_page_ceil(base, base + 0x2000), base + 0x1000);
    }

    #[test]
    fn phys_plan_handles_commit_and_unmap_edges() {
        let cap = 16 * PN_SVC_PAGE_SIZE;
        let bits = zero_atomic(atomic_words_len(cap));
        let base = 0x5000_0000u64;
        alias_pages_slice(&bits, 0, 8 * PN_SVC_PAGE_SIZE, true);
        let commit = unsafe {
            pn_hz_svc_phys_plan(
                true,
                bits.as_ptr().cast::<u64>(),
                base,
                cap,
                base + PN_SVC_PAGE_SIZE,
                2 * PN_SVC_PAGE_SIZE,
                (2 * PN_SVC_PAGE_SIZE) as i64,
                0x4000,
            )
        };
        assert_eq!(
            commit.bounds,
            PnHostBounds {
                lo: base,
                hi: base + 0x4000
            }
        );
        assert_eq!(commit.changed, (2 * PN_SVC_PAGE_SIZE) as i64);
        let unmap = unsafe {
            pn_hz_svc_phys_plan(
                false,
                bits.as_ptr().cast::<u64>(),
                base,
                cap,
                base + PN_SVC_PAGE_SIZE,
                5 * PN_SVC_PAGE_SIZE,
                0,
                0x4000,
            )
        };
        assert_eq!(
            unmap.bounds,
            PnHostBounds {
                lo: base + 0x4000,
                hi: base + 0x4000
            }
        );
        assert_eq!(unmap.changed, (5 * PN_SVC_PAGE_SIZE) as i64);
    }
}
