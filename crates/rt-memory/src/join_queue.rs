// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Bounded queues for deferred same-pool part joins (`g_join`) and targeted cross-pool
//! virtual-pool joins (`g_rjoin`) moved from `engine/gfx/vk_android/vka_mem.c`.
//!
//! Callers serialize pool-state inspection under `g_pmu`; this module's mutex is a strict leaf
//! lock and atomic counts (`pn_mem_joinq_count`, `pn_mem_rjoinq_count`) allow lock-free fast-path
//! skips in `vka_mem_join_due`.

use core::ffi::{c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

const JOIN_CAP: usize = 32;

/// One queued same-pool part join request.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnJoinReq {
    pub id: u64,
    pub a: u64,
    pub e: u64,
    /// Borrowed static literal pointer passed through from C without dereferencing in Rust.
    pub why: *const c_char,
}

// SAFETY: `why` is only passed through as an opaque static literal address from C.
unsafe impl Send for PnJoinReq {}

impl Default for PnJoinReq {
    fn default() -> Self {
        Self {
            id: 0,
            a: 0,
            e: 0,
            why: core::ptr::null(),
        }
    }
}

/// One queued cross-pool virtual-pool join request.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnRjoinReq {
    pub a: u64,
    pub e: u64,
    /// Borrowed static literal pointer passed through from C without dereferencing in Rust.
    pub why: *const c_char,
}

// SAFETY: `why` is only passed through as an opaque static literal address from C.
unsafe impl Send for PnRjoinReq {}

impl Default for PnRjoinReq {
    fn default() -> Self {
        Self {
            a: 0,
            e: 0,
            why: core::ptr::null(),
        }
    }
}

/// Result of popping one ready same-pool join request together with an optional peeked neighbor.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PnJoinPop {
    pub req: PnJoinReq,
    pub next: PnJoinReq,
    pub has_next: bool,
    pub pool_idx: i32,
}

struct JoinQueue {
    items: [PnJoinReq; JOIN_CAP],
    len: usize,
}

impl JoinQueue {
    const fn new() -> Self {
        Self {
            items: [PnJoinReq {
                id: 0,
                a: 0,
                e: 0,
                why: core::ptr::null(),
            }; JOIN_CAP],
            len: 0,
        }
    }

    fn push(&mut self, id: u64, a: u64, e: u64, why: *const c_char, join_cap: u64) -> bool {
        for cur in self.items.iter().take(self.len) {
            if cur.id == id && cur.a == a && cur.e == e {
                return true;
            }
        }
        if join_cap == 0 || self.len == JOIN_CAP {
            return false;
        }
        self.items[self.len] = PnJoinReq { id, a, e, why };
        self.len += 1;
        true
    }

    /// Drops requests whose pool state is gone/whole (`<= 0`). Returns `true` if any request is
    /// ready (`state == 1`).
    fn prune(&mut self, mut state: impl FnMut(u64) -> i32) -> bool {
        let mut any_ready = false;
        for item in self.items.iter().take(self.len) {
            if state(item.id) == 1 {
                any_ready = true;
                break;
            }
        }
        if !any_ready {
            let mut w = 0usize;
            for j in 0..self.len {
                if state(self.items[j].id) == 2 {
                    self.items[w] = self.items[j];
                    w += 1;
                }
            }
            self.len = w;
        }
        any_ready
    }

    /// Pops the first request whose pool is ready (`state == 1`), dropping gone/whole (`<= 0`)
    /// requests encountered along the way, and peeks at the swapped-in entry without consuming it.
    fn pop_ready(&mut self, mut state: impl FnMut(u64, &mut i32) -> i32) -> Option<PnJoinPop> {
        let mut j = 0usize;
        let mut picked = None;
        let mut pool_idx = -1i32;
        while j < self.len {
            let mut idx = -1i32;
            let st = state(self.items[j].id, &mut idx);
            if st <= 0 {
                self.len -= 1;
                self.items[j] = self.items[self.len];
                continue;
            }
            if st == 1 {
                picked = Some(j);
                pool_idx = idx;
                break;
            }
            j += 1;
        }
        let r = picked?;
        let req = self.items[r];
        self.len -= 1;
        self.items[r] = self.items[self.len];
        let (next, has_next) = if r < self.len {
            (self.items[r], true)
        } else {
            (req, false)
        };
        Some(PnJoinPop {
            req,
            next,
            has_next,
            pool_idx,
        })
    }
}

