// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Hook-module writable code view table (`svcMapProcessMemory` / `svcUnmapProcessMemory`)
//! and `svc_hook_views_check` snapshot coordination for `hle_svc.c`.

use std::ffi::c_char;
use std::sync::{Mutex, OnceLock};

use super::layout::{PnAddrRange, PnModuleSpan, pn_hz_svc_view_place, view_hits_live_slice};
use super::tables::{PnMapEntry, PnPmapSpan, map_find_slice, pn_hz_svc_pmap_overlap};
use crate::hook_guard::pn_hz_hook_guard;

/// Maximum concurrent writable code views.
pub const PN_SVC_MAX_PMAP: usize = 64;

/// Callback returning `module_t.text_end` for the module containing `src`, or `0` if none.
pub type PnSvcModTextEndFn = Option<extern "C" fn(src: u64) -> u64>;

struct ViewEntry {
    dst: u64,
    size: u64,
    src: u64,
    before: Option<Vec<u8>>,
}

#[derive(Default)]
struct ViewTable {
    entries: Vec<ViewEntry>,
}

impl ViewTable {
    fn find(&self, addr: u64, size: u64) -> i32 {
        for (i, v) in self.entries.iter().enumerate() {
            if addr < v.dst + v.size && v.dst < addr + size {
                return (i + 1) as i32;
            }
        }
        0
    }

    fn find_exact(&self, dst: u64, size: u64, src: u64) -> Option<usize> {
        self.entries
            .iter()
            .position(|v| v.dst == dst && v.size == size && v.src == src)
    }

    fn spans(&self) -> Vec<PnPmapSpan> {
        self.entries
            .iter()
            .map(|v| PnPmapSpan {
                dst: v.dst,
                size: v.size,
            })
            .collect()
    }

    fn add(&mut self, dst: u64, size: u64, src: u64, before: Option<Vec<u8>>) -> i32 {
        self.entries.push(ViewEntry {
            dst,
            size,
            src,
            before,
        });
        self.entries.len() as i32
    }

    fn remove_at(&mut self, idx: usize) -> (ViewEntry, i32) {
        let removed = self.entries.swap_remove(idx);
        (removed, self.entries.len() as i32)
    }
}

static VIEWS: OnceLock<Mutex<ViewTable>> = OnceLock::new();

fn views() -> &'static Mutex<ViewTable> {
    VIEWS.get_or_init(|| Mutex::new(ViewTable::default()))
}

/// Access live view destination spans while `g_map_lock` is held.
pub(crate) fn current_spans() -> Vec<PnPmapSpan> {
    views().lock().map(|tbl| tbl.spans()).unwrap_or_default()
}

/// Return the destination `[base, size)` of live code view `idx` (0-based), or zeros.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_view_range(idx: usize) -> PnAddrRange {
    views()
        .lock()
        .ok()
        .and_then(|tbl| {
            tbl.entries.get(idx).map(|v| PnAddrRange {
                base: v.dst,
                size: v.size,
            })
        })
        .unwrap_or(PnAddrRange { base: 0, size: 0 })
}

/// Validate destination placement, overlap, view limit, and host page alignment for
/// `svcMapProcessMemory`. Logs refusal reasons and returns `0` when mapping may proceed.
///
/// # Safety
/// `maps` and `mods` must cover their declared lengths; `mod_name` must be null or NUL-terminated.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_view_check_map(
    as_base: u64,
    alias_base: u64,
    alias_cap: u64,
    heap_base: u64,
    heap_cap: u64,
    stack_base: u64,
    stack_cap: u64,
    rtld: u64,
    rtld_size: u64,
    maps: *const PnMapEntry,
    nmap: usize,
    mods: *const PnModuleSpan,
    nmod: usize,
    dst: u64,
    src: u64,
    size: u64,
    host_pg: u64,
    mod_name: *const c_char,
    src_off: u64,
) -> u32 {
    let name = if mod_name.is_null() {
        ""
    } else {
        unsafe { std::ffi::CStr::from_ptr(mod_name) }
            .to_str()
            .unwrap_or("")
    };
    if !pn_hz_svc_view_place(
        as_base, alias_base, alias_cap, heap_base, stack_base, stack_cap, dst, size,
    ) {
        eprintln!(
            "[dm] [RED] MapProcessMemory {dst:#x}, {name}+{src_off:#x} +{size:#x} refused (0xdc01)"
        );
        return 0xdc01;
    }
    let map_slice = if nmap == 0 || maps.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(maps, nmap) }
    };
    if map_find_slice(map_slice, dst, size) != 0 || pn_hz_svc_pmap_find_live(dst, size) != 0 {
        eprintln!(
            "[dm] [RED] MapProcessMemory {dst:#x}, {name}+{src_off:#x} +{size:#x} refused (0xd401)"
        );
        return 0xd401;
    }
    let mod_slice = if nmod == 0 || mods.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(mods, nmod) }
    };
    if view_hits_live_slice(heap_base, heap_cap, rtld, rtld_size, mod_slice, dst, size) {
        eprintln!(
            "[dm] [RED] MapProcessMemory {dst:#x}, {name}+{src_off:#x} +{size:#x} refused (0xd401): the destination overlaps the guest heap, a module or the stand-in rtld"
        );
        return 0xd401;
    }
    if views()
        .lock()
        .map(|t| t.entries.len())
        .unwrap_or(PN_SVC_MAX_PMAP)
        >= PN_SVC_MAX_PMAP
    {
        eprintln!(
            "[dm] [RED] MapProcessMemory {dst:#x}, {name}+{src_off:#x} +{size:#x} refused (0xce01): {PN_SVC_MAX_PMAP} views already"
        );
        return 0xce01;
    }
    if ((dst | src | size) & (host_pg - 1)) != 0 {
        eprintln!(
            "[dm] [RED] MapProcessMemory {dst:#x}, {name}+{src_off:#x} +{size:#x} refused (0xd401): host pages are {host_pg:#x} bytes and exlaunch's 4 KiB views cannot be mapped: hook modules need a 4 KiB-page device"
        );
        return 0xd401;
    }
    0
}

