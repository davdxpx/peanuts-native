// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold startup parsing, validation, relocation math, and AArch64 load-time patching moved from `engine/host/loader.c`.
//!
//! All functions in this module run at module load time or from diagnostics. The C side keeps `mmap`/`mprotect`,
//! `pthread` locks, `g_mod`/`g_loaded`, weak hooks, and the white-box test globals.

pub mod fixups;
pub mod hook_scan;
pub mod nro_manifest;
pub mod reloc;
pub mod text_patch;

use std::ffi::{CStr, c_char, c_int};
use std::slice;

use crate::ue_cvar::PnUeCvar;

/// Copy a Rust message into a C buffer with guaranteed NUL termination.
pub(crate) fn write_c_str(buf: *mut c_char, cap: usize, msg: &str) {
    if buf.is_null() || cap == 0 {
        return;
    }
    let max = cap - 1;
    let bytes = msg.as_bytes();
    let n = bytes.len().min(max);
    // SAFETY: caller guarantees `buf` is writable for `cap` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), n);
        *buf.add(n) = 0;
    }
}

/// FNV-1a 32-bit hash of a NUL-terminated symbol name.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_sym_hash(name: *const c_char) -> u32 {
    if name.is_null() {
        return reloc::sym_hash(&[]);
    }
    // SAFETY: caller guarantees `name` is NUL-terminated.
    let bytes = unsafe { CStr::from_ptr(name).to_bytes() };
    reloc::sym_hash(bytes)
}

/// FNV-1a 64-bit hash of a NUL-terminated symbol name (for `DM_LOADHASH`).
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_sym_hash64(name: *const c_char) -> u64 {
    if name.is_null() {
        return reloc::sym_hash64(&[]);
    }
    // SAFETY: caller guarantees `name` is NUL-terminated.
    let bytes = unsafe { CStr::from_ptr(name).to_bytes() };
    reloc::sym_hash64(bytes)
}

/// Apply `DT_RELR` relative relocations relative to `base` adding `delta` to each slot.
/// Returns the number of slots updated, or `-1` if a bitmap entry precedes any start entry.
///
/// # Safety
/// `base` must point to a mapped module image containing `[relr, relr + relrsz)` and every
/// target slot referenced by the `DT_RELR` stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_relr_apply(
    base: *mut u8,
    relr: u64,
    relrsz: u64,
    delta: u64,
) -> c_int {
    if base.is_null() {
        return -1;
    }
    // SAFETY: caller guarantees the mapped image and DT_RELR entries are valid.
    match unsafe { reloc::relr_apply(base, relr, relrsz, delta) } {
        Some(n) => n as c_int,
        None => -1,
    }
}

/// Return true if a symbol in the `sdk` module matches the private libopus read-only table rule.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_loader_sdk_libopus_match(
    name_first: u8,
    st_info: u8,
    self_addr: u64,
    ro_start: u64,
    data_start: u64,
) -> bool {
    reloc::sdk_libopus_table_match(name_first, st_info, self_addr, ro_start, data_start)
}

/// Parse one line of `<module>.xmod.tsv`.
/// Returns: `0` = skip comment, `1` = `b`, `2` = `bl`, `3` = `ptr`, `-1` = malformed, `-2` = BUILD_ID mismatch.
///
/// # Safety
/// `line` and `build_id` must be valid NUL-terminated strings; `out_off`, `out_toff`, and `out_to` (32 bytes) must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_xmod_parse_line(
    line: *const c_char,
    build_id: *const c_char,
    out_off: *mut u64,
    out_toff: *mut u64,
    out_to: *mut c_char,
) -> c_int {
    if line.is_null() || out_off.is_null() || out_toff.is_null() || out_to.is_null() {
        return -1;
    }
    // SAFETY: caller guarantees valid C strings and output buffers.
    let line_str = match unsafe { CStr::from_ptr(line).to_str() } {
        Ok(s) => s,
        Err(_) => return -1,
    };
    let bid_str = if build_id.is_null() {
        ""
    } else {
        unsafe { CStr::from_ptr(build_id).to_str() }.unwrap_or_default()
    };
    match reloc::parse_xmod_line(line_str, bid_str) {
        Ok(reloc::XmodLine::Skip) => 0,
        Ok(reloc::XmodLine::Row {
            off,
            kind,
            to,
            toff,
        }) => {
            // SAFETY: caller guarantees writable outputs (`out_to` has capacity >= 32).
            unsafe {
                *out_off = off;
                *out_toff = toff;
            }
            write_c_str(out_to, 32, to);
            kind as c_int
        }
        Err(reloc::XmodLineErr::BadRow) => -1,
        Err(reloc::XmodLineErr::BuildMismatch) => -2,
    }
}