struct RjoinQueue {
    items: [PnRjoinReq; JOIN_CAP],
    len: usize,
}

impl RjoinQueue {
    const fn new() -> Self {
        Self {
            items: [PnRjoinReq {
                a: 0,
                e: 0,
                why: core::ptr::null(),
            }; JOIN_CAP],
            len: 0,
        }
    }

    fn covered(&self, a: u64, e: u64) -> bool {
        for item in self.items.iter().take(self.len) {
            if item.a <= a && item.e >= e {
                return true;
            }
        }
        false
    }

    fn push(&mut self, a: u64, e: u64, why: *const c_char) -> bool {
        if self.covered(a, e) {
            return true;
        }
        if self.len == JOIN_CAP {
            return false;
        }
        self.items[self.len] = PnRjoinReq { a, e, why };
        self.len += 1;
        true
    }

    fn pop(&mut self) -> Option<PnRjoinReq> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.items[self.len])
    }
}

static JOINQ: Mutex<JoinQueue> = Mutex::new(JoinQueue::new());
static JOINQ_COUNT: AtomicI32 = AtomicI32::new(0);

static RJOINQ: Mutex<RjoinQueue> = Mutex::new(RjoinQueue::new());
static RJOINQ_COUNT: AtomicI32 = AtomicI32::new(0);

/// Lock-free count of queued same-pool part joins.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_joinq_count() -> i32 {
    JOINQ_COUNT.load(Ordering::Relaxed)
}

/// Queues a same-pool part join request; deduplicates exact `(id, a, e)` matches.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_joinq_push(
    id: u64,
    a: u64,
    e: u64,
    why: *const c_char,
    join_cap: u64,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(mut q) = JOINQ.lock() else {
            return false;
        };
        let ok = q.push(id, a, e, why, join_cap);
        JOINQ_COUNT.store(q.len as i32, Ordering::Relaxed);
        ok
    }))
    .unwrap_or(false)
}

/// Drops gone/whole entries if no queued request is ready (`state == 1`). Returns `true` when at
/// least one ready request exists.
///
/// # Safety
/// `state_fn` must inspect caller pool state without re-entering this queue.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_joinq_prune(
    state_fn: Option<extern "C" fn(*mut c_void, u64) -> i32>,
    ctx: *mut c_void,
) -> bool {
    let Some(f) = state_fn else {
        return false;
    };
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(mut q) = JOINQ.lock() else {
            return false;
        };
        let any = q.prune(|id| f(ctx, id));
        JOINQ_COUNT.store(q.len as i32, Ordering::Relaxed);
        any
    }))
    .unwrap_or(false)
}

/// Pops one ready same-pool join request (`state == 1`) into `out`.
///
/// # Safety
/// `find_fn` must inspect caller pool state without re-entering this queue; `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_joinq_pop_ready(
    find_fn: Option<extern "C" fn(*mut c_void, u64, *mut i32) -> i32>,
    ctx: *mut c_void,
    out: *mut PnJoinPop,
) -> bool {
    let Some(f) = find_fn else {
        return false;
    };
    if out.is_null() {
        return false;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(mut q) = JOINQ.lock() else {
            return false;
        };
        let popped = q.pop_ready(|id, idx| f(ctx, id, idx));
        JOINQ_COUNT.store(q.len as i32, Ordering::Relaxed);
        match popped {
            Some(p) => {
                // SAFETY: `out` is checked non-null and caller guarantees writable storage.
                unsafe { *out = p };
                true
            }
            None => false,
        }
    }))
    .unwrap_or(false)
}

/// Lock-free count of queued cross-pool virtual-pool joins.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_rjoinq_count() -> i32 {
    RJOINQ_COUNT.load(Ordering::Relaxed)
}

/// Returns `true` if a queued cross-pool join already covers `[a, e)`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_rjoinq_covered(a: u64, e: u64) -> bool {
    match RJOINQ.lock() {
        Ok(q) => q.covered(a, e),
        Err(_) => false,
    }
}

/// Queues a cross-pool join if not already covered and under capacity.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_rjoinq_push(a: u64, e: u64, why: *const c_char) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(mut q) = RJOINQ.lock() else {
            return false;
        };
        let ok = q.push(a, e, why);
        RJOINQ_COUNT.store(q.len as i32, Ordering::Relaxed);
        ok
    }))
    .unwrap_or(false)
}

