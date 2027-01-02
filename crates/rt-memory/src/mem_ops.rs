// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold runtime orchestration helpers moved from `engine/gfx/vk_android/vka_mem.c` (Wave 2):
//! - Generation-keyed `vka_mem_chunks` cache and walk (`ChunksCache`, `pn_mem_chunks_get`).
//! - Placement step threshold and cumulative wait counters (`PlaceStats`, `pn_mem_place_account`).
//! - Background `/proc/self/maps` tick state and segment snapshot buffers (`MapsTickState`).
//! - `vka_mem_release` hole-log batch emitter (`PnMemRelHole`, `pn_mem_rel_log_holes`).
//! - `compact` hole backup/restore copy helpers (`pn_mem_compact_save_holes`,
//!   `pn_mem_compact_restore_holes`, `pn_mem_compact_holes_log`).
//! - `vka_mem_join_due` targeted cross-pool and contiguous-segment drain loops.
//!
//! `CHUNKS_CACHE`, `PLACE_PH`, and `MAPS_HIST_CTX` are strict leaf mutexes (no callbacks run while
//! holding them). `MAPS_TICK` serializes the single background `vk-maps` tick thread, so its
//! callbacks (`snapshot_segs`, `compact_seg`, `mono_ns`, `log_cb`) must not re-enter
//! [`pn_mem_mb_tick_step`].

use crate::guest::{PnChunksExport, PnMemRange};
use crate::prot_runs::PnMemProtRun;
use core::ffi::{c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;

fn emit_log(
    cb: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
    ctx: *mut c_void,
    lvl: i32,
    msg: &str,
) {
    if let Some(f) = cb {
        if let Ok(cs) = std::ffi::CString::new(msg) {
            f(ctx, lvl, cs.as_ptr());
        }
    }
}

// ---------- vka_mem_chunks generation-keyed cache & walk ----------

/// Host callbacks used by [`pn_mem_chunks_get`] on a cache miss.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PnChunksHost {
    pub ctx: *mut c_void,
    pub sparse_has: Option<extern "C" fn(*mut c_void) -> bool>,
    pub sparse_runs: Option<extern "C" fn(*mut c_void, *mut u64, *mut u64, *mut u64, i32) -> i32>,
    pub export_locked: Option<
        extern "C" fn(
            *mut c_void,
            *const u64,
            *const u64,
            *const u64,
            i32,
            *mut u64,
            *mut u64,
            *mut u64,
            i32,
            *mut PnChunksExport,
        ) -> i32,
    >,
    pub shadow_read_all: Option<extern "C" fn(*mut c_void)>,
    pub log: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
}

struct ChunksCache {
    sg: u64,
    sp: u64,
    max: i32,
    n: i32,
    data: Vec<u64>,
}

impl ChunksCache {
    const fn new() -> Self {
        Self {
            sg: 0,
            sp: 0,
            max: -1,
            n: 0,
            data: Vec::new(),
        }
    }

    fn matches(&self, max: i32, sg: u64, sp: u64) -> bool {
        self.max == max && self.sg == sg && self.sp == sp
    }

    fn store(&mut self, max: i32, sg: u64, sp: u64, lo: &[u64], hi: &[u64], bda: &[u64]) {
        let k = lo.len();
        let need = match k.checked_mul(3) {
            Some(v) => v,
            None => {
                self.max = -1;
                return;
            }
        };
        if self.data.len() < need {
            if self.data.try_reserve(need - self.data.len()).is_err() {
                self.max = -1;
                return;
            }
            self.data.resize(need, 0);
        }
        if k > 0 {
            self.data[..k].copy_from_slice(lo);
            self.data[k..2 * k].copy_from_slice(hi);
            self.data[2 * k..3 * k].copy_from_slice(bda);
        }
        self.sg = sg;
        self.sp = sp;
        self.max = max;
        self.n = k as i32;
    }
}

static CHUNKS_CACHE: Mutex<ChunksCache> = Mutex::new(ChunksCache::new());
static CHUNKS_VIRT_LOGGED: AtomicBool = AtomicBool::new(false);
static CHUNKS_TRUNC_LOGGED: AtomicBool = AtomicBool::new(false);

