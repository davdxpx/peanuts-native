// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Mapping table, hook-view overlap, and SDK address-region helpers for `hle_svc.c`.

use super::bitmap::{PnHostBounds, PnSvcRange};

/// Default reserve left for regions made after `StandardAllocator::Initialize` (256 MiB).
pub const PN_SVC_STDALLOC_LATER: u64 = 0x1000_0000;
/// Node area size after the SDK-wide cut (62 MiB).
pub const PN_SVC_NODE_REACH: u64 = 0x3e0_0000;

/// One live `svcMapMemory` entry (layout matches `g_map` in `hle_svc.c`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnMapEntry {
    pub base: u64,
    pub size: u64,
    pub src: u64,
    pub state: u32,
}

/// Destination span of one live `svcMapProcessMemory` code view.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnPmapSpan {
    pub dst: u64,
    pub size: u64,
}

/// One live address region recorded from the SDK's `VammManager` gates.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnRegionSpan {
    pub off: u64,
    pub size: u64,
}

/// Find the 1-based index of the first mapping overlapping `[addr, addr + size)`.
pub fn map_find_slice(maps: &[PnMapEntry], addr: u64, size: u64) -> i32 {
    for (i, m) in maps.iter().enumerate() {
        if addr < m.base + m.size && m.base < addr + size {
            return (i + 1) as i32;
        }
    }
    0
}

/// Check whether `[addr, addr + size)` overlaps any live mapping source.
pub fn map_source_busy_slice(maps: &[PnMapEntry], addr: u64, size: u64) -> bool {
    maps.iter()
        .any(|m| addr < m.src + m.size && m.src < addr + size)
}

/// Find the first `MappedMemory` (state `0x0B`) mapping whose source overlaps `[addr, addr + size)`.
pub fn map_source_overlap_slice(maps: &[PnMapEntry], addr: u64, size: u64) -> Option<(u64, u64)> {
    for m in maps {
        if m.state == 0x0b && addr < m.src + m.size && m.src < addr + size {
            return Some((m.src, m.size));
        }
    }
    None
}

/// Clamp a `QueryMemory` span and flip attr/perm when `addr` hits a borrowed mapping source.
pub fn map_source_query_slice(
    maps: &[PnMapEntry],
    addr: u64,
    base: &mut u64,
    size: &mut u64,
    attr: &mut u32,
    perm: &mut u32,
) {
    let mut lo = *base;
    let mut remaining = *size;
    for m in maps {
        let src = m.src;
        let end = src + m.size;
        let mut lower = lo;
        let mut upper = remaining;
        if addr >= src && addr < end {
            if src > lower {
                lower = src;
            }
            if end - lo < upper {
                upper = end - lo;
            }
            *attr = 1;
            *perm = 0;
        } else if end <= addr && end > lower {
            lower = end;
        } else if src > addr && src - lo < upper {
            upper = src - lo;
        }
        remaining = upper - (lower - lo);
        lo = lower;
    }
    *base = lo;
    *size = remaining;
}

/// Compute host-page-aligned release bounds after removing a stack mapping, preserving
/// either edge host page if an adjacent live mapping shares it.
pub fn map_unmap_host_bounds_slice(
    maps: &[PnMapEntry],
    dst: u64,
    size: u64,
    host_pg: u64,
) -> PnHostBounds {
    let mask = host_pg - 1;
    let end = dst + size;
    let mut pl = dst & !mask;
    let mut ph = (end + mask) & !mask;
    if pl < dst && map_find_slice(maps, pl, dst - pl) != 0 {
        pl += host_pg;
    }
    if ph > end && map_find_slice(maps, end, ph - end) != 0 {
        ph -= host_pg;
    }
    PnHostBounds { lo: pl, hi: ph }
}

/// Find the 1-based index of the first code view overlapping `[addr, addr + size)`.
pub fn pmap_find_slice(pmaps: &[PnPmapSpan], addr: u64, size: u64) -> i32 {
    for (i, p) in pmaps.iter().enumerate() {
        if addr < p.dst + p.size && p.dst < addr + size {
            return (i + 1) as i32;
        }
    }
    0
}

