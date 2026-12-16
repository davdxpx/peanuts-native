// PEANUTS: the render graph's plan next to the replay (DM_VK_RG_SHADOW, live, default 0). At a submission's first run the render graph (crates/rt-rendergraph)
// lowers its records and plans where its passes end; every pass the replay then ends is reported with the record it ends at and its cause (vka_draw.c
// vka_rp_end_why), and at the final commit the two are compared per cause (pn_rg_shadow_*). Nothing the replay records changes. This file hands the render graph
// what it reads of the replay through three callbacks, all from lookups that make and load nothing: a command segment's bytes, a render-target record's
// attachments (vka_tex_rt_extent; a view format with no Vulkan format is logged once by vka_fmt_of, as the pass would) and a program bind's facts
// (vka_prog_shaders_peek, vka_tf_noted). With the switch off the replay makes no call into the render graph and takes no lock for it: vka_rg_rec is one pointer
// test per record. The replay thread alone calls in here (the render graph refuses other threads). A build without the render graph's library
// (PN_HAS_RT_RENDERGRAPH unset) compares nothing.
#if defined(__ANDROID__)
#include "vka.h"
#include "vka_bindprog.h"
#include "vka_cmdhandle.h"
#include "vka_tf.h"
#include "../../include/pn_rendergraph.h"
#if defined(PN_HAS_RT_CONFIG) && PN_HAS_RT_CONFIG
#include "../../include/pn_engine_config.h"
#define RG_LIVE_ON() ({ struct PnLiveControls *l_ = vka_rt_live(); l_ && atomic_load_explicit(&l_->rg_shadow, memory_order_relaxed); })
#else
#define RG_LIVE_ON() 0
#endif
#include <string.h>

uint32_t *vka_rg_n;
uint32_t vka_rg_at;

#if defined(PN_HAS_RT_RENDERGRAPH) && PN_HAS_RT_RENDERGRAPH
_Static_assert(sizeof(const uint8_t *) == sizeof(uint64_t), "command handles are handed over as 64-bit values");
static PnRenderGraph *g_rg;
static int g_rg_was_on, g_rg_refused;
static uint64_t g_sub;     // the submission being replayed, while vka_rg_n is set
static uint64_t g_ndone;   // compared submissions, for the summary line