/// Returns placed segments (and placed virtual-pool runs) in address order, cached per
/// `(sg, sp, max)` generation pair.
///
/// # Safety
/// `host` must be valid; `lo`, `hi`, and `bda` must be writable for `max` entries when `max > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_chunks_get(
    host: *const PnChunksHost,
    sg: u64,
    sp: u64,
    lo: *mut u64,
    hi: *mut u64,
    bda: *mut u64,
    max: i32,
) -> i32 {
    if host.is_null() || max <= 0 || lo.is_null() || hi.is_null() || bda.is_null() {
        return 0;
    }
    let h = unsafe { &*host };
    catch_unwind(AssertUnwindSafe(|| {
        if let Ok(cache) = CHUNKS_CACHE.lock() {
            if cache.matches(max, sg, sp) {
                let k = cache.n.clamp(0, max) as usize;
                if k > 0 {
                    unsafe {
                        core::ptr::copy_nonoverlapping(cache.data.as_ptr(), lo, k);
                        core::ptr::copy_nonoverlapping(cache.data.as_ptr().add(k), hi, k);
                        core::ptr::copy_nonoverlapping(cache.data.as_ptr().add(2 * k), bda, k);
                    }
                }
                return cache.n;
            }
        }
        let has_sparse = match h.sparse_has {
            Some(f) => f(h.ctx),
            None => false,
        };
        let vcap = if has_sparse { max.min(4096) } else { 0 };
        let mut vbuf: Vec<u64> = if vcap > 0 {
            vec![0u64; (vcap as usize) * 3]
        } else {
            Vec::new()
        };
        let nvr = if vcap > 0 {
            let cap_u = vcap as usize;
            let got = match h.sparse_runs {
                Some(f) => f(
                    h.ctx,
                    vbuf.as_mut_ptr(),
                    unsafe { vbuf.as_mut_ptr().add(cap_u) },
                    unsafe { vbuf.as_mut_ptr().add(2 * cap_u) },
                    vcap,
                ),
                None => 0,
            };
            got.clamp(0, vcap)
        } else {
            0
        };
        let mut info = PnChunksExport {
            n_out: 0,
            n_direct: 0,
            n_virt: 0,
            n_segs: 0,
            virt_bytes: 0,
            truncated: false,
        };
        let n = match h.export_locked {
            Some(f) => {
                let cap_u = vcap.max(0) as usize;
                let (vlo, vhi, vplo) = if vcap > 0 {
                    (
                        vbuf.as_ptr(),
                        unsafe { vbuf.as_ptr().add(cap_u) },
                        unsafe { vbuf.as_ptr().add(2 * cap_u) },
                    )
                } else {
                    (core::ptr::null(), core::ptr::null(), core::ptr::null())
                };
                f(h.ctx, vlo, vhi, vplo, nvr, lo, hi, bda, max, &mut info)
            }
            None => 0,
        };
        if info.n_virt > 0 && !CHUNKS_VIRT_LOGGED.swap(true, Ordering::Relaxed) {
            emit_log(
                h.log,
                h.ctx,
                1,
                &format!(
                    "gmem virtual pools: {} placed runs ({:.1} MiB) merged into gmem_map ({} direct)",
                    info.n_virt,
                    info.virt_bytes as f64 / (1024.0 * 1024.0),
                    info.n_direct
                ),
            );
        }
        if (info.truncated || (vcap > 0 && nvr == vcap))
            && !CHUNKS_TRUNC_LOGGED.swap(true, Ordering::Relaxed)
        {
            emit_log(
                h.log,
                h.ctx,
                2,
                &format!(
                    "more than {max} placed segments or {vcap} virtual-pool runs (at most 4096): raw global memory sees the first {n} segments and {nvr} runs"
                ),
            );
        }
        if n > 0 {
            if let Some(f) = h.shadow_read_all {
                f(h.ctx);
            }
        }
        if let Ok(mut cache) = CHUNKS_CACHE.lock() {
            let k = n.clamp(0, max) as usize;
            let lo_s = unsafe { core::slice::from_raw_parts(lo, k) };
            let hi_s = unsafe { core::slice::from_raw_parts(hi, k) };
            let bda_s = unsafe { core::slice::from_raw_parts(bda, k) };
            cache.store(max, sg, sp, lo_s, hi_s, bda_s);
        }
        n
    }))
    .unwrap_or(0)
}

// ---------- Placement cumulative stats & 256 MiB log step ----------

const PLACED_LOG_STEP: u64 = 256 << 20;

static PLACE_NS: AtomicU64 = AtomicU64::new(0);
static PLACE_BYTES: AtomicU64 = AtomicU64::new(0);
static PLACE_N: AtomicU64 = AtomicU64::new(0);
static PLACED_LOGGED: AtomicU64 = AtomicU64::new(0);

/// Pure step check for logging total placed bytes every 256 MiB move.
pub fn should_log_placed_total(tot: u64, prev_logged: u64) -> bool {
    tot >= prev_logged.saturating_add(PLACED_LOG_STEP)
        || tot.saturating_add(PLACED_LOG_STEP) <= prev_logged
}

/// Accounts one `place_pool` call and returns `true` when `tot` crossed a 256 MiB step.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_place_account(tot: u64, mine: u64, dt_ns: u64) -> bool {
    if mine != 0 {
        PLACE_BYTES.fetch_add(mine, Ordering::Relaxed);
        PLACE_N.fetch_add(1, Ordering::Relaxed);
    }
    PLACE_NS.fetch_add(dt_ns, Ordering::Relaxed);
    let prev = PLACED_LOGGED.load(Ordering::Relaxed);
    if should_log_placed_total(tot, prev) {
        PLACED_LOGGED.store(tot, Ordering::Relaxed);
        true
    } else {
        false
    }
}

