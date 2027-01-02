// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Rate-limited memory SVC logging, `svcGetInfo` stateful dispatch (unknown IDs,
//! `DM_PROGRAM_ID` caching, 4 KiB-aligned user exception context), and alias high-water tracking.

use std::ffi::{CStr, c_char};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::layout::{
    PnSvcGetInfoKind, PnSvcInfoSnapshot, pn_hz_svc_getinfo_static, pn_hz_svc_parse_hex_u64,
};

const GIB: f64 = 1_073_741_824.0;

#[repr(C, align(4096))]
struct ExcPage([u8; 0x1000]);

struct InfoState {
    seen_svc: [bool; 256],
    seen_info: [bool; 64],
    seen_hi: u64,
    cached_pid: Option<u64>,
}

impl Default for InfoState {
    fn default() -> Self {
        Self {
            seen_svc: [false; 256],
            seen_info: [false; 64],
            seen_hi: 0,
            cached_pid: None,
        }
    }
}

static INFO_STATE: OnceLock<Mutex<InfoState>> = OnceLock::new();
static USER_EXC_ADDR: OnceLock<u64> = OnceLock::new();
static ALIAS_HW: AtomicU64 = AtomicU64::new(0);
static PHYS_REFUSED_LOGS: AtomicU32 = AtomicU32::new(0);
static VIEW_RED_LOGS: AtomicU32 = AtomicU32::new(0);
static VIEW_OK_LOGS: AtomicU32 = AtomicU32::new(0);
static PERM_RED_LOGS: AtomicU32 = AtomicU32::new(0);
static MAP_MEM_LOGS: AtomicU32 = AtomicU32::new(0);
static RELEASE_RED_LOGS: AtomicU32 = AtomicU32::new(0);
static BREAK_COUNT: AtomicU32 = AtomicU32::new(0);
static HEAP_OVER_LOGGED: AtomicBool = AtomicBool::new(false);
static HEAP_LIMIT_LOGGED: AtomicBool = AtomicBool::new(false);
static PROC_VM_RED_LOGGED: AtomicBool = AtomicBool::new(false);

fn info_state() -> &'static Mutex<InfoState> {
    INFO_STATE.get_or_init(|| Mutex::new(InfoState::default()))
}

fn user_exc_addr() -> u64 {
    *USER_EXC_ADDR.get_or_init(|| {
        let page = Box::new(ExcPage([0u8; 0x1000]));
        Box::into_raw(page) as u64
    })
}

fn opt_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

/// Answer `svcGetInfo` IDs that do not require `g_map_lock`: entropy, program ID,
/// user exception context address, and all static/error cases.
/// Returns `0` on success (writing `out_val`), or `0xf001` leaving `out_val` untouched.
///
/// # Safety
/// `env_pid` must be null or NUL-terminated. `out_val` must be valid and non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_getinfo_dispatch(
    id: u64,
    snap: PnSvcInfoSnapshot,
    entropy: u64,
    env_pid: *const c_char,
    default_pid: u64,
    out_val: *mut u64,
) -> u32 {
    let val = match id {
        11 => entropy,
        18 => {
            if let Ok(mut st) = info_state().lock() {
                if let Some(pid) = st.cached_pid {
                    pid
                } else {
                    let parsed = unsafe { pn_hz_svc_parse_hex_u64(env_pid, default_pid) };
                    st.cached_pid = Some(parsed);
                    parsed
                }
            } else {
                unsafe { pn_hz_svc_parse_hex_u64(env_pid, default_pid) }
            }
        }
        20 => user_exc_addr(),
        _ => {
            let ans = pn_hz_svc_getinfo_static(id, snap);
            match ans.kind {
                PnSvcGetInfoKind::Value => ans.value,
                PnSvcGetInfoKind::InvalidEnum => {
                    if let Ok(mut st) = info_state().lock() {
                        if st.seen_hi != id {
                            st.seen_hi = id;
                            eprintln!(
                                "[dm] svc GetInfo: invalid info type {id:#x} (ResultInvalidEnumValue, x1 preserved)"
                            );
                        }
                    }
                    return 0xf001;
                }
                PnSvcGetInfoKind::UnknownRed => {
                    if id < 64 {
                        if let Ok(mut st) = info_state().lock() {
                            let idx = id as usize;
                            if !st.seen_info[idx] {
                                st.seen_info[idx] = true;
                                eprintln!(
                                    "[dm] [RED] svc GetInfo: unknown info type {id} (answered 0)"
                                );
                            }
                        }
                    }
                    0
                }
            }
        }
    };
    unsafe { *out_val = val };
    0
}

