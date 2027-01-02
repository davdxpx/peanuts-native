// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold diagnostics and swap helper logic moved from `engine/gfx/vk_android/vka_mem.c`.
//!
//! Includes:
//! - Thread-local deferred log queue (`logq`) used while `unplace()` holds the dirty tracker so
//!   log lines never take `stderr`'s lock inside `nvn_dirty_hold`.
//! - `unmap_note` counter for CPU mappings kept after `vkUnmapMemory` (issue #265).
//! - Placed-map `prefault` (`MADV_POPULATE_READ` with byte-per-page read fallback) and deferred
//!   progress/refusal formatting (Adreno kgsl split-mapping workaround).
//! - `sw_hole_check` reservation learner (`RESV_LEARN = 4`) for drivers that either tear down or
//!   preserve a `PROT_NONE` reservation after `vkFreeMemory`.
//! - `DM_VK_DEFER_FREE` policy (`should_defer_free`).
//! - Per-hole protection run assembly (`assemble_hole_runs`) for `unplace()` and `compact()`.
//! - Segment neighbor formatter for `DM_VK_NANSCAN` (`pn_mem_format_describe`).

use crate::guest::PnMemRange;
use crate::prot_runs::PnMemProtRun;
use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char, c_void};
use core::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};

const LOGQ_CAP: usize = 4096;
const RESV_LEARN: i32 = 4;
const RED_LIMIT: u32 = 8;
const PROT_NONE: i32 = 0;
const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;

/// Writes UTF-8 `text` as a NUL-terminated C string into `out[..cap]`, truncating on a char
/// boundary when needed.
unsafe fn write_cstr(text: &str, out: *mut c_char, cap: usize) {
    if out.is_null() || cap == 0 {
        return;
    }
    let mut n = text.len().min(cap - 1);
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    // SAFETY: `out` is non-null with space for `cap > n` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), n);
        *out.add(n) = 0;
    }
}

// ---------- Thread-local deferred log queue (dirty-tracker hold) ----------

struct LogQueue {
    buf: [u8; LOGQ_CAP],
    len: usize,
}

impl LogQueue {
    const fn new() -> Self {
        Self {
            buf: [0u8; LOGQ_CAP],
            len: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        let room = LOGQ_CAP.saturating_sub(self.len);
        if room < 2 {
            return;
        }
        let max_copy = room - 2;
        let n = bytes.len().min(max_copy);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
        self.buf[self.len] = b'\n';
        self.len += 1;
        self.buf[self.len] = 0;
    }

    fn flush(&mut self, mut emit: impl FnMut(&[u8])) {
        if self.len == 0 {
            return;
        }
        let mut start = 0usize;
        let end = self.len;
        while start < end {
            match self.buf[start..end].iter().position(|&b| b == b'\n') {
                Some(rel) => {
                    emit(&self.buf[start..start + rel]);
                    start += rel + 1;
                }
                None => break,
            }
        }
        self.len = 0;
        self.buf[0] = 0;
    }
}

thread_local! {
    // No heap allocation and no stderr lock: safe while `nvn_dirty_hold` is held.
    static THREAD_LOGQ: UnsafeCell<LogQueue> = const { UnsafeCell::new(LogQueue::new()) };
}

/// Appends one line (without taking `stderr`'s lock or allocating) to the calling thread's
/// deferred log queue. Lines are emitted later by [`pn_mem_logq_flush`] after `nvn_dirty_unhold`.
///
/// # Safety
/// When `len > 0`, `msg` must be readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_logq_push(msg: *const c_char, len: usize) {
    if msg.is_null() {
        return;
    }
    let slice = unsafe { core::slice::from_raw_parts(msg.cast::<u8>(), len) };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        THREAD_LOGQ.with(|q| {
            // SAFETY: thread-local, never re-entered during `push`.
            unsafe { (*q.get()).push(slice) };
        });
    }));
}

/// Returns `true` when the calling thread has deferred log lines waiting to flush.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_logq_has() -> bool {
    THREAD_LOGQ.with(|q| {
        // SAFETY: thread-local read of `len` without re-entry.
        unsafe { (*q.get()).len != 0 }
    })
}

/// Emits every queued line for the calling thread through `emit(ptr, len)` (without trailing
/// newline) and resets the queue.
///
/// # Safety
/// When provided, `emit` must not re-enter `pn_mem_logq_push` or `pn_mem_logq_flush`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_logq_flush(emit: Option<extern "C" fn(*const c_char, usize)>) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        THREAD_LOGQ.with(|q| {
            // SAFETY: thread-local; caller guarantees `emit` does not re-enter this queue.
            let queue = unsafe { &mut *q.get() };
            if let Some(cb) = emit {
                queue.flush(|line| cb(line.as_ptr().cast::<c_char>(), line.len()));
            } else {
                queue.len = 0;
                queue.buf[0] = 0;
            }
        });
    }));
}

// ---------- CPU maps kept after vkUnmapMemory (issue #265) ----------

static UNMAP_TOTAL: AtomicU64 = AtomicU64::new(0);
static UNMAP_KEPT: AtomicU64 = AtomicU64::new(0);

#[cfg(unix)]
fn first_page_mapped(addr: usize) -> bool {
    let page = addr & !4095usize;
    // SAFETY: `msync` with `MS_ASYNC` only queries whether the page is mapped.
    unsafe { libc::msync(page as *mut c_void, 4096, libc::MS_ASYNC) == 0 }
}

#[cfg(not(unix))]
fn first_page_mapped(_addr: usize) -> bool {
    false
}

/// Records whether the first page of `p` is still mapped after `vkUnmapMemory`.
/// Null pointers are ignored.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_unmap_note(p: *const c_void) {
    if p.is_null() {
        return;
    }
    UNMAP_TOTAL.fetch_add(1, Ordering::Relaxed);
    if first_page_mapped(p as usize) {
        UNMAP_KEPT.fetch_add(1, Ordering::Relaxed);
    }
}

/// Writes cumulative unmap diagnostic counters (`total`, `kept`) into non-null outputs.
///
/// # Safety
/// Non-null output pointers must be valid writable `u64` locations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_unmap_stats(total: *mut u64, kept: *mut u64) {
    // SAFETY: caller provides null or valid writable pointers.
    if let Some(out) = unsafe { total.as_mut() } {
        *out = UNMAP_TOTAL.load(Ordering::Relaxed);
    }
    if let Some(out) = unsafe { kept.as_mut() } {
        *out = UNMAP_KEPT.load(Ordering::Relaxed);
    }
}