/// Writes cumulative placement counters into non-null output pointers.
///
/// # Safety
/// Non-null output pointers must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_place_totals(
    place_ns: *mut u64,
    place_bytes: *mut u64,
    place_n: *mut u64,
) {
    if let Some(o) = unsafe { place_ns.as_mut() } {
        *o = PLACE_NS.load(Ordering::Relaxed);
    }
    if let Some(o) = unsafe { place_bytes.as_mut() } {
        *o = PLACE_BYTES.load(Ordering::Relaxed);
    }
    if let Some(o) = unsafe { place_n.as_mut() } {
        *o = PLACE_N.load(Ordering::Relaxed);
    }
}

static PLACE_PH: Mutex<([u64; 6], u64)> = Mutex::new(([0u64; 6], 0));

/// Accumulates placement phase timings and logs every 256 placements via `log_cb`.
///
/// # Safety
/// `log_cb` may be null.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_mem_place_phases_record(
    p0: u64,
    p1: u64,
    p2: u64,
    p3: u64,
    p4: u64,
    p5: u64,
    maps_lines: u64,
    maps_n: i32,
    maps_max: i32,
    pend_n: u64,
    pend_ns: u64,
    log_cb: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
    ctx: *mut c_void,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut msg = [0 as c_char; 512];
        let mut dg = [0 as c_char; 512];
        let should_log = match PLACE_PH.lock() {
            Ok(mut st) => {
                st.0[0] = st.0[0].wrapping_add(p0);
                st.0[1] = st.0[1].wrapping_add(p1);
                st.0[2] = st.0[2].wrapping_add(p2);
                st.0[3] = st.0[3].wrapping_add(p3);
                st.0[4] = st.0[4].wrapping_add(p4);
                st.0[5] = st.0[5].wrapping_add(p5);
                st.1 = st.1.wrapping_add(1);
                unsafe {
                    crate::stats::pn_mem_format_place_phases(
                        st.1,
                        st.0[0],
                        st.0[1],
                        maps_lines,
                        st.0[2],
                        st.0[3],
                        st.0[4],
                        st.0[5],
                        maps_n,
                        maps_max,
                        msg.as_mut_ptr(),
                        msg.len(),
                    )
                }
            }
            Err(_) => false,
        };
        if should_log {
            unsafe {
                crate::place_diag::pn_mem_place_diag_line(
                    pend_n,
                    pend_ns,
                    dg.as_mut_ptr(),
                    dg.len(),
                );
            }
            let a = unsafe { core::ffi::CStr::from_ptr(msg.as_ptr()) }.to_string_lossy();
            let b = unsafe { core::ffi::CStr::from_ptr(dg.as_ptr()) }.to_string_lossy();
            emit_log(log_cb, ctx, 1, &format!("{a}{b}"));
        }
    }));
}

// ---------- Release-hole log batch (vka_mem_release) ----------

/// One hole entry queued during `vka_mem_release` for logging outside table locks.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnMemRelHole {
    pub lo: u64,
    pub hi: u64,
    pub slo: u64,
    pub shi: u64,
    pub whole: i32,
}

/// Emits release-hole log lines for up to `npart` recorded holes after table locks drop.
///
/// # Safety
/// `parts` must be readable for `npart` items when `npart > 0`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_mem_rel_log_holes(
    parts: *const PnMemRelHole,
    npart: usize,
    rel_lo: u64,
    rel_len: u64,
    nholes: i32,
    hbytes: u64,
    log_cb: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
    ctx: *mut c_void,
) {
    if parts.is_null() || npart == 0 {
        return;
    }
    let slice = unsafe { core::slice::from_raw_parts(parts, npart) };
    let mut msg = [0 as c_char; 512];
    for p in slice {
        let mut pm = 0u64;
        let mut psz = 0u64;
        let (qlo, qhi) = if p.whole != 0 {
            (p.slo, p.shi)
        } else {
            (p.lo, p.hi)
        };
        let live = unsafe { crate::pool_heir::pn_mem_pool_over(qlo, qhi, &mut pm, &mut psz) };
        let wrote = unsafe {
            crate::stats::pn_mem_format_release_hole(
                live,
                p.whole != 0,
                rel_lo,
                rel_len,
                pm,
                psz,
                p.lo,
                p.hi.saturating_sub(p.lo),
                p.slo,
                p.shi.saturating_sub(p.slo),
                nholes,
                hbytes,
                msg.as_mut_ptr(),
                msg.len(),
            )
        };
        if wrote {
            if let Some(f) = log_cb {
                f(ctx, 1, msg.as_ptr());
            }
        }
    }
}

// ---------- compact() hole backup/restore helpers ----------

static COMPACT_HOLE_LOGS: AtomicU32 = AtomicU32::new(0);

