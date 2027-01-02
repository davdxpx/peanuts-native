// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Guest address-space layout validation, module span queries, free-span scans,
//! `GetInfo` static dispatch, and memory-limit checks for `hle_svc.c`.

use std::ffi::{CStr, c_char};
use std::sync::atomic::AtomicU64;

use super::bitmap::{PN_SVC_PAGE_MASK, alias_query_slice, atomic_words_len};
use super::range_contains;
use super::tables::{PnMapEntry, PnPmapSpan};

/// Horizon result codes returned by the memory SVCs.
pub const PN_SVC_OK: u32 = 0;
pub const PN_SVC_INVALID_SIZE: u32 = 0xca01;
pub const PN_SVC_INVALID_ADDRESS: u32 = 0xcc01;
pub const PN_SVC_OUT_OF_MEMORY: u32 = 0xd001;
pub const PN_SVC_INVALID_CURRENT_MEMORY: u32 = 0xd401;
pub const PN_SVC_INVALID_NEW_PERM: u32 = 0xd801;
pub const PN_SVC_INVALID_MEMORY_REGION: u32 = 0xdc01;
pub const PN_SVC_INVALID_HANDLE: u32 = 0xe401;
pub const PN_SVC_INVALID_ENUM_VALUE: u32 = 0xf001;
pub const PN_SVC_LIMIT_REACHED: u32 = 0x10801;
pub const PN_SVC_PSEUDO_HANDLE: u32 = 0xffff_8001;

/// Address range `[base, base + size)`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnAddrRange {
    pub base: u64,
    pub size: u64,
}

/// Compact view of `module_t` fields needed by memory SVCs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnModuleSpan {
    pub base: u64,
    pub size: u64,
    pub text_end: u64,
    pub ro_off: u64,
    pub data_off: u64,
    pub patch_off: i64,
    pub patch_len: u64,
    pub back_off: u64,
    pub back_len: u64,
    pub key_page_off: u64,
    pub key_page_size: u64,
    pub file_image_len: u64,
    pub nro: bool,
    pub loaded: bool,
    pub hook: bool,
}

/// Result of querying a module or free address range.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnMemSpanInfo {
    pub base: u64,
    pub size: u64,
    pub state: u32,
    pub perm: u32,
}

/// Classification of a static `svcGetInfo` query.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PnSvcGetInfoKind {
    Value = 0,
    UnknownRed = 1,
    InvalidEnum = 2,
}

/// Answer to a static `svcGetInfo` query.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnSvcGetInfoResult {
    pub kind: PnSvcGetInfoKind,
    pub value: u64,
}

/// Host state passed to [`pn_hz_svc_getinfo_static`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PnSvcInfoSnapshot {
    pub ounce: bool,
    pub hook_pack: bool,
    pub alias_addr: u64,
    pub alias_size: u64,
    pub heap_addr: u64,
    pub heap_size: u64,
    pub aslr_addr: u64,
    pub aslr_size: u64,
    pub stack_addr: u64,
    pub stack_size: u64,
    pub sys_resource: u64,
    pub threads_used: i32,
}

/// Decision returned by [`pn_hz_svc_heap_check`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PnSvcHeapDecision {
    Ok = 0,
    Oom = 1,
    SourceBusy = 2,
    ImageOverPool = 3,
    LimitReached = 4,
}

/// Validate the native guest address-space profile boundaries.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_validate_layout(
    reserve: u64,
    alias: u64,
    stack: u64,
    page_size: u64,
) -> bool {
    if reserve < 0x1000_0000 {
        return false;
    }
    if alias > reserve - 0x1000_0000 {
        return false;
    }
    if stack > reserve - 0x1000_0000 - alias {
        return false;
    }
    if page_size == 0 || ((reserve | alias | stack) & (page_size - 1)) != 0 {
        return false;
    }
    true
}

/// Parse `DM_APP_POOL_MB` with `atoll` semantics and clamp below `app_pool`.
pub fn parse_pool_mb_bytes(bytes: &[u8], app_pool: u64) -> u64 {
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t'..=b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        neg = bytes[i] == b'-';
        i += 1;
    }
    let mut val = 0u64;
    let mut any = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        any = true;
        val = val
            .saturating_mul(10)
            .saturating_add(u64::from(bytes[i] - b'0'));
        i += 1;
    }
    if !any || neg || val == 0 {
        return app_pool;
    }
    let low = val.wrapping_shl(20);
    if low != 0 && low < app_pool {
        low
    } else {
        app_pool
    }
}