/// Pops one queued cross-pool join request into `out` (LIFO, matching `vka_mem.c`).
///
/// # Safety
/// `out` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_rjoinq_pop(out: *mut PnRjoinReq) -> bool {
    if out.is_null() {
        return false;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(mut q) = RJOINQ.lock() else {
            return false;
        };
        let popped = q.pop();
        RJOINQ_COUNT.store(q.len as i32, Ordering::Relaxed);
        match popped {
            Some(req) => {
                // SAFETY: `out` is checked non-null and caller guarantees writable storage.
                unsafe { *out = req };
                true
            }
            None => false,
        }
    }))
    .unwrap_or(false)
}

static BIG_JOIN_LOGS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static CJOIN_LOGS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Decision summary for a candidate same-pool segment join.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnJoinEval {
    pub alias_mixed: bool,
    pub fits: bool,
    pub use_shadow: bool,
    pub use_alias: bool,
    pub shared: bool,
    pub big_measured_notice: bool,
}

/// Returns whether two same-pool join requests overlap the same middle segment and can combine.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_join_can_combine(
    q_id: u64,
    next_id: u64,
    next_a: u64,
    next_e: u64,
    mid_lo: u64,
    mid_hi: u64,
) -> bool {
    next_id == q_id && next_e > mid_hi && next_a >= mid_lo && next_a < mid_hi
}

/// Evaluates whether a range of `count` segments can be joined under `cap` / `max_alloc`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_join_eval(
    lo: u64,
    hi: u64,
    cap: u64,
    max_alloc: u64,
    measured: bool,
    nalias: i32,
    nshadow: i32,
    count: i32,
    fa_mix: bool,
    any_shared: bool,
) -> PnJoinEval {
    let span = hi.saturating_sub(lo);
    let alias_mixed = fa_mix
        || (nalias != 0 && nalias != count)
        || (nshadow != 0 && nshadow != count)
        || (nalias != 0 && nshadow != 0);
    let fits = span <= cap && (max_alloc == 0 || span <= max_alloc);
    let big_measured_notice =
        fits && measured && span > (crate::pool_parts::PN_MEM_JOIN_MIN_MB << 20);
    PnJoinEval {
        alias_mixed,
        fits,
        use_shadow: nshadow != 0,
        use_alias: nalias != 0,
        shared: any_shared,
        big_measured_notice,
    }
}

/// Returns the human-readable reason string for a refused/failed same-pool join.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_join_reason(
    alias_mixed: bool,
    over_cap: bool,
    over_max_alloc: bool,
    measured: bool,
    pressed: bool,
    cap: u64,
) -> *const c_char {
    if alias_mixed {
        c"placed and exported-alias parts mixed".as_ptr()
    } else if over_cap {
        crate::stats::pn_mem_join_cap_why(measured, pressed, cap)
    } else if over_max_alloc {
        c"more than one allocation can be".as_ptr()
    } else {
        c"the join failed".as_ptr()
    }
}

/// Formats up to 8 notices when a measured join exceeds the old fixed 256 MiB cap.
///
/// # Safety
/// `out` must be null or writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_join_big_note(
    pool_mem: u64,
    pool_size: u64,
    join_bytes: u64,
    avail: u64,
    reserve: u64,
    out: *mut c_char,
    cap: usize,
) -> bool {
    if out.is_null() || cap == 0 || BIG_JOIN_LOGS.fetch_add(1, Ordering::Relaxed) >= 8 {
        return false;
    }
    let text = format!(
        "memory pool {pool_mem:#x}+{pool_size:#x}: a join of {} MiB, past the old 256 MiB cap, taken: {} MiB available, the texture cache's reserve {} MiB",
        join_bytes >> 20,
        avail >> 20,
        reserve >> 20
    );
    let mut n = text.len().min(cap - 1);
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), n);
        *out.add(n) = 0;
    }
    true
}

/// Formats periodic log lines for background contiguous-segment coalescing.
///
/// # Safety
/// `out` must be null or writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_cjoin_log_line(
    count: i32,
    clo: u64,
    len: u64,
    out: *mut c_char,
    cap: usize,
) -> bool {
    let n_total = CJOIN_LOGS.fetch_add(1, Ordering::Relaxed) + 1;
    if out.is_null() || cap == 0 || (n_total > 16 && (n_total & 63) != 0) {
        return false;
    }
    let text = format!(
        "placed memory coalesced: {count} contiguous segments joined into one {clo:#x}+{len:#x} (total: {n_total})"
    );
    let mut n = text.len().min(cap - 1);
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), n);
        *out.add(n) = 0;
    }
    true
}