/// Sums the total byte span of `holes`.
///
/// # Safety
/// `holes` must be null or readable for `nh` items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_holes_span_bytes(holes: *const PnMemRange, nh: usize) -> usize {
    if holes.is_null() || nh == 0 {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(holes, nh) };
    let mut total = 0usize;
    for h in slice {
        total = total.saturating_add(h.hi.saturating_sub(h.lo) as usize);
    }
    total
}

/// Write-protects readable/writable hole runs via `sw_mprotect_cb` and copies readable hole bytes
/// end-to-end into `hsave`.
///
/// # Safety
/// `holes` must hold `nh` items, `hr` must hold `nhr` items, and `hsave` must hold the sum of
/// hole lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_compact_save_holes(
    holes: *const PnMemRange,
    nh: usize,
    hr: *const PnMemProtRun,
    nhr: usize,
    hsave: *mut u8,
    mprotect_cb: Option<extern "C" fn(u64, usize, i32)>,
) {
    if holes.is_null() || nh == 0 || hr.is_null() || nhr == 0 || hsave.is_null() {
        return;
    }
    let h_s = unsafe { core::slice::from_raw_parts(holes, nh) };
    let r_s = unsafe { core::slice::from_raw_parts(hr, nhr) };
    let mut j = 0usize;
    for r in r_s {
        while j < nh && r.lo >= h_s[j].hi {
            j += 1;
        }
        if r.prot < 0 || j == nh {
            continue;
        }
        let mut off = 0usize;
        for q in h_s.iter().take(j) {
            off = off.saturating_add(q.hi.saturating_sub(q.lo) as usize);
        }
        let len = r.hi.saturating_sub(r.lo) as usize;
        if (r.prot & PROT_WRITE) != 0 {
            if let Some(mp) = mprotect_cb {
                mp(r.lo, len, r.prot & !PROT_WRITE);
            }
        }
        if (r.prot & PROT_READ) != 0 {
            let src = core::ptr::with_exposed_provenance::<u8>(r.lo as usize);
            let dst_off = off.saturating_add(r.lo.saturating_sub(h_s[j].lo) as usize);
            unsafe {
                core::ptr::copy_nonoverlapping(src, hsave.add(dst_off), len);
            }
        }
    }
}

/// Copies saved hole bytes from `hsave` back into the newly placed segment memory.
///
/// # Safety
/// `holes` must hold `nh` items and `hsave` must hold the sum of hole lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_compact_restore_holes(
    holes: *const PnMemRange,
    nh: usize,
    hsave: *const u8,
) {
    if holes.is_null() || nh == 0 || hsave.is_null() {
        return;
    }
    let h_s = unsafe { core::slice::from_raw_parts(holes, nh) };
    let mut off = 0usize;
    for h in h_s {
        let len = h.hi.saturating_sub(h.lo) as usize;
        let dst = core::ptr::with_exposed_provenance_mut::<u8>(h.lo as usize);
        unsafe {
            core::ptr::copy_nonoverlapping(hsave.add(off), dst, len);
        }
        off = off.saturating_add(len);
    }
}

/// Formats periodic hole-compaction log line (`c < 8 || (c & 63) == 0`).
///
/// # Safety
/// `out` must be null or writable for `cap` bytes.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_mem_compact_holes_log(
    lo: u64,
    n: usize,
    nh: i32,
    hbytes: usize,
    dt_ns: u64,
    left_holes: i32,
    out: *mut c_char,
    cap: usize,
) -> bool {
    let c = COMPACT_HOLE_LOGS.fetch_add(1, Ordering::Relaxed);
    if out.is_null() || cap == 0 || (c >= 8 && (c & 63) != 0) {
        return false;
    }
    let text = format!(
        "placed memory {lo:#x}+{n:#x}: {nh} ranges given back inside it ({:.1} MiB) are placed again with the bytes the CPU had there ({:.1} ms; {left_holes} left elsewhere)",
        hbytes as f64 / 1_048_576.0,
        dt_ns as f64 / 1e6
    );
    let mut k = text.len().min(cap - 1);
    while k > 0 && !text.is_char_boundary(k) {
        k -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), k);
        *out.add(k) = 0;
    }
    true
}

// ---------- Background vk-maps tick state machine ----------

/// Snapshot inputs passed to [`pn_mem_mb_tick_step`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PnMbTickIn {
    pub maps_max: i32,
    pub glo: u64,
    pub ghi: u64,
    pub hist_pct: i32,
    pub budget_pct: i32,
    pub maps_mode: i32,
    pub dirty_block: usize,
    pub page_size: usize,
    pub um_total: u64,
    pub um_kept: u64,
    pub now_ns: u64,
}

/// Actions returned by [`pn_mem_mb_tick_step`] for the caller to apply outside the tick lock.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnMbTickOut {
    pub maps_total: i32,
    pub dirty_block_want: usize,
    pub release_dirty_all: bool,
    pub builds_log: bool,
}

