// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
// Lowers one submission's command records (crates/rt-ir) into planner ops, the way the replay reads
// them: render targets, scissor, program bindings and rasterizer discard carry over from earlier
// submissions of the same queue, exactly as the replay keeps its per-queue state.
//
// Every record becomes exactly one `PlanOp`, so a planner op index is the record's position in the
// submission's walk (JUMP, CALL and END are not records of the walk).

use rt_ir::{
    DISCARD_DS, IrError, OP_ALPHA_REF, OP_BARRIER, OP_BEGIN, OP_BIND_IMG, OP_BIND_PROGRAM,
    OP_BIND_SAMP, OP_BIND_SSBO, OP_BIND_STATE, OP_BIND_TEX, OP_BIND_TEX1, OP_BIND_UBO,
    OP_BIND_UBO_SMALL, OP_BIND_VATTR, OP_BIND_VBUF, OP_BIND_VBUF1, OP_BIND_VSTREAM, OP_BLEND_COLOR,
    OP_CLEAR_COLOR, OP_CLEAR_DS, OP_COPY_STRIDE, OP_DEPTH_CLAMP, OP_DEPTH_RANGE, OP_DISCARD,
    OP_DRAW, OP_DRAW_IDX, OP_FENCE_SYNC, OP_PATCH_SIZE, OP_POLY_OFFSET, OP_PRIM_RESTART,
    OP_PUSH_CONST, OP_RAST_DISCARD, OP_RENDER_COND, OP_REPORT_COUNTER, OP_RESET_COUNTER,
    OP_SCISSOR, OP_SET_RT, OP_SET_SAMP_POOL, OP_SET_TEX_POOL, OP_SIGNAL_EVENT, OP_STENCIL,
    OP_TF_BIND, OP_TF_STATE, OP_TILED_CACHE, OP_UPDATE_UB, OP_VIEWPORTS, OP_VP_SWIZZLE,
    OP_WAIT_EVENT, OP_WAIT_SYNC, PBindProgram, PClearColor, PClearDs, PDiscard, PRastDiscard,
    PRenderCond, PScissor, PSetRt, PTfState, PUpdateUb, Record,
};

use crate::plan::{
    AttId, ClearTarget, DiscardTarget, PlanOp, Rect, RtSet, SkeletonConfig, SkeletonPlan,
    plan_skeleton,
};

/// Stages a program has, by NVN stage bit (vertex 0, fragment 1, geometry 2, tess control 3,
/// tess evaluation 4, compute 5, task 6, mesh 7).
pub(crate) const STAGE_FRAGMENT: u32 = 1;
pub(crate) const STAGE_COMPUTE: u32 = 5;
const STAGES: usize = 8;
/// More records than this in one submission is taken for a broken walk (the IR view itself stops
/// at 2^26); it bounds the memory one submission's lowering can take.
pub(crate) const MAX_LOWERED_OPS: usize = 1 << 22;

/// What the replay knows about a program bound for draws.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramFacts {
    /// The replay's stable identity of the program: its own copy of the program together with
    /// its serial (what `nvn_prog_bound_gone` retires by), never the record's pointer.
    pub key: u64,
    /// NVN stage bits whose shader writes memory: storage or atomic access, and a geometry shader
    /// with transform feedback output (the replay's `draw_writes`).
    pub writing_stages: u32,
    /// The vertex shader has a transform feedback layout, so its draws capture while transform
    /// feedback is on. The replay's side may fold in what it can tell at bind time (buffers
    /// bound with a size); refusals at draw time (full buffers, device limits, staging, mesh
    /// draws) stay runtime and show as mismatches.
    pub tf_capture: bool,
    /// The replay could tell the facts without side effects (its shaders were resolved before);
    /// a draw with an unknown program makes the comparison uncertain.
    pub known: bool,
}