/// Parse a hex value like `strtoull(s, NULL, 16)`, falling back to `fallback` when `env` is null.
pub fn parse_hex_u64_bytes(bytes: &[u8]) -> u64 {
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t'..=b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        neg = bytes[i] == b'-';
        i += 1;
    }
    if i + 1 < bytes.len() && bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
        i += 2;
    }
    let mut val = 0u64;
    let mut overflow = false;
    while i < bytes.len() {
        let Some(d) = char::from(bytes[i]).to_digit(16) else {
            break;
        };
        match val
            .checked_mul(16)
            .and_then(|v| v.checked_add(u64::from(d)))
        {
            Some(next) => val = next,
            None => overflow = true,
        }
        i += 1;
    }
    if overflow {
        u64::MAX
    } else if neg {
        val.wrapping_neg()
    } else {
        val
    }
}

/// Total size of non-NRO modules rounded up to 2 MiB.
pub fn image_bytes_slice(mods: &[PnModuleSpan]) -> u64 {
    let mut n = 0u64;
    for m in mods {
        if !m.nro {
            n += m.size;
        }
    }
    (n + 0x1f_ffff) & !0x1f_ffffu64
}

/// Giant bss bytes of non-NRO modules with a patch area placed before the base.
pub fn big_bss_bytes_slice(mods: &[PnModuleSpan]) -> u64 {
    let mut n = 0u64;
    for m in mods {
        if !m.nro && m.patch_off < 0 {
            n += m.size - m.back_len - m.file_image_len;
        }
    }
    n
}

/// Used memory beside the heap: profile used + giant bss + mapped alias bytes (when limited).
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_used_beside_heap(
    mem_used: u64,
    big_bss: u64,
    map_limit_mode: u8,
    alias_mapped: i64,
) -> u64 {
    let alias = if map_limit_mode != 0 {
        alias_mapped as u64
    } else {
        0
    };
    mem_used + big_bss + alias
}

/// True when `ExitProcess` of a multi-program application should return to program 0.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_exit_return_to_zero(pid: u64) -> bool {
    let idx = pid & 0xf;
    idx > 0 && (pid & 0xff0) == 0
}

/// Narrow `[lo, hi)` around `addr` given neighboring region `[base, base + size)`.
#[inline]
pub fn span_edge_step(addr: u64, lo: &mut u64, hi: &mut u64, base: u64, size: u64) {
    if size == 0 {
        return;
    }
    let end = base.wrapping_add(size);
    if end <= addr {
        if end > *lo {
            *lo = end;
        }
    } else if base > addr && (*hi == 0 || base < *hi) {
        *hi = base;
    }
}

/// Narrow a module's CodeData span around a read-only run on 16 KiB loader boundaries.
fn module_readonly_run(off: u64, start: u64, end: u64, lo: &mut u64, hi: &mut u64, perm: &mut u32) {
    if start >= end {
        return;
    }
    if off < start {
        if start < *hi {
            *hi = start;
        }
    } else if off >= end {
        if end > *lo {
            *lo = end;
        }
    } else {
        if start > *lo {
            *lo = start;
        }
        if end < *hi {
            *hi = end;
        }
        *perm &= !2u32;
    }
}

fn module_data_query(m: &PnModuleSpan, off: u64, lo: &mut u64, hi: &mut u64, perm: &mut u32) {
    let text_seal = (m.text_end + 0x3fff) & !0x3fffu64;
    module_readonly_run(off, 0, text_seal, lo, hi, perm);
    if m.patch_off > 0 {
        let patch_seal = (m.patch_off as u64) & !0x3fffu64;
        module_readonly_run(off, patch_seal, m.size, lo, hi, perm);
    }
    if m.back_len != 0 {
        module_readonly_run(off, m.back_off, m.back_off + m.back_len, lo, hi, perm);
    }
    module_readonly_run(
        off,
        m.key_page_off,
        m.key_page_off + m.key_page_size,
        lo,
        hi,
        perm,
    );
}

/// Report the Horizon `MemoryInfo` span for an address inside a module (including a
/// pre-base patch area).
pub fn module_query_span(m: &PnModuleSpan, addr: u64) -> PnMemSpanInfo {
    let mb = m.base;
    let ro = if m.ro_off != 0 { m.ro_off } else { m.text_end };
    let da = if m.data_off != 0 { m.data_off } else { ro };
    let pa = if m.patch_off > 0 {
        m.patch_off as u64
    } else if m.back_len != 0 {
        m.back_off
    } else {
        m.size
    };
    if addr < mb {
        let patch_base = mb.wrapping_add_signed(m.patch_off);
        return PnMemSpanInfo {
            base: patch_base,
            size: m.patch_len,
            state: 4,
            perm: 5,
        };
    }
    let off = addr - mb;
    let (mut base, mut size, state, mut perm) = if off < ro {
        (mb, ro, 3u32, 5u32)
    } else if off < da {
        (mb + ro, da - ro, 3u32, 1u32)
    } else if off < pa {
        (mb + da, pa - da, 4u32, 3u32)
    } else {
        (mb + pa, m.size - pa, 4u32, 5u32)
    };
    if state == 4 && perm == 3 {
        let mut lo = base - mb;
        let mut hi = lo + size;
        module_data_query(m, off, &mut lo, &mut hi, &mut perm);
        base = mb + lo;
        size = hi - lo;
    }
    PnMemSpanInfo {
        base,
        size,
        state,
        perm,
    }
}

