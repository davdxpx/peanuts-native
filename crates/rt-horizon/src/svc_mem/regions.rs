// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! SDK `VammManager` address-region tracking, `StandardAllocator` / Unreal engine
//! region caps, and background `DM_REGIONS` / `DM_ALIAS_WINDOWS` reporters.

use std::cell::RefCell;
use std::ffi::{CStr, c_char};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::bitmap::{bits_set_slice, bits_span_slice};
use super::tables::{PnRegionSpan, alias_room_slice, pn_hz_svc_is_pow10};

/// Callback used by background diagnostic threads to lock/unlock `g_map_lock`.
pub type PnSvcLockFn = Option<extern "C" fn()>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct RegionEntry {
    off: u64,
    size: u64,
    via: u64,
    who: String,
}

#[derive(Default)]
struct RegionTable {
    entries: Vec<RegionEntry>,
}

impl RegionTable {
    fn record(&mut self, off: u64, size: u64, via: u64, who: String) {
        self.entries.push(RegionEntry {
            off,
            size,
            via,
            who,
        });
    }

    fn remove(&mut self, off: u64) -> bool {
        if let Some(pos) = self.entries.iter().position(|r| r.off == off) {
            self.entries.swap_remove(pos);
            true
        } else {
            false
        }
    }

    fn alias_room(&self, alias_cap: u64) -> u64 {
        let spans: Vec<PnRegionSpan> = self
            .entries
            .iter()
            .map(|r| PnRegionSpan {
                off: r.off,
                size: r.size,
            })
            .collect();
        alias_room_slice(&spans, alias_cap)
    }

    fn snapshot(&self) -> Vec<RegionEntry> {
        self.entries.clone()
    }
}

#[derive(Default)]
struct PendingRegion {
    size: u64,
    via: u64,
    who: String,
    pending: bool,
}

static REGIONS: OnceLock<Mutex<RegionTable>> = OnceLock::new();
static REFUSED_COUNT: AtomicU64 = AtomicU64::new(0);
static OOM_ONCE: AtomicBool = AtomicBool::new(false);

thread_local! {
    static PENDING_RGN: RefCell<PendingRegion> = RefCell::new(PendingRegion::default());
}

fn regions() -> &'static Mutex<RegionTable> {
    REGIONS.get_or_init(|| Mutex::new(RegionTable::default()))
}

fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    let keep = bytes.len().min(39);
    String::from_utf8_lossy(&bytes[..keep]).into_owned()
}

/// Format a `DM_REGIONS` table row.
fn format_region_row(
    entry: &RegionEntry,
    alias_cap: u64,
    hpg: u64,
    mapped_pages: u64,
    first_exposed: i64,
    last_exposed: i64,
) -> String {
    let lo = entry.off;
    let fo = if first_exposed >= 0 {
        let start = (first_exposed as u64).saturating_mul(hpg);
        let rel = start.saturating_sub(lo);
        format!("{rel:#x}")
    } else {
        "-".to_owned()
    };
    let lo2 = if first_exposed >= 0 {
        let end = ((last_exposed + 1) as u64).saturating_mul(hpg);
        let rel = end.saturating_sub(lo);
        format!("{rel:#x}")
    } else {
        "-".to_owned()
    };
    let _ = alias_cap;
    format!(
        "{:#x}\t{:#x}\t{}\t{:#x}\t{}\t{}\t{:#x}",
        entry.off,
        entry.size,
        entry.who,
        mapped_pages.saturating_mul(4096),
        fo,
        lo2,
        entry.via,
    )
}

/// Compute the capped size for `StandardAllocator::Initialize(nullptr, req)`.
/// Returns `req` unchanged when no cap applies.
pub fn stdalloc_cap(req: u64, profile_cap: u64, room: u64) -> (u64, bool) {
    let cap = if profile_cap != 0 { profile_cap } else { room };
    if cap == 0 || req <= cap {
        (req, false)
    } else {
        (cap, true)
    }
}

/// Compute the capped size for Unreal Engine's engine address region.
/// Returns `0` when unchanged.
pub fn ue_region_cap(req: u64, room: u64) -> u64 {
    if room == 0 || req <= room { 0 } else { room }
}

