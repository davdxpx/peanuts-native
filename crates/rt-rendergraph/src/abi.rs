// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
// Render graph C ABI 1.0: pass-level hazard tracking with a watch set that the replay checks per
// draw without calling into Rust.
//
// `bool` fields and arguments are C `_Bool`: only 0 or 1.

use std::cell::UnsafeCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::ThreadId;

use crate::graph::{HazardTracker, PnRgBarrier, PnRgRangeUse, PnRgResKey, PnRgStats, PnRgWatch};
use crate::plan::{Load, Store};
use crate::vk_bits::*;

pub const PN_RG_ABI_MAJOR: u32 = 1;
pub const PN_RG_ABI_MINOR: u32 = 1;

/// Rule bits for `PnRgConfig::rule_mask`. ABI 1.0 implements none of them yet:
/// every load and store stays conservative until a rule lands.
pub const PN_RG_RULE_L1_DISCARD: u32 = 1 << 0;
pub const PN_RG_RULE_L2_CLEAR: u32 = 1 << 1;
pub const PN_RG_RULE_L3_CROSS_FRAME: u32 = 1 << 2;
pub const PN_RG_RULE_L4_TRANSIENT: u32 = 1 << 3;
pub const PN_RG_RULE_L5_IMAGE_ONLY: u32 = 1 << 4;
pub const PN_RG_RULE_L6_OVERWRITE: u32 = 1 << 5;
pub const PN_RG_RULE_C1_DUP_SLOTS: u32 = 1 << 6;

/// Flags for `PnRgConfig::flags`.
pub const PN_RG_FLAG_POISON: u32 = 1 << 0;
pub const PN_RG_FLAG_OCCLUSION_PRECISE: u32 = 1 << 1;

pub const PN_RG_LOAD_LOAD: u8 = 0;
pub const PN_RG_LOAD_CLEAR: u8 = 1;
pub const PN_RG_LOAD_DONT_CARE: u8 = 2;
pub const PN_RG_STORE_STORE: u8 = 0;
pub const PN_RG_STORE_DONT_CARE: u8 = 1;

/// Answers of `pn_rg_watch_hit`.
pub const PN_RG_HAZARD_NONE: u32 = 0;
/// End the pass (`pn_rg_pass_end`), then begin a new one with this draw as its first draw.
pub const PN_RG_HAZARD_SPLIT: u32 = 1;
/// A resource a rule dropped (`DONT_CARE`) was read. Reserved for the liveness rules.
pub const PN_RG_HAZARD_VIOLATION: u32 = 2;

/// Why a pass ended: the low 8 bits of `PnRgPassEnd::fallback_bits` (one value per pass).
/// The causes follow the places where the replay ends a pass. The first group is
/// visible in the op stream, so the planner predicts it; the rest are decided per draw.
pub const PN_RG_END_UNKNOWN: u32 = 0;
pub const PN_RG_END_TARGETS: u32 = 1;
pub const PN_RG_END_BARRIER: u32 = 2;
pub const PN_RG_END_WORK: u32 = 3;
pub const PN_RG_END_CLEAR: u32 = 4;
pub const PN_RG_END_UB: u32 = 5;
pub const PN_RG_END_SPLIT_BETWEEN: u32 = 6;
pub const PN_RG_END_SPLIT_IN_PASS: u32 = 7;
pub const PN_RG_END_SUBMISSION: u32 = 8;
/// Decided per draw from state the op stream does not show.
pub const PN_RG_END_BAR_HAZARD: u32 = 16;
pub const PN_RG_END_UB_HAZARD: u32 = 17;
pub const PN_RG_END_DEPTH: u32 = 18;
pub const PN_RG_END_IMAGE_PREP: u32 = 19;
pub const PN_RG_END_COLOR_STORE: u32 = 20;
pub const PN_RG_END_AREA: u32 = 21;
pub const PN_RG_END_RES_SCALE: u32 = 22;
pub const PN_RG_END_BC_ALIAS: u32 = 23;
pub const PN_RG_END_MESH: u32 = 24;
pub const PN_RG_END_TF: u32 = 25;
pub const PN_RG_END_QUERY: u32 = 26;
pub const PN_RG_END_GPU_PROFILE: u32 = 27;
pub const PN_RG_END_DEBUG: u32 = 28;
pub const PN_RG_END_DISPATCH: u32 = 29;
/// A title-specific workaround still in core (ledger row `quirk`).
pub const PN_RG_END_TITLE_QUIRK: u32 = 30;
/// The worker gated the submission before a wait (`vka_rp_gate`). A command-buffer switch without
/// a pass end, such as the readback wait inside `vka_rp_end`, is not a cause.
pub const PN_RG_END_GATE: u32 = 31;
pub const PN_RG_END_CAUSE_MASK: u32 = 0xff;
/// Flags in the upper bits of `fallback_bits`.
/// The classic render pass or its framebuffer could not be made; dynamic rendering was used.
pub const PN_RG_FB_CLASSIC_MISS: u32 = 1 << 8;
/// The render area was cropped to the scissor (`DM_VK_RP_AREA`).
pub const PN_RG_FB_AREA_CROP: u32 = 1 << 9;

/// Modes of `pn_rg_cb_switch`.
/// The next command buffer is submitted to the same queue after the old one, in submission
/// order: a barrier recorded later still orders against the earlier work, so the deferred state
/// stays valid and nothing is recorded. Never for another queue or an out-of-order submit.
pub const PN_RG_CB_KEEP: u32 = 0;
/// Make every pending write visible before the old command buffer ends (any other switch).
pub const PN_RG_CB_FLUSH: u32 = 1;
/// Mid-submission submit + host fence wait + CB reset (`vka_rp_flush_wait`): flush all pending
/// writes to both `ALL_COMMANDS` and `HOST` before `vkEndCommandBuffer` so host readbacks and
/// subsequent command buffers see prior GPU writes.
pub const PN_RG_CB_FLUSH_WAIT: u32 = 2;

pub const PN_RG_MAX_ATTACHMENTS: usize = 9;
/// Load and store ops per pass: colour 0..8, depth 8, stencil 9 (Vulkan sets them separately).
pub const PN_RG_LOAD_SLOTS: usize = 10;

/// Split policy per backend, filled from `rt-gpu-hal`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PnSubmitPolicy {
    /// Replaces `DM_VK_CHUNK` / `DM_VK_CHUNK_PASS`; 0 = the replay's own default.
    pub min_draws_per_part: u32,
    /// Submissions per NVN submission; 0 = no limit.
    pub max_parts: u8,
    /// false on tilers that must not split a pass (`PN_QUIRK_NO_MIDPASS_SPLIT`).
    pub split_inside_pass: bool,
    /// true where an early GPU start pays.
    pub early_first_part: bool,
    pub reserved: u8,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PnRgConfig {
    /// `(PN_RG_ABI_MAJOR << 16) | PN_RG_ABI_MINOR` of the caller's header.
    pub abi_version: u32,
    pub rule_mask: u32,
    pub flags: u32,
    pub policy: PnSubmitPolicy,
}

/// One resource use. Images: `key.kind = PnRgResKind::Image`, `key.handle` = image serial.
/// Memory (texel buffers, storage buffers, aliased families): `key.kind = PnRgResKind::FamMem`,
/// `key.handle` = family key; `addr`/`len` give the range (0/0 = the whole family; ABI 1.0
/// tracks whole families only).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PnRgUse {
    pub key: PnRgResKey,
    pub stage: u32,
    pub access: u32,
    pub is_write: bool,
    pub addr: u64,
    pub len: u64,
}

impl PnRgUse {
    #[inline]
    fn range_use(&self) -> PnRgRangeUse {
        PnRgRangeUse {
            key: self.key,
            stage: self.stage,
            access: self.access,
            is_write: self.is_write,
            addr: self.addr,
            len: self.len,
        }
    }
}

