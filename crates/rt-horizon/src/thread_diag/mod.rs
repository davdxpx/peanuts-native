// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold diagnostics, formatting, address/core validation, and the leaf SystemEvent binding table
//! moved from `engine/host/hle_thread.c`.
//!
//! All hot synchronization, signal handlers, core locks, and condition waits stay in C.
//! Lock order: C's `G` -> `se_table`'s leaf mutex (nothing acquires `G` inside this module).

pub mod addr;
pub mod dump;
pub mod fmt;
pub mod se_table;

use std::ffi::{CStr, c_char, c_int};
use std::io::Write as _;
use std::slice;

/// Copy a UTF-8 string into `buf` with guaranteed NUL termination and char-boundary truncation.
pub(crate) fn write_c_str(buf: *mut c_char, cap: usize, msg: &str) {
    if buf.is_null() || cap == 0 {
        return;
    }
    let mut max = (cap - 1).min(msg.len());
    while max > 0 && !msg.is_char_boundary(max) {
        max -= 1;
    }
    // SAFETY: caller guarantees `buf` is writable for `cap` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(msg.as_bytes().as_ptr(), buf.cast::<u8>(), max);
        *buf.add(max) = 0;
    }
}

/// Read an optional NUL-terminated C string safely as lossy UTF-8.
///
/// # Safety
/// When non-null, `ptr` must be a valid NUL-terminated C string.
unsafe fn opt_c_str<'a>(ptr: *const c_char) -> Option<std::borrow::Cow<'a, str>> {
    if ptr.is_null() {
        None
    } else {
        // SAFETY: caller guarantees `ptr` is NUL-terminated when non-null.
        Some(unsafe { CStr::from_ptr(ptr).to_string_lossy() })
    }
}

// ---------- SystemEvent binding table (leaf mutex) ----------

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_thr_se_find(ev: usize) -> u32 {
    se_table::find(ev)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_thr_se_bind(ev: usize, wh: u32) -> bool {
    se_table::bind(ev, wh)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_thr_se_unbind(wh: u32) {
    se_table::unbind_by_wh(wh);
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_thr_se_binding_of(ev: usize) -> u64 {
    se_table::binding_of(ev)
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_thr_se_wh_for_binding(binding: u64) -> u32 {
    se_table::wh_for_binding(binding)
}

// ---------- Address & core-mask helpers ----------

/// Whether `num` is a synchronization SVC recorded in each thread's history ring.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_thr_hist_svc(num: c_int) -> bool {
    fmt::hist_svc(num)
}

/// Parse `DM_HITCH_DUMP=<ms>[:<s>]`. Returns true when enabled (> 0 ms).
///
/// # Safety
/// `spec` may be null or a valid NUL-terminated string; output pointers must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_parse_hitch_env(
    spec: *const c_char,
    out_lim_ns: *mut u64,
    out_skip_ns: *mut u64,
) -> bool {
    if out_lim_ns.is_null() || out_skip_ns.is_null() {
        return false;
    }
    // SAFETY: caller guarantees valid C string when non-null.
    let s = match unsafe { opt_c_str(spec) } {
        Some(s) => s,
        None => return false,
    };
    match fmt::parse_hitch_env(&s) {
        Some((lim, skip)) => {
            // SAFETY: caller guarantees writable outputs.
            unsafe {
                *out_lim_ns = lim;
                *out_skip_ns = skip;
            }
            true
        }
        None => false,
    }
}

/// Compute aligned stack scan range `(aligned_sp, end)` for `dm_guest_stopped_in`.
///
/// # Safety
/// `out_end` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_stack_scan_bounds(
    sp: u64,
    top: u64,
    out_end: *mut u64,
) -> u64 {
    let (start, end) = addr::stack_scan_bounds(sp, top);
    if !out_end.is_null() {
        // SAFETY: caller guarantees `out_end` is writable.
        unsafe { *out_end = end };
    }
    start
}

/// Return true if any aligned 8-byte little-endian word in `bytes` lies in `[lo, hi)`.
///
/// # Safety
/// `bytes` must be readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_has_u64_in_range(
    bytes: *const u8,
    len: usize,
    lo: u64,
    hi: u64,
) -> bool {
    if bytes.is_null() || len < 8 {
        return false;
    }
    // SAFETY: caller guarantees `bytes` is readable for `len` bytes.
    let slice = unsafe { slice::from_raw_parts(bytes, len) };
    addr::has_u64_in_range(slice, lo, hi)
}