// ---------- Placed-map prefault (Adreno kgsl split-mapping workaround) ----------

struct PrefaultState {
    ns: u64,
    bytes: u64,
    nlog: u64,
    refused: i32,
    refused_logged: bool,
}

impl PrefaultState {
    const fn new() -> Self {
        Self {
            ns: 0,
            bytes: 0,
            nlog: 0,
            refused: 0,
            refused_logged: false,
        }
    }

    fn record(&mut self, bytes: u64, dt_ns: u64, refused_errno: i32) {
        if refused_errno != 0 {
            self.refused = refused_errno;
        }
        self.ns = self.ns.wrapping_add(dt_ns);
        self.bytes = self.bytes.wrapping_add(bytes);
        self.nlog = self.nlog.wrapping_add(1);
    }

    fn pending_lines(&mut self) -> (Option<String>, Option<String>) {
        let refused_line = if self.refused != 0 && !self.refused_logged {
            self.refused_logged = true;
            Some(format!(
                "placed memory: MADV_POPULATE_READ refused (errno {}): pages touched one by one",
                self.refused
            ))
        } else {
            None
        };
        let progress_line = if self.nlog < 4 || (self.nlog & 255) == 0 {
            Some(format!(
                "placed memory: {:.1} MiB faulted in so far, {:.1} ms",
                self.bytes as f64 / 1_048_576.0,
                self.ns as f64 / 1e6
            ))
        } else {
            None
        };
        (refused_line, progress_line)
    }
}

static PREFAULT: Mutex<PrefaultState> = Mutex::new(PrefaultState::new());

#[cfg(unix)]
fn touch_pages(lo: u64, hi: u64) -> i32 {
    if hi <= lo {
        return 0;
    }
    const MADV_POPULATE_READ: i32 = 22;
    let len = (hi - lo) as usize;
    let ptr = core::ptr::with_exposed_provenance_mut::<c_void>(lo as usize);
    // SAFETY: caller guarantees `[lo, hi)` is mapped and readable.
    let rc = unsafe { libc::madvise(ptr, len, MADV_POPULATE_READ) };
    if rc == 0 {
        return 0;
    }
    // Fall back to touching every 4 KiB page while keeping the mapping unsplit.
    let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(-1);
    let refused = if err != 0 { err } else { -1 };
    let mut a = lo;
    while a < hi {
        let byte_ptr = core::ptr::with_exposed_provenance::<u8>(a as usize);
        // SAFETY: caller guarantees `[lo, hi)` is mapped and readable.
        unsafe {
            let _ = core::ptr::read_volatile(byte_ptr);
        }
        a = a.saturating_add(4096);
    }
    refused
}

#[cfg(not(unix))]
fn touch_pages(_lo: u64, _hi: u64) -> i32 {
    0
}

/// Faults every page of `[lo, hi)` in while the placed mapping is still a single VMA.
/// Never logs directly because callers run inside `nvn_dirty_hold`; call
/// [`pn_mem_prefault_lines`] after releasing the hold.
///
/// # Safety
/// `[lo, hi)` must be mapped and readable when `hi > lo`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_prefault(
    lo: u64,
    hi: u64,
    mono_ns: Option<extern "C" fn() -> u64>,
) {
    if hi <= lo {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let t0 = match mono_ns {
            Some(f) => f(),
            None => 0,
        };
        let refused = touch_pages(lo, hi);
        let dt = match mono_ns {
            Some(f) => f().wrapping_sub(t0),
            None => 0,
        };
        if let Ok(mut st) = PREFAULT.lock() {
            st.record(hi - lo, dt, refused);
        }
    }));
}

/// Emits deferred prefault diagnostic lines via `emit` (outside `nvn_dirty_hold`).
///
/// # Safety
/// When provided, `emit` must accept a valid NUL-terminated C string pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_prefault_lines(emit: Option<extern "C" fn(*const c_char)>) {
    let Some(cb) = emit else {
        return;
    };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let (refused, progress) = {
            let Ok(mut st) = PREFAULT.lock() else {
                return;
            };
            st.pending_lines()
        };
        for line in [refused, progress].into_iter().flatten() {
            if let Ok(cs) = std::ffi::CString::new(line) {
                cb(cs.as_ptr());
            }
        }
    }));
}

// ---------- Driver reservation learning and swap hole check ----------

/// Tracks whether `vkFreeMemory` tears down a placed range (`0`), keeps its `PROT_NONE`
/// reservation (`1`), or is still being learned (`-1`).
pub struct ResvLearner {
    resv: i32,
    resv_n: i32,
}

impl ResvLearner {
    pub const fn new() -> Self {
        Self {
            resv: -1,
            resv_n: 0,
        }
    }

    pub fn resv(&self) -> i32 {
        self.resv
    }

    /// Handles a successful `MAP_FIXED_NOREPLACE` probe (meaning the range was unmapped).
    pub fn on_range_free(&mut self, freed: bool) -> Option<&'static str> {
        if freed && self.resv < 0 {
            self.resv = 0;
            return Some(
                "placed memory: the driver's vkFreeMemory takes a pool's range down: each give-back checks the range against the text when it finds it occupied",
            );
        }
        None
    }

    /// Downgrades `freed` to `false` once the driver is known to keep its reservations.
    pub fn effective_freed(&self, freed: bool) -> bool {
        if freed && self.resv == 1 {
            false
        } else {
            freed
        }
    }

    /// Records a clean `/proc/self/maps` verification pass over `[lo, lo + n)`.
    pub fn on_runs_ok(
        &mut self,
        freed: bool,
        k: usize,
        maps_line: impl FnOnce() -> String,
    ) -> Option<String> {
        if freed && self.resv < 0 && k == 1 {
            self.resv_n += 1;
            if self.resv_n >= RESV_LEARN {
                let ln = maps_line();
                self.resv = 1;
                return Some(format!(
                    "placed memory: the driver keeps a pool's range reserved after vkFreeMemory ({RESV_LEARN} give-backs; its line: {ln}): no hole can open, the range is no longer checked against the text"
                ));
            }
        }
        None
    }

    /// Records an unexpected mapping inside a swap hole after `vkFreeMemory` or a failed map.
    pub fn on_intruder(&mut self, freed_in: bool, k: usize) -> Option<&'static str> {
        if freed_in && k > 0 && self.resv < 0 {
            self.resv = 0;
            return Some(
                "placed memory: another mapping was found in a pool's range after vkFreeMemory while learning the driver: each give-back keeps checking the range against the text",
            );
        }
        None
    }
}