/// Host callbacks used by [`pn_mem_rjoin_drain`] and [`pn_mem_contig_drain`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PnJoinDrainHost {
    pub ctx: *mut c_void,
    pub lock_pl: Option<extern "C" fn(*mut c_void)>,
    pub unlock_pl: Option<extern "C" fn(*mut c_void)>,
    pub lock_pmu: Option<extern "C" fn(*mut c_void)>,
    pub unlock_pmu: Option<extern "C" fn(*mut c_void)>,
    pub sg_gen: Option<extern "C" fn(*mut c_void) -> u64>,
    pub join_cap: Option<extern "C" fn(*mut c_void, *mut bool, *mut bool) -> u64>,
    pub plan_rjoin: Option<
        extern "C" fn(
            *mut c_void,
            u64,
            u64,
            u64,
            *mut i32,
            *mut i32,
            *mut u64,
            *mut u64,
            *mut bool,
            *mut bool,
        ) -> i32,
    >,
    pub exec_join: Option<extern "C" fn(*mut c_void, i32, i32, i32) -> bool>,
    pub refuse: Option<extern "C" fn(*mut c_void, u64, u64, u64)>,
    pub plan_contig:
        Option<extern "C" fn(*mut c_void, u64, *mut i32, *mut i32, *mut u64, *mut u64) -> bool>,
    pub log: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
}

/// Drains all queued cross-pool virtual-pool join requests.
///
/// # Safety
/// `host` must be null or point to a valid [`PnJoinDrainHost`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_rjoin_drain(host: *const PnJoinDrainHost) {
    if host.is_null() {
        return;
    }
    let h = unsafe { &*host };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut rq = PnRjoinReq::default();
        while unsafe { pn_mem_rjoinq_pop(&mut rq) } {
            if let Some(f) = h.lock_pl {
                f(h.ctx);
            }
            let mut measured = false;
            let mut pressed = false;
            let cap = match h.join_cap {
                Some(f) => f(h.ctx, &mut measured, &mut pressed),
                None => 0,
            };
            let mut k0 = 0i32;
            let mut k1 = 0i32;
            let mut clo = 0u64;
            let mut chi = 0u64;
            let mut all_shadow = false;
            let mut neg = false;
            let plan = match h.plan_rjoin {
                Some(f) => f(
                    h.ctx,
                    rq.a,
                    rq.e,
                    cap,
                    &mut k0,
                    &mut k1,
                    &mut clo,
                    &mut chi,
                    &mut all_shadow,
                    &mut neg,
                ),
                None => 0,
            };
            let mut done = false;
            let cnt = if plan > 0 { k1 - k0 + 1 } else { 0 };
            if plan > 0 {
                let kind = if plan == 2 {
                    1
                } else if all_shadow {
                    2
                } else {
                    0
                };
                done = match h.exec_join {
                    Some(f) => f(h.ctx, kind, k0, k1),
                    None => false,
                };
            }
            let sg_gen = match h.sg_gen {
                Some(f) => f(h.ctx),
                None => 0,
            };
            if let Some(f) = h.unlock_pl {
                f(h.ctx);
            }
            if neg || (!done && plan != 0) {
                if let Some(f) = h.lock_pmu {
                    f(h.ctx);
                }
                if let Some(f) = h.refuse {
                    f(h.ctx, sg_gen, rq.a, rq.e);
                }
                if let Some(f) = h.unlock_pmu {
                    f(h.ctx);
                }
            }
            if done || plan != 0 {
                let reason = crate::stats::pn_mem_rjoin_reason(plan, measured, pressed, cap);
                let mut msg = [0 as c_char; 512];
                let lvl = unsafe {
                    crate::stats::pn_mem_format_rjoin_result(
                        done,
                        cnt,
                        clo,
                        chi.saturating_sub(clo),
                        rq.a,
                        rq.e.saturating_sub(rq.a),
                        rq.why,
                        reason,
                        msg.as_mut_ptr(),
                        msg.len(),
                    )
                };
                if lvl != 0 {
                    if let Some(f) = h.log {
                        f(h.ctx, lvl, msg.as_ptr());
                    }
                }
            }
        }
    }));
}