/// Evaluate `svcSetHeapSize` under `g_map_lock`, logging any refusal once.
/// Returns `0` when resizing may proceed, or a Horizon error code.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_heap_prepare(
    size: u64,
    heap_cap: u64,
    previous: u64,
    source_busy: bool,
    image: u64,
    bss: u64,
    app_pool: u64,
    used: u64,
    ml_mode: u8,
    ml_pool: u64,
) -> u32 {
    let dec = super::layout::pn_hz_svc_heap_check(
        size,
        heap_cap,
        previous,
        source_busy,
        image,
        app_pool,
        used,
        ml_mode,
        ml_pool,
    );
    match dec {
        super::layout::PnSvcHeapDecision::Ok => 0,
        super::layout::PnSvcHeapDecision::Oom => {
            pn_hz_svc_log_heap_error(1, size, heap_cap, 0);
            0xd001
        }
        super::layout::PnSvcHeapDecision::SourceBusy => 0xd401,
        super::layout::PnSvcHeapDecision::ImageOverPool => {
            pn_hz_svc_log_heap_error(3, size, app_pool, image.saturating_sub(bss));
            0x10801
        }
        super::layout::PnSvcHeapDecision::LimitReached => {
            pn_hz_svc_log_heap_error(4, size, ml_pool, used);
            0x10801
        }
    }
}