struct MapsTickState {
    lo: Vec<u64>,
    hi: Vec<u64>,
    pc: Vec<i32>,
    fa: Vec<i32>,
    last_compact_ns: u64,
    last_line_ns: u64,
    last_step: i32,
    read_red_logged: bool,
    hist: Box<crate::mapbudget::PnMemMbHist>,
}

impl MapsTickState {
    fn new() -> Self {
        Self {
            lo: Vec::new(),
            hi: Vec::new(),
            pc: Vec::new(),
            fa: Vec::new(),
            last_compact_ns: 0,
            last_line_ns: 0,
            last_step: -1,
            read_red_logged: false,
            hist: Box::new(unsafe { core::mem::zeroed() }),
        }
    }

    fn ensure_cap(&mut self, need: usize) -> bool {
        if need <= self.lo.len() {
            return true;
        }
        let c = need.saturating_add(need / 2).saturating_add(64);
        if self
            .lo
            .try_reserve(c.saturating_sub(self.lo.len()))
            .is_err()
            || self
                .hi
                .try_reserve(c.saturating_sub(self.hi.len()))
                .is_err()
            || self
                .pc
                .try_reserve(c.saturating_sub(self.pc.len()))
                .is_err()
            || self
                .fa
                .try_reserve(c.saturating_sub(self.fa.len()))
                .is_err()
        {
            return false;
        }
        self.lo.resize(c, 0);
        self.hi.resize(c, 0);
        self.pc.resize(c, 0);
        self.fa.resize(c, 0);
        true
    }
}

static MAPS_TICK: Mutex<Option<MapsTickState>> = Mutex::new(None);
static MAPS_HIST_CTX: Mutex<(
    usize,
    Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
)> = Mutex::new((0, None));

extern "C" fn mb_hist_trampoline(line: *const c_char) {
    if let Ok(guard) = MAPS_HIST_CTX.lock() {
        if let Some(f) = guard.1 {
            f(
                core::ptr::with_exposed_provenance_mut::<c_void>(guard.0),
                1,
                line,
            );
        }
    }
}

extern "C" fn mb_compact_trampoline(lvl: i32, line: *const c_char) {
    if let Ok(guard) = MAPS_HIST_CTX.lock() {
        if let Some(f) = guard.1 {
            f(
                core::ptr::with_exposed_provenance_mut::<c_void>(guard.0),
                lvl,
                line,
            );
        }
    }
}