/// # Safety
/// `who` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_region_ask(size: u64, who: *const c_char, via: u64) {
    let who_s = cstr_to_string(who);
    PENDING_RGN.with(|cell| {
        let mut p = cell.borrow_mut();
        if p.pending {
            let n = REFUSED_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
            if pn_hz_svc_is_pow10(n) {
                eprintln!(
                    "[dm] [mem] address region refused (inferred): {:.2} GB asked, returning to {}, via sdk+{:#x}; {} refused so far",
                    p.size as f64 / 1_073_741_824.0,
                    p.who,
                    p.via,
                    n,
                );
            }
        }
        p.size = size;
        p.via = via;
        p.who = who_s;
        p.pending = true;
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_region_got(addr: u64, alias_base: u64, alias_cap: u64) {
    let (size, via, who) = PENDING_RGN.with(|cell| {
        let mut p = cell.borrow_mut();
        p.pending = false;
        (p.size, p.via, std::mem::take(&mut p.who))
    });
    if addr < alias_base || addr - alias_base >= alias_cap {
        return;
    }
    let off = addr - alias_base;
    if let Ok(mut tbl) = regions().lock() {
        tbl.record(off, size, via, who.clone());
    } else if !OOM_ONCE.swap(true, Ordering::Relaxed) {
        eprintln!("[dm] [RED] address region table lock poisoned; later regions are not recorded");
    }
    if size >= 0x1000_0000 {
        eprintln!(
            "[dm] [mem] address region {:.2} GB at alias +{:.2} GB, returning to {}",
            size as f64 / 1_073_741_824.0,
            off as f64 / 1_073_741_824.0,
            who,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_region_free(addr: u64, alias_base: u64) {
    let off = addr.wrapping_sub(alias_base);
    if let Ok(mut tbl) = regions().lock() {
        tbl.remove(off);
    }
}

/// # Safety
/// `who` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_stdalloc_init(
    req: u64,
    profile_cap: u64,
    alias_cap: u64,
    who: *const c_char,
) -> u64 {
    let room = if profile_cap != 0 {
        0
    } else {
        regions()
            .lock()
            .map(|tbl| tbl.alias_room(alias_cap))
            .unwrap_or(0)
    };
    let (chosen, capped) = stdalloc_cap(req, profile_cap, room);
    if capped {
        let who_s = cstr_to_string(who);
        let src = if profile_cap != 0 {
            "the profile's stdalloc_cap"
        } else {
            "what the alias region has room for (the profile key stdalloc_cap sets it)"
        };
        eprintln!(
            "[dm] [mem] StandardAllocator::Initialize(nullptr, {:.2} GB) returning to {}: {:.2} GB of address space, {}",
            req as f64 / 1_073_741_824.0,
            who_s,
            chosen as f64 / 1_073_741_824.0,
            src,
        );
    }
    chosen
}

#[unsafe(no_mangle)]
pub extern "C" fn pn_hz_svc_ue_region(req: u64, alias_cap: u64) -> u64 {
    let room = regions()
        .lock()
        .map(|tbl| tbl.alias_room(alias_cap))
        .unwrap_or(0);
    let cap = ue_region_cap(req, room);
    if cap != 0 {
        eprintln!(
            "[dm] [mem] Unreal's engine region: {:.2} GB asked, {:.2} GB of address space, what the alias region has room for",
            req as f64 / 1_073_741_824.0,
            cap as f64 / 1_073_741_824.0,
        );
    }
    cap
}

/// Start the `DM_ALIAS_WINDOWS` diagnostic reporter thread.
///
/// # Safety
/// `alias_bits` must remain valid for the process lifetime and cover `alias_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_start_alias_windows(
    window_mb: u64,
    alias_base: u64,
    alias_cap: u64,
    alias_bits: *const u64,
    lock_fn: PnSvcLockFn,
    unlock_fn: PnSvcLockFn,
) {
    if window_mb == 0 || alias_bits.is_null() {
        return;
    }
    let bits_addr = alias_bits as usize;
    let _ = std::thread::Builder::new()
        .name("alias-windows".to_owned())
        .spawn(move || {
            let win = window_mb << 20;
            let a0 = alias_base;
            let a1 = a0.saturating_add(alias_cap);
            let words = super::bitmap::atomic_words_len(alias_cap);
            loop {
                std::thread::sleep(Duration::from_secs(30));
                let mut parts = String::new();
                let mut tot = 0u64;
                if let Some(lock) = lock_fn {
                    lock();
                }
                let slice = unsafe {
                    std::slice::from_raw_parts(
                        (bits_addr as *const u64).cast::<AtomicU64>(),
                        words,
                    )
                };
                let start = a0 & !(win - 1);
                let mut w = start;
                while w < a1 && parts.len() < 8000 {
                    let lo = w.saturating_sub(a0) >> 12;
                    let hi = w.saturating_add(win).min(a1).saturating_sub(a0) >> 12;
                    let n = bits_set_slice(slice, lo, hi);
                    if n != 0 {
                        parts.push_str(&format!(
                            " +{:#x}:{:.1}",
                            w - start,
                            (n * 4096) as f64 / 1_048_576.0,
                        ));
                        tot += n;
                    }
                    w = w.saturating_add(win);
                }
                if let Some(unlock) = unlock_fn {
                    unlock();
                }
                eprintln!(
                    "[dm] [mem] alias windows of {} MB (window offset:MB mapped), {:.1} MB in all:{}",
                    window_mb,
                    (tot * 4096) as f64 / 1_048_576.0,
                    parts,
                );
            }
        });
}

/// Start the `DM_REGIONS` live region table writer thread.
///
/// # Safety
/// `path` must be a valid NUL-terminated string. `alias_bits` and `alias_exposed`
/// must remain valid for the process lifetime and cover `alias_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_svc_start_regions_thread(
    path: *const c_char,
    alias_cap: u64,
    host_pg: u64,
    alias_bits: *const u64,
    alias_exposed: *const u64,
    lock_fn: PnSvcLockFn,
    unlock_fn: PnSvcLockFn,
) {
    if path.is_null() || host_pg == 0 || alias_bits.is_null() || alias_exposed.is_null() {
        return;
    }
    let out_path = unsafe { CStr::from_ptr(path) }
        .to_string_lossy()
        .into_owned();
    let tmp_path = format!("{out_path}.partial");
    let bits_addr = alias_bits as usize;
    let exp_addr = alias_exposed as usize;
    let _ = std::thread::Builder::new()
        .name("regions".to_owned())
        .spawn(move || {
            let b_words = super::bitmap::atomic_words_len(alias_cap);
            let e_words = (alias_cap / host_pg / 64 + 1) as usize;
            loop {
                if let Ok(file) = File::create(&tmp_path) {
                    let mut w = BufWriter::new(file);
                    let _ = writeln!(
                        w,
                        "# alias region {alias_cap:#x}; offset\tsize\treturns to\tmapped\tfirst opened\tend of the last opened (region-relative; - = none)\tvia (sdk offset)"
                    );
                    let snap = regions()
                        .lock()
                        .map(|tbl| tbl.snapshot())
                        .unwrap_or_default();
                    if let Some(lock) = lock_fn {
                        lock();
                    }
                    let bits = unsafe {
                        std::slice::from_raw_parts(
                            (bits_addr as *const u64).cast::<AtomicU64>(),
                            b_words,
                        )
                    };
                    let exposed =
                        unsafe { std::slice::from_raw_parts(exp_addr as *const u64, e_words) };
                    for entry in &snap {
                        let lo = entry.off;
                        let hi = lo.saturating_add(entry.size).min(alias_cap);
                        let mapped = bits_set_slice(bits, lo >> 12, hi >> 12);
                        let span =
                            bits_span_slice(exposed, lo / host_pg, hi.div_ceil(host_pg));
                        let line = format_region_row(
                            entry,
                            alias_cap,
                            host_pg,
                            mapped,
                            span.first,
                            span.last,
                        );
                        let _ = writeln!(w, "{line}");
                    }
                    if let Some(unlock) = unlock_fn {
                        unlock();
                    }
                    let _ = w.flush();
                    drop(w);
                    let _ = std::fs::rename(&tmp_path, &out_path);
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_table_record_remove_and_room() {
        let mut tbl = RegionTable::default();
        tbl.record(0x1000_0000, 0x2000_0000, 0x1234, "main+0x40".to_owned());
        assert_eq!(tbl.alias_room(0x8000_0000), 0x4000_0000);
        assert!(tbl.remove(0x1000_0000));
        assert!(!tbl.remove(0x1000_0000));
        // Only node reach (0x3e00000) + reserve (0x10000000) remain.
        assert_eq!(tbl.alias_room(0x8000_0000), 0x6c00_0000);
    }

    #[test]
    fn stdalloc_and_ue_caps() {
        assert_eq!(
            stdalloc_cap(0x3_0000_0000, 0x1_0000_0000, 0x8000_0000),
            (0x1_0000_0000, true)
        );
        assert_eq!(
            stdalloc_cap(0x4000_0000, 0, 0x8000_0000),
            (0x4000_0000, false)
        );
        assert_eq!(stdalloc_cap(0x3_0000_0000, 0, 0), (0x3_0000_0000, false));
        assert_eq!(ue_region_cap(0x4_0000_0000, 0x8000_0000), 0x8000_0000);
        assert_eq!(ue_region_cap(0x4000_0000, 0x8000_0000), 0);
    }

    #[test]
    fn format_region_row_handles_exposed_and_unexposed() {
        let e = RegionEntry {
            off: 0x4000_0000,
            size: 0x1000_0000,
            via: 0xabc,
            who: "main+0x10".to_owned(),
        };
        assert_eq!(
            format_region_row(&e, 0x8000_0000, 0x1000, 4, -1, -1),
            "0x40000000\t0x10000000\tmain+0x10\t0x4000\t-\t-\t0xabc"
        );
        assert_eq!(
            format_region_row(&e, 0x8000_0000, 0x1000, 4, 0x40001, 0x40004),
            "0x40000000\t0x10000000\tmain+0x10\t0x4000\t0x1000\t0x5000\t0xabc"
        );
    }
}