/// What the replay knows when it is about to begin a pass.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct PnRgPassDesc {
    /// Stable pass signature (image serials, formats, extent, first program); keys what is learned.
    pub signature: u64,
    pub attachments: *const PnRgUse,
    pub n_attachments: u32,
    /// Stages at which the first draw reads through texture or buffer pools (bindless).
    pub first_draw_pool_stages: u32,
    pub first_draw: *const PnRgUse,
    pub n_first_draw: u32,
    /// Index into the submission plan's passes (ABI 1.1), or `PN_RG_NO_PLAN`. Ignored in 1.0.
    pub plan_pass: u32,
    pub first_draw_writes: bool,
}

pub const PN_RG_NO_PLAN: u32 = u32::MAX;

/// Summary of one planned pass from `SkeletonPlan`, with rule-gated load/store ops.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PnRgPlanPass {
    pub first_op: u32,
    pub last_op: u32,
    pub draws: u32,
    pub late_clears: u32,
    pub end_cause: u32,
    pub load: [u8; PN_RG_LOAD_SLOTS],
    pub store: [u8; PN_RG_LOAD_SLOTS],
}

/// The answer for a pass begin.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct PnRgBegin {
    /// Record before vkCmdBeginRendering when `emit`.
    pub before_begin: PnRgBarrier,
    pub load: [u8; PN_RG_LOAD_SLOTS],
    pub store: [u8; PN_RG_LOAD_SLOTS],
    /// Any non-attachment use of a draw in this pass is a hit (tracker overflow).
    pub watch_all: bool,
    /// A draw that writes memory is a hit.
    pub writes_hit: bool,
    /// A draw reading through pools at stages outside this mask is a hit.
    pub pool_synced_stages: u32,
    /// Sorted by (kind, handle); see `PnRgWatch::hit`. Valid until the next call on this instance.
    pub watch: *const PnRgWatch,
    pub n_watch: u32,
}

/// What the replay saw when the pass ended.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct PnRgPassEnd {
    pub color_writes: *const PnRgResKey,
    pub n_color_writes: u32,
    /// `handle == 0`: no depth/stencil attachment.
    pub depth: PnRgResKey,
    pub depth_wrote: bool,
    pub has_shader_writes: bool,
    pub need_transfer_after: bool,
    pub reads: *const PnRgUse,
    pub n_reads: u32,
    pub pool_read_stages: u32,
    /// Low 8 bits: why the pass ended (`PN_RG_END_*`); upper bits: `PN_RG_FB_*` flags.
    /// Counted for the shadow comparison; 1.0 does not act on it.
    pub fallback_bits: u32,
    /// Samples counted by the L6 proof query of this pass, or `u64::MAX`. Ignored in 1.0.
    pub occlusion_samples: u64,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct PnRgStatsV1 {
    pub tracker: PnRgStats,
    pub passes: u64,
    pub watch_hits: u64,
    pub watch_splits: u64,
    pub ops: u64,
    pub cb_switches: u64,
    pub bad_args: u64,
    pub panics: u64,
    pub wrong_thread: u64,
    pub poisoned: bool,
}

/// A barrier that orders everything before it against everything after it.
pub const PN_RG_FULL_BARRIER: PnRgBarrier = PnRgBarrier {
    src_stage: PN_RG_STAGE_ALL_COMMANDS,
    src_access: PN_RG_ACC_MEM_WRITE,
    dst_stage: PN_RG_STAGE_ALL_COMMANDS,
    dst_access: PN_RG_ACC_MEM_READ | PN_RG_ACC_MEM_WRITE,
    emit: true,
};

const CONSERVATIVE_BEGIN: PnRgBegin = PnRgBegin {
    before_begin: PN_RG_FULL_BARRIER,
    load: [PN_RG_LOAD_LOAD; PN_RG_LOAD_SLOTS],
    store: [PN_RG_STORE_STORE; PN_RG_LOAD_SLOTS],
    watch_all: false,
    writes_hit: false,
    pool_synced_stages: u32::MAX,
    watch: std::ptr::null(),
    n_watch: 0,
};

#[inline]
const fn abi_version() -> u32 {
    (PN_RG_ABI_MAJOR << 16) | PN_RG_ABI_MINOR
}

/// Borrow `n` items at `p`. `None` when `n > 0` and `p` is null or misaligned.
///
/// # Safety
/// `p` must point to `n` valid, initialized items for the duration of the borrow.
#[inline]
unsafe fn slice<'a, T>(p: *const T, n: u32) -> Option<&'a [T]> {
    if n == 0 {
        Some(&[])
    } else if p.is_null() || !p.is_aligned() {
        None
    } else {
        // SAFETY: the caller guarantees `p` points to `n` valid items.
        Some(unsafe { std::slice::from_raw_parts(p, n as usize) })
    }
}

/// Opaque instance: one per replay thread. Only the thread that created it may use it; a call
/// from any other thread touches nothing but an atomic counter, and the owner poisons the
/// instance at its next call. Other threads report the full barriers they record through a flag
/// that the replay thread passes on with `pn_rg_full_barrier`.
pub struct PnRenderGraph {
    owner: ThreadId,
    foreign_calls: AtomicU64,
    inner: UnsafeCell<Inner>,
    /// The shadow comparison's counters as of the last finished submission, readable from any
    /// thread without touching the owner's state.
    pub(crate) shadow_snapshot: std::sync::Mutex<crate::shadow::PnRgShadowStats>,
}

pub(crate) struct Inner {
    tracker: HazardTracker,
    config: PnRgConfig,
    poisoned: bool,
    signature: u64,
    active_sub: Option<u64>,
    pass_attachments: Vec<PnRgResKey>,
    watch: Vec<PnRgWatch>,
    scratch: Vec<PnRgRangeUse>,
    scratch_att: Vec<PnRgRangeUse>,
    stats: PnRgStatsV1,
    pub(crate) shadow: crate::shadow::ShadowState,
}

impl PnRenderGraph {
    fn new(config: PnRgConfig) -> Self {
        Self {
            owner: std::thread::current().id(),
            foreign_calls: AtomicU64::new(0),
            shadow_snapshot: std::sync::Mutex::new(crate::shadow::PnRgShadowStats::default()),
            inner: UnsafeCell::new(Inner {
                tracker: HazardTracker::new(),
                config,
                poisoned: false,
                signature: 0,
                active_sub: None,
                pass_attachments: Vec::with_capacity(PN_RG_MAX_ATTACHMENTS),
                watch: Vec::with_capacity(64),
                scratch: Vec::with_capacity(64),
                scratch_att: Vec::with_capacity(PN_RG_MAX_ATTACHMENTS),
                shadow: crate::shadow::ShadowState::default(),
                stats: PnRgStatsV1::default(),
            }),
        }
    }

    /// The state, for the owner thread only. `None` on any other thread.
    ///
    /// # Safety
    /// The exported functions never nest, so the owner thread holds at most one borrow.
    #[allow(clippy::mut_from_ref)]
    pub(crate) unsafe fn enter(&self) -> Option<&mut Inner> {
        if std::thread::current().id() != self.owner {
            self.foreign_calls.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        // SAFETY: only the owner thread reaches this point, and calls do not nest.
        let inner = unsafe { &mut *self.inner.get() };
        let foreign = self.foreign_calls.load(Ordering::Relaxed);
        if foreign != 0 {
            inner.stats.wrong_thread = foreign;
            inner.poison();
        }
        Some(inner)
    }
}

impl Inner {
    /// Runs `f` unless the instance is poisoned; a panic poisons it.
    /// `None` means: answer conservatively.
    pub(crate) fn guarded<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if self.poisoned {
            return None;
        }
        match catch_unwind(AssertUnwindSafe(|| f(self))) {
            Ok(r) => Some(r),
            Err(_) => {
                self.stats.panics += 1;
                self.poison();
                None
            }
        }
    }