/// The facts only the replay can supply, asked once per record that carries an object reference
/// (never per draw).
pub trait Facts {
    /// The planner's identity of a render-target record: image serials, views, extents, layers,
    /// format channels and depth/stencil aspects, and the pass extent (the smallest attachment).
    fn targets(&mut self, rt: &PSetRt) -> RtSet;
    /// A program bind for NVN `stages`: the stages it really binds (the replay's rule for programs
    /// without a vertex shader) and the program's facts; `None` unbinds those stages.
    fn bind(&mut self, prog: u64, stages: u32) -> (u32, Option<ProgramFacts>);
}

/// The render condition (`OP_RENDER_COND`) as far as the stream decides it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum RenderCond {
    /// Draws and clears run (mode 2, or no condition).
    #[default]
    Draw,
    /// Draws and clears are skipped (mode 3): clears do not even run their preparation.
    Skip,
    /// Decided by counters in memory at replay time (modes 0 and 1).
    Unknown,
}

/// The replay's per-queue state that outlives a submission.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct QueueState {
    pub targets: Option<RtSet>,
    pub scissor: Option<[i32; 4]>,
    pub programs: [Option<ProgramFacts>; STAGES],
    pub rast_discard: bool,
    pub render_cond: RenderCond,
    /// Transform feedback is on (Begin or Resume, until End or Pause).
    pub tf_active: bool,
    /// A draw captured since the last Begin, End or Pause.
    pub tf_captured: bool,
    /// An earlier walk stopped at a malformed record, where the replay may have gone on: the
    /// state is only a prefix of the replay's until the next `OP_SET_RT`.
    pub stale: bool,
}

impl QueueState {
    /// The replay drops a finalized program from every queue's bindings (`vka_rp_prog_forget`);
    /// that is not in the record stream, so the replay's side calls this.
    pub fn forget_program(&mut self, key: u64) {
        for p in &mut self.programs {
            if p.is_some_and(|f| f.key == key) {
                *p = None;
            }
        }
    }

    fn draw_writes(&self) -> bool {
        self.programs.iter().enumerate().any(|(st, p)| {
            let st = st as u32;
            p.is_some_and(|p| {
                !(st == STAGE_FRAGMENT && self.rast_discard) && p.writing_stages >> st & 1 != 0
            })
        })
    }
}

/// One submission, lowered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lowered {
    pub ops: Vec<PlanOp>,
    /// Distinct target sets; `PlanOp::SetRt` indexes into it.
    pub targets: Vec<RtSet>,
    /// The queue's targets when the submission begins.
    pub initial: Option<u32>,
    /// Clears and draws under a render condition only memory decides: the comparison with the
    /// replay is uncertain for this submission when this is not 0.
    pub uncertain: u32,
}

/// Why a submission could not be lowered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LowerError {
    Ir(IrError),
    /// More than `MAX_LOWERED_OPS` records.
    TooLong,
}

impl Lowered {
    fn intern(&mut self, rt: RtSet) -> u32 {
        let i = self
            .targets
            .iter()
            .position(|t| *t == rt)
            .unwrap_or_else(|| {
                self.targets.push(rt);
                self.targets.len() - 1
            });
        u32::try_from(i).unwrap_or(u32::MAX)
    }

    /// The pass skeleton of this submission.
    pub fn plan(&self, cfg: SkeletonConfig) -> SkeletonPlan {
        plan_skeleton(&self.ops, &self.targets, self.initial, cfg)
    }
}

/// The replay's `scissored()`: the scissor (if any) clamped to the attachment's level.
fn scissored(att: &AttId, sc: Option<[i32; 4]>) -> Rect {
    let full = Rect {
        x: 0,
        y: 0,
        w: att.width,
        h: att.height,
    };
    let Some([x, y, w, h]) = sc else {
        return full;
    };
    let x0 = i64::from(x.max(0));
    let y0 = i64::from(y.max(0));
    let x1 = (i64::from(x) + i64::from(w)).min(i64::from(att.width));
    let y1 = (i64::from(y) + i64::from(h)).min(i64::from(att.height));
    if x1 <= x0 || y1 <= y0 {
        return Rect::default();
    }
    Rect {
        x: x0 as i32,
        y: y0 as i32,
        w: (x1 - x0) as u32,
        h: (y1 - y0) as u32,
    }
}