/// Check whether `[src, src + size)` is backed by writable data inside active module `m`.
pub fn module_source_backed_span(m: &PnModuleSpan, src: u64, size: u64) -> bool {
    if !m.loaded || !range_contains(m.base, m.size, src, size) {
        return false;
    }
    let mut lo = if m.data_off != 0 {
        m.data_off
    } else if m.ro_off != 0 {
        m.ro_off
    } else {
        m.text_end
    };
    let mut hi = if m.patch_off > 0 {
        m.patch_off as u64
    } else if m.back_len != 0 {
        m.back_off
    } else {
        m.size
    };
    let off = src - m.base;
    let mut perm = 3u32;
    module_data_query(m, off, &mut lo, &mut hi, &mut perm);
    perm == 3 && hi >= lo && range_contains(lo, hi - lo, off, size)
}

/// Compute the free span around `addr` outside the guest block, thread stack, stand-in
/// rtld, and loaded modules. The last span runs to `2^64`.
#[allow(clippy::too_many_arguments)]
pub fn host_free_span_slice(
    addr: u64,
    as_base: u64,
    as_size: u64,
    stack: u64,
    stack_size: u64,
    rtld: u64,
    rtld_size: u64,
    mods: &[PnModuleSpan],
) -> PnAddrRange {
    let mut lo = 0u64;
    let mut hi = 0u64;
    span_edge_step(addr, &mut lo, &mut hi, as_base, as_size);
    span_edge_step(addr, &mut lo, &mut hi, stack, stack_size);
    if rtld != 0 {
        span_edge_step(addr, &mut lo, &mut hi, rtld, rtld_size);
    }
    for m in mods {
        if m.nro && !m.loaded {
            continue;
        }
        span_edge_step(addr, &mut lo, &mut hi, m.base, m.size);
        if m.patch_off < 0 {
            let patch_base = m.base.wrapping_add_signed(m.patch_off);
            span_edge_step(addr, &mut lo, &mut hi, patch_base, m.patch_len);
        }
    }
    PnAddrRange {
        base: lo,
        size: hi.wrapping_sub(lo),
    }
}

/// Compute the free span around `addr` inside `[as_base, as_base + as_size)`.
#[allow(clippy::too_many_arguments)]
pub fn as_free_span_slice(
    addr: u64,
    as_base: u64,
    as_size: u64,
    heap_base: u64,
    heap_cur: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: &[AtomicU64],
    maps: &[PnMapEntry],
    pmaps: &[PnPmapSpan],
) -> PnAddrRange {
    let mut lo = as_base;
    let mut hi = as_base + as_size;
    if addr >= heap_base {
        lo = heap_base + heap_cur;
    } else if hi > heap_base {
        hi = heap_base;
    }
    let ae = alias_base + alias_cap;
    let in_alias = addr >= alias_base && addr < ae;
    if in_alias {
        let run = alias_query_slice(alias_bits, alias_base, alias_cap, addr);
        if run.base > alias_base && run.base > lo {
            lo = run.base;
        }
        if run.base + run.size < ae && run.base + run.size < hi {
            hi = run.base + run.size;
        }
    } else if alias_cap != 0 && addr < alias_base {
        let run = alias_query_slice(alias_bits, alias_base, alias_cap, alias_base);
        let edge = if run.mapped {
            alias_base
        } else {
            run.base + run.size
        };
        if (run.mapped || edge < ae) && edge < hi {
            hi = edge;
        }
    } else if alias_cap != 0 {
        let run = alias_query_slice(alias_bits, alias_base, alias_cap, ae - 1);
        let edge = if run.mapped { ae } else { run.base };
        if (run.mapped || edge > alias_base) && edge > lo {
            lo = edge;
        }
    }
    for m in maps {
        span_edge_step(addr, &mut lo, &mut hi, m.base, m.size);
    }
    for p in pmaps {
        span_edge_step(addr, &mut lo, &mut hi, p.dst, p.size);
    }
    PnAddrRange {
        base: lo,
        size: hi - lo,
    }
}

/// Check whether `[dst, dst + size)` lies in an ASLR slot allowed for a hook code view.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_view_place(
    as_base: u64,
    alias_base: u64,
    alias_cap: u64,
    heap_base: u64,
    stack_base: u64,
    stack_cap: u64,
    dst: u64,
    size: u64,
) -> bool {
    let behind = alias_base + alias_cap;
    range_contains(as_base, alias_base - as_base, dst, size)
        || range_contains(behind, heap_base - behind, dst, size)
        || range_contains(stack_base, stack_cap, dst, size)
}

