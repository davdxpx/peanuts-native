// Diagnostics of the draw path whose state no draw touches: the range watch (DM_VK_RANGE_WATCH) and the record tables of DM_VK_TEX_STATS_TABLE. Split from
// vka_draw.c; the peeks, shader stats and timing lines stay there, beside the per-draw state they read
#include "vka_draw_int.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
uint64_t vka_frame(void);

// DM_VK_TEX_STATS_TABLE (vka_nanscan.c has the format): the bindless textures a draw reads through a record table of handles in a storage buffer, added to ims / bs / ts
// (m used of cap); returns the new count. Words are read as the CPU sees them now (the records are the CPU's). Every texture is scanned once a frame (the draw's own inputs too)
static const vka_res *res_buf(const vka_res *r, int n, int binding) { for (int i = 0; i < n; i++) if (r[i].what == VKA_R_BUF && r[i].binding == binding) return &r[i]; return NULL; }
// A uniform word of the fragment stage: guest memory (VKA_R_BUF) or a driver segment the host fills (VKA_R_DRV, c0 / c2: the words the shader reads, from vka_drv_fill). The
// table's base is c0's storage buffer table, a driver segment, so a VKA_R_BUF-only read never found it. 1 = read, 0 = binding not there (-1 in *why) or word past its end
static int res_word(const vka_bstate *s, const vka_res *r, int n, int binding, int word, uint32_t *v) {
    for (int i = 0; i < n; i++) {
        if (r[i].binding != binding || word < 0) continue;
        if (r[i].what == VKA_R_BUF) return (!r[i].size || (uint64_t)word * 4 + 4 <= r[i].size) && vka_cpu_read(r[i].addr + (uint64_t)word * 4, v, 4);
        if (r[i].what == VKA_R_DRV) {
            static uint8_t seg[DMSH_DRV_SIZE > DMSH_PUSH_SIZE ? DMSH_DRV_SIZE : DMSH_PUSH_SIZE];
            size_t sz = vka_drv_size(r[i].bank); if ((size_t)word * 4 + 4 > sz) return 0;
            vka_drv_fill(s, 1, r[i].bank, 0, seg); memcpy(v, seg + (size_t)word * 4, 4); return 1;
        }
        return 0;
    }
    return 0;
}
static const char *res_what(const vka_res *r, int n, int binding) {   // for the failure line: what the walk found at that binding
    static const char *nm[] = {"null", "buffer", "c1", "support", "driver segment", "texture", "image", "buffer texture", "gmem map", "gmem log", "shared spill"};
    for (int i = 0; i < n; i++) if (r[i].binding == binding) return r[i].what < sizeof nm / sizeof *nm ? nm[r[i].what] : "other";
    return "absent";
}
int texstats_table(VkCommandBuffer cb, const vka_bstate *s, uint64_t fs, const vka_res *r, int n, vka_img **ims, int *bs, int *ts, int m, int cap) {
    uint64_t vka_frame(void);
    int k0 = 0;   // the draw's own inputs: each texture once a frame (DM_VK_TEX_STATS_DRAWS > 1 scans several draws that share most of them)
    for (int i = 0; i < m; i++) if (vka_texstats_table_new(ts[i])) { ims[k0] = ims[i]; bs[k0] = bs[i]; ts[k0++] = ts[i]; }
    m = k0;
    char e[160]; if (!vka_env_str("DM_VK_TEX_STATS_TABLE", e, sizeof e) || !*e) return m;
    int sb, bu, bw, au, aw, iu, iw[4], ni = 0, off[4], no = 0; char *q = e, *x;
    sb = (int)strtol(q, &x, 10); if (*x != ',') return m; q = x + 1;
    bu = (int)strtol(q, &x, 10); if (*x != ':') return m; bw = (int)strtol(x + 1, &x, 10); if (*x != ',') return m; q = x + 1;
    au = (int)strtol(q, &x, 10); if (*x != ':') return m; aw = (int)strtol(x + 1, &x, 10); if (*x != ',') return m; q = x + 1;
    iu = (int)strtol(q, &x, 10); if (*x != ':') return m;
    do { iw[ni++] = (int)strtol(x + 1, &x, 10); } while (*x == '/' && ni < 4);
    if (*x != ',') return m;
    do { off[no++] = (int)strtol(x + 1, &x, 10); } while (*x == '/' && no < 4);
    const vka_res *t = res_buf(r, n, sb); uint32_t base = 0, bias = 0;
    int okb = res_word(s, r, n, bu, bw, &base), oka = res_word(s, r, n, au, aw, &bias);
    if (!t || !okb || !oka) {
        if (vka_texstats_room()) VLOG("tex stats table: frame %llu fragment %016llx: not readable: storage binding %d %s (%s), base word %d:%d %s (%s), bias word %d:%d %s (%s)", (unsigned long long)vka_frame(), (unsigned long long)fs,
                                      sb, t ? "ok" : "missing", res_what(r, n, sb), bu, bw, okb ? "ok" : "missing", res_what(r, n, bu), au, aw, oka ? "ok" : "missing", res_what(r, n, au));
        return m;
    }
    for (int k = 0; k < ni; k++) {
        uint32_t v = 0; if (!res_word(s, r, n, iu, iw[k], &v)) continue;
        uint64_t rec = (v & 0xC0000000u) == 0x80000000u ? (uint64_t)(((v & 0xFFFFFu) + bias) << 5) : 0, a = t->addr + (base & 63u) + rec;
        uint32_t w[8] = {0}; int ok = vka_cpu_read(a, w, sizeof w);
        char hb[200] = ""; size_t o = 0;
        for (int j = 0; j < no && o < sizeof hb - 48; j++) {
            uint32_t h = 0; if (ok && off[j] >= 0 && off[j] + 4 <= 32) memcpy(&h, (const uint8_t *)w + off[j], 4);
            int tid = (int)(h & 0xFFFFFu), sid = (int)(h >> 20);
            o += (size_t)snprintf(hb + o, sizeof hb - o, "; +%d: handle %#x (texture ID %d sampler %d)", off[j], h, tid, sid);
            if (!tid || m >= cap || !vka_texstats_table_new(tid)) continue;
            ims[m] = vka_tex_id_img(tid, cb); bs[m] = 1000 + 100 * k + off[j]; ts[m++] = tid;
            if (vka_texstats_desc_new(fs, bs[m - 1], tid)) { char why[320]; vka_tex_id_desc(tid, why, sizeof why); vka_img *im = ims[m - 1];
                VLOG("tex stats: fragment %016llx table binding %d texture ID %d sampler %d: %s; image inited %d gpu_owned %d track %d", (unsigned long long)fs, bs[m - 1], tid, sid, why, im ? im->inited : -1, im ? im->gpu_owned : -1, im ? im->track : -1); }
        }
        if (vka_texstats_room())
            VLOG("tex stats table: frame %llu fragment %016llx index %d:%d = %#x (%s), bias %#x, base %#x: record %#llx at %#llx%s: %08x %08x %08x %08x %08x %08x %08x %08x%s", (unsigned long long)vka_frame(), (unsigned long long)fs,
                 iu, iw[k], v, (v & 0xC0000000u) == 0x80000000u ? "a record" : "none: record 0", bias, base, (unsigned long long)rec, (unsigned long long)a, ok ? "" : " (not readable)", w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7], hb);
    }
    return m;
}
// DM_VK_RANGE_WATCH=<hex addr>[+<hex bytes>] (diagnostic, default 16 bytes, at most 64): who writes those guest bytes, whatever the path (a storage binding, a store through a
// loaded address, a copy, a fill, inline data). In DM_VK_RANGE_WATCH_FRAMES (default 3) frames from DM_VK_LOG_FROM, the GPU copies the range into a slot of its own
// before the submission's first dispatch or transfer (vka_rw_pre) and after each one (vka_rw_point); once the submission is done, every step that changed the bytes is logged with its
// shader key or transfer (`range watch`), then the bytes the CPU reads. Draws are not separated: what a draw writes shows at the next step or the submission's end ('e')
enum { RW_SLOTS = 192, RW_SUBS = 8 };
typedef struct { vka_span s; uint64_t frame, fence; int n, len, busy; uint8_t rec[64]; struct { uint64_t key, a, b; char kind; } ev[RW_SLOTS]; } rw_sub;
static rw_sub g_rws[RW_SUBS], *g_rwc; static _Atomic int g_rw_lines;
static int rw_range(uint64_t *addr, int *len) {
    static uint64_t a; static int n = -1;
    if (n < 0) { const char *q = getenv("DM_VK_RANGE_WATCH"); char *e = NULL; a = q ? strtoull(q, &e, 16) : 0; n = 0;
        if (a) { n = e && *e == '+' ? (int)strtol(e + 1, NULL, 16) : 16; if (n <= 0) n = 16; if (n > 64) n = 64; n = (n + 3) & ~3; } }
    *addr = a; *len = n; return n > 0;
}
static void rw_copy(VkCommandBuffer cb, rw_sub *w, uint64_t addr) {
    VkBuffer b; VkDeviceSize o; if (!vka_addr(addr, (uint64_t)w->len, &b, &o, NULL)) return;
    VkBufferCopy c = {o, w->s.off + (VkDeviceSize)w->n * 64, (VkDeviceSize)w->len}; vk.vkCmdCopyBuffer(cb, b, w->s.buf, 1, &c); vka_barrier(cb);
}
static int rw_on(VkCommandBuffer cb, uint64_t *addr, int *len) {
    uint64_t vka_frame(void);
    if (!cb || !rw_range(addr, len)) return 0;
    uint64_t f = vka_frame(), from = VKA_LOG_FROM();
    return f >= from && f < from + (uint64_t)VKA_ENV("DM_VK_RANGE_WATCH_FRAMES", 3);
}
// Before a dispatch or transfer: the submission's first one takes a slot set and copies the bytes before it (slot 0)
void vka_rw_pre(VkCommandBuffer cb) {
    uint64_t addr, vka_frame(void); int len; if (g_rwc || !rw_on(cb, &addr, &len)) return;
    for (int i = 0; i < RW_SUBS && !g_rwc; i++) if (!__atomic_load_n(&g_rws[i].busy, __ATOMIC_ACQUIRE)) g_rwc = &g_rws[i];
    if (!g_rwc) return;   // all in flight: this submission is not followed
    if (!g_rwc->s.ptr && !vka_static((VkDeviceSize)RW_SLOTS * 64, 64, &g_rwc->s)) { g_rwc = NULL; return; }
    g_rwc->busy = 1; g_rwc->n = 0; g_rwc->len = len; g_rwc->frame = vka_frame(); vka_cpu_read(addr, g_rwc->rec, (size_t)len);
    g_rwc->ev[0].kind = 's'; vka_barrier(cb); rw_copy(cb, g_rwc, addr); g_rwc->n = 1;
}
// After a dispatch (kind 'd', key: its shader) or a transfer ('c' copy a -> b, 'f' fill of b, 'u' inline data into b, 't' a texture's bytes written into b) that the replay recorded into cb
void vka_rw_point(VkCommandBuffer cb, char kind, uint64_t key, uint64_t a, uint64_t b) {
    uint64_t addr; int len; if (!g_rwc || !rw_on(cb, &addr, &len) || g_rwc->n >= RW_SLOTS) return;
    g_rwc->ev[g_rwc->n].kind = kind; g_rwc->ev[g_rwc->n].key = key; g_rwc->ev[g_rwc->n].a = a; g_rwc->ev[g_rwc->n].b = b;
    vka_barrier(cb); rw_copy(cb, g_rwc, addr); g_rwc->n++;
}
static void rw_hex(const uint8_t *p, int n, char *o) { for (int i = 0; i < n; i += 4) { uint32_t v; memcpy(&v, p + i, 4); o += sprintf(o, "%s%08x", i ? " " : "", v); } }
static void rw_done(void *arg) {   // a submission whose bytes no step changed, which the CPU reads as the GPU left them and as it read them when recorded, is not logged
    rw_sub *w = arg; uint64_t addr; int len; rw_range(&addr, &len);
    char h[64 * 9 + 8], h2[64 * 9 + 8], fl[160]; uint8_t now[64];
    int any = 0; for (int i = 1; i < w->n && !any; i++) any = memcmp(w->s.ptr + (size_t)i * 64, w->s.ptr + (size_t)(i - 1) * 64, (size_t)w->len) != 0;
    int rd = vka_cpu_read(addr, now, (size_t)w->len), last = w->n - 1;
    if (!any && rd && !memcmp(now, w->s.ptr + (size_t)last * 64, (size_t)w->len) && !memcmp(now, w->rec, (size_t)w->len)) { __atomic_store_n(&w->busy, 0, __ATOMIC_RELEASE); return; }
    if (atomic_fetch_add(&g_rw_lines, 1) < VKA_LOG_LINES(400)) { rw_hex(w->rec, w->len, h); rw_hex(w->s.ptr, w->len, h2);
        VLOG("range watch: frame %llu fence %llu: %d steps; at recording the CPU read %s, the GPU before the first step %s", (unsigned long long)w->frame, (unsigned long long)w->fence, w->n - 1, h, h2); }
    for (int i = 1; i < w->n; i++) {
        const uint8_t *p = w->s.ptr + (size_t)i * 64, *q = p - 64;
        if (!memcmp(p, q, (size_t)w->len) || atomic_fetch_add(&g_rw_lines, 1) >= VKA_LOG_LINES(400)) continue;
        rw_hex(p, w->len, h); fl[0] = 0; for (int j = 0; j < w->len / 4 && j < 8; j++) { float x; memcpy(&x, p + 4 * j, 4); snprintf(fl + strlen(fl), sizeof fl - strlen(fl), "%s%g", j ? " " : "", x); }
        if (w->ev[i].kind == 'd') VLOG("range watch: frame %llu step %d dispatch of %016llx wrote %s (%s)", (unsigned long long)w->frame, i, (unsigned long long)w->ev[i].key, h, fl);
        else if (w->ev[i].kind == 'e') VLOG("range watch: frame %llu step %d the submission's end (draws since the last step) wrote %s (%s)", (unsigned long long)w->frame, i, h, fl);
        else VLOG("range watch: frame %llu step %d %s %#llx -> %#llx wrote %s (%s)", (unsigned long long)w->frame, i, w->ev[i].kind == 'c' ? "copy" : w->ev[i].kind == 'f' ? "fill" : w->ev[i].kind == 'u' ? "inline data" : "texture to buffer",
                  (unsigned long long)w->ev[i].a, (unsigned long long)w->ev[i].b, h, fl);
    }
    if (rd && atomic_fetch_add(&g_rw_lines, 1) < VKA_LOG_LINES(400)) { rw_hex(now, w->len, h);
        VLOG("range watch: frame %llu fence %llu done: the CPU reads %s", (unsigned long long)w->frame, (unsigned long long)w->fence, h); }
    __atomic_store_n(&w->busy, 0, __ATOMIC_RELEASE);
}
void vka_rw_commit(uint64_t fence) { rw_sub *w = g_rwc; g_rwc = NULL; if (w) { w->fence = fence; vka_after(fence, rw_done, w); } }