/// Validate `CreateThread` ideal core (maps `-2` to `0`). Returns `0` on success or `R_BAD_CORE`.
///
/// # Safety
/// `out_core` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_create_core(
    raw_core: c_int,
    ounce: bool,
    out_core: *mut c_int,
) -> u32 {
    match addr::create_thread_core(raw_core, ounce) {
        Some(c) => {
            if !out_core.is_null() {
                // SAFETY: caller guarantees `out_core` is writable.
                unsafe { *out_core = c };
            }
            0
        }
        None => addr::R_BAD_CORE,
    }
}

/// Validate and normalize `SetThreadCoreMask`. Returns `0` on success or Horizon error code.
///
/// # Safety
/// `out_core` and `out_mask` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_core_mask_validate(
    raw_core: c_int,
    mask: u64,
    ounce: bool,
    cur_core: c_int,
    out_core: *mut c_int,
    out_mask: *mut u64,
) -> u32 {
    match addr::core_mask_validate(raw_core, mask, ounce, cur_core) {
        Ok((c, m)) => {
            // SAFETY: caller guarantees output pointers are writable.
            unsafe {
                if !out_core.is_null() {
                    *out_core = c;
                }
                if !out_mask.is_null() {
                    *out_mask = m;
                }
            }
            0
        }
        Err(rc) => rc,
    }
}

// ---------- Cold diagnostic formatting ----------

/// Track `[lockspin]` 10 s reporting interval and format the line into `out` when due.
/// Returns true if a line was written.
///
/// # Safety
/// `counts` must point to 7 `u64` entries; `out` must be writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_lockspin_report(
    now_ns: u64,
    counts: *const u64,
    out: *mut c_char,
    cap: usize,
) -> bool {
    if counts.is_null() || out.is_null() || cap == 0 {
        return false;
    }
    // SAFETY: caller guarantees `counts` holds 7 entries.
    let slice = unsafe { slice::from_raw_parts(counts, 7) };
    let arr: [u64; 7] = [
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6],
    ];
    match fmt::lock_spin_report_due(now_ns, &arr) {
        Some(line) => {
            write_c_str(out, cap, &line);
            true
        }
        None => false,
    }
}

/// Format `dm_thread_describe` output into `out`.
///
/// # Safety
/// `name` must be a valid NUL-terminated string (or null); `out` must hold `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_fmt_describe(
    name: *const c_char,
    prio: c_int,
    core: c_int,
    mask: u64,
    out: *mut c_char,
    cap: usize,
) {
    // SAFETY: caller guarantees valid C string when non-null.
    let name_s = unsafe { opt_c_str(name) };
    let line = fmt::format_thread_describe(name_s.as_deref().unwrap_or("?"), prio, core, mask);
    write_c_str(out, cap, &line);
}

/// Format `dm_guest_wait_take`'s `what` string into `out`.
///
/// # Safety
/// `by_name` may be null or a valid NUL-terminated string; `out` must hold `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_fmt_wait_what(
    kind: c_int,
    max_ns: u64,
    by_handle: u32,
    by_name: *const c_char,
    has_by: bool,
    raw_by: u32,
    out: *mut c_char,
    cap: usize,
) {
    // SAFETY: caller guarantees valid C string when non-null.
    let name_s = unsafe { opt_c_str(by_name) };
    let line = fmt::format_guest_wait_what(
        kind,
        max_ns,
        by_handle,
        name_s.as_deref().unwrap_or("?"),
        has_by,
        raw_by,
    );
    write_c_str(out, cap, &line);
}

/// Format `svc_thread_crashed`'s thread summary line into `out`.
///
/// # Safety
/// Strings may be null or valid NUL-terminated; `svcs` must hold at least 8 bytes when `nsvcs > 0`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_hz_thr_fmt_crashed(
    handle: u32,
    name: *const c_char,
    last_svc: c_int,
    mod_name: *const c_char,
    mod_off: u64,
    last_lr: u64,
    svcs: *const u8,
    nsvcs: u32,
    out: *mut c_char,
    cap: usize,
) {
    // SAFETY: caller guarantees valid C strings and ring buffer length.
    let name_s = unsafe { opt_c_str(name) };
    let mod_s = unsafe { opt_c_str(mod_name) };
    let ring = if svcs.is_null() {
        &[][..]
    } else {
        unsafe { slice::from_raw_parts(svcs, 8) }
    };
    let line = fmt::format_crashed(
        handle,
        name_s.as_deref().unwrap_or("?"),
        last_svc,
        mod_s.as_deref(),
        mod_off,
        last_lr,
        ring,
        nsvcs,
    );
    write_c_str(out, cap, &line);
}