    fn poison(&mut self) {
        self.poisoned = true;
        self.stats.poisoned = true;
        self.watch.clear();
        self.pass_attachments.clear();
    }

    /// # Safety
    /// The pointers in `desc` must be valid for their counts.
    unsafe fn pass_begin(&mut self, desc: &PnRgPassDesc) -> Result<PnRgBegin, ()> {
        // SAFETY: forwarded from the caller.
        let atts = unsafe { slice(desc.attachments, desc.n_attachments) }.ok_or(())?;
        // SAFETY: forwarded from the caller.
        let first = unsafe { slice(desc.first_draw, desc.n_first_draw) }.ok_or(())?;
        if atts.len() > PN_RG_MAX_ATTACHMENTS {
            return Err(());
        }
        self.stats.passes += 1;
        self.signature = desc.signature;
        self.pass_attachments.clear();
        self.pass_attachments.extend(atts.iter().map(|u| u.key));

        self.scratch_att.clear();
        self.scratch_att.extend(atts.iter().map(PnRgUse::range_use));
        self.scratch.clear();
        self.scratch.extend(first.iter().map(PnRgUse::range_use));
        let before_begin = self.tracker.prepare_pass_begin_ranges(
            desc.signature,
            &self.scratch_att,
            &self.scratch,
            desc.first_draw_pool_stages,
            desc.first_draw_writes,
        );

        self.tracker.watch_entries(&mut self.watch);
        let pass_atts = &self.pass_attachments;
        self.watch.retain(|w| !pass_atts.contains(&w.key));
        let (load, store) = self.planned_load_store(desc.plan_pass);
        Ok(PnRgBegin {
            before_begin,
            load,
            store,
            watch_all: self.tracker.wildcard_pending(),
            writes_hit: self.tracker.buffer_war_pending(),
            pool_synced_stages: self.tracker.pool_synced_stages(),
            watch: if self.watch.is_empty() {
                std::ptr::null()
            } else {
                self.watch.as_ptr()
            },
            n_watch: self.watch.len() as u32,
        })
    }

    /// # Safety
    /// `uses` must be valid for `n`.
    unsafe fn watch_hit(
        &mut self,
        uses: *const PnRgUse,
        n: u32,
        pool_stages: u32,
        draw_writes: bool,
    ) -> Result<u32, ()> {
        // SAFETY: forwarded from the caller.
        let uses = unsafe { slice(uses, n) }.ok_or(())?;
        self.stats.watch_hits += 1;
        self.scratch.clear();
        self.scratch.extend(uses.iter().map(PnRgUse::range_use));
        let split = self.tracker.check_mid_pass_draw_ranges(
            self.signature,
            &self.scratch,
            pool_stages,
            &self.pass_attachments,
            draw_writes,
        );
        if split {
            self.stats.watch_splits += 1;
            Ok(PN_RG_HAZARD_SPLIT)
        } else {
            Ok(PN_RG_HAZARD_NONE)
        }
    }

    /// # Safety
    /// The pointers in `end` must be valid for their counts.
    unsafe fn pass_end(&mut self, end: &PnRgPassEnd) -> Result<PnRgBarrier, ()> {
        // SAFETY: forwarded from the caller.
        let colors = unsafe { slice(end.color_writes, end.n_color_writes) }.ok_or(())?;
        // SAFETY: forwarded from the caller.
        let reads = unsafe { slice(end.reads, end.n_reads) }.ok_or(())?;
        self.scratch.clear();
        self.scratch.extend(reads.iter().map(PnRgUse::range_use));
        let depth = (end.depth.handle != 0).then_some(end.depth);
        let bar = self.tracker.on_pass_end_ranges(
            colors,
            depth,
            end.depth_wrote,
            &self.scratch,
            end.pool_read_stages,
            end.has_shader_writes,
            false,
            end.need_transfer_after,
        );
        self.pass_attachments.clear();
        self.watch.clear();
        Ok(bar)
    }

    /// # Safety
    /// `uses` must be valid for `n`.
    unsafe fn op(&mut self, uses: *const PnRgUse, n: u32) -> Result<PnRgBarrier, ()> {
        // SAFETY: forwarded from the caller.
        let uses = unsafe { slice(uses, n) }.ok_or(())?;
        self.stats.ops += 1;
        self.scratch.clear();
        self.scratch.extend(uses.iter().map(PnRgUse::range_use));
        let bar = self.tracker.prepare_image_ops_ranges(&self.scratch);
        for u in uses.iter().filter(|u| u.is_write) {
            self.tracker
                .record_write_range(u.key, u.addr, u.len, u.stage, u.access);
        }
        Ok(bar)
    }

    fn cb_switch(&mut self, mode: u32) -> Result<PnRgBarrier, ()> {
        self.stats.cb_switches += 1;
        match mode {
            PN_RG_CB_KEEP => Ok(PnRgBarrier::none()),
            PN_RG_CB_FLUSH => Ok(self.tracker.flush_all()),
            PN_RG_CB_FLUSH_WAIT => Ok(self.tracker.flush_for_host_wait()),
            _ => Err(()),
        }
    }

    fn planned_load_store(
        &self,
        plan_pass: u32,
    ) -> ([u8; PN_RG_LOAD_SLOTS], [u8; PN_RG_LOAD_SLOTS]) {
        let mut load = [PN_RG_LOAD_LOAD; PN_RG_LOAD_SLOTS];
        let mut store = [PN_RG_STORE_STORE; PN_RG_LOAD_SLOTS];
        if plan_pass == PN_RG_NO_PLAN {
            return (load, store);
        }
        let Some(pass) = self
            .active_sub
            .and_then(|s| self.shadow.plan_of(s))
            .and_then(|p| p.passes.get(plan_pass as usize))
        else {
            return (load, store);
        };
        if (self.config.rule_mask & PN_RG_RULE_L2_CLEAR) != 0 {
            for (dst, &src) in load.iter_mut().zip(pass.load.iter()) {
                if src == Load::Clear {
                    *dst = PN_RG_LOAD_CLEAR;
                }
            }
        }
        if (self.config.rule_mask & PN_RG_RULE_L1_DISCARD) != 0 {
            for (dst, &src) in store.iter_mut().zip(pass.store.iter()) {
                if src == Store::DontCare {
                    *dst = PN_RG_STORE_DONT_CARE;
                }
            }
        }
        (load, store)
    }

    fn stats(&self) -> PnRgStatsV1 {
        let mut s = self.stats;
        s.tracker = self.tracker.stats();
        s
    }
}

/// Runs `f` on the owner thread and writes its barrier to `out`. Returns 0, or -1 after
/// leaving the conservative full barrier in `out`.
///
/// # Safety
/// `rg` null or live; `out` non-null and writable.
unsafe fn barrier_call(
    rg: *mut PnRenderGraph,
    out: *mut PnRgBarrier,
    f: impl FnOnce(&mut Inner) -> Result<PnRgBarrier, ()>,
) -> i32 {
    // SAFETY: checked by the callers.
    unsafe { *out = PN_RG_FULL_BARRIER };
    // SAFETY: the caller guarantees `rg` is live or null.
    let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) else {
        return -1;
    };
    match inner.guarded(f) {
        Some(Ok(b)) => {
            // SAFETY: checked by the callers.
            unsafe { *out = b };
            0
        }
        Some(Err(())) => {
            inner.stats.bad_args += 1;
            -1
        }
        None => -1,
    }
}

// ---------------------------------------------------------------------------------------------
// Exported functions. Every one catches panics; a poisoned or misused instance answers with the
// conservative choice (full barrier, LOAD/STORE, no split) and keeps counting.
// ---------------------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn pn_rg_abi_version() -> u32 {
    abi_version()
}