/// Runs one periodic `vk-maps` budget tick (called every 5 s from the background thread).
///
/// # Safety
/// `input`, `line_due`, and `out` must be null or valid pointers.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_mem_mb_tick_step(
    input: *const PnMbTickIn,
    line_due: *mut i32,
    snapshot_segs: Option<extern "C" fn(*mut c_void, *mut u64, *mut u64, *mut i32, i32) -> i32>,
    compact_seg: Option<extern "C" fn(*mut c_void, u64, u64) -> bool>,
    mono_ns: Option<extern "C" fn(*mut c_void) -> u64>,
    log_cb: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
    ctx: *mut c_void,
    out: *mut PnMbTickOut,
) {
    if input.is_null() || out.is_null() {
        return;
    }
    let inp = unsafe { &*input };
    let res = unsafe { &mut *out };
    *res = PnMbTickOut::default();
    if inp.maps_max <= 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let now_fn = || match mono_ns {
            Some(f) => f(ctx),
            None => inp.now_ns,
        };
        let Ok(mut slot) = MAPS_TICK.lock() else {
            return;
        };
        if slot.is_none() {
            *slot = Some(MapsTickState::new());
        }
        let Some(st) = slot.as_mut() else {
            return;
        };
        let cap = st.lo.len() as i32;
        let mut nseg = match snapshot_segs {
            Some(f) => f(
                ctx,
                st.lo.as_mut_ptr(),
                st.hi.as_mut_ptr(),
                st.fa.as_mut_ptr(),
                cap,
            ),
            None => 0,
        };
        if nseg < 0 {
            return;
        }
        if nseg > cap {
            if !st.ensure_cap(nseg as usize) {
                emit_log(
                    log_cb,
                    ctx,
                    2,
                    &format!(
                        "memory maps: no memory for the list of {nseg} segments: the maps budget skips this check"
                    ),
                );
                return;
            }
            nseg = match snapshot_segs {
                Some(f) => f(
                    ctx,
                    st.lo.as_mut_ptr(),
                    st.hi.as_mut_ptr(),
                    st.fa.as_mut_ptr(),
                    st.lo.len() as i32,
                ),
                None => 0,
            };
            if nseg < 0 || nseg > st.lo.len() as i32 {
                return;
            }
        }
        let mut scan = crate::mapbudget::PnMemMbScan::default();
        let t0 = now_fn();
        let hist_ptr = if inp.hist_pct > 0 {
            st.hist.as_mut() as *mut crate::mapbudget::PnMemMbHist
        } else {
            core::ptr::null_mut()
        };
        let ok = unsafe {
            crate::mapbudget::pn_mem_mb_scan(
                &mut scan,
                st.lo.as_ptr(),
                st.hi.as_ptr(),
                st.pc.as_mut_ptr(),
                nseg,
                inp.glo,
                inp.ghi,
                hist_ptr,
            )
        };
        if !ok || scan.total <= 0 {
            if !st.read_red_logged {
                st.read_red_logged = true;
                emit_log(
                    log_cb,
                    ctx,
                    2,
                    "memory maps: /proc/self/maps could not be read: the maps budget is off",
                );
            }
            return;
        }
        let scan_ms = now_fn().wrapping_sub(t0) as f64 / 1e6;
        res.maps_total = scan.total as i32;
        let mx = inp.maps_max;
        let pct = (scan.total * 100 / i64::from(mx)) as i32;
        let step = pct / 10;
        let mut act = false;
        let want = crate::mapbudget::pn_mem_mb_block(scan.total, i64::from(mx), 64 << 10);
        if want > inp.dirty_block {
            res.dirty_block_want = want;
            act = true;
        }
        let shed = crate::mapbudget::pn_mem_mb_shed(
            scan.total,
            i64::from(mx),
            inp.budget_pct,
            crate::mapbudget::PN_MEM_MB_TARGET_PCT,
        );
        let mut npieced = 0i32;
        let mut inseg = 0i64;
        unsafe {
            crate::mapbudget::pn_mem_mb_count_pieced(
                st.pc.as_ptr(),
                nseg,
                &mut npieced,
                &mut inseg,
            );
        }
        if shed > 0
            && inp.maps_mode < 2
            && now_fn().wrapping_sub(st.last_compact_ns) >= 20_000_000_000
        {
            let mut idx = [0i32; 8];
            let mut covered = 0i64;
            let k = unsafe {
                crate::mapbudget::pn_mem_mb_pick(
                    st.pc.as_ptr(),
                    st.fa.as_ptr(),
                    nseg,
                    shed,
                    idx.as_mut_ptr(),
                    8,
                    &mut covered,
                )
            };
            let c0 = now_fn();
            let mut done = 0i32;
            let mut shed_done = 0i64;
            let mut bytes = 0u64;
            for &si in idx.iter().take(k.max(0) as usize) {
                let sidx = si as usize;
                let ok_c = match compact_seg {
                    Some(f) => f(ctx, st.lo[sidx], st.hi[sidx]),
                    None => false,
                };
                if ok_c {
                    done += 1;
                    shed_done += i64::from(st.pc[sidx] - 1);
                    bytes = bytes.saturating_add(st.hi[sidx].saturating_sub(st.lo[sidx]));
                }
            }
            st.last_compact_ns = now_fn();
            act = true;
            if let Ok(mut hc) = MAPS_HIST_CTX.lock() {
                *hc = (ctx as usize, log_cb);
            }
            res.release_dirty_all = unsafe {
                crate::mapbudget::pn_mem_mb_compact_report(
                    scan.total,
                    mx,
                    pct,
                    done,
                    bytes,
                    shed_done,
                    st.last_compact_ns.wrapping_sub(c0),
                    shed,
                    covered,
                    scan.placed,
                    scan.guest,
                    Some(mb_compact_trampoline),
                )
            };
        }
        let now = now_fn();
        let due_flag = !line_due.is_null() && unsafe { *line_due != 0 };
        if due_flag
            || act
            || step != st.last_step
            || now.wrapping_sub(st.last_line_ns) >= 60_000_000_000
        {
            let mut msg = [0 as c_char; 512];
            unsafe {
                crate::stats::pn_mem_format_maps_summary(
                    scan.total,
                    mx,
                    pct,
                    scan.placed,
                    nseg,
                    npieced,
                    inseg,
                    scan.guest - scan.placed,
                    scan.total - scan.guest,
                    scan.out_kgsl,
                    res.dirty_block_want.max(inp.dirty_block),
                    inp.page_size,
                    scan_ms,
                    inp.um_kept,
                    inp.um_total,
                    msg.as_mut_ptr(),
                    msg.len(),
                );
            }
            if let Some(f) = log_cb {
                f(ctx, 1, msg.as_ptr());
            }
            st.last_line_ns = now;
            st.last_step = step;
            if !line_due.is_null() {
                unsafe { *line_due = 0 };
            }
        }
        if let Ok(mut hc) = MAPS_HIST_CTX.lock() {
            *hc = (ctx as usize, log_cb);
        }
        res.builds_log = unsafe {
            crate::mapbudget::pn_mem_mb_hist_emit(
                st.hist.as_ref(),
                &scan,
                pct,
                step,
                inp.hist_pct,
                now,
                Some(mb_hist_trampoline),
            )
        };
    }));
}