/// Format the thread lifetime clause of `svc_thread_dump`.
///
/// # Safety
/// `out` must be writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_fmt_life(
    exited: bool,
    born_ns: u64,
    born_tick: u32,
    exit_ns: u64,
    exit_tick: u32,
    now_ns: u64,
    out: *mut c_char,
    cap: usize,
) {
    let line = fmt::format_life(exited, born_ns, born_tick, exit_ns, exit_tick, now_ns);
    write_c_str(out, cap, &line);
}

/// Format `raw` bytes as space-separated lowercase 32-bit hex words.
///
/// # Safety
/// `raw` must be readable for `len` bytes; `out` must hold `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_fmt_hex_words(
    raw: *const u8,
    len: usize,
    out: *mut c_char,
    cap: usize,
) {
    if raw.is_null() || len == 0 {
        write_c_str(out, cap, "");
        return;
    }
    // SAFETY: caller guarantees `raw` is readable for `len` bytes.
    let bytes = unsafe { slice::from_raw_parts(raw, len) };
    let line = fmt::format_hex_words(bytes);
    write_c_str(out, cap, &line);
}

/// Format the wait header (`waiting X s, timeout ...`) for `svc_thread_dump`.
///
/// # Safety
/// `out` must be writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_fmt_dump_wait_head(
    wait_ns: u64,
    timeout_ns: i64,
    out: *mut c_char,
    cap: usize,
) {
    let line = fmt::format_dump_wait_head(wait_ns, timeout_ns);
    write_c_str(out, cap, &line);
}

/// Format the `sched:` base flags string for `svc_thread_dump`.
///
/// # Safety
/// `out` must be writable for `cap` bytes.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_hz_thr_fmt_dump_sched_flags(
    runnable: bool,
    sleeping: bool,
    native_wait: c_int,
    pause_req: bool,
    world: bool,
    paused: bool,
    host_work: bool,
    cancel_no_wait: bool,
    out: *mut c_char,
    cap: usize,
) {
    let line = fmt::format_dump_sched_flags(
        runnable,
        sleeping,
        native_wait,
        pause_req,
        world,
        paused,
        host_work,
        cancel_no_wait,
    );
    write_c_str(out, cap, &line);
}

/// Format one history ring entry for `svc_thread_dump`.
///
/// # Safety
/// `out` must be writable for `cap` bytes.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_hz_thr_fmt_dump_hist_item(
    age_ns: u64,
    svc: u16,
    a0: u64,
    a1: u64,
    res: u32,
    dur_ns: u64,
    by: u32,
    nmade: u16,
    out: *mut c_char,
    cap: usize,
) {
    let line = fmt::format_dump_hist_item(age_ns, svc, a0, a1, res, dur_ns, by, nmade);
    write_c_str(out, cap, &line);
}

// ---------- Backtrace & hitch-log writers ----------

type ReadMemCb = Option<unsafe extern "C" fn(u64, *mut u8, usize) -> c_int>;
type ResolveModCb = Option<unsafe extern "C" fn(u64, *mut u64, *mut u64, *mut c_char, usize) -> bool>;
type DlSymCb = Option<unsafe extern "C" fn(u64, *mut c_char, usize) -> bool>;

struct CCallbacks {
    read_mem: ReadMemCb,
    resolve_mod: ResolveModCb,
    dl_sym: DlSymCb,
}

impl dump::DumpEnv for CCallbacks {
    fn read_mem(&self, addr: u64, out: &mut [u8]) -> bool {
        let Some(f) = self.read_mem else {
            return false;
        };
        // SAFETY: caller guarantees `read_mem` returns 0 when all `out.len()` bytes were written.
        unsafe { f(addr, out.as_mut_ptr(), out.len()) == 0 }
    }

    fn resolve_mod(&self, addr: u64) -> Option<dump::ModInfo> {
        let f = self.resolve_mod?;
        let mut base = 0u64;
        let mut text_end = 0u64;
        let mut name = [0u8; 32];
        // SAFETY: caller guarantees callback writes valid NUL-terminated name when returning true.
        let hit = unsafe {
            f(
                addr,
                &mut base,
                &mut text_end,
                name.as_mut_ptr().cast::<c_char>(),
                name.len(),
            )
        };
        if !hit {
            return None;
        }
        let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        Some(dump::ModInfo {
            name: String::from_utf8_lossy(&name[..len]).into_owned(),
            base,
            text_end,
        })
    }

    fn dl_sym(&self, addr: u64) -> Option<String> {
        let f = self.dl_sym?;
        let mut name = [0u8; 160];
        // SAFETY: caller guarantees callback writes valid NUL-terminated text when returning true.
        let hit = unsafe { f(addr, name.as_mut_ptr().cast::<c_char>(), name.len()) };
        if !hit {
            return None;
        }
        let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        Some(String::from_utf8_lossy(&name[..len]).into_owned())
    }
}