/// Compute the intersection `[lo, hi - lo)` between two text views (empty when disjoint).
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_pmap_overlap(
    src_a: u64,
    len_a: u64,
    src_b: u64,
    len_b: u64,
) -> PnSvcRange {
    let lo = src_a.max(src_b);
    let hi = src_a.saturating_add(len_a).min(src_b.saturating_add(len_b));
    if lo < hi {
        PnSvcRange {
            start: lo,
            len: hi - lo,
        }
    } else {
        PnSvcRange { start: 0, len: 0 }
    }
}

/// Compute room left in the alias region for one more large region, rounded to 32 MiB steps.
pub fn alias_room_slice(regions: &[PnRegionSpan], alias_cap: u64) -> u64 {
    let mut reach = PN_SVC_NODE_REACH;
    for r in regions {
        let end = r.off.saturating_add(r.size);
        if end > reach {
            reach = end;
        }
    }
    let need = reach.saturating_add(PN_SVC_STDALLOC_LATER);
    if alias_cap > need {
        (alias_cap - need) & !0x1ff_ffffu64
    } else {
        0
    }
}

/// True when `n` is an exact power of 10 (`1, 10, 100, ...`), used to rate-limit refusal logs.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_is_pow10(n: u64) -> bool {
    let mut p = 1u64;
    while p < n && p <= u64::MAX / 10 {
        p *= 10;
    }
    p == n
}

/// # Safety
/// `maps` must point to `nmap` valid [`PnMapEntry`] items (may be null when `nmap == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_map_find(
    maps: *const PnMapEntry,
    nmap: usize,
    addr: u64,
    size: u64,
) -> i32 {
    if nmap == 0 || maps.is_null() {
        return 0;
    }
    map_find_slice(
        unsafe { std::slice::from_raw_parts(maps, nmap) },
        addr,
        size,
    )
}

/// # Safety
/// `maps` must point to `*nmap` valid entries and `idx < *nmap`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_map_del(maps: *mut PnMapEntry, nmap: *mut i32, idx: usize) {
    let count = unsafe { &mut *nmap };
    *count -= 1;
    let last = *count as usize;
    unsafe {
        *maps.add(idx) = *maps.add(last);
    }
}

/// # Safety
/// `maps` must point to `nmap` valid [`PnMapEntry`] items (may be null when `nmap == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_map_source_busy(
    maps: *const PnMapEntry,
    nmap: usize,
    addr: u64,
    size: u64,
) -> bool {
    if nmap == 0 || maps.is_null() {
        return false;
    }
    map_source_busy_slice(
        unsafe { std::slice::from_raw_parts(maps, nmap) },
        addr,
        size,
    )
}

/// # Safety
/// `maps` must point to `nmap` valid entries. `out_src` and `out_size` must be valid if non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_map_source_overlap(
    maps: *const PnMapEntry,
    nmap: usize,
    addr: u64,
    size: u64,
    out_src: *mut u64,
    out_size: *mut u64,
) -> bool {
    if nmap == 0 || maps.is_null() {
        return false;
    }
    let slice = unsafe { std::slice::from_raw_parts(maps, nmap) };
    if let Some((src, len)) = map_source_overlap_slice(slice, addr, size) {
        if !out_src.is_null() {
            unsafe { *out_src = src };
        }
        if !out_size.is_null() {
            unsafe { *out_size = len };
        }
        true
    } else {
        false
    }
}

/// # Safety
/// `maps` must point to `nmap` valid entries. Output pointers must be valid and non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_map_source_query(
    maps: *const PnMapEntry,
    nmap: usize,
    addr: u64,
    base: *mut u64,
    size: *mut u64,
    attr: *mut u32,
    perm: *mut u32,
) {
    if nmap == 0 || maps.is_null() {
        return;
    }
    let slice = unsafe { std::slice::from_raw_parts(maps, nmap) };
    unsafe {
        map_source_query_slice(slice, addr, &mut *base, &mut *size, &mut *attr, &mut *perm);
    }
}

/// # Safety
/// `maps` must point to `nmap` valid entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_map_unmap_host_bounds(
    maps: *const PnMapEntry,
    nmap: usize,
    dst: u64,
    size: u64,
    host_pg: u64,
) -> PnHostBounds {
    let slice = if nmap == 0 || maps.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(maps, nmap) }
    };
    map_unmap_host_bounds_slice(slice, dst, size, host_pg)
}

