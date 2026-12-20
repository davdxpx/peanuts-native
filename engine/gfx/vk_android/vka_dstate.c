// A queue's draw state (vka_dstate): NVN's defaults, the state records a queue takes as vka_exec.c walks them (vka_state_op), and the stamps that tell a draw
// which inputs changed. Split from vka_draw.c, which reads the state at each draw
#include "vka_draw_int.h"
#include "../nvn/nvn_vprange.h"   // the viewport range of a VIEWPORTS or VP_SWIZZLE record (vka_state_op)
#include "vka_bindprog.h"   // the stages a BindProgram record replaces (vka_state_op)
#include "../../host/plat/plat.h"
#include <string.h>

int g_vattr_clear = 1;   // DM_VK_VATTR_CLEAR: a BindVertexAttribState replaces the whole attribute state;
                         // 0 = the old merge, where the attributes past its count keep the earlier binds' formats and offsets

void vka_dstate_reset(vka_dstate *d) {   // NVN's defaults (nvn_mtl.m state_reset)
    memset(d, 0, sizeof *d); d->inited = 1;
    d->patch = 3;   // NVN's default patch size
    for (int i = 0; i < 8; i++) d->blend[i] = (blend_st){i, NVN_BLEND_FUNC_ONE, NVN_BLEND_FUNC_ZERO, NVN_BLEND_FUNC_ONE, NVN_BLEND_FUNC_ZERO, NVN_BLEND_EQUATION_ADD, NVN_BLEND_EQUATION_ADD};
    d->color = (color_st){0, NVN_LOGIC_OP_COPY, NVN_ALPHA_FUNC_ALWAYS}; d->chmask.mask = 0xffffffffu;
    d->poly = (poly_st){NVN_FACE_NONE, NVN_FRONT_FACE_CCW, NVN_POLYGON_MODE_FILL, 0};
    d->ds = (ds_st){0, 1, NVN_DEPTH_FUNC_LESS, 0, NVN_STENCIL_FUNC_ALWAYS, NVN_STENCIL_FUNC_ALWAYS, 1, 1, 1, 1, 1, 1};
    d->st_vmask[0] = d->st_vmask[1] = d->st_wmask[0] = d->st_wmask[1] = 0xff; d->dr[1] = 1; d->b.samples = 1;
    d->s_vfmt = vka_stamp(); d->s_vbuf = vka_stamp(); d->s_push = vka_stamp();
    for (int st = 0; st < VKA_NSTAGE; st++) { d->s_ssbo[st] = vka_stamp(); d->s_tex[st] = vka_stamp(); }
}
static _Atomic uint64_t g_stamp;
uint64_t vka_stamp(void) { return atomic_fetch_add_explicit(&g_stamp, 1, memory_order_relaxed) + 1; }
int nvn_dpool_base(const void *pool, int tex);   // nvn_dpool.c: where a descriptor pool's IDs start in the host table
int nvn_dpool_base_first(const void *pool, int tex, int *first);   // nvn_dpool.c: the base and the first ID with host entries (256 for a small pool), under one lock
// The binding a BindProgram record gives the queue: its own copy of the record's program (nvn_progsnap.h nvn_prog_own), one per bind
static const prog_t *own_prog(vka_dstate *d, const prog_t *p) {
    const prog_t *refs[VKA_NSTAGE + 1];
    for (int st = 0; st < VKA_NSTAGE; st++) refs[st] = d->bst[st];
    refs[VKA_NSTAGE] = d->cprog;
    return nvn_prog_own(d->pown, VKA_NSTAGE + 2, refs, VKA_NSTAGE + 1, p);
}
// After a queue state was copied whole from another (vka_exec.c): its bindings name the copies in its own pool, not in the one it was copied from
void vka_dstate_moved(vka_dstate *to, const vka_dstate *from) {
    for (int st = 0; st < VKA_NSTAGE; st++) to->bst[st] = nvn_prog_moved(to->bst[st], from->pown, to->pown, VKA_NSTAGE + 2);
    to->cprog = nvn_prog_moved(to->cprog, from->pown, to->pown, VKA_NSTAGE + 2);
}
int vka_state_op(vka_dstate *d, uint32_t op, const void *a) {
    if (!d->inited) vka_dstate_reset(d);
    if (op != OP_BIND_UBO && op != OP_BIND_UBO_SMALL) { d->bind_gen++; }
    switch (op) {
    case OP_SET_TEX_POOL: case OP_SET_SAMP_POOL: { int tex = op == OP_SET_TEX_POOL, lo = 0, b = nvn_dpool_base_first(((const p_set_pool *)a)->pool, tex, &lo);   // with its first ID
        if (b != (tex ? d->b.tex_base : d->b.samp_base) && VKA_ENV("DM_VK_SAMP_LOG", 0)) { static _Atomic int n_; if (atomic_fetch_add(&n_, 1) < 40) VLOG("%s pool bound at replay: base %d (was %d)", tex ? "texture" : "sampler", b, tex ? d->b.tex_base : d->b.samp_base); }   // DM_VK_SAMP_LOG: the first 40 changes of the bound pools
        if (tex) d->b.tex_base = b, d->b.tex_first = lo; else d->b.samp_base = b, d->b.samp_first = lo; break; }
    case OP_BIND_PROGRAM: { const p_bind_program *b = a;
        const prog_t *bp = own_prog(d, b->prog);   // the queue's own copy: the record's is in the game's command memory, the binding lasts into later submissions
        if (b->stages & 0x20) d->cprog = bp;
        unsigned m = (unsigned)b->stages;
        // a program with no vertex shader leaves the vertex stage bound (vka_bindprog.h: Maxwell cannot disable it; nn::gfx binds one-stage programs with 0x1f)
        if (bp && (m & 1)) { vka_progsh ps; int known = prog_ps(bp, &ps) && !(ps.bad & VKA_BAD_MISSING);
            m = vka_bindprog_mask(m, 1, known, known && (ps.sh[0] || (ps.bad & 1)), known && (ps.sh[6] || ps.sh[7] || (ps.bad & 0xc0))); }
        for (int st = 0; st < VKA_NSTAGE; st++) if (st != 5 && (m >> st & 1)) d->bst[st] = bp;   // NVN binds per stage (nvn_mtl.m bind_stages); 6 / 7: NVN2's task and mesh
        break; }
    case OP_BIND_STATE: {
        const p_bind_state *b = a; blend_st bs;
        switch (b->kind) {
        case 0: memcpy(&bs, b->bytes, sizeof bs); d->blend[bs.target] = bs; break;
        case 1: memcpy(&d->color, b->bytes, sizeof d->color); break;
        case 2: memcpy(&d->chmask, b->bytes, sizeof d->chmask); break;
        case 3: memcpy(&d->ms, b->bytes, sizeof d->ms); break;
        case 4: memcpy(&d->poly, b->bytes, sizeof d->poly); break;
        case 5: memcpy(&d->ds, b->bytes, sizeof d->ds); break;
        }
        break; }
    case OP_BIND_VATTR: { const p_bind_vattr *b = a; d->s_vfmt = vka_stamp();
        // The bind replaces the attribute state: shader inputs past its count read the default attribute (0, 0, 0, 1) (vin_build).
        // Merging kept the attributes past the count from earlier binds, so such an input read another mesh's format and offset from this mesh's stream.
        if ((unsigned)b->first <= 16 && (unsigned)b->n <= 16u - (unsigned)b->first) {   // bounded draw ranges
            if (g_vattr_clear) { memset(d->attr, 0, sizeof d->attr); d->nattr = 0; }
            memcpy(&d->attr[b->first], b->st, 4 * (size_t)b->n); if (b->first + b->n > d->nattr) d->nattr = b->first + b->n;
        }
        break; }
    case OP_BIND_VSTREAM: { const p_bind_vstream *b = a; d->s_vfmt = vka_stamp(); if ((unsigned)b->first <= 16 && (unsigned)b->n <= 16u - (unsigned)b->first) { memcpy(&d->stream[b->first], b->st, 8 * (size_t)b->n); if (b->first + b->n > d->nstream) d->nstream = b->first + b->n; } break; }   // bounded draw ranges
    case OP_BIND_VBUF: case OP_BIND_VBUF1: { p_bind_vbuf tmp; const p_bind_vbuf *b = vbuf_rec(op, a, &tmp); d->s_vbuf = vka_stamp(); if ((unsigned)b->first <= 16 && (unsigned)b->n <= 16u - (unsigned)b->first) memcpy(&d->vbuf[b->first], b->r, sizeof *b->r * (size_t)b->n); break; }
    case OP_BIND_UBO: case OP_BIND_UBO_SMALL: { p_bind_buf tmp; const p_bind_buf *b = bind_buf_rec(op, a, &tmp); if (b->stage >= 0 && b->stage < VKA_NSTAGE && b->index >= 0 && b->index < 16) { d->ubo_dirty[b->stage] |= 1u << b->index; d->b.ubo[b->stage][b->index] = (vka_range){b->addr, b->size}; } break; }
    case OP_BIND_SSBO: { const p_bind_buf *b = a; if (b->stage >= 0 && b->stage < VKA_NSTAGE && b->index >= 0 && b->index < 16) { d->b.ssbo[b->stage][b->index] = (vka_range){b->addr, b->size}; d->s_ssbo[b->stage] = vka_stamp(); } break; }
    case OP_BIND_TEX: case OP_BIND_TEX1: { p_bind_handles t1; const p_bind_handles *b = bind_rec(op, a, &t1);
        if (b->n < 0 || b->n > 32) { VRED_ONCE("texture bind record with count %d: overwritten after recording", b->n); break; }
        uint64_t h[32]; memcpy(h, b->h, 8 * (size_t)b->n);
        if (b->defer && b->src && b->n) {   // BindTexturesDeferred: the handles as memory holds them now (nvn_mtl.m bh_fresh); placed guest memory read directly, else word by word through the fault-safe read
            uint32_t w[32];
            if (vka_cpu_read_gpu(b->src, 4u * (uint64_t)b->n, w)) { for (int k = 0; k < b->n; k++) h[k] = w[k]; }   // resolve virtual-pool deferred texture handles
            else if (!plat_mem_read(b->src, w, 4 * (size_t)b->n)) for (int k = 0; k < b->n; k++) h[k] = w[k];   // one read for the run (they are in the game's heap; profile p2: 3.4 % in process_vm_readv)
            else for (int k = 0; k < b->n; k++) if (!plat_mem_read(b->src + 4u * k, &w[k], 4)) h[k] = w[k];   // a run across an unreadable page: word by word
        }
        if (b->stage >= 0 && b->stage < VKA_NSTAGE && b->first >= 0 && b->first + b->n <= VKA_NTEX) { memcpy(&d->b.tex[b->stage][b->first], h, 8 * (size_t)b->n); d->s_tex[b->stage] = vka_stamp(); }
        break; }
    case OP_BIND_SAMP: { const p_bind_handles *b = a; if (b->stage >= 0 && b->stage < VKA_NSTAGE && b->first >= 0 && b->n >= 0 && b->first + b->n <= 128) { memcpy(&d->b.samp[b->stage][b->first], b->h, 8 * (size_t)b->n); d->s_tex[b->stage] = vka_stamp(); } break; }
    case OP_BIND_IMG: { const p_bind_handles *b = a; if (b->stage >= 0 && b->stage < VKA_NSTAGE && b->first >= 0 && b->n >= 0 && b->first + b->n <= 32) { memcpy(&d->b.img[b->stage][b->first], b->h, 8 * (size_t)b->n); d->s_tex[b->stage] = vka_stamp(); } break; }
    case OP_STENCIL: { const p_stencil *b = a;
        for (int f = 0; f < 2; f++) if (b->face & (1 << f)) { if (b->which == 0) d->st_vmask[f] = (uint32_t)b->value_mask; else if (b->which == 1) d->st_wmask[f] = (uint32_t)b->mask; else d->st_ref[f] = (uint32_t)b->ref; }
        break; }
    case OP_POLY_OFFSET: d->po = *(const p_poly_offset *)a; break;
    case OP_VIEWPORTS: { const p_viewports *b = a; if (nvn_vp_range_ok(b->first, b->n)) { for (int i = 0; i < b->n; i++) memcpy(d->vp[b->first + i], b->v[i], 16); d->has_vp = 1; } break; }
    case OP_DEPTH_RANGE: { const p_depth_range *b = a; d->dr[0] = b->n; d->dr[1] = b->f; break; }
    case OP_DEPTH_CLAMP: d->depth_clamp = ((const p_depth_clamp *)a)->on; break;
    case OP_VP_SWIZZLE: { const p_vp_swizzle *b = a; if (nvn_vp_range_ok(b->first, b->n)) memcpy(d->vp_sw[b->first], b->sw, 4 * (size_t)b->n); break; }
    case OP_BLEND_COLOR: memcpy(d->blend_color, ((const p_blend_color *)a)->rgba, 16); break;
    case OP_ALPHA_REF: d->alpha_ref = ((const p_alpha_ref *)a)->ref; break;
    case OP_PUSH_CONST: { const p_push_const *b = a; if ((uint32_t)b->offset + b->size <= DMSH_PUSH_SIZE) { memcpy(d->b.push[b->compute ? 1 : 0] + b->offset, b->data, b->size); d->s_push = vka_stamp(); } break; }
    case OP_TF_BIND: { const p_tf_bind *b = a; if (b->index >= 0 && b->index < 4) d->tf[b->index] = *b; break; }   // kept for the captures (vka_tf.c)
    case OP_TF_STATE: { const p_tf_state *b = a; d->tf_on = b->what == 0 || b->what == 3; break; }
    case OP_PRIM_RESTART: d->restart = *(const p_prim_restart *)a; break;
    case OP_PATCH_SIZE: d->patch = ((const p_patch_size *)a)->size; break;
    case OP_RAST_DISCARD: d->rast_discard = ((const p_rast_discard *)a)->on; break;
    default: return 0;
    }
    return 1;
}