impl Default for ResvLearner {
    fn default() -> Self {
        Self::new()
    }
}

static RESV_STATE: AtomicI32 = AtomicI32::new(-1);
static HOLE_RED_N: AtomicU32 = AtomicU32::new(0);
static RESV_LEARNER: Mutex<ResvLearner> = Mutex::new(ResvLearner::new());

/// Returns whether Vulkan memory may be freed after its guest range holds new pages: true for
/// exported aliases or once the driver is learned to keep its `PROT_NONE` reservations.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_frees_late(fd_alias: bool) -> bool {
    fd_alias || RESV_STATE.load(Ordering::Acquire) == 1
}

fn emit_log(cb: Option<extern "C" fn(i32, *const c_char)>, lvl: i32, msg: &str) {
    if let Some(f) = cb {
        if let Ok(cs) = std::ffi::CString::new(msg) {
            f(lvl, cs.as_ptr());
        }
    }
}

/// Verifies that `[lo, lo + n)` is either free or still holds the driver's expected reservation
/// before a swap maps anonymous pages over it. Returns `true` when `g_sw_fail` should be set.
///
/// Uses raw `SYS_mmap` / `SYS_munmap` so it bypasses `vka_mem.c`'s protection-cache wrappers.
///
/// # Safety
/// `what` must be null or a NUL-terminated C string; `maps_lines` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_sw_hole_check(
    lo: u64,
    n: usize,
    freed: bool,
    what: *const c_char,
    maps_lines: *mut u64,
    log_cb: Option<extern "C" fn(i32, *const c_char)>,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        #[cfg(not(unix))]
        {
            let _ = (lo, n, freed, what, maps_lines, log_cb);
            false
        }
        #[cfg(unix)]
        {
            const MAP_FIXED_NOREPLACE: i32 = 0x10_0000;
            let freed_in = freed;
            // SAFETY: raw syscall avoids C interposition; `PROT_NONE` probe touches no data.
            let r = unsafe {
                libc::syscall(
                    libc::SYS_mmap,
                    lo as usize,
                    n,
                    PROT_NONE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE | MAP_FIXED_NOREPLACE,
                    -1i32,
                    0i64,
                )
            };
            if r == lo as libc::c_long {
                if let Ok(mut lr) = RESV_LEARNER.lock() {
                    if let Some(msg) = lr.on_range_free(freed) {
                        RESV_STATE.store(lr.resv(), Ordering::Release);
                        emit_log(log_cb, 1, msg);
                    }
                }
                return false;
            }
            if r != -1 {
                // Pre-4.17 kernel treated MAP_FIXED_NOREPLACE as a hint.
                unsafe {
                    libc::syscall(libc::SYS_munmap, r, n);
                }
                return false;
            }
            let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            let freed_eff = match RESV_LEARNER.lock() {
                Ok(lr) => lr.effective_freed(freed),
                Err(_) => freed,
            };
            if errno != libc::EEXIST {
                return false;
            }
            if !freed_eff {
                // SAFETY: `msync(..., MS_ASYNC)` only verifies the whole range is mapped.
                let mapped = unsafe { libc::msync(lo as *mut c_void, n, libc::MS_ASYNC) == 0 };
                if mapped {
                    return false;
                }
            }
            let mut pr = [PnMemProtRun::default(); 64];
            let mut dummy_lines = 0u64;
            let lines_ptr = if maps_lines.is_null() {
                &mut dummy_lines
            } else {
                unsafe { &mut *maps_lines }
            };
            let k = match std::fs::File::open("/proc/self/maps") {
                Ok(f) => crate::prot_runs::prot_runs(
                    std::io::BufReader::new(f),
                    lo,
                    lo.saturating_add(n as u64),
                    &mut pr,
                    lines_ptr,
                ),
                Err(_) => 0,
            };
            let mut i = 0usize;
            while i < k {
                let want = if freed_eff { PROT_NONE } else { pr[i].prot };
                if pr[i].prot != want || pr[i].prot < 0 {
                    break;
                }
                i += 1;
            }
            if k > 0 && i == k {
                let msg = match RESV_LEARNER.lock() {
                    Ok(mut lr) => {
                        let m = lr.on_runs_ok(freed_eff, k, || {
                            let mut buf = [0u8; 512];
                            unsafe {
                                crate::stats::pn_mem_maps_line_of(
                                    lo,
                                    buf.as_mut_ptr().cast::<c_char>(),
                                    buf.len(),
                                );
                            }
                            CStr::from_bytes_until_nul(&buf)
                                .map(|c| c.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        });
                        if lr.resv() >= 0 {
                            RESV_STATE.store(lr.resv(), Ordering::Release);
                        }
                        m
                    }
                    Err(_) => None,
                };
                if let Some(text) = msg {
                    emit_log(log_cb, 1, &text);
                }
                return false;
            }
            if let Ok(mut lr) = RESV_LEARNER.lock() {
                if let Some(msg) = lr.on_intruder(freed_in, k) {
                    RESV_STATE.store(lr.resv(), Ordering::Release);
                    emit_log(log_cb, 1, msg);
                }
            }
            if HOLE_RED_N.fetch_add(1, Ordering::Relaxed) < RED_LIMIT {
                let label = if what.is_null() {
                    "pool memory"
                } else {
                    unsafe { CStr::from_ptr(what) }.to_str().unwrap_or("pool memory")
                };
                let (odd_lo, odd_hi, odd_prot) = if i < k {
                    (pr[i].lo, pr[i].hi, pr[i].prot)
                } else {
                    (0, 0, -2)
                };
                let red = format!(
                    "{label} {lo:#x}+{n:#x}: the range is not as the driver left it (another mapping took all or part of it while it was not mapped; first odd piece {odd_lo:#x}-{odd_hi:#x} prot {odd_prot}, {k} pieces): the guest's pages replace it"
                );
                emit_log(log_cb, 2, &red);
            }
            true
        }
    }))
    .unwrap_or(true)
}