/// Coalesces up to 32 contiguous segments while pressure holds.
///
/// # Safety
/// `host` must be null or point to a valid [`PnJoinDrainHost`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_contig_drain(host: *const PnJoinDrainHost) {
    if host.is_null() {
        return;
    }
    let h = unsafe { &*host };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(f) = h.lock_pl {
            f(h.ctx);
        }
        let mut msg = [0 as c_char; 512];
        for _ in 0..32 {
            let mut measured = false;
            let mut pressed = false;
            let cap = match h.join_cap {
                Some(f) => f(h.ctx, &mut measured, &mut pressed),
                None => 0,
            };
            let mut k0 = -1i32;
            let mut k1 = -1i32;
            let mut clo = 0u64;
            let mut chi = 0u64;
            let found = match h.plan_contig {
                Some(f) => f(h.ctx, cap, &mut k0, &mut k1, &mut clo, &mut chi),
                None => false,
            };
            if !found {
                break;
            }
            let ok = match h.exec_join {
                Some(f) => f(h.ctx, 0, k0, k1),
                None => false,
            };
            if !ok {
                break;
            }
            if unsafe {
                pn_mem_cjoin_log_line(
                    k1 - k0 + 1,
                    clo,
                    chi.saturating_sub(clo),
                    msg.as_mut_ptr(),
                    msg.len(),
                )
            } {
                if let Some(f) = h.log {
                    f(h.ctx, 1, msg.as_ptr());
                }
            }
        }
        if let Some(f) = h.unlock_pl {
            f(h.ctx);
        }
    }));
}

static RJOIN_REFUSE_LOGS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn rjoin_refusal_should_log(counter: &std::sync::atomic::AtomicU32) -> bool {
    counter.fetch_add(1, Ordering::Relaxed) < 8
}

