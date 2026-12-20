// Diagnostics of placed memory (vka_mem.c), logging only: what the placements were asked for, how long placements waited for give-backs (pend_wait), placements of a
// range that was given back shortly before, and where a give-back's time goes. Free of Vulkan so the unit test (engine/host/tests/t_android_placediag.c) can run it.
// The ask table and the ring of give-backs are read and written under vka_mem.c's g_pl (pool_need holds it around place_pool, place and detach run under it); the
// wait times are atomics, since threads add to them without g_pl (the give-back worker, the game's thread finalizing a pool)
#ifndef VKA_PLACEDIAG_H
#define VKA_PLACEDIAG_H
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

enum { VKPG_WHY = 16, VKPG_RING = 64, VKPG_TOP = 3 };
#define VKPG_AGAIN_NS 2000000000ull   // a placement of a range given back at most this long before counts as placed again
typedef struct { const char *why; uint64_t n, bytes; } vkpg_ask_row;
typedef struct { uint64_t lo, hi, t; } vkpg_gone_row;
typedef struct {
    vkpg_ask_row w[VKPG_WHY]; int nw; uint64_t other_n, other_bytes;   // asks that placed bytes, by their text (callers pass constant strings); past VKPG_WHY texts: other
    vkpg_gone_row ring[VKPG_RING]; uint32_t nring;                     // the last VKPG_RING segments given back or queued for it (detach), with the time
    uint64_t again_n, again_bytes;                                     // placements whose range (same start and size) was in the ring at most VKPG_AGAIN_NS before
    _Atomic uint64_t pend_n, pend_ns;                                  // pend_wait's waits for give-backs over the range (placements and releases)
    _Atomic uint64_t gb_fence_ns, gb_pl_ns;                            // give-backs: the wait for the GPU, the wait for g_pl
} vkpg_tab;

// An ask placed bytes (0: nothing placed, not counted). The row is found by the pointer, else by the text (a literal may have one copy per file)
static inline void vkpg_ask(vkpg_tab *t, const char *why, uint64_t bytes) {
    if (!bytes) return;
    if (!why) why = "(no reason)";
    int i = 0;
    for (; i < t->nw; i++) if (t->w[i].why == why) break;
    if (i == t->nw) for (i = 0; i < t->nw; i++) if (!strcmp(t->w[i].why, why)) break;
    if (i == t->nw) {
        if (t->nw == VKPG_WHY) { t->other_n++; t->other_bytes += bytes; return; }
        t->w[t->nw++] = (vkpg_ask_row){why, 0, 0};
    }
    t->w[i].n++; t->w[i].bytes += bytes;
}
// A segment [lo, hi) left the table to be given back (now, ns)
static inline void vkpg_gone(vkpg_tab *t, uint64_t lo, uint64_t hi, uint64_t now) { t->ring[t->nring++ % VKPG_RING] = (vkpg_gone_row){lo, hi, now}; }
// [lo, hi) is placed (now, ns): 1 = it was given back at most VKPG_AGAIN_NS before (that give-back's entry is used up)
static inline int vkpg_place(vkpg_tab *t, uint64_t lo, uint64_t hi, uint64_t now) {
    uint32_t n = t->nring < VKPG_RING ? t->nring : VKPG_RING;
    for (uint32_t k = 0; k < n; k++) {
        vkpg_gone_row *g = &t->ring[(t->nring - 1 - k) % VKPG_RING];
        if (now - g->t > VKPG_AGAIN_NS) break;   // (newest first: the rest are older)
        if (g->lo == lo && g->hi == hi) { t->again_n++; t->again_bytes += hi - lo; g->lo = g->hi = 0; return 1; }
    }
    return 0;
}
static inline void vkpg_pend(vkpg_tab *t, uint64_t ns) { atomic_fetch_add_explicit(&t->pend_n, 1, memory_order_relaxed); atomic_fetch_add_explicit(&t->pend_ns, ns, memory_order_relaxed); }
// The tail of the "N placements" line: the waits for give-backs, the asks that placed most bytes, the placements again
static inline void vkpg_line(const vkpg_tab *t, char *out, size_t n) {
    if (!n) return;
    size_t o = (size_t)snprintf(out, n, "; waited for give-backs %.0f ms (%llu); by ask:", atomic_load_explicit(&t->pend_ns, memory_order_relaxed) / 1e6,
                                (unsigned long long)atomic_load_explicit(&t->pend_n, memory_order_relaxed));
    int used[VKPG_WHY] = {0}, shown = 0;
    for (int r = 0; r < VKPG_TOP; r++) {
        int b = -1; for (int i = 0; i < t->nw; i++) if (!used[i] && (b < 0 || t->w[i].bytes > t->w[b].bytes)) b = i;
        if (b < 0) break;
        used[b] = 1;
        if (o < n) o += (size_t)snprintf(out + o, n - o, "%s %s %llu (%.0f MiB)", shown++ ? "," : "", t->w[b].why, (unsigned long long)t->w[b].n, t->w[b].bytes / 1048576.0);
    }
    uint64_t rn = t->other_n, rb = t->other_bytes; for (int i = 0; i < t->nw; i++) if (!used[i]) { rn += t->w[i].n; rb += t->w[i].bytes; }
    if (rn && o < n) o += (size_t)snprintf(out + o, n - o, "%s the rest %llu (%.0f MiB)", shown++ ? "," : "", (unsigned long long)rn, rb / 1048576.0);
    if (!shown && o < n) o += (size_t)snprintf(out + o, n - o, " none");
    if (o < n) snprintf(out + o, n - o, "; placed again within %.0f s of their give-back %llu (%.0f MiB)", VKPG_AGAIN_NS / 1e9, (unsigned long long)t->again_n, t->again_bytes / 1048576.0);
}
#endif