// ---------- Callbacks (inside pn_rg_shadow_submit only) ----------
// A command segment from addr to its END or JUMP, as the replay walks it; NULL for a record that cannot be one (the render graph then plans nothing for the
// submission)
static const uint8_t *seg_cb(void *ctx, uint64_t addr, size_t *len) {
    (void)ctx;
    const uint8_t *p = (const uint8_t *)(uintptr_t)addr; size_t n = 0;
    if (!p || vka_cmd_bad(p)) return NULL;
    for (;;) {
        op_hdr h; memcpy(&h, p + n, sizeof h);
        if (h.size < 8 || (h.size & 7) || h.size > (64u << 20) || h.op >= OP_COUNT_) return NULL;
        n += h.size;
        if (h.op == OP_END || h.op == OP_JUMP) break;
        if (n > (256u << 20)) return NULL;
    }
    *len = n;
    return p;
}
// What the pass compares of a target (vka_draw.c rt_same): the texture object and the view fields view_same reads
static uint64_t view_hash(const tex_t *t, const view_t *v, int has_v) {
    uint64_t x = 1469598103934665603ull;
    uint64_t f[6] = {(uint64_t)(uintptr_t)t, (uint64_t)!!has_v, 0, 0, 0, 0};
    if (has_v) {
        f[2] = (uint64_t)v->set_levels | (uint64_t)v->set_layers << 1 | (uint64_t)v->set_format << 2;
        if (v->set_levels) f[3] = (uint64_t)v->base_level | (uint64_t)v->nlevels << 8;
        if (v->set_layers) f[4] = (uint64_t)v->min_layer | (uint64_t)v->nlayers << 16;
        if (v->set_format) f[5] = v->format;
    }
    for (int i = 0; i < 6; i++) { x ^= f[i]; x *= 1099511628211ull; }
    return x;
}
// One attachment as the pass begin attaches it (vka_draw.c): a colour target through its view's format when that is a colour format, the depth target in its
// texture's own format when that is a depth or stencil format. kind out: that format's vka_fmt kind, -1 when it is left out
static void att(const tex_t *t, const view_t *v, int has_v, int depth, PnRgAttachment *a, int *kind) {
    *kind = -1;
    if (!t) return;
    vka_fmt f;
    if (!vka_fmt_of(!depth && has_v && v->set_format ? v->format : t->d.format, &f) || (depth ? f.kind < 3 : f.kind >= 3)) return;
    uint32_t w, h, nl; int r = vka_tex_rt_extent(t, v, has_v, &w, &h, &nl);
    if (r < 0) return;
    if (!r) {   // shortcut: no image yet, so its shape as img_create lays it out (no sparse base level, scaling or 1D rows); the first pass makes the image
        vka_img s; memset(&s, 0, sizeof s);
        int is3d = t->d.target == NVN_TEXTURE_TARGET_3D;
        s.d = t->d; s.w = t->d.width ? t->d.width : 1; s.h = t->d.height ? t->d.height : 1; s.depth = is3d && t->d.depth ? t->d.depth : 1;
        s.layers = is3d || !t->L.layers ? 1 : t->L.layers; s.levels = t->d.levels ? t->d.levels : 1;
        uint32_t lv, l0; vka_img_rt_range(&s, v, has_v, &lv, &l0, &nl);
        if (lv < s.levels) { w = s.w >> lv ? s.w >> lv : 1; h = s.h >> lv ? s.h >> lv : 1; }
    }
    if (!nl) return;
    *a = (PnRgAttachment){.serial = t->serial, .view = view_hash(t, v, has_v), .width = w, .height = h, .layers = nl, .channels = vka_fmt_chan_mask(f.view), .present = true};
    *kind = f.kind;
}
static void targets_cb(void *ctx, const void *rec, PnRgTargets *out) {
    (void)ctx;
    const p_set_rt *rt = rec;
    int n = rt->n < 0 ? 0 : rt->n > 8 ? 8 : rt->n, kind;
    out->n_colors = (uint8_t)n;
    uint32_t w = UINT32_MAX, h = UINT32_MAX, layers = UINT32_MAX;
    for (int i = 0; i <= n; i++) {
        PnRgAttachment *a = i < n ? &out->colors[i] : &out->depth;
        if (i < n) att(rt->color[i], &rt->cview[i], rt->has_cview[i], 0, a, &kind);
        else att(rt->depth, &rt->dview, rt->has_dview, 1, a, &kind);
        if (i == n && kind >= 3) { out->depth_aspect = kind == 3 || kind == 5; out->stencil_aspect = kind == 4 || kind == 5; }
        if (!a->present) continue;
        if (a->width < w) w = a->width;
        if (a->height < h) h = a->height;
        if (a->layers < layers) layers = a->layers;
    }
    if (w != UINT32_MAX) { out->width = w; out->height = h; out->layers = layers; }   // (no attachment: 0, the render graph takes the viewport's)
}
// The shader writes memory as vka_draw.c draw_writes counts a binding: storage or atomic access, raw global stores (their write log), or a binding of a kind the
// library could not tell (the resource walk refuses it, and a draw whose walk failed counts as writing)
static int sh_writes(const vka_shader *s) {
    for (uint32_t j = 0; j < s->e->bind_count; j++)
        if ((s->b[j].flags & (DMSH_VK_BF_RW | DMSH_VK_BF_ATOMIC)) || s->b[j].kind == DMSH_VK_KIND_GMEM_LOG || s->b[j].kind == DMSH_VK_KIND_UNKNOWN) return 1;
    return 0;
}
// A BindProgram for NVN stages: the stages it binds as vka_draw.c vka_state_op does, and the program's facts when its shaders were resolved before
static uint32_t bind_cb(void *ctx, uint64_t prog, uint32_t stages, PnRgProgramFacts *out) {
    (void)ctx;
    const prog_t *p = (const prog_t *)(uintptr_t)prog;
    unsigned m = stages;
    if (!p) return m & ~VKA_BINDPROG_COMPUTE;
    vka_progsh ps = {0}; int known = p->serial && vka_prog_shaders_peek(p, &ps) && !(ps.bad & VKA_BAD_MISSING);
    if (m & 1) m = vka_bindprog_mask(m, 1, known, known && (ps.sh[0] || (ps.bad & 1)), known && (ps.sh[6] || ps.sh[7] || (ps.bad & 0xc0)));
    else m &= ~VKA_BINDPROG_COMPUTE;
    out->key = p->serial;
    out->bound = true;
    out->known = known;
    if (!known) return m;
    for (int st = 0; st < VKA_NSTAGE; st++) {
        const vka_shader *s = ps.sh[st];
        if (s && ((st == 2 && s->gs_fx > 0) || sh_writes(s))) out->writing_stages |= 1u << st;
    }
    out->tf_capture = ps.sh[0] && !ps.sh[2] && !ps.sh[3] && !ps.sh[4] && vka_tf_noted(ps.sh[0]);
    return m;
}