/// Check whether a hook view destination overlaps the guest heap, any module, or rtld.
pub fn view_hits_live_slice(
    heap_base: u64,
    heap_cap: u64,
    rtld: u64,
    rtld_size: u64,
    mods: &[PnModuleSpan],
    dst: u64,
    size: u64,
) -> bool {
    let end = dst + size;
    if heap_base != 0 && dst < heap_base + heap_cap && heap_base < end {
        return true;
    }
    for m in mods {
        if m.base != 0 && dst < m.base + m.size && m.base < end {
            return true;
        }
    }
    rtld != 0 && dst < rtld + rtld_size && rtld < end
}

/// Common argument validation for `svcMapProcessMemory` / `svcUnmapProcessMemory`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_validate_view_args(handle: u32, dst: u64, src: u64, size: u64) -> u32 {
    if handle != PN_SVC_PSEUDO_HANDLE {
        return PN_SVC_INVALID_HANDLE;
    }
    if ((dst | src) & PN_SVC_PAGE_MASK) != 0 {
        return PN_SVC_INVALID_ADDRESS;
    }
    if size == 0 || (size & PN_SVC_PAGE_MASK) != 0 {
        return PN_SVC_INVALID_SIZE;
    }
    PN_SVC_OK
}

/// Common argument validation for `svcSetProcessMemoryPermission`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_validate_perm_args(
    handle: u32,
    addr: u64,
    size: u64,
    perm: u64,
) -> u32 {
    if handle != PN_SVC_PSEUDO_HANDLE {
        return PN_SVC_INVALID_HANDLE;
    }
    if (addr & PN_SVC_PAGE_MASK) != 0 {
        return PN_SVC_INVALID_ADDRESS;
    }
    if size == 0 || (size & PN_SVC_PAGE_MASK) != 0 {
        return PN_SVC_INVALID_SIZE;
    }
    if perm != 1 && perm != 3 && perm != 5 {
        return PN_SVC_INVALID_NEW_PERM;
    }
    PN_SVC_OK
}

/// Answer static `svcGetInfo` IDs (everything except memory totals/used, entropy,
/// program ID, and user exception context area).
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_getinfo_static(id: u64, snap: PnSvcInfoSnapshot) -> PnSvcGetInfoResult {
    let val = |value: u64| PnSvcGetInfoResult {
        kind: PnSvcGetInfoKind::Value,
        value,
    };
    match id {
        0 => val(if snap.ounce { 0x3f } else { 7 }),
        1 => val(0),
        2 => val(snap.alias_addr),
        3 => val(snap.alias_size),
        4 => val(snap.heap_addr),
        5 => val(snap.heap_size),
        8 => val(0),
        12 => val(snap.aslr_addr),
        13 => val(snap.aslr_size),
        14 => val(snap.stack_addr),
        15 => val(snap.stack_size),
        16 => val(snap.sys_resource),
        17 => val(if snap.sys_resource != 0 { 0x40_0000 } else { 0 }),
        23 => val(1),
        24 => {
            let free = if snap.threads_used < 96 {
                (96 - snap.threads_used) as u64
            } else {
                0
            };
            val(free)
        }
        25..=32 | 0xf000_0002 => val(0),
        33 => val(0x1000),
        65001 if snap.hook_pack => val(u64::from(PN_SVC_PSEUDO_HANDLE)),
        _ if id >= 64 => PnSvcGetInfoResult {
            kind: PnSvcGetInfoKind::InvalidEnum,
            value: 0,
        },
        _ => PnSvcGetInfoResult {
            kind: PnSvcGetInfoKind::UnknownRed,
            value: 0,
        },
    }
}

/// Evaluate `svcSetHeapSize` limits in Horizon order before host protection calls.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_heap_check(
    size: u64,
    heap_cap: u64,
    heap_cur: u64,
    source_busy: bool,
    image_bytes: u64,
    app_pool: u64,
    used_beside: u64,
    map_limit_mode: u8,
    map_limit_pool: u64,
) -> PnSvcHeapDecision {
    if size > heap_cap {
        return PnSvcHeapDecision::Oom;
    }
    if size < heap_cur && source_busy {
        return PnSvcHeapDecision::SourceBusy;
    }
    if image_bytes > app_pool || size > app_pool - image_bytes {
        return PnSvcHeapDecision::ImageOverPool;
    }
    if map_limit_mode != 0 && (used_beside > map_limit_pool || size > map_limit_pool - used_beside)
    {
        return PnSvcHeapDecision::LimitReached;
    }
    PnSvcHeapDecision::Ok
}