/// Check bounds and alignment for an `.xmod.tsv` row (`kind`: 1=`b`, 2=`bl`, 3=`ptr`).
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_loader_xmod_check_bounds(
    kind: c_int,
    off: u64,
    toff: u64,
    src_text_end: u64,
    src_data_end: u64,
    dst_text_end: u64,
    dst_key_page_off: u64,
) -> bool {
    reloc::check_xmod_bounds(
        kind,
        off,
        toff,
        src_text_end,
        src_data_end,
        dst_text_end,
        dst_key_page_off,
    )
}

/// Re-encode an AArch64 `b` or `bl` instruction to reach `to_addr` from `from_addr`.
/// Returns `0` on success, `-1` if `insn` does not match `is_bl`, `-2` if distance exceeds +/-128 MiB.
///
/// # Safety
/// `out_insn` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_xmod_encode_branch(
    insn: u32,
    is_bl: bool,
    from_addr: u64,
    to_addr: u64,
    out_insn: *mut u32,
) -> c_int {
    if out_insn.is_null() {
        return -1;
    }
    match reloc::encode_xmod_branch(insn, is_bl, from_addr, to_addr) {
        Ok(encoded) => {
            // SAFETY: caller guarantees `out_insn` is writable.
            unsafe { *out_insn = encoded };
            0
        }
        Err(code) => code,
    }
}

/// Find NVN2's `nvnDeviceGetInteger` switch inside the `sdk` text segment.
/// Returns true if found, filling `out_table`, `out_cases`, and `out_last`.
///
/// # Safety
/// `text_base` must be readable for `nwords` `u32` words; outputs must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_nvn2_find_switch(
    text_base: *const u32,
    nwords: usize,
    ro_start: usize,
    ro_end: usize,
    out_table: *mut usize,
    out_cases: *mut usize,
    out_last: *mut u32,
) -> bool {
    if text_base.is_null() || out_table.is_null() || out_cases.is_null() || out_last.is_null() {
        return false;
    }
    // SAFETY: caller guarantees `text_base` covers `nwords` words.
    let words = unsafe { slice::from_raw_parts(text_base, nwords) };
    match text_patch::nvn2_find_switch(words, text_base as usize, ro_start, ro_end) {
        Some((tb, cases, last)) => {
            // SAFETY: caller guarantees output pointers are writable.
            unsafe {
                *out_table = tb;
                *out_cases = cases;
                *out_last = last;
            }
            true
        }
        None => false,
    }
}

/// Decode a constant NVN2 switch case (`mov w0, #imm16; b`).
///
/// # Safety
/// `out` must be writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_nvn2_decode_item(
    case_w0: u32,
    case_w1: u32,
    out: *mut c_int,
) -> bool {
    if out.is_null() {
        return false;
    }
    match text_patch::nvn2_decode_item(case_w0, case_w1) {
        Some(v) => {
            // SAFETY: null checked above; caller guarantees valid out pointer.
            unsafe { *out = v };
            true
        }
        None => false,
    }
}

/// Rewrite `RETAB`/`RETAA` returns to `RET` in writable module text.
/// Returns the number of instructions rewritten.
///
/// # Safety
/// `words` must be writable for `nwords` `u32` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_pac_patch_text(words: *mut u32, nwords: usize) -> usize {
    if words.is_null() || nwords == 0 {
        return 0;
    }
    // SAFETY: caller guarantees `words` is writable for `nwords` entries.
    let slice = unsafe { slice::from_raw_parts_mut(words, nwords) };
    text_patch::pac_patch_text(slice)
}

/// Switch `FiberImplByHorizon::Initialize` / `DispatchFiberContext` from APIAKey to APIBKey.
/// Returns true if patched and fills byte offsets `out_init_off` and `out_dispatch_off`.
///
/// # Safety
/// `words` must be writable for `nwords` `u32` words; output pointers must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_fiber_pac_apply(
    words: *mut u32,
    nwords: usize,
    out_init_off: *mut usize,
    out_dispatch_off: *mut usize,
) -> bool {
    if words.is_null() || nwords == 0 || out_init_off.is_null() || out_dispatch_off.is_null() {
        return false;
    }
    // SAFETY: caller guarantees `words` is writable for `nwords` entries.
    let slice = unsafe { slice::from_raw_parts_mut(words, nwords) };
    match text_patch::fiber_pac_apply(slice) {
        Some((i_off, j_off)) => {
            // SAFETY: caller guarantees output pointers are writable.
            unsafe {
                *out_init_off = i_off;
                *out_dispatch_off = j_off;
            }
            true
        }
        None => false,
    }
}