// ---------- Background vk-maps thread launcher ----------

static MAPS_START_ONCE: std::sync::Once = std::sync::Once::new();

fn start_maps_thread_with(
    enabled: bool,
    spawn: impl FnOnce(),
    mut log: impl FnMut(i32, &str),
) -> bool {
    if !enabled {
        log(
            1,
            "DM_VK_MAPS=0: the memory maps are not counted (no budget for the dirty tracker, no compaction)",
        );
        return false;
    }
    spawn();
    true
}

/// Starts the background `vk-maps` thread once when `enabled` is `true`.
///
/// # Safety
/// `tick_fn` (when provided) must be safe to call repeatedly from a detached background thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_maps_start(
    enabled: bool,
    tick_fn: Option<extern "C" fn(*mut i32)>,
    log_cb: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
    ctx: *mut c_void,
) {
    MAPS_START_ONCE.call_once(|| {
        let Some(tick) = tick_fn else {
            return;
        };
        let _ = start_maps_thread_with(
            enabled,
            || {
                let res = std::thread::Builder::new()
                    .name("vk-maps".to_owned())
                    .spawn(move || {
                        let mut line_due: i32 = 1;
                        loop {
                            std::thread::sleep(core::time::Duration::from_secs(5));
                            tick(&mut line_due);
                        }
                    });
                if res.is_err() {
                    emit_log(
                        log_cb,
                        ctx,
                        2,
                        "memory maps: the counting thread did not start",
                    );
                }
            },
            |lvl, msg| emit_log(log_cb, ctx, lvl, msg),
        );
    });
}

// ---------- gpb_pool_add diagnostic logging ----------

struct PoolAddLogState {
    once_lazy: bool,
    once_part: bool,
    red_unplaced: u32,
}