/// Check whether `MapPhysicalMemory` would exceed the active application pool limit.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_phys_map_over_limit(
    map_limit_mode: u8,
    map_limit_pool: u64,
    heap_cur: u64,
    used_beside: u64,
    need: i64,
) -> bool {
    if map_limit_mode == 0 || need <= 0 {
        return false;
    }
    let room = (map_limit_pool as i64).wrapping_sub((heap_cur + used_beside) as i64);
    need > room
}

/// # Safety
/// `env` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_parse_pool_mb(env: *const c_char, app_pool: u64) -> u64 {
    if env.is_null() {
        return app_pool;
    }
    let bytes = unsafe { CStr::from_ptr(env) }.to_bytes();
    parse_pool_mb_bytes(bytes, app_pool)
}

/// # Safety
/// `env` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_parse_hex_u64(env: *const c_char, fallback: u64) -> u64 {
    if env.is_null() {
        return fallback;
    }
    let bytes = unsafe { CStr::from_ptr(env) }.to_bytes();
    parse_hex_u64_bytes(bytes)
}

/// # Safety
/// `mods` must point to `n` valid [`PnModuleSpan`] entries (may be null when `n == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_image_bytes(mods: *const PnModuleSpan, n: usize) -> u64 {
    if n == 0 || mods.is_null() {
        return 0;
    }
    image_bytes_slice(unsafe { std::slice::from_raw_parts(mods, n) })
}

/// # Safety
/// `mods` must point to `n` valid [`PnModuleSpan`] entries (may be null when `n == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_big_bss_bytes(mods: *const PnModuleSpan, n: usize) -> u64 {
    if n == 0 || mods.is_null() {
        return 0;
    }
    big_bss_bytes_slice(unsafe { std::slice::from_raw_parts(mods, n) })
}

/// # Safety
/// `m` must be a valid non-null pointer to [`PnModuleSpan`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_module_query(
    m: *const PnModuleSpan,
    addr: u64,
) -> PnMemSpanInfo {
    module_query_span(unsafe { &*m }, addr)
}

/// # Safety
/// `m` must be a valid non-null pointer to [`PnModuleSpan`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_module_source_backed(
    m: *const PnModuleSpan,
    src: u64,
    size: u64,
) -> bool {
    module_source_backed_span(unsafe { &*m }, src, size)
}

/// Horizon `MemoryInfo` ABI struct (40 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnSvcMemoryInfo {
    pub base: u64,
    pub size: u64,
    pub state: u32,
    pub attr: u32,
    pub perm: u32,
    pub ipc: u32,
    pub device: u32,
    pub reserved: u32,
}

/// Snapshot passed to [`pn_hz_svc_query_memory`] under `g_map_lock`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PnSvcQueryCtx {
    pub addr: u64,
    pub as_base: u64,
    pub as_size: u64,
    pub heap_base: u64,
    pub heap_cur: u64,
    pub alias_base: u64,
    pub alias_cap: u64,
    pub alias_bits: *const u64,
    pub maps: *const PnMapEntry,
    pub nmap: usize,
    pub rtld: u64,
    pub rtld_page: u64,
    pub stack_top: u64,
    pub stack_size: u64,
    pub hit_mod: *const PnModuleSpan,
    pub mods: *const PnModuleSpan,
    pub nmod: usize,
}