/// A clear the replay drops after its preparation step: lowered with an empty rectangle, so the
/// planner still runs the preparation (ending a pass over other targets) and then drops it.
fn dropped(target: ClearTarget) -> PlanOp {
    PlanOp::Clear {
        target,
        rect: Rect::default(),
        layers: 0,
        masked: false,
    }
}

fn clear_color(q: &QueueState, c: &PClearColor) -> PlanOp {
    let slot = if (0..8).contains(&c.index) {
        c.index as u8
    } else {
        8
    };
    let target = ClearTarget::Color(slot);
    let att = q
        .targets
        .filter(|rt| slot < rt.n_colors)
        .and_then(|rt| rt.colors.get(usize::from(slot)).copied().flatten());
    let Some(att) = att else {
        return dropped(target);
    };
    let mask = c.mask as u32;
    if mask == 0 {
        return dropped(target);
    }
    PlanOp::Clear {
        target,
        rect: scissored(&att, q.scissor),
        layers: att.layers,
        masked: mask & att.channels != att.channels,
    }
}

fn clear_ds(q: &QueueState, c: &PClearDs) -> PlanOp {
    let Some((rt, att)) = q.targets.and_then(|rt| rt.depth.map(|d| (rt, d))) else {
        return dropped(ClearTarget::DepthStencil {
            depth: false,
            stencil: false,
        });
    };
    let sm = (c.stencil_mask as u32) & 0xff;
    let masked = sm != 0 && sm != 0xff && rt.stencil_aspect;
    let depth = c.depth_mask != 0 && rt.depth_aspect;
    let stencil = masked || (sm == 0xff && rt.stencil_aspect);
    PlanOp::Clear {
        target: ClearTarget::DepthStencil { depth, stencil },
        rect: scissored(&att, q.scissor),
        layers: att.layers,
        masked,
    }
}

/// Records that never end a pass: the replay's own list (`exec`) and what `vka_state_op` takes.
fn is_state(op: u32) -> bool {
    matches!(
        op,
        OP_BEGIN
            | OP_SIGNAL_EVENT
            | OP_REPORT_COUNTER
            | OP_FENCE_SYNC
            | OP_RENDER_COND
            | OP_RESET_COUNTER
            | OP_WAIT_EVENT
            | OP_WAIT_SYNC
            | OP_COPY_STRIDE
            | OP_ALPHA_REF
            | OP_BIND_IMG
            | OP_BIND_SAMP
            | OP_BIND_SSBO
            | OP_BIND_STATE
            | OP_BIND_TEX
            | OP_BIND_TEX1
            | OP_BIND_UBO
            | OP_BIND_UBO_SMALL
            | OP_BIND_VATTR
            | OP_BIND_VBUF
            | OP_BIND_VBUF1
            | OP_BIND_VSTREAM
            | OP_BLEND_COLOR
            | OP_DEPTH_CLAMP
            | OP_DEPTH_RANGE
            | OP_PATCH_SIZE
            | OP_POLY_OFFSET
            | OP_PRIM_RESTART
            | OP_PUSH_CONST
            | OP_SET_SAMP_POOL
            | OP_SET_TEX_POOL
            | OP_STENCIL
            | OP_TF_BIND
            | OP_VIEWPORTS
            | OP_VP_SWIZZLE
    )
}