// ---------- The replay's side ----------
int vka_rg_begin(uint64_t queue, uint64_t sub, const uint64_t *h, uint32_t n) {
    int on = RG_LIVE_ON(), was = g_rg_was_on;
    g_rg_was_on = on;
    if (!on || g_rg_refused) return 0;
    if (g_rg && !was) { pn_rg_destroy(g_rg); g_rg = NULL; }   // on again: what it knew of the queues before the gap is stale
    if (!g_rg) {
        PnRgConfig c = {.abi_version = (uint32_t)PN_RG_ABI_MAJOR << 16 | PN_RG_ABI_MINOR};
        if (!(g_rg = pn_rg_create(&c))) { g_rg_refused = 1; VRED("render graph comparison: the render graph refused this build's header (ABI %u.%u): off", PN_RG_ABI_MAJOR, PN_RG_ABI_MINOR); return 0; }
    }
    PnRgShadowSwitches sw;
    if (!vka_rg_switches(&sw)) return 0;   // (no command buffer: the replay opens no pass in this submission)
    PnRgShadowHooks k = {.ctx = NULL, .segment = seg_cb, .targets = targets_cb, .bind = bind_cb};
    pn_rg_shadow_submit(g_rg, queue, sub, h, n, &k, &sw);   // (one it could not plan is counted failed there; its ends and done are absorbed)
    return 1;
}
void vka_rg_enter(uint64_t sub, uint32_t *count) { g_sub = sub; vka_rg_n = count; }
void vka_rg_commit(int parked) { if (vka_rg_n && !parked) vka_rg_at = *vka_rg_n; }   // before the commit's pass end: the final one is after the last record
void vka_rg_leave(int parked) {
    if (!vka_rg_n) return;
    vka_rg_n = NULL;
    if (parked) return;
    pn_rg_shadow_done(g_rg, g_sub);
    if (++g_ndone % 2000) return;
    PnRgShadowStats s; pn_rg_shadow_stats(g_rg, &s);
    uint64_t m = 0, w = 0, r = 0, x = 0, e = 0;
    for (size_t i = 0; i < sizeof s.matched / sizeof s.matched[0]; i++) { m += s.matched[i]; w += s.wrong_cause[i]; r += s.runtime[i]; x += s.missed[i]; e += s.extra[i]; }
    VLOG("render graph comparison: %llu submissions (%llu uncertain, %llu failed, %llu unpaired), pass ends matched %llu, other cause %llu, runtime %llu, missed %llu, "
         "extra %llu, cause past the table %llu", (unsigned long long)s.submissions, (unsigned long long)s.uncertain, (unsigned long long)s.failed, (unsigned long long)s.unpaired,
         (unsigned long long)m, (unsigned long long)w, (unsigned long long)r, (unsigned long long)x, (unsigned long long)e, (unsigned long long)s.other);
}
void vka_rg_end(uint32_t bits) { if (vka_rg_n) pn_rg_shadow_end(g_rg, g_sub, vka_rg_at, bits); }
#else
int vka_rg_begin(uint64_t queue, uint64_t sub, const uint64_t *h, uint32_t n) { (void)queue; (void)sub; (void)h; (void)n; return 0; }
void vka_rg_enter(uint64_t sub, uint32_t *count) { (void)sub; (void)count; }
void vka_rg_commit(int parked) { (void)parked; }
void vka_rg_leave(int parked) { (void)parked; }
void vka_rg_end(uint32_t bits) { (void)bits; }
#endif
#endif