/// Resolve a full `svcQueryMemory` answer (including borrowed-source clamping).
///
/// # Safety
/// All non-null pointers in `ctx` must cover their declared lengths under `g_map_lock`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_query_memory(ctx: *const PnSvcQueryCtx) -> PnSvcMemoryInfo {
    let c = unsafe { &*ctx };
    let addr = c.addr;
    let ab = c.alias_base;
    let ae = ab.saturating_add(c.alias_cap);
    let in_alias = c.alias_cap != 0 && addr >= ab && addr < ae;
    let bits = if c.alias_cap != 0 && !c.alias_bits.is_null() {
        unsafe {
            std::slice::from_raw_parts(
                c.alias_bits.cast::<AtomicU64>(),
                atomic_words_len(c.alias_cap),
            )
        }
    } else {
        &[]
    };
    let maps = if c.nmap == 0 || c.maps.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(c.maps, c.nmap) }
    };
    let pmaps = super::views::current_spans();
    let (mut base, mut size, state, mut perm) = if c.heap_base != 0
        && addr >= c.heap_base
        && addr < c.heap_base.saturating_add(c.heap_cur)
    {
        (c.heap_base, c.heap_cur, 5u32, 3u32)
    } else {
        let mk = super::tables::map_find_slice(maps, addr, 1);
        if mk != 0 {
            let m = maps[(mk - 1) as usize];
            (m.base, m.size, m.state, 3u32)
        } else if let Some(v) = pmaps
            .iter()
            .find(|p| addr < p.dst + p.size && p.dst < addr + 1)
        {
            (v.dst, v.size, 0x0fu32, 3u32)
        } else if in_alias {
            let run = alias_query_slice(bits, ab, c.alias_cap, addr);
            if run.mapped {
                (run.base, run.size, 5u32, 3u32)
            } else {
                let fr = as_free_span_slice(
                    addr,
                    c.as_base,
                    c.as_size,
                    c.heap_base,
                    c.heap_cur,
                    ab,
                    c.alias_cap,
                    bits,
                    maps,
                    &pmaps,
                );
                (fr.base, fr.size, 0u32, 0u32)
            }
        } else if c.as_size != 0 && addr >= c.as_base && addr < c.as_base.saturating_add(c.as_size)
        {
            let fr = as_free_span_slice(
                addr,
                c.as_base,
                c.as_size,
                c.heap_base,
                c.heap_cur,
                ab,
                c.alias_cap,
                bits,
                maps,
                &pmaps,
            );
            (fr.base, fr.size, 0u32, 0u32)
        } else if c.rtld != 0
            && c.rtld_page != 0
            && addr >= c.rtld
            && addr < c.rtld.saturating_add(3 * c.rtld_page)
        {
            let k = (addr - c.rtld) / c.rtld_page;
            let st = if k < 2 { 3u32 } else { 4u32 };
            let pm = if k == 0 {
                5u32
            } else if k == 1 {
                1u32
            } else {
                3u32
            };
            (c.rtld + k * c.rtld_page, c.rtld_page, st, pm)
        } else if !c.hit_mod.is_null() {
            let info = module_query_span(unsafe { &*c.hit_mod }, addr);
            (info.base, info.size, info.state, info.perm)
        } else if addr < c.stack_top && addr >= c.stack_top.saturating_sub(c.stack_size) {
            (c.stack_top - c.stack_size, c.stack_size, 0x0bu32, 3u32)
        } else {
            let mods = if c.nmod == 0 || c.mods.is_null() {
                &[]
            } else {
                unsafe { std::slice::from_raw_parts(c.mods, c.nmod) }
            };
            let fr = host_free_span_slice(
                addr,
                c.as_base,
                c.as_size,
                c.stack_top.saturating_sub(c.stack_size),
                c.stack_size,
                c.rtld,
                3 * c.rtld_page,
                mods,
            );
            (fr.base, fr.size, 0u32, 0u32)
        }
    };
    let mut attr = 0u32;
    super::tables::map_source_query_slice(maps, addr, &mut base, &mut size, &mut attr, &mut perm);
    PnSvcMemoryInfo {
        base,
        size,
        state,
        attr,
        perm,
        ipc: 0,
        device: 0,
        reserved: 0,
    }
}

/// # Safety
/// `mods` must point to `nmod` valid [`PnModuleSpan`] entries (may be null when `nmod == 0`).
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_host_free_span(
    addr: u64,
    as_base: u64,
    as_size: u64,
    stack: u64,
    stack_size: u64,
    rtld: u64,
    rtld_size: u64,
    mods: *const PnModuleSpan,
    nmod: usize,
) -> PnAddrRange {
    let slice = if nmod == 0 || mods.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(mods, nmod) }
    };
    host_free_span_slice(
        addr, as_base, as_size, stack, stack_size, rtld, rtld_size, slice,
    )
}

/// # Safety
/// `alias_bits` and `maps` must cover their declared lengths.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_as_free_span(
    addr: u64,
    as_base: u64,
    as_size: u64,
    heap_base: u64,
    heap_cur: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: *const u64,
    maps: *const PnMapEntry,
    nmap: usize,
) -> PnAddrRange {
    let bits = if alias_cap != 0 && !alias_bits.is_null() {
        unsafe {
            std::slice::from_raw_parts(alias_bits.cast::<AtomicU64>(), atomic_words_len(alias_cap))
        }
    } else {
        &[]
    };
    let map_slice = if nmap == 0 || maps.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(maps, nmap) }
    };
    let pmap_vec = super::views::current_spans();
    as_free_span_slice(
        addr, as_base, as_size, heap_base, heap_cur, alias_base, alias_cap, bits, map_slice,
        &pmap_vec,
    )
}