/// Returns null on a null config, a major version mismatch or a panic. Call it on the replay
/// thread: the creating thread owns the instance, and calls from any other thread are refused.
///
/// # Safety
/// `cfg` must be null or point to a valid `PnRgConfig`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_create(cfg: *const PnRgConfig) -> *mut PnRenderGraph {
    catch_unwind(|| {
        if cfg.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: checked non-null; the caller guarantees validity.
        let cfg = unsafe { *cfg };
        if cfg.abi_version >> 16 != PN_RG_ABI_MAJOR {
            return std::ptr::null_mut();
        }
        Box::into_raw(Box::new(PnRenderGraph::new(cfg)))
    })
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `rg` must be null or a pointer from `pn_rg_create` not yet destroyed, and no other call on
/// it may run.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_destroy(rg: *mut PnRenderGraph) {
    if rg.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: from pn_rg_create, destroyed once.
        drop(unsafe { Box::from_raw(rg) });
    }));
}

/// Writes the answer to `out` and returns 0, or writes the conservative answer and returns -1.
///
/// # Safety
/// `rg` from `pn_rg_create` or null; `desc` null or valid with its pointers valid for their
/// counts; `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_pass_begin(
    rg: *mut PnRenderGraph,
    desc: *const PnRgPassDesc,
    out: *mut PnRgBegin,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    // SAFETY: `out` checked non-null; the caller guarantees it is writable.
    unsafe { *out = CONSERVATIVE_BEGIN };
    // SAFETY: the caller guarantees `rg` is live or null.
    let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) else {
        return -1;
    };
    if desc.is_null() {
        inner.stats.bad_args += 1;
        return -1;
    }
    // SAFETY: checked non-null; the caller guarantees validity.
    let desc = unsafe { *desc };
    // SAFETY: the pointers inside `desc` are valid per this function's contract.
    match inner.guarded(|g| unsafe { g.pass_begin(&desc) }) {
        Some(Ok(b)) => {
            // SAFETY: checked above.
            unsafe { *out = b };
            0
        }
        Some(Err(())) => {
            inner.stats.bad_args += 1;
            -1
        }
        None => -1,
    }
}

/// Called only when a draw's use hits the watch set (`PnRgWatch::hit`), `watch_all`,
/// `writes_hit` or `pool_synced_stages`. Returns a `PN_RG_HAZARD_*` value.
///
/// # Safety
/// `rg` from `pn_rg_create` or null; `uses` valid for `n`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_watch_hit(
    rg: *mut PnRenderGraph,
    uses: *const PnRgUse,
    n: u32,
    pool_stages: u32,
    draw_writes: bool,
) -> u32 {
    // SAFETY: the caller guarantees `rg` is live or null.
    let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) else {
        return PN_RG_HAZARD_NONE;
    };
    // SAFETY: `uses` is valid for `n` per this function's contract.
    match inner.guarded(|g| unsafe { g.watch_hit(uses, n, pool_stages, draw_writes) }) {
        Some(Ok(h)) => h,
        Some(Err(())) => {
            inner.stats.bad_args += 1;
            // A hit that cannot be evaluated: split, so the next pass begin synchronizes.
            PN_RG_HAZARD_SPLIT
        }
        None => PN_RG_HAZARD_NONE,
    }
}

/// # Safety
/// `rg` from `pn_rg_create` or null; `end` null or valid with its pointers valid for their
/// counts; `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_pass_end(
    rg: *mut PnRenderGraph,
    end: *const PnRgPassEnd,
    out: *mut PnRgBarrier,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    if end.is_null() {
        // SAFETY: `out` checked non-null.
        unsafe { *out = PN_RG_FULL_BARRIER };
        // SAFETY: the caller guarantees `rg` is live or null.
        if let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) {
            inner.stats.bad_args += 1;
        }
        return -1;
    }
    // SAFETY: checked non-null; the caller guarantees validity.
    let end = unsafe { *end };
    // SAFETY: `out` checked; the pointers inside `end` are valid per this function's contract.
    unsafe { barrier_call(rg, out, |g| g.pass_end(&end)) }
}

/// A copy, clear, dispatch, DLSS or other transfer outside a pass.
///
/// # Safety
/// `rg` from `pn_rg_create` or null; `uses` valid for `n`; `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_op(
    rg: *mut PnRenderGraph,
    uses: *const PnRgUse,
    n: u32,
    out: *mut PnRgBarrier,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    // SAFETY: `out` checked; `uses` valid per this function's contract.
    unsafe { barrier_call(rg, out, |g| g.op(uses, n)) }
}

/// Call before the old command buffer ends, with `PN_RG_CB_KEEP` or `PN_RG_CB_FLUSH`.
/// Record `out` into the old command buffer when `emit`.
///
/// # Safety
/// `rg` from `pn_rg_create` or null; `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_cb_switch(
    rg: *mut PnRenderGraph,
    mode: u32,
    out: *mut PnRgBarrier,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    // SAFETY: `out` checked.
    unsafe { barrier_call(rg, out, |g| g.cb_switch(mode)) }
}

/// Another thread recorded a full barrier into the replay's command buffer (capture, frame
/// generation, upscalers). That thread sets a flag; the replay thread calls this.
///
/// # Safety
/// `rg` from `pn_rg_create` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_full_barrier(rg: *mut PnRenderGraph) {
    // SAFETY: the caller guarantees `rg` is live or null.
    if let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) {
        let _ = inner.guarded(|g| g.tracker.on_full_barrier());
    }
}

/// Counters for the per-frame statistics line. From the replay thread; on any other thread
/// only `wrong_thread` is filled.
///
/// # Safety
/// `rg` from `pn_rg_create` or null; `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_stats(rg: *mut PnRenderGraph, out: *mut PnRgStatsV1) {
    if out.is_null() {
        return;
    }
    let mut s = PnRgStatsV1::default();
    // SAFETY: the caller guarantees `rg` is live or null.
    if let Some(h) = unsafe { rg.as_ref() } {
        // SAFETY: calls do not nest.
        match unsafe { h.enter() } {
            Some(inner) => match catch_unwind(AssertUnwindSafe(|| inner.stats())) {
                Ok(v) => s = v,
                Err(_) => {
                    inner.stats.panics += 1;
                    inner.poison();
                    s.panics = inner.stats.panics;
                    s.poisoned = true;
                }
            },
            None => s.wrong_thread = h.foreign_calls.load(Ordering::Relaxed),
        }
    }
    // SAFETY: checked non-null.
    unsafe { *out = s };
}

/// Selects `sub` as the active submission for `pn_rg_pass_begin` (`plan_pass` lookup).
/// Returns 0 if a certain plan exists for `sub`, or -1 otherwise.
///
/// # Safety
/// `rg` from `pn_rg_create` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_plan_enter(rg: *mut PnRenderGraph, sub: u64) -> i32 {
    let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) else {
        return -1;
    };
    inner
        .guarded(|g| {
            if g.shadow.plan_of(sub).is_some() {
                g.active_sub = Some(sub);
                0
            } else {
                g.active_sub = None;
                -1
            }
        })
        .unwrap_or(-1)
}

/// Clears the active submission for `pn_rg_pass_begin`.
///
/// # Safety
/// `rg` from `pn_rg_create` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_plan_leave(rg: *mut PnRenderGraph) {
    if let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) {
        let _ = inner.guarded(|g| g.active_sub = None);
    }
}

/// Returns the number of planned passes for `sub`, or 0 if `sub` has no certain plan.
///
/// # Safety
/// `rg` from `pn_rg_create` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_plan_pass_count(rg: *mut PnRenderGraph, sub: u64) -> u32 {
    let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) else {
        return 0;
    };
    inner
        .guarded(|g| {
            g.shadow
                .plan_of(sub)
                .map_or(0, |p| u32::try_from(p.passes.len()).unwrap_or(u32::MAX))
        })
        .unwrap_or(0)
}