// ---------- Deferred Vulkan free policy (DM_VK_DEFER_FREE) ----------

static DEFER_FREE_LOGGED: AtomicBool = AtomicBool::new(false);

/// Returns whether a give-back should defer `vkFreeMemory` until the GPU passes the fence.
/// Config `defer_cfg` (`DM_VK_DEFER_FREE`) applies only to non-alias, non-drop-pages give-backs
/// on drivers that keep their reservation after `vkFreeMemory` (`frees_late`) and are not hung.
pub fn should_defer_free(
    gb_later: bool,
    t_needs: bool,
    drop_pages: bool,
    fd_alias: bool,
    defer_cfg: bool,
    frees_late: bool,
    hung: bool,
) -> bool {
    let late = (gb_later && !t_needs) || (!drop_pages && !fd_alias && defer_cfg);
    late && frees_late && !hung
}

/// C ABI wrapper for [`should_defer_free`].
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_should_defer_free(
    gb_later: bool,
    t_needs: bool,
    drop_pages: bool,
    fd_alias: bool,
    defer_cfg: bool,
    frees_late: bool,
    hung: bool,
) -> bool {
    should_defer_free(
        gb_later, t_needs, drop_pages, fd_alias, defer_cfg, frees_late, hung,
    )
}

/// Returns `true` the first time `DM_VK_DEFER_FREE=1` is observed so the caller logs it once.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_defer_free_first_log(enabled: bool) -> bool {
    enabled && !DEFER_FREE_LOGGED.swap(true, Ordering::Relaxed)
}

// ---------- Hole protection run assembly (unplace / compact) ----------

const HOLE_RUN_MAX: usize = 256;

/// Builds a flat run list covering the `holes` inside `[lo, hi)`. When `gaps` is `true`, the
/// placed spans between holes are emitted as single `PROT_READ | PROT_WRITE` runs (for
/// `unplace()`). Any hole whose reader returns `0` is recorded as `PROT_NONE` and sets `bad`.
pub fn assemble_hole_runs(
    holes: &[PnMemRange],
    lo: u64,
    hi: u64,
    gaps: bool,
    mut read_hole: impl FnMut(u64, u64, &mut [PnMemProtRun]) -> usize,
) -> (Vec<PnMemProtRun>, bool) {
    let mut out = Vec::with_capacity(holes.len().saturating_mul(2).saturating_add(1));
    let mut tmp = [PnMemProtRun::default(); HOLE_RUN_MAX];
    let mut at = lo;
    let mut bad = false;
    for i in 0..=holes.len() {
        let gl = at;
        let ge = if i < holes.len() { holes[i].lo } else { hi };
        let mut k = 0usize;
        if i < holes.len() {
            k = read_hole(holes[i].lo, holes[i].hi, &mut tmp);
            if k == 0 {
                tmp[0] = PnMemProtRun {
                    lo: holes[i].lo,
                    hi: holes[i].hi,
                    prot: PROT_NONE,
                };
                k = 1;
                bad = true;
            }
        }
        if gaps && ge > gl {
            out.push(PnMemProtRun {
                lo: gl,
                hi: ge,
                prot: PROT_READ | PROT_WRITE,
            });
        }
        out.extend_from_slice(&tmp[..k.min(HOLE_RUN_MAX)]);
        if i < holes.len() {
            at = holes[i].hi;
        }
    }
    (out, bad)
}

/// C ABI wrapper around [`assemble_hole_runs`]. Caller frees non-null return with
/// [`pn_mem_hole_runs_free`].
///
/// # Safety
/// `holes` must be readable for `nh` items when `nh > 0`; `out_n` and `out_bad` must be null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_hole_runs_build(
    holes: *const PnMemRange,
    nh: usize,
    lo: u64,
    hi: u64,
    gaps: bool,
    read_fn: Option<extern "C" fn(*mut c_void, u64, u64, *mut PnMemProtRun, usize) -> usize>,
    ctx: *mut c_void,
    out_n: *mut usize,
    out_bad: *mut bool,
) -> *mut PnMemProtRun {
    catch_unwind(AssertUnwindSafe(|| {
        let hole_slice = if holes.is_null() || nh == 0 {
            &[]
        } else {
            unsafe { core::slice::from_raw_parts(holes, nh) }
        };
        let (vec, bad) =
            assemble_hole_runs(hole_slice, lo, hi, gaps, |hlo, hhi, buf| match read_fn {
                Some(f) => f(ctx, hlo, hhi, buf.as_mut_ptr(), buf.len()),
                None => 0,
            });
        let boxed = vec.into_boxed_slice();
        let len = boxed.len();
        let ptr = Box::into_raw(boxed).cast::<PnMemProtRun>();
        if let Some(n_out) = unsafe { out_n.as_mut() } {
            *n_out = len;
        }
        if let Some(bad_out) = unsafe { out_bad.as_mut() } {
            *bad_out = bad;
        }
        ptr
    }))
    .unwrap_or(core::ptr::null_mut())
}

/// Frees a buffer returned by [`pn_mem_hole_runs_build`].
///
/// # Safety
/// `(ptr, len)` must come from a single call to [`pn_mem_hole_runs_build`] or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_hole_runs_free(ptr: *mut PnMemProtRun, len: usize) {
    if ptr.is_null() {
        return;
    }
    let slice_ptr = core::ptr::slice_from_raw_parts_mut(ptr, len);
    // SAFETY: pointer and length came from `Box::into_raw(vec.into_boxed_slice())`.
    let _ = unsafe { Box::from_raw(slice_ptr) };
}

// ---------- Segment neighbor description (DM_VK_NANSCAN) ----------

/// Compact description of one placed segment for [`pn_mem_format_describe`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnMemDescSeg {
    pub lo: u64,
    pub hi: u64,
    pub refs: i32,
    pub mem: u64,
}