/// Parse `DM_WINDOW_SIZE` (`NULL`, `""`, or `"original"` -> `0`; valid `<w>x<h>` -> `1`; invalid -> `-1`).
///
/// # Safety
/// `spec` may be null or a valid NUL-terminated string; `out_w` and `out_h` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_window_parse_size(
    spec: *const c_char,
    out_w: *mut u32,
    out_h: *mut u32,
) -> c_int {
    if out_w.is_null() || out_h.is_null() {
        return -1;
    }
    let s = if spec.is_null() {
        None
    } else {
        // SAFETY: caller guarantees valid C string when non-null.
        match unsafe { CStr::from_ptr(spec).to_str() } {
            Ok(s) => Some(s),
            Err(_) => return -1,
        }
    };
    match text_patch::window_parse_size(s) {
        text_patch::WindowSpec::Original => 0,
        text_patch::WindowSpec::Size(w, h) => {
            // SAFETY: caller guarantees output pointers are writable.
            unsafe {
                *out_w = w;
                *out_h = h;
            }
            1
        }
        text_patch::WindowSpec::Invalid => -1,
    }
}

/// Validate and patch the pair of `movz w0, #imm; ret` window-size functions.
/// Returns `0` on success, or non-zero with a formatted diagnostic written into `err`.
///
/// # Safety
/// `base` must be writable for `text_end` bytes; `out_old` (2 `u32`s) and `err` (`err_cap` bytes) must be writable.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_hz_loader_window_patch_pair(
    base: *mut u8,
    text_end: u64,
    wfn: u64,
    hfn: u64,
    w: u32,
    h: u32,
    out_old: *mut u32,
    err: *mut c_char,
    err_cap: usize,
) -> c_int {
    if base.is_null() || out_old.is_null() {
        write_c_str(err, err_cap, "[RED] window_fn: null argument");
        return -1;
    }
    let nwords = (text_end / 4) as usize;
    // SAFETY: caller guarantees `base` is writable for `text_end` bytes and 4-byte aligned.
    let words = unsafe { slice::from_raw_parts_mut(base.cast::<u32>(), nwords) };
    let res = text_patch::window_patch_pair(words, text_end, wfn, hfn, w, h);
    if let Some(msg) = res.error_message(wfn, hfn) {
        write_c_str(err, err_cap, &msg);
        return -1;
    }
    if let text_patch::WindowPatchResult::Patched { old_w, old_h } = res {
        // SAFETY: caller guarantees 2 `u32` slots in `out_old`.
        unsafe {
            *out_old = old_w;
            *out_old.add(1) = old_h;
        }
    }
    0
}

/// Read, parse, and validate `<dir>/<name>.fixups.tsv`.
/// Returns `0` on success, `-1` on invalid contents/layout (message written to `err`), `-2` if opening failed.
///
/// Output buffers:
/// - `out_u64`: `fixups::U64_COUNT` (21) entries
/// - `out_meta`: `fixups::META_COUNT` (7) entries (`K18..KGATE`, `ue_malloc_slot`, `fps_target_field`, `n_ue_cvar`)
/// - `out_build_id`: 33 bytes (NUL-terminated)
/// - `out_cvars`: 8 `PnUeCvar` entries
///
/// # Safety
/// All pointers must be valid and sized as documented above.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_hz_loader_read_fixups(
    path: *const c_char,
    plat_android: bool,
    out_u64: *mut u64,
    out_meta: *mut u32,
    out_build_id: *mut c_char,
    out_cvars: *mut PnUeCvar,
    err: *mut c_char,
    err_cap: usize,
) -> c_int {
    if path.is_null()
        || out_u64.is_null()
        || out_meta.is_null()
        || out_build_id.is_null()
        || out_cvars.is_null()
    {
        write_c_str(err, err_cap, "null argument");
        return -1;
    }
    // SAFETY: caller guarantees `path` is a valid C string.
    let path_str = match unsafe { CStr::from_ptr(path).to_str() } {
        Ok(s) => s,
        Err(_) => {
            write_c_str(err, err_cap, "invalid UTF-8 path");
            return -2;
        }
    };
    let text = match std::fs::read_to_string(path_str) {
        Ok(t) => t,
        Err(_) => {
            write_c_str(err, err_cap, &format!("open {path_str}"));
            return -2;
        }
    };
    match fixups::parse_and_validate(path_str, &text, plat_android) {
        Ok(fx) => {
            // SAFETY: caller guarantees exact buffer capacities.
            unsafe {
                std::ptr::copy_nonoverlapping(fx.u64s.as_ptr(), out_u64, fixups::U64_COUNT);
                std::ptr::copy_nonoverlapping(fx.meta.as_ptr(), out_meta, fixups::META_COUNT);
                std::ptr::copy_nonoverlapping(
                    fx.build_id.as_ptr().cast::<c_char>(),
                    out_build_id,
                    33,
                );
                std::ptr::copy_nonoverlapping(fx.cvars.as_ptr(), out_cvars, fx.cvar_count());
            }
            0
        }
        Err(msg) => {
            write_c_str(err, err_cap, &msg);
            -1
        }
    }
}