impl PoolAddLogState {
    const fn new() -> Self {
        Self {
            once_lazy: false,
            once_part: false,
            red_unplaced: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &mut self,
        lazy: bool,
        part: bool,
        placed: bool,
        mem: u64,
        size: u64,
        part_gran: u64,
        part_min: u64,
        bda: u64,
        dt_ns: u64,
        mut log: impl FnMut(i32, &str),
    ) {
        if lazy {
            if !self.once_lazy {
                self.once_lazy = true;
                log(
                    1,
                    &format!(
                        "memory pool {mem:#x}+{size:#x}: placed when the GPU is first given an address in it"
                    ),
                );
            }
            if part && !self.once_part {
                self.once_part = true;
                log(
                    1,
                    &format!(
                        "memory pool {mem:#x}+{size:#x}: placed by parts of {} MiB, those the GPU is given an address in (pools of {} MiB and more; DM_VK_PLACE_PART_MB)",
                        part_gran >> 20,
                        part_min >> 20
                    ),
                );
            }
            return;
        }
        if !placed {
            if size != 0 && self.red_unplaced < 8 {
                self.red_unplaced += 1;
                log(
                    2,
                    &format!(
                        "memory pool {mem:#x}+{size:#x} is not in placed memory: the GPU does not see it"
                    ),
                );
            }
        } else {
            log(
                1,
                &format!(
                    "memory pool {mem:#x}+{size:#x} placed at device address {bda:#x} ({:.1} ms)",
                    dt_ns as f64 / 1e6
                ),
            );
        }
    }
}

static POOL_ADD_LOG: Mutex<PoolAddLogState> = Mutex::new(PoolAddLogState::new());

/// Emits one-time/first-8 diagnostic lines for `gpb_pool_add` outside pool/placement locks.
///
/// # Safety
/// `log_cb` may be null.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_mem_pool_add_log(
    lazy: bool,
    part: bool,
    placed: bool,
    first: bool,
    mem: u64,
    size: u64,
    part_gran: u64,
    part_min: u64,
    bda: u64,
    dt_ns: u64,
    log_cb: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
    ctx: *mut c_void,
) {
    if !lazy && placed && !first {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut pending: Vec<(i32, String)> = Vec::new();
        if let Ok(mut st) = POOL_ADD_LOG.lock() {
            st.emit(
                lazy,
                part,
                placed,
                mem,
                size,
                part_gran,
                part_min,
                bda,
                dt_ns,
                |lvl, msg| pending.push((lvl, msg.to_owned())),
            );
        }
        for (lvl, msg) in pending {
            emit_log(log_cb, ctx, lvl, &msg);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_cache_returns_cached_entries_and_invalidates_on_gen() {
        let mut cache = ChunksCache::new();
        assert!(!cache.matches(16, 1, 1));
        cache.store(16, 1, 1, &[0x1000, 0x3000], &[0x2000, 0x4000], &[0xa, 0xb]);
        assert!(cache.matches(16, 1, 1));
        assert!(!cache.matches(16, 2, 1));
        assert!(!cache.matches(16, 1, 2));
        assert!(!cache.matches(32, 1, 1));
        assert_eq!(cache.n, 2);
        assert_eq!(
            &cache.data[..6],
            &[0x1000, 0x3000, 0x2000, 0x4000, 0xa, 0xb]
        );
    }

    #[test]
    fn placed_total_log_step_triggers_at_256_mib_delta() {
        assert!(!should_log_placed_total(100 << 20, 0));
        assert!(should_log_placed_total(256 << 20, 0));
        assert!(should_log_placed_total(0, 256 << 20));
        assert!(!should_log_placed_total(200 << 20, 256 << 20));
    }

    #[test]
    fn compact_save_and_restore_holes_round_trips_bytes() {
        let mut mem_a = [0x11u8; 64];
        let mut mem_b = [0x22u8; 32];
        let a_addr = mem_a.as_ptr().expose_provenance() as u64;
        let b_addr = mem_b.as_ptr().expose_provenance() as u64;
        let holes = [
            PnMemRange {
                lo: a_addr,
                hi: a_addr + 64,
            },
            PnMemRange {
                lo: b_addr,
                hi: b_addr + 32,
            },
        ];
        let runs = [
            PnMemProtRun {
                lo: a_addr,
                hi: a_addr + 64,
                prot: PROT_READ | PROT_WRITE,
            },
            PnMemProtRun {
                lo: b_addr,
                hi: b_addr + 32,
                prot: PROT_READ,
            },
        ];
        let total = unsafe { pn_mem_holes_span_bytes(holes.as_ptr(), holes.len()) };
        assert_eq!(total, 96);
        let mut save = vec![0u8; total];
        unsafe {
            pn_mem_compact_save_holes(
                holes.as_ptr(),
                holes.len(),
                runs.as_ptr(),
                runs.len(),
                save.as_mut_ptr(),
                None,
            );
        }
        mem_a.fill(0xAA);
        mem_b.fill(0xBB);
        unsafe {
            pn_mem_compact_restore_holes(holes.as_ptr(), holes.len(), save.as_ptr());
        }
        assert!(mem_a.iter().all(|&b| b == 0x11));
        assert!(mem_b.iter().all(|&b| b == 0x22));
    }

    #[test]
    fn compact_holes_log_formats_first_and_skips_9th() {
        COMPACT_HOLE_LOGS.store(0, Ordering::Relaxed);
        let mut buf = [0 as c_char; 256];
        for _ in 0..8 {
            assert!(unsafe {
                pn_mem_compact_holes_log(
                    0x1000,
                    0x2000,
                    2,
                    1 << 20,
                    1_500_000,
                    3,
                    buf.as_mut_ptr(),
                    buf.len(),
                )
            });
        }
        assert!(!unsafe {
            pn_mem_compact_holes_log(
                0x1000,
                0x2000,
                2,
                1 << 20,
                1_500_000,
                3,
                buf.as_mut_ptr(),
                buf.len(),
            )
        });
    }

    #[test]
    fn pool_add_log_state_respects_once_first_and_red_caps() {
        let mut st = PoolAddLogState::new();
        let mut out = Vec::new();
        st.emit(
            true,
            true,
            false,
            0x1000,
            64 << 20,
            16 << 20,
            1024 << 20,
            0,
            0,
            |l, m| {
                out.push((l, m.to_owned()));
            },
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, 1);
        assert!(
            out[0]
                .1
                .contains("placed when the GPU is first given an address in it")
        );
        assert!(out[1].1.contains("placed by parts of 16 MiB"));

        out.clear();
        st.emit(
            true,
            true,
            false,
            0x2000,
            64 << 20,
            16 << 20,
            1024 << 20,
            0,
            0,
            |l, m| {
                out.push((l, m.to_owned()));
            },
        );
        assert!(out.is_empty());

        for _ in 0..10 {
            st.emit(false, false, false, 0x3000, 4096, 0, 0, 0, 0, |l, m| {
                out.push((l, m.to_owned()));
            });
        }
        assert_eq!(out.len(), 8);
        assert!(
            out.iter()
                .all(|(l, m)| *l == 2 && m.contains("not in placed memory"))
        );

        out.clear();
        st.emit(
            false,
            false,
            true,
            0x4000,
            4096,
            0,
            0,
            0xdead,
            1_500_000,
            |l, m| {
                out.push((l, m.to_owned()));
            },
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, 1);
        assert!(out[0].1.contains("0xdead"));
    }

    #[test]
    fn maps_start_disabled_never_calls_tick() {
        let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = called.clone();
        let mut logs = Vec::new();
        let started = start_maps_thread_with(
            false,
            move || {
                flag.store(true, Ordering::Relaxed);
            },
            |l, m| logs.push((l, m.to_owned())),
        );
        assert!(!started);
        assert!(!called.load(Ordering::Relaxed));
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].0, 1);
        assert!(logs[0].1.contains("DM_VK_MAPS=0"));
    }
}