/// Formats `nsg` and up to 3 neighbor segments around `hit_idx` into `out[..cap]`.
///
/// # Safety
/// `segs` must be null or readable for `seg_count` entries; `out` must be null or hold `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_format_describe(
    nsg: i32,
    hit_idx: i32,
    segs: *const PnMemDescSeg,
    seg_count: usize,
    out: *mut c_char,
    cap: usize,
) {
    if out.is_null() || cap == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let slice = if segs.is_null() || seg_count == 0 {
            &[]
        } else {
            unsafe { core::slice::from_raw_parts(segs, seg_count) }
        };
        let mut s = format!("{nsg} segments; ");
        for (idx, seg) in slice.iter().enumerate() {
            let star = if idx as i32 == hit_idx { "*" } else { "" };
            let _ = write!(
                s,
                "{star}[{:#x}-{:#x} refs {} mem {:#x}] ",
                seg.lo, seg.hi, seg.refs, seg.mem
            );
        }
        unsafe { write_cstr(&s, out, cap) };
    }));
}

/// Reads `n` bytes from guest GPU address `addr` (either direct placed memory or split across
/// virtual-pool sparse mappings) into `out` (or probes readability when `out` is null).
///
/// # Safety
/// When `out` is non-null, it must be writable for `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_cpu_read_gpu(
    addr: u64,
    n: u64,
    out: *mut u8,
    is_placed: Option<extern "C" fn(*mut c_void, u64, u64) -> bool>,
    sparse_run: Option<extern "C" fn(*mut c_void, u64, u64, *mut u64) -> u64>,
    read_plat: Option<extern "C" fn(*mut c_void, u64, *mut u8, usize) -> i32>,
    is_unmapped: Option<extern "C" fn(*mut c_void, u64, u64) -> bool>,
    ctx: *mut c_void,
) -> bool {
    if n == 0 {
        return true;
    }
    let placed_fn = match is_placed {
        Some(f) => f,
        None => return false,
    };
    if placed_fn(ctx, addr, n) {
        if !out.is_null() {
            let src = core::ptr::with_exposed_provenance::<u8>(addr as usize);
            unsafe { core::ptr::copy_nonoverlapping(src, out, n as usize) };
        }
        return true;
    }
    let sparse_fn = match sparse_run {
        Some(f) => f,
        None => return false,
    };
    let mut done = 0u64;
    while done < n {
        let mut phys = 0u64;
        let k = sparse_fn(ctx, addr + done, n - done, &mut phys);
        if k == 0 {
            return false;
        }
        if !out.is_null() {
            if placed_fn(ctx, phys, k) {
                let src = core::ptr::with_exposed_provenance::<u8>(phys as usize);
                unsafe { core::ptr::copy_nonoverlapping(src, out.add(done as usize), k as usize) };
            } else {
                let rp = match read_plat {
                    Some(f) => f,
                    None => return false,
                };
                if rp(ctx, phys, unsafe { out.add(done as usize) }, k as usize) != 0 {
                    return false;
                }
            }
        } else if !placed_fn(ctx, phys, k) {
            if let Some(um) = is_unmapped {
                if um(ctx, phys, k) {
                    return false;
                }
            }
        }
        done += k;
    }
    true
}

// ---------- Storage buffer tail action (BotW #731 Cause #9) ----------

/// Action returned by [`decide_buf_tail_action`] when a storage buffer's first placed segment
/// ends before its declared length.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PnBufTailAction {
    None = 0,
    PlacePool = 1,
    CompactHole = 2,
    QueueJoin = 3,
}

/// Decides what the cold `vka_mem_buf_join` fallback should do when a buffer `[addr, addr + len)`
/// has its first placed run ending at `addr + run`.
///
/// Never widens past an actual pool end: `PlacePool` and `CompactHole` are returned only when a
/// live pool overlaps `[addr + run, addr + len)`.
pub fn decide_buf_tail_action(
    addr: u64,
    len: u64,
    run: u64,
    next_placed: bool,
    hole_over_tail: bool,
    pool_over_tail: bool,
    has_lazy_pool: bool,
) -> PnBufTailAction {
    if run == 0 || run >= len || addr.checked_add(len).is_none() {
        return PnBufTailAction::None;
    }
    if next_placed {
        return PnBufTailAction::QueueJoin;
    }
    if !pool_over_tail {
        return PnBufTailAction::None;
    }
    if hole_over_tail {
        return PnBufTailAction::CompactHole;
    }
    if has_lazy_pool {
        return PnBufTailAction::PlacePool;
    }
    PnBufTailAction::None
}

/// C ABI wrapper for [`decide_buf_tail_action`].
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_buf_tail_action(
    addr: u64,
    len: u64,
    run: u64,
    next_placed: bool,
    hole_over_tail: bool,
    pool_over_tail: bool,
    has_lazy_pool: bool,
) -> PnBufTailAction {
    decide_buf_tail_action(
        addr,
        len,
        run,
        next_placed,
        hole_over_tail,
        pool_over_tail,
        has_lazy_pool,
    )
}

// ---------- Lock-free swap history ring & crash-report explanation ----------

const SWHIST_CAP: usize = 64;
const SWHIST_MAX_SHOWN: usize = 6;

struct StackLine {
    buf: [u8; 256],
    len: usize,
}