/// Writes rule-gated info for planned pass `pass_idx` of `sub` into `out`.
/// Returns 0 on success, or -1 on bad arguments or missing plan/pass.
///
/// # Safety
/// `rg` from `pn_rg_create` or null; `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_plan_pass_info(
    rg: *mut PnRenderGraph,
    sub: u64,
    pass_idx: u32,
    out: *mut PnRgPlanPass,
) -> i32 {
    if out.is_null() || !out.is_aligned() {
        return -1;
    }
    let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) else {
        return -1;
    };
    inner
        .guarded(|g| {
            let Some(pass) = g
                .shadow
                .plan_of(sub)
                .and_then(|p| p.passes.get(pass_idx as usize))
            else {
                return -1;
            };
            let mut load = [PN_RG_LOAD_LOAD; PN_RG_LOAD_SLOTS];
            let mut store = [PN_RG_STORE_STORE; PN_RG_LOAD_SLOTS];
            if (g.config.rule_mask & PN_RG_RULE_L2_CLEAR) != 0 {
                for (dst, &src) in load.iter_mut().zip(pass.load.iter()) {
                    if src == Load::Clear {
                        *dst = PN_RG_LOAD_CLEAR;
                    }
                }
            }
            if (g.config.rule_mask & PN_RG_RULE_L1_DISCARD) != 0 {
                for (dst, &src) in store.iter_mut().zip(pass.store.iter()) {
                    if src == Store::DontCare {
                        *dst = PN_RG_STORE_DONT_CARE;
                    }
                }
            }
            let info = PnRgPlanPass {
                first_op: pass.first_op,
                last_op: pass.last_op,
                draws: pass.draws,
                late_clears: pass.late_clears,
                end_cause: pass.end.code(),
                load,
                store,
            };
            // SAFETY: `out` checked non-null and aligned.
            unsafe { *out = info };
            0
        })
        .unwrap_or(-1)
}