/// Parse one row of `nro.tsv`.
/// Returns: `0` = skip (comment/empty), `1` = module row, `2` = refused row (`out_flags & 1` = EOS SDK), `-1` = malformed.
///
/// # Safety
/// `line` must be a valid NUL-terminated C string; `out_name` must hold 16 bytes; `out_sha` must hold 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_nro_parse_row(
    line: *const c_char,
    out_name: *mut c_char,
    out_sha: *mut u8,
    out_size: *mut u32,
    out_flags: *mut u32,
) -> c_int {
    if line.is_null()
        || out_name.is_null()
        || out_sha.is_null()
        || out_size.is_null()
        || out_flags.is_null()
    {
        return -1;
    }
    // SAFETY: caller guarantees `line` is a valid C string.
    let s = match unsafe { CStr::from_ptr(line).to_str() } {
        Ok(s) => s,
        Err(_) => return -1,
    };
    match nro_manifest::parse_nro_row(s) {
        Ok(nro_manifest::NroRow::Skip) => 0,
        Ok(nro_manifest::NroRow::Module { name, sha256, size }) => {
            write_c_str(out_name, 16, name);
            // SAFETY: caller guarantees output capacities.
            unsafe {
                std::ptr::copy_nonoverlapping(sha256.as_ptr(), out_sha, 32);
                *out_size = size;
                *out_flags = 0;
            }
            1
        }
        Ok(nro_manifest::NroRow::Refused { sha256, is_eos }) => {
            write_c_str(out_name, 16, "refused");
            // SAFETY: caller guarantees output capacities.
            unsafe {
                std::ptr::copy_nonoverlapping(sha256.as_ptr(), out_sha, 32);
                *out_size = 0;
                *out_flags = u32::from(is_eos);
            }
            2
        }
        Err(()) => -1,
    }
}

/// Return true if `bytes` contains `exl::` or `exlaunch` (ASCII case-insensitive).
///
/// # Safety
/// `bytes` must be readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_has_exlaunch_marker(bytes: *const u8, len: usize) -> bool {
    if bytes.is_null() || len == 0 {
        return false;
    }
    // SAFETY: caller guarantees `bytes` is readable for `len` bytes.
    let slice = unsafe { slice::from_raw_parts(bytes, len) };
    hook_scan::has_exlaunch_marker(slice)
}

/// Read `<path>` (`game.tsv`) and check whether its `modules` row names `name`.
/// Returns `1` if present, `0` if absent, `-1` if the file or row is missing.
///
/// # Safety
/// `path` and `name` must be valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_loader_profile_has_module(
    path: *const c_char,
    name: *const c_char,
) -> c_int {
    if path.is_null() || name.is_null() {
        return -1;
    }
    // SAFETY: caller guarantees valid C strings.
    let path_str = match unsafe { CStr::from_ptr(path).to_str() } {
        Ok(s) => s,
        Err(_) => return -1,
    };
    let name_str = match unsafe { CStr::from_ptr(name).to_str() } {
        Ok(s) => s,
        Err(_) => return -1,
    };
    let text = match std::fs::read_to_string(path_str) {
        Ok(t) => t,
        Err(_) => return -1,
    };
    hook_scan::profile_has_module(&text, name_str)
}