impl StackLine {
    const fn new() -> Self {
        Self {
            buf: [0u8; 256],
            len: 0,
        }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl core::fmt::Write for StackLine {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let room = self.buf.len().saturating_sub(self.len);
        if room == 0 {
            return Ok(());
        }
        let mut n = s.len().min(room);
        while n > 0 && !s.is_char_boundary(n) {
            n -= 1;
        }
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

struct SwapHist {
    lo: [AtomicU64; SWHIST_CAP],
    hi: [AtomicU64; SWHIST_CAP],
    end_ns: [AtomicU64; SWHIST_CAP],
    by: [AtomicU64; SWHIST_CAP],
    count: AtomicU32,
}

impl SwapHist {
    const fn new() -> Self {
        Self {
            lo: [const { AtomicU64::new(0) }; SWHIST_CAP],
            hi: [const { AtomicU64::new(0) }; SWHIST_CAP],
            end_ns: [const { AtomicU64::new(0) }; SWHIST_CAP],
            by: [const { AtomicU64::new(0) }; SWHIST_CAP],
            count: AtomicU32::new(0),
        }
    }

    fn record(&self, lo: u64, hi: u64, end_ns: u64, by: u64) {
        let idx = (self.count.load(Ordering::Relaxed) as usize) % SWHIST_CAP;
        self.lo[idx].store(lo, Ordering::Relaxed);
        self.hi[idx].store(hi, Ordering::Relaxed);
        self.end_ns[idx].store(end_ns, Ordering::Relaxed);
        self.by[idx].store(by, Ordering::Relaxed);
        self.count.fetch_add(1, Ordering::Release);
    }

    #[allow(clippy::too_many_arguments)]
    fn explain(
        &self,
        addr: u64,
        in_seg: bool,
        seg_lo: u64,
        seg_hi: u64,
        seg_refs: i32,
        seg_fd_alias: bool,
        nsg: i32,
        now_ns: u64,
        sym_off: impl Fn(u64) -> u64,
        mut emit: impl FnMut(&str),
    ) {
        let mut line = StackLine::new();
        if in_seg {
            let mib = seg_hi.saturating_sub(seg_lo) as f64 / 1_048_576.0;
            let alias = if seg_fd_alias { ", exported alias" } else { "" };
            let _ = write!(
                line,
                "[dm] fault placed: segment {seg_lo:#x}-{seg_hi:#x} ({mib:.1} MiB), {seg_refs} references{alias}; {nsg} segments"
            );
        } else {
            let _ = write!(
                line,
                "[dm] fault placed: in no placed segment ({nsg} segments)"
            );
        }
        emit(line.as_str());

        let n = self.count.load(Ordering::Acquire);
        let kept = (n as usize).min(SWHIST_CAP);
        let mut shown = 0usize;
        for i in 0..kept {
            let h = (n.wrapping_sub(1).wrapping_sub(i as u32) as usize) % SWHIST_CAP;
            let lo = self.lo[h].load(Ordering::Relaxed);
            let hi = self.hi[h].load(Ordering::Relaxed);
            if addr < lo || addr >= hi {
                continue;
            }
            let end_ns = self.end_ns[h].load(Ordering::Relaxed);
            let by = self.by[h].load(Ordering::Relaxed);
            let off = if by != 0 { sym_off(by) } else { 0 };
            let age_s = now_ns.wrapping_sub(end_ns) as f64 / 1e9;
            line.clear();
            let _ = write!(
                line,
                "[dm] fault placed: swap {} of the last {kept} over it: {lo:#x}-{hi:#x}, {age_s:.1} s ago, run from libnxhost+{off:#x}",
                i + 1
            );
            emit(line.as_str());
            shown += 1;
            if shown >= SWHIST_MAX_SHOWN {
                break;
            }
        }
        if shown == 0 {
            line.clear();
            let _ = write!(
                line,
                "[dm] fault placed: none of the last {kept} swaps (of {n}) covered it"
            );
            emit(line.as_str());
        }
    }
}

static SWHIST: SwapHist = SwapHist::new();

/// Records one completed swap in the lock-free crash-report history ring.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_swhist_record(lo: u64, hi: u64, end_ns: u64, by: *const c_void) {
    SWHIST.record(lo, hi, end_ns, by as usize as u64);
}

/// Formats the placed-segment and recent-swap crash report lines without locking or allocating.
///
/// # Safety
/// `sym_off` and `emit` (when provided) must be async-signal-safe and avoid re-entering this ring.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_mem_fault_explain(
    addr: u64,
    in_seg: bool,
    seg_lo: u64,
    seg_hi: u64,
    seg_refs: i32,
    seg_fd_alias: bool,
    nsg: i32,
    now_ns: u64,
    sym_off: Option<extern "C" fn(*const c_void) -> usize>,
    emit: Option<extern "C" fn(*const c_char, usize)>,
) {
    let Some(emit_fn) = emit else {
        return;
    };
    SWHIST.explain(
        addr,
        in_seg,
        seg_lo,
        seg_hi,
        seg_refs,
        seg_fd_alias,
        nsg,
        now_ns,
        |by| match sym_off {
            Some(f) => f(core::ptr::with_exposed_provenance::<c_void>(by as usize)) as u64,
            None => 0,
        },
        |s| emit_fn(s.as_ptr().cast::<c_char>(), s.len()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logq_frames_multiple_lines_and_truncates_at_capacity() {
        let mut q = LogQueue::new();
        q.push(b"first line");
        q.push(b"second line");
        let mut got = Vec::new();
        q.flush(|l| got.push(String::from_utf8(l.to_vec()).unwrap()));
        assert_eq!(got, vec!["first line", "second line"]);

        // Empty flush emits nothing.
        got.clear();
        q.flush(|l| got.push(String::from_utf8(l.to_vec()).unwrap()));
        assert!(got.is_empty());

        // Oversized line truncates cleanly and leaves space for newline + NUL.
        let big = vec![b'x'; LOGQ_CAP + 100];
        q.push(&big);
        assert_eq!(q.len, LOGQ_CAP - 1);
        q.push(b"dropped");
        assert_eq!(q.len, LOGQ_CAP - 1);
        q.flush(|l| got.push(String::from_utf8(l.to_vec()).unwrap()));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].len(), LOGQ_CAP - 2);
    }

    #[test]
    fn prefault_state_reports_refused_once_and_progress_cadence() {
        let mut st = PrefaultState::new();
        st.record(1 << 20, 500_000, 0);
        let (r1, p1) = st.pending_lines();
        assert!(r1.is_none());
        assert_eq!(
            p1.as_deref(),
            Some("placed memory: 1.0 MiB faulted in so far, 0.5 ms")
        );

        st.record(1 << 20, 500_000, 22);
        let (r2, p2) = st.pending_lines();
        assert!(r2.unwrap().contains("errno 22"));
        assert!(p2.is_some());

        // Refused line emitted only once; count 3 still logs, count 4 stays quiet.
        st.record(0, 0, 22);
        let (r3, p3) = st.pending_lines();
        assert!(r3.is_none());
        assert!(p3.is_some());

        st.record(0, 0, 0);
        let (r4, p4) = st.pending_lines();
        assert!(r4.is_none());
        assert!(p4.is_none());

        // Count 256 logs again.
        while st.nlog < 256 {
            st.record(0, 0, 0);
        }
        assert!(st.pending_lines().1.is_some());
    }

    #[test]
    fn resv_learner_transitions_match_driver_rules() {
        // Free range immediately locks learner to 0.
        let mut l0 = ResvLearner::new();
        assert!(l0.on_range_free(false).is_none());
        assert_eq!(l0.resv(), -1);
        assert!(l0.on_range_free(true).is_some());
        assert_eq!(l0.resv(), 0);
        assert!(l0.on_range_free(true).is_none());

        // Four consecutive clean PROT_NONE single-piece give-backs learn 1.
        let mut l1 = ResvLearner::new();
        for _ in 0..3 {
            assert!(l1.on_runs_ok(true, 1, || "line".to_string()).is_none());
            assert_eq!(l1.resv(), -1);
        }
        let msg = l1.on_runs_ok(true, 1, || "0-1000 ---p".to_string());
        assert!(msg.unwrap().contains("0-1000 ---p"));
        assert_eq!(l1.resv(), 1);
        assert!(!l1.effective_freed(true));
        assert!(!l1.effective_freed(false));

        // Intruder during non-freed path or empty read (k == 0) does not lock learner to 0.
        let mut l2 = ResvLearner::new();
        assert!(l2.on_intruder(false, 2).is_none());
        assert!(l2.on_intruder(true, 0).is_none());
        assert_eq!(l2.resv(), -1);
        assert!(l2.on_intruder(true, 2).is_some());
        assert_eq!(l2.resv(), 0);
    }

    #[test]
    fn should_defer_free_respects_all_guards() {
        assert!(!should_defer_free(
            false, false, false, false, false, true, false
        ));
        assert!(should_defer_free(
            false, false, false, false, true, true, false
        ));
        assert!(!should_defer_free(
            false, false, true, false, true, true, false
        ));
        assert!(!should_defer_free(
            false, false, false, true, true, true, false
        ));
        assert!(!should_defer_free(
            false, false, false, false, true, false, false
        ));
        assert!(!should_defer_free(
            false, false, false, false, true, true, true
        ));
        assert!(should_defer_free(
            true, false, false, false, false, true, false
        ));
        assert!(!should_defer_free(
            true, true, false, false, false, true, false
        ));
        assert!(should_defer_free(
            true, false, true, true, false, true, false
        ));
    }

    #[test]
    fn assemble_hole_runs_handles_gaps_and_unreadable_holes() {
        let holes = [
            PnMemRange {
                lo: 0x2000,
                hi: 0x4000,
            },
            PnMemRange {
                lo: 0x6000,
                hi: 0x7000,
            },
        ];
        let (with_gaps, bad) = assemble_hole_runs(&holes, 0x1000, 0x9000, true, |lo, hi, buf| {
            if lo == 0x6000 {
                return 0;
            }
            buf[0] = PnMemProtRun {
                lo,
                hi,
                prot: PROT_READ,
            };
            1
        });
        assert!(bad);
        assert_eq!(
            with_gaps,
            vec![
                PnMemProtRun {
                    lo: 0x1000,
                    hi: 0x2000,
                    prot: PROT_READ | PROT_WRITE,
                },
                PnMemProtRun {
                    lo: 0x2000,
                    hi: 0x4000,
                    prot: PROT_READ,
                },
                PnMemProtRun {
                    lo: 0x4000,
                    hi: 0x6000,
                    prot: PROT_READ | PROT_WRITE,
                },
                PnMemProtRun {
                    lo: 0x6000,
                    hi: 0x7000,
                    prot: PROT_NONE,
                },
                PnMemProtRun {
                    lo: 0x7000,
                    hi: 0x9000,
                    prot: PROT_READ | PROT_WRITE,
                },
            ]
        );

        let (no_gaps, bad2) = assemble_hole_runs(&holes, 0x1000, 0x9000, false, |lo, hi, buf| {
            buf[0] = PnMemProtRun {
                lo,
                hi,
                prot: PROT_NONE,
            };
            1
        });
        assert!(!bad2);
        assert_eq!(no_gaps.len(), 2);
        assert_eq!(no_gaps[0].lo, 0x2000);
        assert_eq!(no_gaps[1].hi, 0x7000);
    }

    #[test]
    fn format_describe_marks_hit_segment() {
        let segs = [
            PnMemDescSeg {
                lo: 0x1000,
                hi: 0x2000,
                refs: 1,
                mem: 0xaa,
            },
            PnMemDescSeg {
                lo: 0x2000,
                hi: 0x5000,
                refs: 2,
                mem: 0xbb,
            },
        ];
        let mut buf = [0 as c_char; 256];
        unsafe {
            pn_mem_format_describe(2, 1, segs.as_ptr(), segs.len(), buf.as_mut_ptr(), buf.len());
        }
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap();
        assert_eq!(
            s,
            "2 segments; [0x1000-0x2000 refs 1 mem 0xaa] *[0x2000-0x5000 refs 2 mem 0xbb] "
        );
    }

    #[test]
    fn cpu_read_gpu_handles_empty_direct_and_sparse_runs() {
        assert!(unsafe {
            pn_mem_cpu_read_gpu(
                0,
                0,
                core::ptr::null_mut(),
                None,
                None,
                None,
                None,
                core::ptr::null_mut(),
            )
        });

        let src = [10u8, 20, 30, 40, 50, 60, 70, 80];
        let src_addr = src.as_ptr().expose_provenance() as u64;
        let mut dst = [0u8; 8];
        extern "C" fn placed_exact(ctx: *mut c_void, addr: u64, len: u64) -> bool {
            let base = ctx as usize as u64;
            addr >= base && addr + len <= base + 8
        }
        let ok = unsafe {
            pn_mem_cpu_read_gpu(
                src_addr,
                8,
                dst.as_mut_ptr(),
                Some(placed_exact),
                None,
                None,
                None,
                src_addr as usize as *mut c_void,
            )
        };
        assert!(ok);
        assert_eq!(dst, src);

        // Sparse split: first 4 bytes at src+4, next 4 bytes via read_plat.
        struct Ctx {
            base: u64,
        }
        extern "C" fn placed_tail(ctx: *mut c_void, addr: u64, len: u64) -> bool {
            let c = unsafe { &*(ctx as *const Ctx) };
            addr >= c.base + 4 && addr + len <= c.base + 8
        }
        extern "C" fn sparse_split(ctx: *mut c_void, addr: u64, len: u64, phys: *mut u64) -> u64 {
            let c = unsafe { &*(ctx as *const Ctx) };
            if addr == 0x2000 {
                unsafe { *phys = c.base + 4 };
                len.min(4)
            } else if addr == 0x2004 {
                unsafe { *phys = 0x9000 };
                len.min(4)
            } else {
                0
            }
        }
        extern "C" fn read_plat(_ctx: *mut c_void, phys: u64, dst: *mut u8, len: usize) -> i32 {
            if phys != 0x9000 || len != 4 {
                return -1;
            }
            let bytes = [1u8, 2, 3, 4];
            unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, 4) };
            0
        }
        let mut ctx = Ctx { base: src_addr };
        let mut out = [0u8; 8];
        let ok_sparse = unsafe {
            pn_mem_cpu_read_gpu(
                0x2000,
                8,
                out.as_mut_ptr(),
                Some(placed_tail),
                Some(sparse_split),
                Some(read_plat),
                None,
                (&mut ctx as *mut Ctx).cast::<c_void>(),
            )
        };
        assert!(ok_sparse);
        assert_eq!(out, [50, 60, 70, 80, 1, 2, 3, 4]);
    }

    #[test]
    fn buf_tail_action_handles_botw_page_boundary_cases() {
        let addr = 0x0040_cef4_6a00_u64;
        let len = 0x750u64;
        let run = 0x600u64;
        assert_eq!(
            decide_buf_tail_action(addr, len, 0, true, true, true, true),
            PnBufTailAction::None
        );
        assert_eq!(
            decide_buf_tail_action(addr, len, len, true, true, true, true),
            PnBufTailAction::None
        );
        assert_eq!(
            decide_buf_tail_action(u64::MAX - 0x10, 0x20, 0x10, true, true, true, true),
            PnBufTailAction::None
        );
        assert_eq!(
            decide_buf_tail_action(addr, len, run, true, false, false, false),
            PnBufTailAction::QueueJoin
        );
        assert_eq!(
            decide_buf_tail_action(addr, len, run, false, true, false, true),
            PnBufTailAction::None
        );
        assert_eq!(
            decide_buf_tail_action(addr, len, run, false, true, true, false),
            PnBufTailAction::CompactHole
        );
        assert_eq!(
            decide_buf_tail_action(addr, len, run, false, false, true, true),
            PnBufTailAction::PlacePool
        );
        assert_eq!(
            decide_buf_tail_action(addr, len, run, false, false, true, false),
            PnBufTailAction::None
        );
    }

    #[test]
    fn swap_hist_reports_newest_first_max_six_and_miss() {
        let hist = SwapHist::new();
        let mut lines = Vec::new();
        hist.explain(
            0x5000,
            false,
            0,
            0,
            0,
            false,
            3,
            10_000_000_000,
            |_| 0,
            |s| {
                lines.push(s.to_owned());
            },
        );
        assert_eq!(
            lines,
            vec![
                "[dm] fault placed: in no placed segment (3 segments)",
                "[dm] fault placed: none of the last 0 swaps (of 0) covered it",
            ]
        );

        lines.clear();
        for i in 0u64..10 {
            let (lo, hi) = if i == 2 || i == 7 {
                (0x9000, 0xa000)
            } else {
                (0x4000, 0x6000)
            };
            hist.record(lo, hi, (i + 1) * 1_000_000_000, 0x1000 + i);
        }
        hist.explain(
            0x5000,
            true,
            0x4000,
            0x60_0000 + 0x4000,
            2,
            true,
            5,
            12_000_000_000,
            |by| by - 0x1000,
            |s| lines.push(s.to_owned()),
        );
        assert_eq!(lines.len(), 1 + SWHIST_MAX_SHOWN);
        assert_eq!(
            lines[0],
            "[dm] fault placed: segment 0x4000-0x604000 (6.0 MiB), 2 references, exported alias; 5 segments"
        );
        assert!(lines[1].starts_with("[dm] fault placed: swap 1 of the last 10 over it: 0x4000-0x6000, 2.0 s ago, run from libnxhost+0x9"));
        assert!(lines[2].starts_with("[dm] fault placed: swap 2 of the last 10 over it: 0x4000-0x6000, 3.0 s ago, run from libnxhost+0x8"));
        assert!(lines[3].starts_with("[dm] fault placed: swap 4 of the last 10 over it: 0x4000-0x6000, 5.0 s ago, run from libnxhost+0x6"));

        // Wrap past SWHIST_CAP (64): kept saturates at 64.
        for i in 0u64..70 {
            hist.record(0x1000, 0x2000, i * 1_000_000, 0);
        }
        lines.clear();
        hist.explain(
            0x5000,
            false,
            0,
            0,
            0,
            false,
            1,
            0,
            |_| 0,
            |s| {
                lines.push(s.to_owned());
            },
        );
        assert_eq!(
            lines[1],
            "[dm] fault placed: none of the last 64 swaps (of 80) covered it"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unmap_note_and_prefault_work_on_real_mapping() {
        let before_total = UNMAP_TOTAL.load(Ordering::Relaxed);
        let before_kept = UNMAP_KEPT.load(Ordering::Relaxed);
        pn_mem_unmap_note(core::ptr::null());
        assert_eq!(UNMAP_TOTAL.load(Ordering::Relaxed), before_total);

        // SAFETY: anonymous mapping for test only.
        let p = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                8192,
                PROT_READ | PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(p, libc::MAP_FAILED);
        pn_mem_unmap_note(p);
        assert_eq!(UNMAP_TOTAL.load(Ordering::Relaxed), before_total + 1);
        assert_eq!(UNMAP_KEPT.load(Ordering::Relaxed), before_kept + 1);

        let lo = p as usize as u64;
        unsafe { pn_mem_prefault(lo, lo + 8192, None) };
        unsafe {
            pn_mem_prefault_lines(Some(noop_emit));
            libc::munmap(p, 8192);
        }
        pn_mem_unmap_note(p);
        assert_eq!(UNMAP_TOTAL.load(Ordering::Relaxed), before_total + 2);
        assert_eq!(UNMAP_KEPT.load(Ordering::Relaxed), before_kept + 1);
    }

    #[cfg(unix)]
    extern "C" fn noop_emit(_s: *const c_char) {}
}