/// Find the 1-based index of the first live code view overlapping `[addr, addr + size)`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_pmap_find_live(addr: u64, size: u64) -> i32 {
    views().lock().map(|tbl| tbl.find(addr, size)).unwrap_or(0)
}

/// Register a newly mapped writable code view. When `is_main` is true and
/// `src_off < text_end`, copies the original text bytes for hook-guard comparison.
/// Returns the new view count, or `-1` if the table is full.
///
/// # Safety
/// When `is_main` is true and `src_off < text_end`, `src` must be readable for
/// `min(text_end - src_off, size)` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_view_add(
    dst: u64,
    size: u64,
    src: u64,
    src_off: u64,
    text_end: u64,
    is_main: bool,
) -> i32 {
    let before = if is_main && src_off < text_end {
        let blen = (text_end - src_off).min(size) as usize;
        let slice = unsafe { std::slice::from_raw_parts(src as *const u8, blen) };
        Some(slice.to_vec())
    } else {
        None
    };
    let Ok(mut tbl) = views().lock() else {
        return -1;
    };
    if tbl.entries.len() >= PN_SVC_MAX_PMAP {
        return -1;
    }
    tbl.add(dst, size, src, before)
}

/// Remove a matching code view, running the hook guard and updating overlapping
/// snapshots of main's text. Returns the new view count, or `-1` if no exact match exists.
///
/// # Safety
/// `main_dir` and `main_build` must be null or NUL-terminated. `dst`, `src`, and
/// overlapping live views must remain readable for the guarded length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_view_remove(
    dst: u64,
    size: u64,
    src: u64,
    main_dir: *const c_char,
    main_build: *const c_char,
    mod_base: u64,
    text_end: u64,
) -> i32 {
    let Ok(mut tbl) = views().lock() else {
        return -1;
    };
    let Some(idx) = tbl.find_exact(dst, size, src) else {
        return -1;
    };
    let (removed, remaining) = tbl.remove_at(idx);
    if let Some(ref before) = removed.before {
        let off = src.saturating_sub(mod_base);
        unsafe {
            pn_hz_hook_guard(
                main_dir,
                main_build,
                text_end,
                off,
                dst as *mut u8,
                before.as_ptr(),
                before.len(),
            );
        }
        for other in &mut tbl.entries {
            if let Some(ref mut ob) = other.before {
                let ov =
                    pn_hz_svc_pmap_overlap(src, before.len() as u64, other.src, ob.len() as u64);
                if ov.len != 0 {
                    let dst_off = (ov.start - other.src) as usize;
                    let len = ov.len as usize;
                    let live = unsafe { std::slice::from_raw_parts(ov.start as *const u8, len) };
                    ob[dst_off..dst_off + len].copy_from_slice(live);
                }
            }
        }
    }
    remaining
}

/// Run the hook guard across every live view of main's text and refresh each snapshot.
///
/// # Safety
/// `main_dir` and `main_build` must be null or NUL-terminated. `g_map_lock` must be held.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_view_check_all(
    main_dir: *const c_char,
    main_build: *const c_char,
    mod_base_fn: PnSvcModTextEndFn,
    text_end_fn: PnSvcModTextEndFn,
) {
    let (Some(base_of), Some(text_end_of)) = (mod_base_fn, text_end_fn) else {
        return;
    };
    let Ok(mut tbl) = views().lock() else {
        return;
    };
    for v in &mut tbl.entries {
        if let Some(ref mut before) = v.before {
            let mbase = base_of(v.src);
            let text_end = text_end_of(v.src);
            if mbase == 0 && text_end == 0 {
                continue;
            }
            let off = v.src.saturating_sub(mbase);
            unsafe {
                pn_hz_hook_guard(
                    main_dir,
                    main_build,
                    text_end,
                    off,
                    v.dst as *mut u8,
                    before.as_ptr(),
                    before.len(),
                );
            }
            let live = unsafe { std::slice::from_raw_parts(v.dst as *const u8, before.len()) };
            before.copy_from_slice(live);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_table_tracks_overlap_and_exact_removal() {
        let mut tbl = ViewTable::default();
        assert_eq!(
            tbl.add(0x1000_0000, 0x4000, 0x2000_0000, Some(vec![1, 2, 3, 4])),
            1
        );
        assert_eq!(tbl.find(0x1000_2000, 0x1000), 1);
        assert_eq!(tbl.find(0x1000_4000, 0x1000), 0);
        assert_eq!(tbl.find_exact(0x1000_0000, 0x4000, 0x2000_1000), None);
        assert_eq!(tbl.find_exact(0x1000_0000, 0x4000, 0x2000_0000), Some(0));
        let spans = tbl.spans();
        assert_eq!(
            spans,
            vec![PnPmapSpan {
                dst: 0x1000_0000,
                size: 0x4000
            }]
        );
        let (_removed, left) = tbl.remove_at(0);
        assert_eq!(left, 0);
        assert_eq!(tbl.find(0x1000_0000, 0x1000), 0);
    }
}