/// Evaluate `svcMapMemory` preconditions under `g_map_lock`, logging any refusal.
/// Returns `0` when mapping may proceed, or a Horizon error code.
///
/// # Safety
/// `unbacked_why` must be null or NUL-terminated.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_map_mem_prepare(
    dst_busy: bool,
    src_busy: bool,
    src_backed: bool,
    nmap: i32,
    max_map: i32,
    dst: u64,
    src: u64,
    size: u64,
    unbacked_why: *const c_char,
) -> u32 {
    if dst_busy {
        eprintln!(
            "[dm] [RED] MapMemory refused (0xd401): {dst:#x} <- {src:#x} +{size:#x}: the destination is mapped already"
        );
        return 0xd401;
    }
    if src_busy {
        eprintln!(
            "[dm] [RED] MapMemory refused (0xd401): {dst:#x} <- {src:#x} +{size:#x}: the source is mapped elsewhere"
        );
        return 0xd401;
    }
    if !src_backed {
        let h = opt_cstr(unbacked_why);
        eprintln!(
            "[dm] [RED] MapMemory refused (0xd401): {dst:#x} <- {src:#x} +{size:#x}: the source is not backed memory: {h}"
        );
        return 0xd401;
    }
    if nmap >= max_map {
        eprintln!(
            "[dm] [RED] MapMemory refused (0xce01): {dst:#x} <- {src:#x} +{size:#x}: {max_map} mappings already"
        );
        return 0xce01;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_heap_error(
    kind: u8,
    size: u64,
    cap_or_pool: u64,
    mods_or_used: u64,
) {
    match kind {
        1 => eprintln!("[dm] SetHeapSize OOM: req {size:#x} > cap {cap_or_pool:#x}"),
        3 if !HEAP_OVER_LOGGED.swap(true, Ordering::Relaxed) => eprintln!(
            "[dm] [mem] SetHeapSize {size:#x} + modules {mods_or_used:#x} > app pool {cap_or_pool:#x}"
        ),
        4 if !HEAP_LIMIT_LOGGED.swap(true, Ordering::Relaxed) => eprintln!(
            "[dm] [mem] SetHeapSize {size:#x} > pool {cap_or_pool:#x} less used memory {mods_or_used:#x}"
        ),
        _ => {}
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_phys_refused(size: u64, alias_mapped: i64) {
    if PHYS_REFUSED_LOGS.fetch_add(1, Ordering::Relaxed) < 8 {
        eprintln!(
            "[dm] [mem] MapPhysicalMemory +{size:#x} refused: {:.2} GB mapped, the application pool is full (ResultLimitReached, the SDK frees cached pages and retries)",
            alias_mapped as f64 / GIB,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_note_alias_hw(end: u64, alias_cap: u64) {
    let mut old = ALIAS_HW.load(Ordering::Relaxed);
    while end > old {
        match ALIAS_HW.compare_exchange_weak(old, end, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => {
                if (end >> 28) != (old >> 28) {
                    eprintln!(
                        "[dm] [mem] alias region mapped up to +{:.2} GB (alias region {:.2} GB)",
                        end as f64 / GIB,
                        alias_cap as f64 / GIB,
                    );
                }
                break;
            }
            Err(cur) => old = cur,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_alias_mapped(
    before: i64,
    after: i64,
    app_pool: u64,
    ml_mode: u8,
    ml_pool: u64,
    rep_total: u64,
) {
    if (before >> 28) == (after >> 28) {
        return;
    }
    let mut extra = String::new();
    if ml_mode != 0 && ml_pool != app_pool {
        extra.push_str(&format!(", map limit at {:.2} GB", ml_pool as f64 / GIB));
    }
    if rep_total != app_pool {
        extra.push_str(&format!(
            ", reported total {:.2} GB",
            rep_total as f64 / GIB
        ));
    }
    eprintln!(
        "[dm] [mem] alias region mapped {:.2} GB (the profile's app_pool {:.2} GB{extra})",
        after as f64 / GIB,
        app_pool as f64 / GIB,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_rep_lift(id: u64, rt: u64, nt: u64, app_pool: u64, used: u64) {
    let reason = if nt == app_pool {
        "the profile's app_pool"
    } else {
        "the map limit's pool, used is past the profile's app_pool"
    };
    eprintln!(
        "[dm] [mem] reported total lifted {:.2} -> {:.2} GB ({reason}): Used {:.2} GB; trigger GetInfo id {id}",
        rt as f64 / GIB,
        nt as f64 / GIB,
        used as f64 / GIB,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_release_red(lo: u64, len: u64, err: i32) {
    if RELEASE_RED_LOGS.fetch_add(1, Ordering::Relaxed) < 8 {
        eprintln!(
            "[dm] [RED] guest memory {lo:#x}+{len:#x} not given back (errno {err}): it stays resident"
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_proc_vm_red(err: i32) {
    if !PROC_VM_RED_LOGGED.swap(true, Ordering::Relaxed) {
        eprintln!(
            "[dm] [RED] process_vm_readv refused (errno {err}): guest pages are copied without fault protection"
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_map_mem(
    is_map: bool,
    svc_flag: bool,
    dst: u64,
    src: u64,
    size: u64,
) {
    if !svc_flag && MAP_MEM_LOGS.fetch_add(1, Ordering::Relaxed) >= 256 {
        return;
    }
    if is_map {
        eprintln!("[dm] MapMemory {dst:#x} <- {src:#x} +{size:#x}");
    } else {
        eprintln!("[dm] UnmapMemory {dst:#x} -> {src:#x} +{size:#x} (contents copied back)");
    }
}

/// # Safety
/// `why` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_log_map_refused(
    result: u32,
    dst: u64,
    src: u64,
    size: u64,
    why: *const c_char,
) {
    let reason = opt_cstr(why);
    eprintln!(
        "[dm] [RED] MapMemory refused ({result:#x}): {dst:#x} <- {src:#x} +{size:#x}: {reason}"
    );
}

/// # Safety
/// `mod_name` and `why` must be null or NUL-terminated.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_log_view(
    is_map: bool,
    svc_flag: bool,
    dst: u64,
    mod_name: *const c_char,
    src_off: u64,
    size: u64,
    result: u32,
    why: *const c_char,
) {
    let what = if is_map {
        "MapProcessMemory"
    } else {
        "UnmapProcessMemory"
    };
    let name = opt_cstr(mod_name);
    if result != 0 {
        if VIEW_RED_LOGS.fetch_add(1, Ordering::Relaxed) < 16 {
            let reason = opt_cstr(why);
            let sep = if reason.is_empty() { "" } else { ": " };
            eprintln!(
                "[dm] [RED] {what} {dst:#x}, {name}+{src_off:#x} +{size:#x} refused ({result:#x}){sep}{reason}"
            );
        }
    } else if svc_flag || VIEW_OK_LOGS.fetch_add(1, Ordering::Relaxed) < 64 {
        eprintln!("[dm] {what} {dst:#x}, {name}+{src_off:#x} +{size:#x}");
    }
}

/// # Safety
/// `mod_name` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_log_perm_refused(mod_name: *const c_char, off: u64) {
    if PERM_RED_LOGS.fetch_add(1, Ordering::Relaxed) < 8 {
        let name = opt_cstr(mod_name);
        eprintln!(
            "[dm] [RED] SetProcessMemoryPermission {name}+{off:#x} refused: only the hook module's own pages change protection"
        );
    }
}

/// # Safety
/// `what` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_log_maps_red(
    what: *const c_char,
    addr: u64,
    len: u64,
    count: i32,
    max_count: i32,
) {
    if count < 0 {
        return;
    }
    let name = opt_cstr(what);
    let tail = if count >= max_count - 64 {
        ": at the limit, a change that splits a mapping fails"
    } else {
        ""
    };
    eprintln!(
        "[dm] [RED] {name} {addr:#x}+{len:#x}: ENOMEM with {count} memory maps in the process (vm.max_map_count {max_count}){tail}"
    );
}

#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_mem_init(
    from_kind: u8,
    alias_cap: u64,
    profile_alias: u64,
    heap_cap: u64,
    stack_cap: u64,
    ml_mode: u8,
    ml_from: u8,
    ml_pool: u64,
    app_pool: u64,
) {
    if from_kind != 0 {
        let src = if from_kind == 2 {
            "DM_ALIAS_SIZE"
        } else {
            "the Switch's for a 39-bit address space, the profile's address_space"
        };
        eprintln!(
            "[dm] [mem] alias region {:.2} GB ({src}), the profile's {:.2} GB; heap region {:.2} GB, stack region {:.2} GB",
            alias_cap as f64 / GIB,
            profile_alias as f64 / GIB,
            heap_cap as f64 / GIB,
            stack_cap as f64 / GIB,
        );
    }
    if ml_pool != app_pool || ml_from != 0 {
        let mode = match ml_mode {
            0 => "off",
            1 => "at the profile's pool",
            _ => "at the Switch's pool",
        };
        let from = match ml_from {
            1 => "DM_MEM_MAP_LIMIT",
            2 => "the profile's mem_map_limit off",
            _ => "the host's default",
        };
        let note = if ml_pool != app_pool {
            "; the profile's app_pool is the total GetInfo reports"
        } else {
            ""
        };
        eprintln!(
            "[dm] [mem] map limit {mode} ({from}): {:.2} GB{note}",
            ml_pool as f64 / GIB,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_heap_done(
    svc_flag: bool,
    size: u64,
    previous: u64,
    heap_base: u64,
    heap_cap: u64,
    rc: i32,
    err: i32,
) {
    if svc_flag {
        eprintln!("[dm] SetHeapSize {size:#x} -> base {heap_base:#x} mprotect={rc} errno={err}");
    } else if size > previous {
        eprintln!(
            "[dm] [mem] heap {:.2} GB (heap region {:.2} GB)",
            size as f64 / GIB,
            heap_cap as f64 / GIB,
        );
    }
}

/// # Safety
/// `mod_name` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_log_perm_ok(
    mod_name: *const c_char,
    off: u64,
    size: u64,
    perm: u64,
) {
    let name = opt_cstr(mod_name);
    let label = match perm {
        5 => "r-x",
        3 => "rw-",
        _ => "r--",
    };
    eprintln!("[dm] SetProcessMemoryPermission {name}+{off:#x} +{size:#x} {label}");
}

/// # Safety
/// `mod_name` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_log_break(
    reason: u64,
    res: u32,
    mod_name: *const c_char,
    orig_addr: u64,
) {
    let n = BREAK_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    let name = if mod_name.is_null() {
        "?".to_owned()
    } else {
        opt_cstr(mod_name)
    };
    eprintln!("[dm] Break#{n} reason={reason:#x} Result={res:#x} svc at {name}+{orig_addr:#x}");
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_log_unhandled(num: i32, is_red: bool, x0: u64, x1: u64, x2: u64) {
    let idx = (num & 0xff) as usize;
    let Ok(mut st) = info_state().lock() else {
        return;
    };
    if st.seen_svc[idx] {
        return;
    }
    st.seen_svc[idx] = true;
    let tag = if is_red { "[RED] " } else { "" };
    eprintln!(
        "[dm] {tag}SVC {num:#x} x0={x0:#x} x1={x1:#x} x2={x2:#x} (placeholder returns success)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_exc_page_is_4k_aligned_and_stable() {
        let a = user_exc_addr();
        let b = user_exc_addr();
        assert_eq!(a, b);
        assert_eq!(a & 0xfff, 0);
    }

    #[test]
    fn getinfo_dispatch_preserves_out_on_invalid_enum() {
        let snap = PnSvcInfoSnapshot::default();
        let mut out = 0x55u64;
        let rc =
            unsafe { pn_hz_svc_getinfo_dispatch(0x55, snap, 0, std::ptr::null(), 0, &mut out) };
        assert_eq!(rc, 0xf001);
        assert_eq!(out, 0x55);
        let rc_ent =
            unsafe { pn_hz_svc_getinfo_dispatch(11, snap, 0x1234, std::ptr::null(), 0, &mut out) };
        assert_eq!(rc_ent, 0);
        assert_eq!(out, 0x1234);
    }

    #[test]
    fn log_helpers_handle_boundaries_safely() {
        pn_hz_svc_log_heap_done(false, 0, 0, 0, 0x1000_0000, 0, 0);
        pn_hz_svc_log_alias_mapped(0, 0, 0xcd50_0000, 0, 0xcd50_0000, 0xcd50_0000);
        unsafe { pn_hz_svc_log_maps_red(std::ptr::null(), 0, 0, -1, 65536) };
    }
}