/// Returns `true` if the plan for `sub` schedules a command buffer part split before `op_seq`.
///
/// # Safety
/// `rg` from `pn_rg_create` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_rg_plan_is_split(
    rg: *mut PnRenderGraph,
    sub: u64,
    op_seq: u32,
) -> bool {
    let Some(inner) = (unsafe { rg.as_ref() }).and_then(|h| unsafe { h.enter() }) else {
        return false;
    };
    inner
        .guarded(|g| {
            g.shadow
                .plan_of(sub)
                .is_some_and(|p| p.splits.binary_search(&op_seq).is_ok())
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::PnRgResKind;

    fn cfg() -> PnRgConfig {
        PnRgConfig {
            abi_version: abi_version(),
            ..Default::default()
        }
    }

    fn img(h: u64) -> PnRgResKey {
        PnRgResKey {
            handle: h,
            kind: PnRgResKind::Image as u8,
        }
    }

    fn color_att(h: u64) -> PnRgUse {
        PnRgUse {
            key: img(h),
            stage: PN_RG_STAGE_COLOR_ATT_OUTPUT,
            access: PN_RG_ACC_COLOR_WRITE,
            is_write: true,
            ..Default::default()
        }
    }

    fn frag_sample(h: u64) -> PnRgUse {
        PnRgUse {
            key: img(h),
            stage: PN_RG_STAGE_FRAGMENT_SHADER,
            access: PN_RG_ACC_SHADER_READ,
            is_write: false,
            ..Default::default()
        }
    }

    fn vert_sample(h: u64) -> PnRgUse {
        PnRgUse {
            stage: PN_RG_STAGE_VERTEX_SHADER,
            ..frag_sample(h)
        }
    }

    fn create() -> *mut PnRenderGraph {
        let c = cfg();
        let rg = unsafe { pn_rg_create(&c) };
        assert!(!rg.is_null());
        rg
    }

    fn desc(sig: u64, atts: &[PnRgUse], first: &[PnRgUse]) -> PnRgPassDesc {
        PnRgPassDesc {
            signature: sig,
            attachments: atts.as_ptr(),
            n_attachments: atts.len() as u32,
            first_draw_pool_stages: 0,
            first_draw: first.as_ptr(),
            n_first_draw: first.len() as u32,
            plan_pass: PN_RG_NO_PLAN,
            first_draw_writes: false,
        }
    }

    fn begin(rg: *mut PnRenderGraph, sig: u64, atts: &[PnRgUse], first: &[PnRgUse]) -> PnRgBegin {
        let d = desc(sig, atts, first);
        let mut out = CONSERVATIVE_BEGIN;
        assert_eq!(unsafe { pn_rg_pass_begin(rg, &d, &mut out) }, 0);
        out
    }

    fn end(rg: *mut PnRenderGraph, colors: &[PnRgResKey]) -> PnRgBarrier {
        let e = PnRgPassEnd {
            color_writes: colors.as_ptr(),
            n_color_writes: colors.len() as u32,
            depth: PnRgResKey::default(),
            depth_wrote: false,
            has_shader_writes: false,
            need_transfer_after: false,
            reads: std::ptr::null(),
            n_reads: 0,
            pool_read_stages: 0,
            fallback_bits: 0,
            occlusion_samples: u64::MAX,
        };
        let mut out = PnRgBarrier::none();
        assert_eq!(unsafe { pn_rg_pass_end(rg, &e, &mut out) }, 0);
        out
    }

    fn watch_of(b: &PnRgBegin) -> Vec<PnRgWatch> {
        if b.n_watch == 0 {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(b.watch, b.n_watch as usize) }.to_vec()
    }

    /// The replay's check in C, applied to one use.
    fn c_side_hits(b: &PnRgBegin, u: &PnRgUse) -> bool {
        b.watch_all
            || (u.is_write && b.writes_hit)
            || watch_of(b)
                .iter()
                .find(|w| w.key == u.key)
                .is_some_and(|w| w.hit(u.stage, u.access, u.is_write))
    }

    fn stats(rg: *mut PnRenderGraph) -> PnRgStatsV1 {
        let mut st = PnRgStatsV1::default();
        unsafe { pn_rg_stats(rg, &mut st) };
        st
    }

    #[test]
    fn version_and_create_checks() {
        assert_eq!(pn_rg_abi_version() >> 16, PN_RG_ABI_MAJOR);
        assert!(unsafe { pn_rg_create(std::ptr::null()) }.is_null());
        let bad = PnRgConfig {
            abi_version: (PN_RG_ABI_MAJOR + 1) << 16,
            ..Default::default()
        };
        assert!(unsafe { pn_rg_create(&bad) }.is_null());
        let minor = PnRgConfig {
            abi_version: (PN_RG_ABI_MAJOR << 16) | 7,
            ..Default::default()
        };
        let rg = unsafe { pn_rg_create(&minor) };
        assert!(!rg.is_null());
        unsafe { pn_rg_destroy(rg) };
        unsafe { pn_rg_destroy(std::ptr::null_mut()) };
    }

    #[test]
    fn written_attachment_is_watched_and_a_sampling_draw_splits_the_pass() {
        let rg = create();
        let b0 = begin(rg, 1, &[color_att(10)], &[]);
        assert!(!b0.before_begin.emit);
        assert_eq!(b0.load, [PN_RG_LOAD_LOAD; PN_RG_LOAD_SLOTS]);
        assert_eq!(b0.store, [PN_RG_STORE_STORE; PN_RG_LOAD_SLOTS]);
        assert!(
            !end(rg, &[img(10)]).emit,
            "the pass-end barrier is deferred"
        );

        // The next pass renders elsewhere; its first draw samples nothing.
        let b1 = begin(rg, 2, &[color_att(20)], &[]);
        let w = watch_of(&b1);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].key, img(10));
        assert!(w[0].pending_write);

        // A later draw samples image 10: the C check hits, Rust says split.
        let s = [frag_sample(10)];
        assert!(c_side_hits(&b1, &s[0]));
        assert!(
            !c_side_hits(&b1, &frag_sample(30)),
            "untracked images never call into Rust"
        );
        assert_eq!(
            unsafe { pn_rg_watch_hit(rg, s.as_ptr(), 1, 0, false) },
            PN_RG_HAZARD_SPLIT
        );

        // The split pass begins with the sampling draw first: barrier before begin, fragment only.
        end(rg, &[img(20)]);
        let b2 = begin(rg, 2, &[color_att(20)], &s);
        assert!(b2.before_begin.emit);
        assert_ne!(b2.before_begin.dst_stage & PN_RG_STAGE_FRAGMENT_SHADER, 0);
        assert_eq!(b2.before_begin.dst_stage & PN_RG_STAGE_VERTEX_SHADER, 0);
        assert!(
            !c_side_hits(&b2, &s[0]),
            "already visible to fragment reads"
        );
        assert!(
            c_side_hits(&b2, &vert_sample(10)),
            "but not to vertex reads"
        );

        let st = stats(rg);
        assert_eq!((st.passes, st.watch_hits, st.watch_splits), (3, 1, 1));
        assert!(!st.poisoned);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn a_read_with_an_unsynced_access_hits_even_at_a_synced_stage() {
        let rg = create();
        begin(rg, 1, &[color_att(10)], &[]);
        end(rg, &[img(10)]);
        // The first draw samples image 10: SHADER_READ at FRAGMENT becomes visible before begin.
        let b = begin(rg, 2, &[color_att(20)], &[frag_sample(10)]);
        assert!(b.before_begin.emit);
        assert!(!c_side_hits(&b, &frag_sample(10)));
        // A later draw reads it as a uniform buffer at FRAGMENT: same stage, other access.
        let ub = PnRgUse {
            access: PN_RG_ACC_UNIFORM_READ,
            ..frag_sample(10)
        };
        assert!(c_side_hits(&b, &ub), "UNIFORM_READ was not made visible");
        assert_eq!(
            unsafe { pn_rg_watch_hit(rg, &ub, 1, 0, false) },
            PN_RG_HAZARD_SPLIT
        );
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn the_watch_check_agrees_with_the_tracker_on_every_single_use() {
        // For each kind of use after a written attachment, C's watch check must hit whenever the
        // tracker reports a hazard (a miss would be a missing barrier).
        let uses = [
            frag_sample(10),
            vert_sample(10),
            PnRgUse {
                access: PN_RG_ACC_UNIFORM_READ,
                ..frag_sample(10)
            },
            PnRgUse {
                is_write: true,
                access: PN_RG_ACC_SHADER_WRITE,
                ..frag_sample(10)
            },
            frag_sample(11),
        ];
        for first in [None, Some(frag_sample(10)), Some(vert_sample(10))] {
            for u in uses {
                let rg = create();
                begin(rg, 1, &[color_att(10)], &[]);
                end(rg, &[img(10)]);
                let f: Vec<PnRgUse> = first.into_iter().collect();
                let b = begin(rg, 2, &[color_att(20)], &f);
                let c_hit = c_side_hits(&b, &u);
                let hazard =
                    unsafe { pn_rg_watch_hit(rg, &u, 1, 0, u.is_write) } == PN_RG_HAZARD_SPLIT;
                assert!(
                    c_hit || !hazard,
                    "missed hazard: first {first:?}, use {u:?}"
                );
                unsafe { pn_rg_destroy(rg) };
            }
        }
    }

    #[test]
    fn misaligned_arrays_are_refused() {
        let rg = create();
        let raw = [0u64; 16]; // 8-byte aligned, so one byte in is misaligned for PnRgUse
        let p = raw.as_ptr().cast::<u8>().wrapping_add(1).cast::<PnRgUse>();
        let mut bar = PnRgBarrier::none();
        assert_eq!(unsafe { pn_rg_op(rg, p, 1, &mut bar) }, -1);
        assert_eq!(bar, PN_RG_FULL_BARRIER);
        assert_eq!(stats(rg).bad_args, 1);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn own_attachments_are_not_watched() {
        let rg = create();
        begin(rg, 1, &[color_att(10)], &[]);
        end(rg, &[img(10)]);
        let b = begin(rg, 1, &[color_att(10)], &[]);
        assert!(watch_of(&b).is_empty());
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn a_learned_signature_needs_no_call_into_rust_in_the_next_frame() {
        let rg = create();
        for frame in 0..2 {
            begin(rg, 1, &[color_att(10)], &[]);
            end(rg, &[img(10)]);
            let b = begin(rg, 2, &[color_att(20)], &[]);
            let s = frag_sample(10);
            if frame == 0 {
                assert!(!b.before_begin.emit);
                assert!(c_side_hits(&b, &s));
                assert_eq!(
                    unsafe { pn_rg_watch_hit(rg, &s, 1, 0, false) },
                    PN_RG_HAZARD_SPLIT
                );
            } else {
                assert!(b.before_begin.emit, "learned from the split in frame 0");
                assert!(!c_side_hits(&b, &s), "no FFI call for the same read again");
            }
            end(rg, &[img(20)]);
            let mut bar = PnRgBarrier::none();
            assert_eq!(unsafe { pn_rg_cb_switch(rg, PN_RG_CB_FLUSH, &mut bar) }, 0);
        }
        assert_eq!(stats(rg).watch_hits, 1);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn cb_switch_flush_makes_pending_writes_visible_and_keep_records_nothing() {
        let rg = create();
        begin(rg, 1, &[color_att(10)], &[]);
        end(rg, &[img(10)]);
        let mut bar = PnRgBarrier::none();
        assert_eq!(unsafe { pn_rg_cb_switch(rg, PN_RG_CB_KEEP, &mut bar) }, 0);
        assert!(!bar.emit);
        assert_eq!(unsafe { pn_rg_cb_switch(rg, PN_RG_CB_FLUSH, &mut bar) }, 0);
        assert!(bar.emit);
        assert_ne!(bar.src_stage & PN_RG_STAGE_COLOR_ATT_OUTPUT, 0);
        assert_eq!(unsafe { pn_rg_cb_switch(rg, PN_RG_CB_FLUSH, &mut bar) }, 0);
        assert!(!bar.emit, "nothing left to flush");
        assert_eq!(unsafe { pn_rg_cb_switch(rg, 99, &mut bar) }, -1);
        assert_eq!(bar, PN_RG_FULL_BARRIER);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn op_reading_a_pending_write_gets_a_transfer_barrier_and_op_writes_are_tracked() {
        let rg = create();
        begin(rg, 1, &[color_att(10)], &[]);
        end(rg, &[img(10)]);
        let copy = [
            PnRgUse {
                key: img(10),
                stage: PN_RG_STAGE_TRANSFER,
                access: PN_RG_ACC_TRANSFER_READ,
                is_write: false,
                ..Default::default()
            },
            PnRgUse {
                key: img(11),
                stage: PN_RG_STAGE_TRANSFER,
                access: PN_RG_ACC_TRANSFER_WRITE,
                is_write: true,
                ..Default::default()
            },
        ];
        let mut bar = PnRgBarrier::none();
        assert_eq!(unsafe { pn_rg_op(rg, copy.as_ptr(), 2, &mut bar) }, 0);
        assert!(bar.emit);
        assert_eq!(bar.dst_stage, PN_RG_STAGE_TRANSFER);
        let b = begin(rg, 3, &[color_att(20)], &[]);
        assert!(
            c_side_hits(&b, &frag_sample(11)),
            "the copy destination is a pending write"
        );
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn bad_arguments_answer_conservatively_without_poisoning() {
        let rg = create();
        let mut d = desc(1, &[], &[]);
        d.attachments = std::ptr::null();
        d.n_attachments = 2;
        let mut out = CONSERVATIVE_BEGIN;
        out.pool_synced_stages = 0;
        assert_eq!(unsafe { pn_rg_pass_begin(rg, &d, &mut out) }, -1);
        assert_eq!(out.before_begin, PN_RG_FULL_BARRIER);
        assert_eq!(out.pool_synced_stages, u32::MAX);
        assert_eq!(
            unsafe { pn_rg_pass_begin(rg, std::ptr::null(), &mut out) },
            -1
        );
        assert_eq!(
            unsafe { pn_rg_pass_begin(std::ptr::null_mut(), &d, &mut out) },
            -1
        );
        assert_eq!(
            unsafe { pn_rg_watch_hit(rg, std::ptr::null(), 1, 0, false) },
            PN_RG_HAZARD_SPLIT
        );
        let mut bar = PnRgBarrier::none();
        assert_eq!(
            unsafe { pn_rg_pass_end(rg, std::ptr::null(), &mut bar) },
            -1
        );
        assert_eq!(bar, PN_RG_FULL_BARRIER);
        let too_many = [color_att(1); PN_RG_MAX_ATTACHMENTS + 1];
        let d2 = desc(1, &too_many, &[]);
        assert_eq!(unsafe { pn_rg_pass_begin(rg, &d2, &mut out) }, -1);
        let st = stats(rg);
        assert_eq!(st.bad_args, 5);
        assert!(!st.poisoned);
        begin(rg, 1, &[color_att(10)], &[]);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn a_panic_poisons_the_instance_and_later_calls_stay_conservative() {
        let rg = create();
        let inner = unsafe { (*rg).enter() }.unwrap();
        // The injected panic prints its message; the process-wide hook is left alone because
        // tests run in parallel.
        assert!(
            inner
                .guarded(|_| -> u32 { panic!("injected panic (expected)") })
                .is_none()
        );

        let atts = [color_att(10)];
        let d = desc(1, &atts, &[]);
        let mut out = CONSERVATIVE_BEGIN;
        assert_eq!(unsafe { pn_rg_pass_begin(rg, &d, &mut out) }, -1);
        assert_eq!(out.before_begin, PN_RG_FULL_BARRIER);
        let s = frag_sample(10);
        assert_eq!(
            unsafe { pn_rg_watch_hit(rg, &s, 1, 0, false) },
            PN_RG_HAZARD_NONE
        );
        let mut bar = PnRgBarrier::none();
        assert_eq!(unsafe { pn_rg_cb_switch(rg, PN_RG_CB_KEEP, &mut bar) }, -1);
        assert_eq!(bar, PN_RG_FULL_BARRIER);
        let st = stats(rg);
        assert!(st.poisoned);
        assert_eq!(st.panics, 1);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn a_call_from_another_thread_is_refused_and_poisons_at_the_next_owner_call() {
        let rg = create();
        let addr = rg as usize;
        std::thread::spawn(move || {
            let p = addr as *mut PnRenderGraph;
            let mut bar = PnRgBarrier::none();
            assert_eq!(unsafe { pn_rg_cb_switch(p, PN_RG_CB_KEEP, &mut bar) }, -1);
            assert_eq!(bar, PN_RG_FULL_BARRIER);
            let mut st = PnRgStatsV1::default();
            unsafe { pn_rg_stats(p, &mut st) };
            assert_eq!(st.wrong_thread, 2, "both foreign calls are counted");
        })
        .join()
        .unwrap();
        let st = stats(rg);
        assert_eq!(st.wrong_thread, 2);
        assert!(st.poisoned);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn abi_layout_is_stable() {
        use std::mem::{align_of, size_of};
        assert_eq!(size_of::<PnSubmitPolicy>(), 8);
        assert_eq!(size_of::<PnRgConfig>(), 20);
        assert_eq!(size_of::<PnRgResKey>(), 16);
        assert_eq!(size_of::<PnRgUse>(), 48);
        assert_eq!(align_of::<PnRgUse>(), 8);
        assert_eq!(size_of::<PnRgWatch>(), 32);
        assert_eq!(size_of::<PnRgBegin>(), 64);
        assert_eq!(size_of::<PnRgBarrier>(), 20);
        assert_eq!(size_of::<PnRgPassDesc>(), 48);
        assert_eq!(size_of::<PnRgPassEnd>(), 72);
    }

    #[test]
    fn cb_switch_flush_wait_flushes_to_host_and_clears_watch() {
        let rg = create();
        begin(rg, 1, &[color_att(10)], &[]);
        end(rg, &[img(10)]);
        let mut bar = PnRgBarrier::none();
        assert_eq!(
            unsafe { pn_rg_cb_switch(rg, PN_RG_CB_FLUSH_WAIT, &mut bar) },
            0
        );
        assert!(bar.emit);
        assert_ne!(bar.dst_stage & PN_RG_STAGE_HOST, 0);
        assert_ne!(bar.dst_access & PN_RG_ACC_HOST_READ, 0);
        let b = begin(rg, 2, &[color_att(20)], &[]);
        assert!(watch_of(&b).is_empty());
        assert_eq!(
            unsafe { pn_rg_cb_switch(rg, PN_RG_CB_FLUSH_WAIT, &mut bar) },
            0
        );
        assert!(!bar.emit);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn texel_buffer_reads_through_fam_mem_trigger_watch_and_split_when_overlapping() {
        let rg = create();
        let fam_key = PnRgResKey {
            handle: 0xBEEF,
            kind: PnRgResKind::FamMem as u8,
        };
        let write_op = PnRgUse {
            key: fam_key,
            stage: PN_RG_STAGE_TRANSFER,
            access: PN_RG_ACC_TRANSFER_WRITE,
            is_write: true,
            addr: 0x1000,
            len: 0x200,
        };
        let mut bar = PnRgBarrier::none();
        assert_eq!(unsafe { pn_rg_op(rg, &write_op, 1, &mut bar) }, 0);

        let b = begin(rg, 10, &[color_att(1)], &[]);
        let disjoint = PnRgUse {
            key: fam_key,
            stage: PN_RG_STAGE_FRAGMENT_SHADER,
            access: PN_RG_ACC_SHADER_READ,
            is_write: false,
            addr: 0x2000,
            len: 0x200,
        };
        assert!(c_side_hits(&b, &disjoint));
        assert_eq!(
            unsafe { pn_rg_watch_hit(rg, &disjoint, 1, 0, false) },
            PN_RG_HAZARD_NONE
        );

        let overlap = PnRgUse {
            addr: 0x1100,
            ..disjoint
        };
        assert!(c_side_hits(&b, &overlap));
        assert_eq!(
            unsafe { pn_rg_watch_hit(rg, &overlap, 1, 0, false) },
            PN_RG_HAZARD_SPLIT
        );
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn texel_buffer_war_via_pass_end_reads_tracks_ranges() {
        let rg = create();
        let fam_key = PnRgResKey {
            handle: 0xCAFE,
            kind: PnRgResKind::FamMem as u8,
        };
        let tbuf_read = PnRgUse {
            key: fam_key,
            stage: PN_RG_STAGE_FRAGMENT_SHADER,
            access: PN_RG_ACC_SHADER_READ,
            is_write: false,
            addr: 0x1000,
            len: 0x200,
        };
        begin(rg, 1, &[color_att(10)], &[]);
        let e = PnRgPassEnd {
            color_writes: std::ptr::null(),
            n_color_writes: 0,
            depth: PnRgResKey::default(),
            depth_wrote: false,
            has_shader_writes: false,
            need_transfer_after: false,
            reads: &tbuf_read,
            n_reads: 1,
            pool_read_stages: 0,
            fallback_bits: 0,
            occlusion_samples: u64::MAX,
        };
        let mut bar = PnRgBarrier::none();
        assert_eq!(unsafe { pn_rg_pass_end(rg, &e, &mut bar) }, 0);

        let disjoint_write = PnRgUse {
            key: fam_key,
            stage: PN_RG_STAGE_TRANSFER,
            access: PN_RG_ACC_TRANSFER_WRITE,
            is_write: true,
            addr: 0x2000,
            len: 0x200,
        };
        assert_eq!(unsafe { pn_rg_op(rg, &disjoint_write, 1, &mut bar) }, 0);
        assert!(!bar.emit);

        let overlap_write = PnRgUse {
            addr: 0x1100,
            ..disjoint_write
        };
        assert_eq!(unsafe { pn_rg_op(rg, &overlap_write, 1, &mut bar) }, 0);
        assert!(bar.emit);
        assert_eq!(bar.src_stage, PN_RG_STAGE_FRAGMENT_SHADER);
        assert_eq!(bar.dst_stage, PN_RG_STAGE_TRANSFER);
        unsafe { pn_rg_destroy(rg) };
    }

    #[test]
    fn plan_query_abi_and_rule_gated_pass_begin_work() {
        use crate::shadow::{
            PnRgAttachment, PnRgProgramFacts, PnRgShadowHooks, PnRgShadowSwitches, PnRgTargets,
            pn_rg_shadow_done, pn_rg_shadow_submit,
        };
        use rt_ir::{
            OP_CLEAR_COLOR, OP_DISCARD, OP_DRAW, OP_END, OP_SET_RT, PClearColor, PDiscard, PSetRt,
        };
        use std::collections::HashMap;
        use std::ffi::c_void;

        struct W(HashMap<u64, Vec<u8>>);
        unsafe extern "C" fn seg(ctx: *mut c_void, h: u64, len: *mut usize) -> *const u8 {
            let w = unsafe { &*(ctx as *const W) };
            match w.0.get(&h) {
                Some(v) => {
                    unsafe { *len = v.len() };
                    v.as_ptr()
                }
                None => std::ptr::null(),
            }
        }
        unsafe extern "C" fn tgts(_: *mut c_void, rt: *const c_void, out: *mut PnRgTargets) {
            let rt = unsafe { &*(rt as *const PSetRt) };
            let out = unsafe { &mut *out };
            out.n_colors = 1;
            out.width = 1280;
            out.height = 720;
            out.layers = 1;
            out.colors[0] = PnRgAttachment {
                serial: rt.color[0],
                view: 1,
                width: 1280,
                height: 720,
                layers: 1,
                channels: 0xf,
                present: true,
            };
        }
        unsafe extern "C" fn bnd(
            _: *mut c_void,
            p: u64,
            s: u32,
            out: *mut PnRgProgramFacts,
        ) -> u32 {
            unsafe {
                *out = PnRgProgramFacts {
                    key: p,
                    writing_stages: 0,
                    tf_capture: false,
                    bound: p != 0,
                    known: true,
                }
            };
            s
        }
        fn mk(op: u32, pay: &[u8]) -> Vec<u8> {
            let sz = (8 + pay.len()).div_ceil(8) * 8;
            let mut v = Vec::with_capacity(sz);
            v.extend_from_slice(&op.to_le_bytes());
            v.extend_from_slice(&(sz as u32).to_le_bytes());
            v.extend_from_slice(pay);
            v.resize(sz, 0);
            v
        }
        let mut rt: PSetRt = unsafe { std::mem::zeroed() };
        rt.n = 1;
        rt.color[0] = 7;
        let mut cc: PClearColor = unsafe { std::mem::zeroed() };
        cc.mask = 0xf;
        let dc = PDiscard { index: 0, kind: 0 };
        let mut seg_bytes = [
            mk(OP_SET_RT, unsafe {
                std::slice::from_raw_parts((&rt as *const PSetRt).cast(), size_of::<PSetRt>())
            }),
            mk(OP_CLEAR_COLOR, unsafe {
                std::slice::from_raw_parts(
                    (&cc as *const PClearColor).cast(),
                    size_of::<PClearColor>(),
                )
            }),
            mk(OP_DRAW, &[0u8; 64]),
            mk(OP_DISCARD, unsafe {
                std::slice::from_raw_parts((&dc as *const PDiscard).cast(), size_of::<PDiscard>())
            }),
            mk(OP_END, &[]),
        ]
        .concat();
        let w = W(HashMap::from([(0x1000u64, std::mem::take(&mut seg_bytes))]));
        let h = PnRgShadowHooks {
            ctx: (&w as *const W).cast_mut().cast(),
            segment: Some(seg),
            targets: Some(tgts),
            bind: Some(bnd),
        };
        let sw = PnRgShadowSwitches {
            chunk_draws: 150,
            chunk_pass_draws: 150,
            max_parts: 32,
            pass_keep: true,
            bar_keep: true,
            pass_clears: true,
        };
        let handles = [0x1000u64];

        // 1. Default rule_mask == 0 stays conservative (LOAD/STORE).
        let rg0 = create();
        assert_eq!(
            unsafe { pn_rg_shadow_submit(rg0, 1, 42, handles.as_ptr(), 1, &h, &sw) },
            0
        );
        assert_eq!(unsafe { pn_rg_plan_enter(rg0, 42) }, 0);
        assert_eq!(unsafe { pn_rg_plan_pass_count(rg0, 42) }, 1);
        let mut d0 = desc(1, &[color_att(7)], &[]);
        d0.plan_pass = 0;
        let mut b0 = CONSERVATIVE_BEGIN;
        assert_eq!(unsafe { pn_rg_pass_begin(rg0, &d0, &mut b0) }, 0);
        assert_eq!(b0.load[0], PN_RG_LOAD_LOAD);
        assert_eq!(b0.store[0], PN_RG_STORE_STORE);
        unsafe { pn_rg_plan_leave(rg0) };
        unsafe { pn_rg_shadow_done(rg0, 42) };
        unsafe { pn_rg_destroy(rg0) };

        // 2. With L1 + L2 enabled, pass_begin and pass_info return CLEAR + DONT_CARE.
        let c12 = PnRgConfig {
            rule_mask: PN_RG_RULE_L1_DISCARD | PN_RG_RULE_L2_CLEAR,
            ..cfg()
        };
        let rg1 = unsafe { pn_rg_create(&c12) };
        assert_eq!(
            unsafe { pn_rg_shadow_submit(rg1, 1, 42, handles.as_ptr(), 1, &h, &sw) },
            0
        );
        assert_eq!(unsafe { pn_rg_plan_enter(rg1, 42) }, 0);
        let mut b1 = CONSERVATIVE_BEGIN;
        assert_eq!(unsafe { pn_rg_pass_begin(rg1, &d0, &mut b1) }, 0);
        assert_eq!(b1.load[0], PN_RG_LOAD_CLEAR);
        assert_eq!(b1.store[0], PN_RG_STORE_DONT_CARE);
        let mut info = PnRgPlanPass::default();
        assert_eq!(unsafe { pn_rg_plan_pass_info(rg1, 42, 0, &mut info) }, 0);
        assert_eq!(info.draws, 1);
        assert_eq!(info.load[0], PN_RG_LOAD_CLEAR);
        assert_eq!(info.store[0], PN_RG_STORE_DONT_CARE);
        assert!(!unsafe { pn_rg_plan_is_split(rg1, 42, 0) });
        assert_eq!(size_of::<PnRgPlanPass>(), 40);
        unsafe { pn_rg_plan_leave(rg1) };
        unsafe { pn_rg_shadow_done(rg1, 42) };
        unsafe { pn_rg_destroy(rg1) };
    }
}