/// # Safety
/// `mods` must point to `nmod` valid [`PnModuleSpan`] entries (may be null when `nmod == 0`).
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_view_hits_live(
    heap_base: u64,
    heap_cap: u64,
    rtld: u64,
    rtld_size: u64,
    mods: *const PnModuleSpan,
    nmod: usize,
    dst: u64,
    size: u64,
) -> bool {
    let slice = if nmod == 0 || mods.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(mods, nmod) }
    };
    view_hits_live_slice(heap_base, heap_cap, rtld, rtld_size, slice, dst, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_layout_enforces_bounds_and_alignment() {
        assert!(pn_hz_svc_validate_layout(
            0x1_4000_0000,
            0xb800_0000,
            0x1000_0000,
            0x1000
        ));
        assert!(!pn_hz_svc_validate_layout(0x0800_0000, 0, 0, 0x1000));
        assert!(!pn_hz_svc_validate_layout(
            0x2000_0000,
            0x1000_1000,
            0x1000_0000,
            0x1000
        ));
        assert!(pn_hz_svc_validate_layout(
            0x4000_0000,
            0x1000_0000,
            0x1000_0000,
            0x4000
        ));
        assert!(!pn_hz_svc_validate_layout(
            0x4000_0000,
            0x1000_1000,
            0x1000_0000,
            0x4000
        ));
    }

    #[test]
    fn parse_pool_and_hex_match_c_helpers() {
        assert_eq!(parse_pool_mb_bytes(b"2048", 0xcd50_0000), 2048u64 << 20);
        assert_eq!(parse_pool_mb_bytes(b"4096", 0xcd50_0000), 0xcd50_0000);
        assert_eq!(parse_pool_mb_bytes(b"-10", 0xcd50_0000), 0xcd50_0000);
        assert_eq!(parse_pool_mb_bytes(b"", 0xcd50_0000), 0xcd50_0000);
        assert_eq!(
            parse_hex_u64_bytes(b"0x0123456789abcdef"),
            0x0123_4567_89ab_cdef
        );
        assert_eq!(parse_hex_u64_bytes(b"  0100abcd"), 0x0100_abcd);
    }

    #[test]
    fn module_query_and_backing_respect_seals_and_back_patch() {
        let m = PnModuleSpan {
            base: 0x1000_0000,
            size: 0x2_8000,
            text_end: 0x2800,
            ro_off: 0x2800,
            data_off: 0x3000,
            patch_off: -0x8000,
            patch_len: 0x4000,
            back_off: 0x2_0000,
            back_len: 0x8000,
            key_page_off: 0x1_0000,
            key_page_size: 0x4000,
            file_image_len: 0x4000,
            nro: false,
            loaded: true,
            hook: false,
        };
        assert_eq!(
            module_query_span(&m, 0x1000_0000 - 0x8000),
            PnMemSpanInfo {
                base: 0x1000_0000 - 0x8000,
                size: 0x4000,
                state: 4,
                perm: 5
            }
        );
        assert_eq!(
            module_query_span(&m, 0x1000_4000),
            PnMemSpanInfo {
                base: 0x1000_4000,
                size: 0xc000,
                state: 4,
                perm: 3
            }
        );
        assert_eq!(
            module_query_span(&m, 0x1001_0000),
            PnMemSpanInfo {
                base: 0x1001_0000,
                size: 0x4000,
                state: 4,
                perm: 1
            }
        );
        assert_eq!(
            module_query_span(&m, 0x1002_7000),
            PnMemSpanInfo {
                base: 0x1002_0000,
                size: 0x8000,
                state: 4,
                perm: 5
            }
        );
        assert!(module_source_backed_span(&m, 0x1001_4000, 0x1000));
        assert!(!module_source_backed_span(&m, 0x1001_f000, 0x2000));
        assert!(!module_source_backed_span(&m, 0x1002_0000, 0x1000));
        assert_eq!(big_bss_bytes_slice(&[m]), 0x2_8000 - 0x8000 - 0x4000);
        let nro = PnModuleSpan {
            nro: true,
            size: 0x1_0000_0000,
            ..m
        };
        assert_eq!(image_bytes_slice(&[m, nro]), 0x20_0000);
        assert_eq!(big_bss_bytes_slice(&[m, nro]), 0x1_c000);
    }

    #[test]
    fn host_free_span_wraps_last_region_to_end() {
        let m = PnModuleSpan {
            base: 0x3000_0000,
            size: 0x1_0000,
            loaded: true,
            ..PnModuleSpan::default()
        };
        let top = host_free_span_slice(
            u64::MAX,
            0x1000_0000,
            0x1000_0000,
            0x2000_0000,
            0x1000,
            0,
            0,
            &[m],
        );
        assert_eq!(top.base, 0x3001_0000);
        assert_eq!(top.base.wrapping_add(top.size), 0);
        let below = host_free_span_slice(
            0x1000,
            0x1000_0000,
            0x1000_0000,
            0x2000_0000,
            0x1000,
            0,
            0,
            &[m],
        );
        assert_eq!(
            below,
            PnAddrRange {
                base: 0,
                size: 0x1000_0000
            }
        );
    }

    #[test]
    fn getinfo_static_matches_horizon_rules() {
        let snap = PnSvcInfoSnapshot {
            ounce: true,
            hook_pack: true,
            sys_resource: 0x200_0000,
            threads_used: 10,
            ..PnSvcInfoSnapshot::default()
        };
        assert_eq!(pn_hz_svc_getinfo_static(0, snap).value, 0x3f);
        assert_eq!(pn_hz_svc_getinfo_static(17, snap).value, 0x40_0000);
        assert_eq!(pn_hz_svc_getinfo_static(24, snap).value, 86);
        assert_eq!(pn_hz_svc_getinfo_static(33, snap).value, 0x1000);
        assert_eq!(
            pn_hz_svc_getinfo_static(0xf000_0002, snap),
            PnSvcGetInfoResult {
                kind: PnSvcGetInfoKind::Value,
                value: 0
            }
        );
        assert_eq!(
            pn_hz_svc_getinfo_static(65001, snap).value,
            u64::from(PN_SVC_PSEUDO_HANDLE)
        );
        assert_eq!(
            pn_hz_svc_getinfo_static(65000, snap).kind,
            PnSvcGetInfoKind::InvalidEnum
        );
        assert_eq!(
            pn_hz_svc_getinfo_static(9, snap).kind,
            PnSvcGetInfoKind::UnknownRed
        );
        let no_hook = PnSvcInfoSnapshot {
            hook_pack: false,
            ..snap
        };
        assert_eq!(
            pn_hz_svc_getinfo_static(65001, no_hook).kind,
            PnSvcGetInfoKind::InvalidEnum
        );
    }

    #[test]
    fn view_place_and_exit_return() {
        assert!(pn_hz_svc_view_place(
            0x1000_0000,
            0x2000_0000,
            0x1000_0000,
            0x4000_0000,
            0x6000_0000,
            0x1000_0000,
            0x3000_0000,
            0x4000
        ));
        assert!(!pn_hz_svc_view_place(
            0x1000_0000,
            0x2000_0000,
            0x1000_0000,
            0x4000_0000,
            0x6000_0000,
            0x1000_0000,
            0x2000_0000,
            0x4000
        ));
        assert_eq!(
            pn_hz_svc_validate_view_args(1, 0, 0, 0x1000),
            PN_SVC_INVALID_HANDLE
        );
        assert_eq!(
            pn_hz_svc_validate_perm_args(PN_SVC_PSEUDO_HANDLE, 0x1000, 0x1000, 7),
            PN_SVC_INVALID_NEW_PERM
        );
        assert!(pn_hz_svc_exit_return_to_zero(0x0100_5ea0_1c0f_c001));
        assert!(!pn_hz_svc_exit_return_to_zero(0x0100_5ea0_1c0f_c000));
    }

    #[test]
    fn query_memory_resolves_heap_rtld_stack_and_host_free() {
        let ctx = PnSvcQueryCtx {
            addr: 0x2000_1000,
            as_base: 0x1000_0000,
            as_size: 0x2000_0000,
            heap_base: 0x2000_0000,
            heap_cur: 0x4000,
            alias_base: 0,
            alias_cap: 0,
            alias_bits: std::ptr::null(),
            maps: std::ptr::null(),
            nmap: 0,
            rtld: 0x4000_0000,
            rtld_page: 0x4000,
            stack_top: 0x6000_0000,
            stack_size: 0x1_0000,
            hit_mod: std::ptr::null(),
            mods: std::ptr::null(),
            nmod: 0,
        };
        let heap = unsafe { pn_hz_svc_query_memory(&ctx) };
        assert_eq!(
            (heap.base, heap.size, heap.state, heap.perm),
            (0x2000_0000, 0x4000, 5, 3)
        );
        let rtld_ro = PnSvcQueryCtx {
            addr: 0x4000_4100,
            ..ctx
        };
        let r = unsafe { pn_hz_svc_query_memory(&rtld_ro) };
        assert_eq!(
            (r.base, r.size, r.state, r.perm),
            (0x4000_4000, 0x4000, 3, 1)
        );
        let stk = PnSvcQueryCtx {
            addr: 0x5fff_8000,
            ..ctx
        };
        let s = unsafe { pn_hz_svc_query_memory(&stk) };
        assert_eq!(
            (s.base, s.size, s.state, s.perm),
            (0x5fff_0000, 0x1_0000, 0x0b, 3)
        );
        let top = PnSvcQueryCtx {
            addr: u64::MAX,
            ..ctx
        };
        let t = unsafe { pn_hz_svc_query_memory(&top) };
        assert_eq!((t.base, t.state, t.perm), (0x6000_0000, 0, 0));
        assert_eq!(t.base.wrapping_add(t.size), 0);
    }
}