fn lower_one(
    r: &Record<'_>,
    q: &mut QueueState,
    facts: &mut impl Facts,
    out: &mut Lowered,
) -> PlanOp {
    if r.op == OP_SET_RT {
        q.stale = false;
    }
    if q.stale {
        out.uncertain += 1;
    }
    match r.op {
        OP_SET_RT => {
            let rt = facts.targets(&r.read::<PSetRt>());
            q.targets = Some(rt);
            PlanOp::SetRt(out.intern(rt))
        }
        OP_SCISSOR => {
            let s = r.read::<PScissor>();
            q.scissor = Some([s.x, s.y, s.w, s.h]);
            PlanOp::State
        }
        OP_BIND_PROGRAM => {
            let b = r.read::<PBindProgram>();
            let (mask, prog) = facts.bind(b.prog, b.stages as u32);
            for st in 0..STAGES as u32 {
                if st != STAGE_COMPUTE && mask >> st & 1 != 0 {
                    q.programs[st as usize] = prog;
                }
            }
            PlanOp::State
        }
        OP_RAST_DISCARD => {
            q.rast_discard = r.read::<PRastDiscard>().on != 0;
            PlanOp::State
        }
        OP_RENDER_COND => {
            let c = r.read::<PRenderCond>();
            q.render_cond = match c.mode {
                3 => RenderCond::Skip,
                m if m >= 2 => RenderCond::Draw,
                _ => RenderCond::Unknown,
            };
            PlanOp::State
        }
        OP_TF_STATE => {
            let what = r.read::<PTfState>().what;
            match what {
                0 => {
                    q.tf_active = true;
                    q.tf_captured = false;
                    PlanOp::State
                }
                3 => {
                    q.tf_active = true;
                    PlanOp::State
                }
                _ => {
                    q.tf_active = false;
                    if std::mem::take(&mut q.tf_captured) {
                        PlanOp::TfEnd
                    } else {
                        PlanOp::State
                    }
                }
            }
        }
        OP_CLEAR_COLOR | OP_CLEAR_DS | OP_DRAW | OP_DRAW_IDX => match q.render_cond {
            // The replay calls neither the clear nor the draw path: no preparation, no pass.
            RenderCond::Skip => PlanOp::State,
            cond => {
                if cond == RenderCond::Unknown {
                    out.uncertain += 1;
                }
                match r.op {
                    OP_CLEAR_COLOR => clear_color(q, &r.read::<PClearColor>()),
                    OP_CLEAR_DS => clear_ds(q, &r.read::<PClearDs>()),
                    _ => {
                        if q.programs.iter().flatten().any(|p| !p.known) {
                            out.uncertain += 1;
                        }
                        let vertex = q.programs[0];
                        if q.tf_active && vertex.is_some_and(|p| p.tf_capture) {
                            q.tf_captured = true;
                        }
                        PlanOp::Draw {
                            storage_writes: q.draw_writes(),
                        }
                    }
                }
            }
        },
        OP_BARRIER => PlanOp::Barrier,
        OP_UPDATE_UB => PlanOp::UpdateUb {
            len: u32::try_from(r.read::<PUpdateUb>().size).unwrap_or(u32::MAX),
        },
        OP_DISCARD => {
            let d = r.read::<PDiscard>();
            let target = if d.kind == DISCARD_DS {
                DiscardTarget::DepthStencil
            } else if (0..8).contains(&d.index) {
                DiscardTarget::Color(d.index as u8)
            } else {
                DiscardTarget::None
            };
            PlanOp::Discard(target)
        }
        OP_TILED_CACHE => PlanOp::TiledCache,
        op if is_state(op) => PlanOp::State,
        // What `vka_state_op` refuses ends the pass: dispatch, DLSS, clear_tex, clear_buf, the
        // B2B/B2T/T2B/T2T copies, draw_tex, and any op it does not know.
        _ => PlanOp::Work,
    }
}

/// Lowers one submission's records. On a malformed walk the records before it stay applied to the
/// queue state, as the replay applies them; the replay may also go on where this walk stops (a
/// CALL to an unknown segment, a short record), so the queue is marked `stale` and its later
/// submissions count as uncertain until the next `OP_SET_RT`.
pub fn lower<'a>(
    records: impl IntoIterator<Item = Result<Record<'a>, IrError>>,
    facts: &mut impl Facts,
    q: &mut QueueState,
) -> Result<Lowered, LowerError> {
    lower_capped(records, facts, q, MAX_LOWERED_OPS)
}