fn write_stderr(text: &str) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(text.as_bytes());
}

/// Format and emit a `DM_HITCH_DUMP` thread line to stderr.
///
/// # Safety
/// `regs_x` (10 entries), `pcs` (`npc` entries), `name`, and callbacks must be valid.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_hz_thr_hitch_log(
    handle: u32,
    name: *const c_char,
    prio: c_int,
    core: c_int,
    mask: u64,
    wkind: c_int,
    waddr: u64,
    wkey: u64,
    flags: u32,
    rs: c_int,
    svc: u32,
    lr: u64,
    regs_x: *const u64,
    pcs: *const u64,
    npc: usize,
    resolve_mod: ResolveModCb,
    dl_sym: DlSymCb,
) {
    // SAFETY: caller guarantees valid C string and slices.
    let name_s = unsafe { opt_c_str(name) };
    let mut x = [0u64; 10];
    if !regs_x.is_null() {
        let xs = unsafe { slice::from_raw_parts(regs_x, 10) };
        x.copy_from_slice(xs);
    }
    let pc_slice = if pcs.is_null() || npc == 0 {
        &[][..]
    } else {
        unsafe { slice::from_raw_parts(pcs, npc) }
    };
    let env = CCallbacks {
        read_mem: None,
        resolve_mod,
        dl_sym,
    };
    let line = dump::format_hitch_line(
        &env,
        handle,
        name_s.as_deref().unwrap_or("?"),
        prio,
        core,
        mask,
        wkind,
        waddr,
        wkey,
        (flags & 1) != 0,
        (flags & 2) != 0,
        rs,
        svc,
        lr,
        (flags & 4) != 0,
        (flags & 8) != 0,
        &x,
        pc_slice,
    );
    write_stderr(&line);
}

/// Format and emit a guest thread's registers/memory/stack/backtrace (`thr_bt`) to stderr.
///
/// # Safety
/// `x19_28` (10 entries) and callbacks must be valid.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_hz_thr_dump_guest_bt(
    handle: u32,
    wkind: c_int,
    pc: u64,
    sp: u64,
    fp: u64,
    lr: u64,
    x19_28: *const u64,
    read_mem: ReadMemCb,
    resolve_mod: ResolveModCb,
) {
    let mut x = [0u64; 10];
    if !x19_28.is_null() {
        // SAFETY: caller guarantees `x19_28` holds 10 entries.
        let xs = unsafe { slice::from_raw_parts(x19_28, 10) };
        x.copy_from_slice(xs);
    }
    let env = CCallbacks {
        read_mem,
        resolve_mod,
        dl_sym: None,
    };
    let text = dump::format_guest_bt(&env, handle, wkind, pc, sp, fp, lr, &x);
    write_stderr(&text);
}

/// Format and emit guest stack words pointing into module text (`svc_thread_dump`).
///
/// # Safety
/// `stk_bytes` (`stk_len` bytes), `x19_28` (10 entries), and `resolve_mod` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_dump_guest_stack(
    handle: u32,
    stk_bytes: *const u8,
    stk_len: usize,
    x19_28: *const u64,
    resolve_mod: ResolveModCb,
) {
    let stk = if stk_bytes.is_null() || stk_len == 0 {
        &[][..]
    } else {
        // SAFETY: caller guarantees `stk_bytes` covers `stk_len` bytes.
        unsafe { slice::from_raw_parts(stk_bytes, stk_len) }
    };
    let mut x = [0u64; 10];
    if !x19_28.is_null() {
        // SAFETY: caller guarantees `x19_28` holds 10 entries.
        let xs = unsafe { slice::from_raw_parts(x19_28, 10) };
        x.copy_from_slice(xs);
    }
    let env = CCallbacks {
        read_mem: None,
        resolve_mod,
        dl_sym: None,
    };
    let line = dump::format_guest_stack_words(&env, handle, stk, &x);
    write_stderr(&line);
}

/// Format and emit a host thread backtrace (`svc_thread_dump`) to stderr.
///
/// # Safety
/// `tname` and callbacks must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_thr_dump_host_bt(
    tid: u32,
    tname: *const c_char,
    pc: u64,
    fp: u64,
    read_mem: ReadMemCb,
    resolve_mod: ResolveModCb,
    dl_sym: DlSymCb,
) {
    // SAFETY: caller guarantees valid C string when non-null.
    let name_s = unsafe { opt_c_str(tname) };
    let env = CCallbacks {
        read_mem,
        resolve_mod,
        dl_sym,
    };
    let line = dump::format_host_bt(&env, tid, name_s.as_deref().unwrap_or(""), pc, fp);
    write_stderr(&line);
}