/// # Safety
/// `pmaps` must point to `npmap` valid entries (may be null when `npmap == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_pmap_find(
    pmaps: *const PnPmapSpan,
    npmap: usize,
    addr: u64,
    size: u64,
) -> i32 {
    if npmap == 0 || pmaps.is_null() {
        return 0;
    }
    pmap_find_slice(
        unsafe { std::slice::from_raw_parts(pmaps, npmap) },
        addr,
        size,
    )
}

/// # Safety
/// `regions` must point to `nrgn` valid entries (may be null when `nrgn == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_alias_room(
    regions: *const PnRegionSpan,
    nrgn: usize,
    alias_cap: u64,
) -> u64 {
    let slice = if nrgn == 0 || regions.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(regions, nrgn) }
    };
    alias_room_slice(slice, alias_cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_find_busy_and_query_handle_borrowed_sources() {
        let maps = [
            PnMapEntry {
                base: 0x2000_0000,
                size: 0x2000,
                src: 0x1000_1000,
                state: 0x0b,
            },
            PnMapEntry {
                base: 0x2000_4000,
                size: 0x1000,
                src: 0x1000_8000,
                state: 0x0b,
            },
        ];
        assert_eq!(map_find_slice(&maps, 0x2000_1000, 0x1000), 1);
        assert_eq!(map_find_slice(&maps, 0x2000_2000, 0x1000), 0);
        assert!(map_source_busy_slice(&maps, 0x1000_2000, 0x1000));
        assert!(!map_source_busy_slice(&maps, 0x1000_3000, 0x1000));
        assert_eq!(
            map_source_overlap_slice(&maps, 0x1000_1500, 0x100),
            Some((0x1000_1000, 0x2000))
        );
        let (mut base, mut size, mut attr, mut perm) = (0x1000_0000, 0x1_0000, 0, 3);
        map_source_query_slice(
            &maps,
            0x1000_1000,
            &mut base,
            &mut size,
            &mut attr,
            &mut perm,
        );
        assert_eq!((base, size, attr, perm), (0x1000_1000, 0x2000, 1, 0));
        let (mut base2, mut size2, mut attr2, mut perm2) = (0x1000_0000, 0x1_0000, 0, 3);
        map_source_query_slice(
            &maps,
            0x1000_3000,
            &mut base2,
            &mut size2,
            &mut attr2,
            &mut perm2,
        );
        assert_eq!((base2, size2, attr2, perm2), (0x1000_3000, 0x5000, 0, 3));
    }

    #[test]
    fn unmap_bounds_keeps_shared_16k_edge() {
        let maps = [PnMapEntry {
            base: 0x3000_0000,
            size: 0x2000,
            src: 0,
            state: 0x0b,
        }];
        let b = map_unmap_host_bounds_slice(&maps, 0x3000_2000, 0x6000, 0x4000);
        assert_eq!(
            b,
            PnHostBounds {
                lo: 0x3000_4000,
                hi: 0x3000_8000
            }
        );
    }

    #[test]
    fn alias_room_and_pow10() {
        let regions = [PnRegionSpan {
            off: 0x1000_0000,
            size: 0x2000_0000,
        }];
        assert_eq!(alias_room_slice(&regions, 0x8000_0000), 0x4000_0000);
        assert_eq!(alias_room_slice(&regions, 0x3000_0000), 0);
        assert!(pn_hz_svc_is_pow10(1));
        assert!(pn_hz_svc_is_pow10(10));
        assert!(pn_hz_svc_is_pow10(1000));
        assert!(!pn_hz_svc_is_pow10(0));
        assert!(!pn_hz_svc_is_pow10(2));
        assert!(!pn_hz_svc_is_pow10(15));
    }

    #[test]
    fn pmap_overlap_computes_intersection() {
        assert_eq!(
            pn_hz_svc_pmap_overlap(0x1000, 0x3000, 0x2000, 0x4000),
            PnSvcRange {
                start: 0x2000,
                len: 0x2000
            }
        );
        assert_eq!(
            pn_hz_svc_pmap_overlap(0x1000, 0x1000, 0x3000, 0x1000),
            PnSvcRange { start: 0, len: 0 }
        );
    }
}