/// Evaluates and queues one targeted cross-pool join request if not already covered or refused.
///
/// # Safety
/// `host` must be null or point to a valid [`PnJoinDrainHost`]; `why` must be null or a static
/// NUL-terminated C string.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_mem_rjoin_queue(
    a: u64,
    e: u64,
    why: *const c_char,
    max_alloc: u64,
    host: *const PnJoinDrainHost,
    is_refused: Option<extern "C" fn(*mut c_void, u64, u64, u64) -> bool>,
    plan_locked: Option<extern "C" fn(*mut c_void, u64, u64, u64, *mut u64) -> i32>,
) {
    if host.is_null() {
        return;
    }
    let h = unsafe { &*host };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut measured = false;
        let mut pressed = false;
        let cap = match h.join_cap {
            Some(f) => f(h.ctx, &mut measured, &mut pressed),
            None => 0,
        };
        if cap == 0 || e <= a || e - a > cap || (max_alloc != 0 && e - a > max_alloc) {
            return;
        }
        let gen0 = match h.sg_gen {
            Some(f) => f(h.ctx),
            None => 0,
        };
        if let Some(f) = h.lock_pmu {
            f(h.ctx);
        }
        let skip = pn_mem_rjoinq_covered(a, e)
            || match is_refused {
                Some(f) => f(h.ctx, gen0, a, e),
                None => false,
            };
        if let Some(f) = h.unlock_pmu {
            f(h.ctx);
        }
        if skip {
            return;
        }
        let mut sg_gen = gen0;
        let plan = match plan_locked {
            Some(f) => f(h.ctx, a, e, cap, &mut sg_gen),
            None => 0,
        };
        if plan == 0 {
            return;
        }
        if plan < 0 {
            if let Some(f) = h.lock_pmu {
                f(h.ctx);
            }
            if let Some(f) = h.refuse {
                f(h.ctx, sg_gen, a, e);
            }
            if let Some(f) = h.unlock_pmu {
                f(h.ctx);
            }
            if rjoin_refusal_should_log(&RJOIN_REFUSE_LOGS) {
                let w = if why.is_null() {
                    ""
                } else {
                    unsafe { core::ffi::CStr::from_ptr(why) }
                        .to_str()
                        .unwrap_or("")
                };
                let rptr = crate::stats::pn_mem_rjoin_reason(plan, measured, pressed, cap);
                let r = if rptr.is_null() {
                    "refused"
                } else {
                    unsafe { core::ffi::CStr::from_ptr(rptr) }
                        .to_str()
                        .unwrap_or("refused")
                };
                let msg = format!(
                    "virtual pool range {a:#x}+{:#x} ({w}): cross-pool join refused ({r})",
                    e - a
                );
                if let (Some(f), Ok(cs)) = (h.log, std::ffi::CString::new(msg)) {
                    f(h.ctx, 2, cs.as_ptr());
                }
            }
            return;
        }
        if let Some(f) = h.lock_pmu {
            f(h.ctx);
        }
        pn_mem_rjoinq_push(a, e, why);
        if let Some(f) = h.unlock_pmu {
            f(h.ctx);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_queue_dedups_caps_prunes_and_pops_ready() {
        let mut q = JoinQueue::new();
        assert!(!q.push(1, 0x1000, 0x2000, core::ptr::null(), 0));
        assert!(q.push(1, 0x1000, 0x2000, core::ptr::null(), 64));
        assert!(q.push(1, 0x1000, 0x2000, core::ptr::null(), 64));
        assert_eq!(q.len, 1);

        assert!(q.push(2, 0x3000, 0x4000, core::ptr::null(), 64));
        assert!(q.push(3, 0x5000, 0x6000, core::ptr::null(), 64));

        // No ready entries: drop gone (id 1), keep busy (id 2) and wait on 3.
        let any = q.prune(|id| match id {
            1 => 0,
            2 => 2,
            _ => -1,
        });
        assert!(!any);
        assert_eq!(q.len, 1);
        assert_eq!(q.items[0].id, 2);

        // Add ready entries (id 4, id 5) and pop with peek.
        assert!(q.push(4, 0x7000, 0x8000, core::ptr::null(), 64));
        assert!(q.push(5, 0x9000, 0xa000, core::ptr::null(), 64));
        let p = q
            .pop_ready(|id, idx| {
                if id == 4 {
                    *idx = 11;
                    1
                } else {
                    2
                }
            })
            .unwrap();
        assert_eq!(p.req.id, 4);
        assert_eq!(p.pool_idx, 11);
        assert!(p.has_next);
        assert_eq!(p.next.id, 5);
        assert_eq!(q.len, 2);

        // Capacity cap enforced at 32.
        for i in 100u64..140 {
            let _ = q.push(i, i << 12, (i + 1) << 12, core::ptr::null(), 64);
        }
        assert_eq!(q.len, JOIN_CAP);
    }

    #[test]
    fn rjoin_queue_checks_coverage_and_pops_lifo() {
        let mut q = RjoinQueue::new();
        assert!(q.push(0x1000, 0x4000, core::ptr::null()));
        assert!(q.covered(0x2000, 0x3000));
        assert!(!q.covered(0x1000, 0x5000));
        // Covered push is a no-op returning true.
        assert!(q.push(0x2000, 0x3000, core::ptr::null()));
        assert_eq!(q.len, 1);

        assert!(q.push(0x5000, 0x6000, core::ptr::null()));
        assert_eq!(q.pop().unwrap().a, 0x5000);
        assert_eq!(q.pop().unwrap().a, 0x1000);
        assert!(q.pop().is_none());
    }

    #[test]
    fn join_eval_and_combine_enforce_limits_and_mixing_rules() {
        assert!(pn_mem_join_can_combine(
            7, 7, 0x2000, 0x4000, 0x2000, 0x3000
        ));
        assert!(!pn_mem_join_can_combine(
            7, 8, 0x2000, 0x4000, 0x2000, 0x3000
        ));
        assert!(!pn_mem_join_can_combine(
            7, 7, 0x2000, 0x3000, 0x2000, 0x3000
        ));

        let ok = pn_mem_join_eval(0, 300 << 20, 512 << 20, 0, true, 0, 0, 3, false, true);
        assert!(!ok.alias_mixed);
        assert!(ok.fits);
        assert!(ok.shared);
        assert!(ok.big_measured_notice);

        let mixed = pn_mem_join_eval(0, 16 << 20, 512 << 20, 0, false, 1, 0, 2, false, false);
        assert!(mixed.alias_mixed);

        let over_alloc = pn_mem_join_eval(
            0,
            128 << 20,
            512 << 20,
            64 << 20,
            false,
            0,
            2,
            2,
            false,
            false,
        );
        assert!(!over_alloc.fits);
        assert!(over_alloc.use_shadow);
    }

    #[test]
    fn rjoin_refusal_log_caps_at_eight() {
        let ctr = std::sync::atomic::AtomicU32::new(0);
        for _ in 0..8 {
            assert!(rjoin_refusal_should_log(&ctr));
        }
        assert!(!rjoin_refusal_should_log(&ctr));
    }
}