fn lower_capped<'a>(
    records: impl IntoIterator<Item = Result<Record<'a>, IrError>>,
    facts: &mut impl Facts,
    q: &mut QueueState,
    cap: usize,
) -> Result<Lowered, LowerError> {
    let mut out = Lowered::default();
    if let Some(rt) = q.targets {
        out.initial = Some(out.intern(rt));
    }
    for r in records {
        if out.ops.len() >= cap {
            q.stale = true;
            return Err(LowerError::TooLong);
        }
        let r = r.map_err(|e| {
            q.stale = true;
            LowerError::Ir(e)
        })?;
        let op = lower_one(&r, q, facts, &mut out);
        out.ops.push(op);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{EndCause, Load, SLOT_DEPTH, SLOT_STENCIL};
    use rt_ir::{OP_DISPATCH, OP_END, Payload, SubmissionView};
    use std::collections::HashMap;

    const W: u32 = 1280;
    const H: u32 = 720;
    const STORE_PROG: u64 = 0x5000;
    const FS_STORE_PROG: u64 = 0x6000;
    const TF_PROG: u64 = 0x7000;
    const UNKNOWN_PROG: u64 = 0x8000;

    struct Mock;

    impl Facts for Mock {
        fn targets(&mut self, rt: &PSetRt) -> RtSet {
            let mut r = RtSet {
                n_colors: rt.n.clamp(0, 8) as u8,
                width: W,
                height: H,
                layers: 1,
                ..Default::default()
            };
            for i in 0..usize::from(r.n_colors) {
                if rt.color[i] != 0 {
                    r.colors[i] = Some(AttId {
                        serial: rt.color[i],
                        view: 1,
                        width: W,
                        height: H,
                        layers: 1,
                        channels: 0xf,
                    });
                }
            }
            if rt.depth != 0 {
                r.depth = Some(AttId {
                    serial: rt.depth,
                    view: 2,
                    width: W,
                    height: H,
                    layers: 1,
                    channels: 0,
                });
                r.depth_aspect = true;
                r.stencil_aspect = true;
            }
            r
        }

        fn bind(&mut self, prog: u64, stages: u32) -> (u32, Option<ProgramFacts>) {
            let writing_stages = match prog {
                STORE_PROG => 1 << 0,
                FS_STORE_PROG => 1 << STAGE_FRAGMENT,
                _ => 0,
            };
            let facts = ProgramFacts {
                key: prog,
                writing_stages,
                tf_capture: prog == TF_PROG,
                known: prog != UNKNOWN_PROG,
            };
            (stages, (prog != 0).then_some(facts))
        }
    }

    fn bytes<T: Payload>(p: &T) -> Vec<u8> {
        // SAFETY: payload types are plain data without padding the schema does not name.
        unsafe { std::slice::from_raw_parts((p as *const T).cast::<u8>(), size_of::<T>()) }.to_vec()
    }

    fn rec(op: u32, payload: &[u8]) -> Vec<u8> {
        let size = (8 + payload.len()).div_ceil(8) * 8;
        let mut v = Vec::with_capacity(size);
        v.extend_from_slice(&op.to_le_bytes());
        v.extend_from_slice(&(size as u32).to_le_bytes());
        v.extend_from_slice(payload);
        v.resize(size, 0);
        v
    }

    fn zeroed<T: Payload>() -> T {
        // SAFETY: payload types are plain data; all-zero is a valid value.
        unsafe { std::mem::zeroed() }
    }

    fn set_rt(color: u64, depth: u64) -> Vec<u8> {
        let mut p: PSetRt = zeroed();
        p.n = 1;
        p.color[0] = color;
        p.depth = depth;
        rec(OP_SET_RT, &bytes(&p))
    }

    fn clear_color(mask: i32) -> Vec<u8> {
        let mut p: PClearColor = zeroed();
        p.mask = mask;
        rec(OP_CLEAR_COLOR, &bytes(&p))
    }

    fn clear_ds(depth_mask: i32, stencil_mask: i32) -> Vec<u8> {
        let mut p: PClearDs = zeroed();
        p.depth_mask = depth_mask;
        p.stencil_mask = stencil_mask;
        rec(OP_CLEAR_DS, &bytes(&p))
    }

    fn scissor(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
        let p = PScissor { x, y, w, h };
        rec(OP_SCISSOR, &bytes(&p))
    }

    fn bind(prog: u64, stages: i32) -> Vec<u8> {
        let mut p: PBindProgram = zeroed();
        p.prog = prog;
        p.stages = stages;
        rec(OP_BIND_PROGRAM, &bytes(&p))
    }

    fn draw() -> Vec<u8> {
        rec(OP_DRAW, &[0u8; 64])
    }

    fn simple(op: u32) -> Vec<u8> {
        rec(op, &[0u8; 64])
    }

    fn lower_seg(parts: &[Vec<u8>], q: &mut QueueState) -> Result<Lowered, LowerError> {
        let mut seg: Vec<u8> = parts.concat();
        seg.extend(rec(OP_END, &[]));
        let segs: HashMap<u64, &[u8]> = HashMap::from([(0x1000u64, seg.as_slice())]);
        let handles = [0x1000u64];
        let view = SubmissionView::new(&handles, &segs);
        lower(view.ops(), &mut Mock, q)
    }

    fn turnip() -> SkeletonConfig {
        SkeletonConfig::default()
    }

    #[test]
    fn a_whole_clear_folds_into_the_load_op() {
        let mut q = QueueState::default();
        let l = lower_seg(&[set_rt(7, 0), clear_color(0xf), draw()], &mut q).unwrap();
        assert_eq!(l.ops.len(), 3, "one planner op per record");
        let p = l.plan(turnip());
        assert_eq!(p.passes.len(), 1);
        assert_eq!(p.passes[0].load[0], Load::Clear);
    }

    #[test]
    fn a_scissored_clear_is_late_and_a_scissor_outside_drops_it() {
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            scissor(10, 10, 100, 100),
            clear_color(0xf),
            draw(),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(p.passes[0].late_clears, 1);
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            scissor(2000, 0, 10, 10),
            clear_color(0xf),
            draw(),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!((p.passes[0].late_clears, p.clears_outside), (0, 0));
    }

    #[test]
    fn a_channel_masked_clear_goes_outside() {
        let mut q = QueueState::default();
        let p = lower_seg(&[set_rt(7, 0), draw(), clear_color(0x7), draw()], &mut q)
            .unwrap()
            .plan(turnip());
        assert_eq!(p.passes.len(), 2);
        assert_eq!(p.passes[0].end, EndCause::Clear);
        assert_eq!(p.clears_outside, 1);
    }

    #[test]
    fn a_clear_of_an_unbound_slot_or_with_no_mask_is_dropped() {
        let mut q = QueueState::default();
        let p = lower_seg(&[set_rt(7, 0), clear_color(0), draw()], &mut q)
            .unwrap()
            .plan(turnip());
        assert_eq!(p.passes[0].load[0], Load::Load);
        let mut q = QueueState::default();
        let mut c: PClearColor = zeroed();
        c.index = 3;
        c.mask = 0xf;
        let ops = [set_rt(7, 0), rec(OP_CLEAR_COLOR, &bytes(&c)), draw()];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!((p.passes[0].late_clears, p.clears_outside), (0, 0));
    }

    #[test]
    fn depth_and_stencil_clears_follow_the_replay() {
        let mut q = QueueState::default();
        let p = lower_seg(&[set_rt(7, 9), clear_ds(1, 0xff), draw()], &mut q)
            .unwrap()
            .plan(turnip());
        assert_eq!(p.passes[0].load[SLOT_DEPTH], Load::Clear);
        assert_eq!(p.passes[0].load[SLOT_STENCIL], Load::Clear);
        let mut q = QueueState::default();
        let p = lower_seg(&[set_rt(7, 9), draw(), clear_ds(1, 0x0f), draw()], &mut q)
            .unwrap()
            .plan(turnip());
        assert_eq!(p.clears_outside, 2, "stencil drawn, depth cleared outside");
        let mut q = QueueState::default();
        let p = lower_seg(&[set_rt(7, 0), draw(), clear_ds(1, 0xff), draw()], &mut q)
            .unwrap()
            .plan(turnip());
        assert_eq!(p.passes.len(), 1, "no depth attachment: dropped");
    }

    #[test]
    fn storage_writes_of_the_bound_program_end_the_pass_at_a_barrier() {
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            bind(STORE_PROG, 0x1f),
            draw(),
            simple(OP_BARRIER),
            draw(),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(p.passes.len(), 2);
        assert_eq!(p.passes[0].end, EndCause::Barrier);
        // A fragment-only writer does not write while rasterization is discarded.
        let mut q = QueueState::default();
        let discard = rec(OP_RAST_DISCARD, &bytes(&PRastDiscard { on: 1 }));
        let ops = [
            set_rt(7, 0),
            bind(FS_STORE_PROG, 0x1f),
            discard,
            draw(),
            simple(OP_BARRIER),
            draw(),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(p.passes.len(), 1);
    }

    #[test]
    fn work_ops_end_the_pass_and_state_ops_do_not() {
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            draw(),
            simple(OP_TF_STATE),
            simple(OP_WAIT_SYNC),
            draw(),
            simple(OP_DISPATCH),
            draw(),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(p.passes.len(), 2);
        assert_eq!(p.passes[0].end, EndCause::Work);
        assert_eq!(p.passes[0].draws, 2);
    }

    #[test]
    fn a_large_inline_update_ends_the_pass() {
        let mut q = QueueState::default();
        let mut u: PUpdateUb = zeroed();
        u.size = 70_000;
        let ops = [set_rt(7, 0), draw(), rec(OP_UPDATE_UB, &bytes(&u)), draw()];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(p.passes[0].end, EndCause::Ub);
    }

    #[test]
    fn targets_scissor_and_programs_carry_into_the_next_submission() {
        let mut q = QueueState::default();
        lower_seg(
            &[
                set_rt(7, 0),
                scissor(10, 10, 100, 100),
                bind(STORE_PROG, 0x1f),
            ],
            &mut q,
        )
        .unwrap();
        let l = lower_seg(
            &[clear_color(0xf), draw(), simple(OP_BARRIER), draw()],
            &mut q,
        )
        .unwrap();
        assert!(l.initial.is_some());
        let p = l.plan(turnip());
        assert_eq!(
            p.passes[0].late_clears, 1,
            "the scissor from the earlier submission"
        );
        assert_eq!(
            p.passes[0].end,
            EndCause::Barrier,
            "the storage-writing program is still bound"
        );
    }

    #[test]
    fn a_malformed_walk_keeps_what_was_applied_before_it() {
        let mut q = QueueState::default();
        let mut bad = set_rt(8, 0);
        bad[4] = 3; // size below 8
        let r = lower_seg(&[set_rt(7, 0), scissor(1, 2, 3, 4), bad], &mut q);
        assert!(matches!(r, Err(LowerError::Ir(_))));
        assert_eq!(
            q.targets.map(|t| t.colors[0].map(|a| a.serial)),
            Some(Some(7))
        );
        assert_eq!(q.scissor, Some([1, 2, 3, 4]));
        assert!(q.stale);
        let l = lower_seg(&[draw(), set_rt(7, 0), draw()], &mut q).unwrap();
        assert_eq!(l.uncertain, 1, "uncertain until the next OP_SET_RT");
        assert!(!q.stale);
    }

    #[test]
    fn a_draw_with_an_unknown_program_makes_the_submission_uncertain() {
        let mut q = QueueState::default();
        let l = lower_seg(&[set_rt(7, 0), bind(UNKNOWN_PROG, 0x1f), draw()], &mut q).unwrap();
        assert_eq!(l.uncertain, 1);
        let mut q = QueueState::default();
        let l = lower_seg(&[set_rt(7, 0), bind(STORE_PROG, 0x1f), draw()], &mut q).unwrap();
        assert_eq!(l.uncertain, 0);
    }

    fn tf(what: i32) -> Vec<u8> {
        let mut p: PTfState = zeroed();
        p.what = what;
        rec(OP_TF_STATE, &bytes(&p))
    }

    #[test]
    fn a_transform_feedback_end_after_a_capture_ends_the_pass() {
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            bind(TF_PROG, 0x1f),
            tf(0),
            draw(),
            tf(1),
            draw(),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(p.passes.len(), 2);
        assert_eq!(p.passes[0].end, EndCause::Tf);
        // No capture since Begin: End does nothing.
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            bind(STORE_PROG, 0x1f),
            tf(0),
            draw(),
            tf(1),
            draw(),
        ];
        assert_eq!(
            lower_seg(&ops, &mut q).unwrap().plan(turnip()).passes.len(),
            1
        );
        // Pause after a capture ends the pass; the capture after Resume ends it again at End.
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            bind(TF_PROG, 0x1f),
            tf(0),
            draw(),
            tf(2),
            tf(3),
            draw(),
            tf(1),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(p.passes.len(), 2);
        assert_eq!(p.passes[0].end, EndCause::Tf);
        assert_eq!(p.passes[1].end, EndCause::Tf);
    }

    fn render_cond(mode: i32) -> Vec<u8> {
        let mut p: PRenderCond = zeroed();
        p.mode = mode;
        rec(OP_RENDER_COND, &bytes(&p))
    }

    #[test]
    fn a_skipping_render_condition_skips_clears_and_draws_without_preparation() {
        let mut q = QueueState::default();
        let ops = [
            set_rt(7, 0),
            draw(),
            set_rt(8, 0),
            render_cond(3),
            clear_color(0xf),
            draw(),
            render_cond(2),
            set_rt(7, 0),
            draw(),
        ];
        let p = lower_seg(&ops, &mut q).unwrap().plan(turnip());
        assert_eq!(
            p.passes.len(),
            1,
            "the skipped clear for other targets did not end the pass"
        );
        assert_eq!(p.passes[0].draws, 2);
        assert_eq!(p.clears_outside, 0);
    }

    #[test]
    fn a_render_condition_from_memory_makes_the_submission_uncertain() {
        let mut q = QueueState::default();
        let l = lower_seg(
            &[set_rt(7, 0), render_cond(0), clear_color(0xf), draw()],
            &mut q,
        )
        .unwrap();
        assert_eq!(l.uncertain, 2);
        assert_eq!(
            q.render_cond,
            RenderCond::Unknown,
            "it carries into the next submission"
        );
    }

    #[test]
    fn a_forgotten_program_no_longer_counts_as_bound() {
        let mut q = QueueState::default();
        lower_seg(&[set_rt(7, 0), bind(STORE_PROG, 0x1f)], &mut q).unwrap();
        q.forget_program(STORE_PROG);
        let p = lower_seg(&[draw(), simple(OP_BARRIER), draw()], &mut q)
            .unwrap()
            .plan(turnip());
        assert_eq!(p.passes.len(), 1);
    }

    #[test]
    fn too_many_records_are_refused() {
        let mut q = QueueState::default();
        let mut seg: Vec<u8> = [set_rt(7, 0), draw(), draw(), draw()].concat();
        seg.extend(rec(OP_END, &[]));
        let segs: HashMap<u64, &[u8]> = HashMap::from([(0x1000u64, seg.as_slice())]);
        let handles = [0x1000u64];
        let view = SubmissionView::new(&handles, &segs);
        assert_eq!(
            lower_capped(view.ops(), &mut Mock, &mut q, 3),
            Err(LowerError::TooLong)
        );
    }
}
