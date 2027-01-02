// NVN pools use placed memory. See rt-vk-backend/src/memory/mod.rs for the swap and locking rules.
#include "vka.h"
#include "../nvn/nvn_gpu.h"
#include "../nvn/nvn_dirty.h"
#include "vka_hal.h"
#include "../../host/dm.h"
#include <errno.h>
#include <stddef.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <stdarg.h>
// Deferred log queue while unplace holds the dirty tracker (rt-memory mem_diag.rs).
static __thread int t_logq_on; static __thread char t_msg[512];
static void logq_add(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void logq_add(const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); int k = vsnprintf(t_msg, sizeof t_msg, fmt, ap); va_end(ap);
    if (k > 0) pn_mem_logq_push(t_msg, (size_t)k < sizeof t_msg ? (size_t)k : sizeof t_msg - 1);
}
static void logq_emit(const char *line, size_t len) { fprintf(stderr, "[dm] %.*s\n", (int)len, line); }
static void logq_flush(void) {
    t_logq_on = 0; if (!pn_mem_logq_has()) return;
    flockfile(stderr); pn_mem_logq_flush(logq_emit); funlockfile(stderr);
}
#undef VLOG
#undef VRED
#define VLOG(...) do { if (t_logq_on) logq_add("[vk] " __VA_ARGS__); else LOG("[vk] " __VA_ARGS__); } while (0)
#define VRED(...) do { if (t_logq_on) logq_add("[RED] vk: " __VA_ARGS__); else LOG("[RED] vk: " __VA_ARGS__); } while (0)
#include <unistd.h>
#include <time.h>
#include <fcntl.h>
#include "vka_fd_alias.h"
#include "../../include/pn_memory.h"   // PEANUTS: ranges given back inside a placed segment
#include "../../host/plat/plat_guestmap.h"
#if defined(PN_HAS_RT_CONFIG) && PN_HAS_RT_CONFIG
#include "../../include/pn_engine_config.h"
#include "../../include/pn_vk_backend.h"
#define MEM_CFG_BOOL(field, def) ({ const struct PnEngineConfig *c_ = vka_rt_cfg(); c_ ? (c_->field ? 1 : 0) : (def); })
#define MEM_CFG_I32(field, def) ({ const struct PnEngineConfig *c_ = vka_rt_cfg(); c_ ? (int)c_->field : (int)(def); })
#define MEM_CFG_I64(field, def) ({ const struct PnEngineConfig *c_ = vka_rt_cfg(); c_ ? (int64_t)c_->field : (int64_t)(def); })
#define MEM_LOOKED(addr, len) do { if (g_diag & PN_VKB_DIAG_LOOKUPS) pn_vkb_tail_looked(addr, len, __builtin_return_address(0)); } while (0)   // DM_NVN_TAIL_RELEASE=2
#define MEM_LIVE_BOOL(field, def) ({ struct PnLiveControls *l_ = vka_rt_live(); l_ ? (atomic_load_explicit(&l_->field, memory_order_relaxed) ? 1 : 0) : (def); })
#define MEM_LIVE_I32(field, def) ({ struct PnLiveControls *l_ = vka_rt_live(); l_ ? (int)atomic_load_explicit(&l_->field, memory_order_relaxed) : (int)(def); })
static inline const char *mem_fileback_kinds_str(void) { return vka_rt_str(PnConfigStrId_MemFilebackKinds); }
static inline const char *mem_tmpdir_str(void) { return vka_rt_str(PnConfigStrId_TmpDir); }
#else
#define MEM_CFG_BOOL(field, def) (def)
#define MEM_CFG_I32(field, def) ((int)(def))
#define MEM_CFG_I64(field, def) ((int64_t)(def))
#define MEM_LOOKED(addr, len) ((void)0)
#define MEM_LIVE_BOOL(field, def) (def)
#define MEM_LIVE_I32(field, def) ((int)(def))
static inline const char *mem_fileback_kinds_str(void) { return NULL; }
static inline const char *mem_tmpdir_str(void) { return NULL; }
#endif
#define VRED_FEW(...) do { static _Atomic unsigned n_; unsigned k_ = atomic_fetch_add(&n_, 1); if (k_ < 8 || !(k_ & (k_ + 1))) VRED(__VA_ARGS__); } while (0)   // the first 8, then ever fewer
static void fb_placed(uintptr_t lo, uintptr_t hi);           // File-backed pools (below): a placement took [lo, hi) from the file
static void fb_gone(uintptr_t lo, uintptr_t hi, int back);   // a pool's range finalized (back 1: its pieces go back to anonymous memory) or released (0: dropped)
typedef struct { uintptr_t lo, hi; VkDeviceMemory mem; VkBuffer buf; VkDeviceAddress bda; int refs, fd_alias;
                 VkDeviceSize boff; uint8_t *shadow; uint8_t drop_pages; } seg_t;   // fd_alias: 1 the exported alias, 2 the same over an AHardwareBuffer (no driver map to unmap); PEANUTS: boff, the offset of lo in buf: 0 in the table; a lookup's answer for a segment with holes is the part between two holes (lookup)
static seg_t *g_sg; static int g_nsg, g_sgcap;   // sorted by lo, disjoint
// Bumped (under g_rw for writing) whenever a segment comes or goes: the replay's per-thread lookup cache (vka_addr, vka_addr_run) holds while it stands
static _Atomic uint64_t g_sg_gen = 1;
uint64_t vka_mem_gen(void) { return atomic_load_explicit(&g_sg_gen, memory_order_acquire); }
// sparse pool helpers and pair generation (segments + virtual-pool mappings)
int nvn_sparse_has(void);
uint64_t nvn_sparse_gen(void);
int nvn_sparse_runs(uint64_t *vlo, uint64_t *vhi, uint64_t *plo, int max);
vka_gmem_gen_t vka_gmem_gen(void) { return (vka_gmem_gen_t){atomic_load_explicit(&g_sg_gen, memory_order_acquire), nvn_sparse_gen()}; }
static pthread_rwlock_t g_rw = PTHREAD_RWLOCK_INITIALIZER;
static pthread_mutex_t g_pl = PTHREAD_MUTEX_INITIALIZER;   // table changes and placements, one at a time (see Locks above)
// Attribution ([longframe], rt-vk-backend diag/host/perf): time in placements and give-backs (any thread), and lookups that waited for the table's lock (the replay thread's and the others')
static _Atomic uint64_t g_place_ns, g_place_bytes, g_place_n, g_give_ns, g_lkw_rec_ns, g_lkw_oth_ns;
void vka_mem_waits(uint64_t *place_ns, uint64_t *place_bytes, uint64_t *place_n, uint64_t *give_ns, uint64_t *wait_rec_ns, uint64_t *wait_other_ns) {
    *place_ns = atomic_load(&g_place_ns); *place_bytes = atomic_load(&g_place_bytes); *place_n = atomic_load(&g_place_n); *give_ns = atomic_load(&g_give_ns);
    *wait_rec_ns = atomic_load(&g_lkw_rec_ns); *wait_other_ns = atomic_load(&g_lkw_oth_ns);
}
// Placement diagnostics (rt-memory place_diag.rs), logging only: in the "N placements" and "N give-backs" lines below, and the waits also in [longframe] (vka_mem_pend_waits)
static _Atomic uint64_t g_pend_n, g_pend_ns, g_gb_fence_ns, g_gb_pl_ns;   // the waits for give-backs over a range; give-backs: the wait for the GPU, for g_pl
void vka_mem_pend_waits(uint64_t *ns, uint64_t *n) { *ns = atomic_load_explicit(&g_pend_ns, memory_order_relaxed); *n = atomic_load_explicit(&g_pend_n, memory_order_relaxed); }
static uint64_t g_placed_bytes, g_placed_peak, g_placed_logged;
static _Atomic int g_maps_n = -1, g_maps_max;   // the process's memory maps at the last count (maps_tick, below) and vm.max_map_count
static int placed_on(void) { static int v = -1; if (v < 0) { v = MEM_CFG_BOOL(mem.placed, 1); if (!v) VLOG("DM_VK_PLACED=0: memory pools stay anonymous memory (the GPU sees none)"); } return v; }
static uintptr_t pg_align(void) { return V.placed_align > 4096 ? (uintptr_t)V.placed_align : 4096; }
static int sg_find(uintptr_t a) {   // the last segment with lo <= a, or -1; caller holds g_rw
    int lo = 0, hi = g_nsg - 1, hit = -1;
    while (lo <= hi) { int m = (lo + hi) / 2; if (g_sg[m].lo <= a) { hit = m; lo = m + 1; } else hi = m - 1; }
    return hit;
}
static int sg_room(void) {   // room for one more segment; 0 = no memory (the table is as it was). Caller holds g_rw for writing
    if (g_nsg < g_sgcap) return 1;
    int c = g_sgcap ? g_sgcap * 2 : 64; seg_t *t = realloc(g_sg, (size_t)c * sizeof *t);
    if (!t) return 0;
    g_sg = t; g_sgcap = c; return 1;
}
static int sg_insert(const seg_t *s) {   // caller holds g_rw for writing; 0 = no memory, not inserted
    if (!sg_room()) return 0;
    atomic_fetch_add(&g_sg_gen, 1);
    int i = sg_find(s->lo) + 1; memmove(&g_sg[i + 1], &g_sg[i], (size_t)(g_nsg - i) * sizeof *g_sg); g_sg[i] = *s; g_nsg++;
    pn_mem_gs_insert(s->lo, s->hi, (uint64_t)(uintptr_t)s->buf, s->bda,   // the guest map follows the table: lookups ask it (crates/rt-memory guest.rs)
                     (uint64_t)(uintptr_t)s->mem, (uint64_t)(uintptr_t)s->shadow);
    return 1;
}
static void gs_out(uintptr_t lo, uintptr_t hi, int n) {   // the table's n segments starting in [lo, hi) went: the guest map drops the same ones
    if (!pn_mem_gs_remove_run(lo, hi, (uint64_t)n))
        VRED_ONCE("guest map: the %d segment(s) starting in %#lx-%#lx that left the placed table were not all in it (or it stopped after a panic): lookups no longer answer as the table would", n, (unsigned long)lo, (unsigned long)hi);
}
// ---------- Swaps and the threads that meet them ----------
// The range being swapped (lo < hi while one runs) and the last few finished ones with their end times. Read in the fault handler: atomics, clock_gettime and sched_yield only.
// A fault taken during a swap can reach the hook just after the swap ended; a fault in a range that finished less than RECENT_NS ago is retried. The cost of a wrong claim
// (a page another hook owns, a real bad access) is at most RECENT_NS of retrying before that hook or the crash report sees it
enum { NRECENT = 8 };
static const uint64_t RECENT_NS = 50000000ull;
static _Atomic uintptr_t g_sw_lo, g_sw_hi;
static struct { _Atomic uintptr_t lo, hi; _Atomic uint64_t end; } g_recent[NRECENT];
static _Atomic unsigned g_nrecent;
static pthread_mutex_t g_swmu = PTHREAD_MUTEX_INITIALIZER;   // one swap at a time
static uint64_t mono_ns(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (uint64_t)t.tv_sec * 1000000000ull + (uint64_t)t.tv_nsec; }
static int in_swap(uintptr_t a, uintptr_t b) { uintptr_t lo = atomic_load(&g_sw_lo), hi = atomic_load(&g_sw_hi); return lo < hi && a < hi && b > lo; }
static _Atomic long g_sw_owner;   // the thread that runs the swap (gettid), 0 when none
// A fault the swap's own thread takes in its range is not a writer to hold back: nothing would end the swap, and the thread (with g_pl, the dirty tracker's hold and the swap's
// lock) would spin here for ever while every other thread that needs them stops too. It goes to the next hook and, unhandled, is a crash with a backtrace
static int swap_fault(void *addr, int is_write, void *uc) {
    (void)is_write; (void)uc; uintptr_t a = (uintptr_t)addr;
    if (in_swap(a, a + 1)) { if (atomic_load(&g_sw_owner) == (long)gettid()) return 0; while (in_swap(a, a + 1)) sched_yield(); return 1; }
    uint64_t t = mono_ns();
    for (int i = 0; i < NRECENT; i++) { uint64_t e = atomic_load(&g_recent[i].end); if (e && t - e < RECENT_NS && a >= atomic_load(&g_recent[i].lo) && a < atomic_load(&g_recent[i].hi)) return 1; }
    return 0;
}
static void swap_prep(void *addr, size_t len) { uintptr_t a = (uintptr_t)addr; if (atomic_load(&g_sw_owner) == (long)gettid()) return; while (len && in_swap(a, a + len)) sched_yield(); }
static bool g_sw_begun; static int g_sw_fail;   // the swap is counted in the protections' cache; a memory call of it failed (sw_*, below). Under g_swmu
// The swap's hooks go in before nvn_dirty's (hooks run in the order they were registered): gpb_pool_add registers them, and rt-nvn host/pools.rs tracks a pool only after gpb_pool_add.
// A pool is no longer placed at gpb_pool_add, so the first swap can come long after the tracker's hooks
// The last swaps for the crash report (fault_explain): range, end time and the function that ran it (under g_swmu; read without a lock by the crash report only)
enum { NHIST = 64 };
static struct { uintptr_t lo, hi; uint64_t end; void *by; } g_swhist[NHIST]; static unsigned g_nswhist; static void *g_sw_by;
static void fault_explain(void *addr);
static void swap_hooks_once(void) { dm_fault_hook_register(swap_fault); dm_guest_write_prep_register(swap_prep); dm_fault_explain_register(fault_explain); }
static void swap_hooks(void) { static pthread_once_t o = PTHREAD_ONCE_INIT; pthread_once(&o, swap_hooks_once); }   // (every caller returns after they are in)
static __attribute__((noinline)) void swap_begin(uintptr_t lo, uintptr_t hi) {
    swap_hooks();
    pthread_mutex_lock(&g_swmu); atomic_store(&g_sw_hi, 0); atomic_store(&g_sw_lo, lo); atomic_store(&g_sw_owner, (long)gettid()); atomic_store(&g_sw_hi, hi);
    g_sw_by = __builtin_return_address(0);
    g_sw_fail = 0; g_sw_begun = pn_mem_prot_begin(lo, hi - lo, -2);
}
// The swap left its range with these runs (all of it, every run mapped). left 0, or a call failed: with what is not known, and the next look reads the text
static void swap_end_ok(int left, const struct PnMemProtRun *r, int n) {
    uintptr_t lo = atomic_load(&g_sw_lo), hi = atomic_load(&g_sw_hi);
    if (left && !g_sw_fail) pn_mem_prot_end_runs(g_sw_begun, r, (size_t)n); else pn_mem_prot_end(lo, hi - lo, g_sw_begun, -2);
}
static void swap_end(void) {
    unsigned k = atomic_fetch_add(&g_nrecent, 1) % NRECENT;
    atomic_store(&g_recent[k].end, 0); atomic_store(&g_recent[k].lo, atomic_load(&g_sw_lo)); atomic_store(&g_recent[k].hi, atomic_load(&g_sw_hi)); atomic_store(&g_recent[k].end, mono_ns());
    { unsigned h = g_nswhist++ % NHIST; g_swhist[h].lo = atomic_load(&g_sw_lo); g_swhist[h].hi = atomic_load(&g_sw_hi); g_swhist[h].end = mono_ns(); g_swhist[h].by = g_sw_by; }
    atomic_store(&g_sw_hi, 0); atomic_store(&g_sw_lo, 0); atomic_store(&g_sw_owner, 0);
    pthread_mutex_unlock(&g_swmu);
}
// For the crash report: the placed segment holding the address, and the recorded swaps over it (newest first), each with the function that ran it as an offset in this
// library (llvm-addr2line on libnxhost_<title ID>.so names it). Read without locks: the process is ending
#include <dlfcn.h>
static void fault_explain(void *addr) {
    uintptr_t a = (uintptr_t)addr; int k = sg_find(a);
    if (k >= 0 && a < g_sg[k].hi) fprintf(stderr, "[dm] fault placed: segment %#lx-%#lx (%.1f MiB), %d references%s; %d segments\n", (unsigned long)g_sg[k].lo, (unsigned long)g_sg[k].hi,
                                          (g_sg[k].hi - g_sg[k].lo) / 1048576.0, g_sg[k].refs, g_sg[k].fd_alias ? ", exported alias" : "", g_nsg);
    else fprintf(stderr, "[dm] fault placed: in no placed segment (%d segments)\n", g_nsg);
    uint64_t now = mono_ns(); unsigned n = g_nswhist, shown = 0;
    for (unsigned i = 0; i < NHIST && i < n; i++) {
        unsigned h = (n - 1 - i) % NHIST;
        if (a < g_swhist[h].lo || a >= g_swhist[h].hi) continue;
        Dl_info di; uintptr_t off = 0; if (g_swhist[h].by && dladdr(g_swhist[h].by, &di) && di.dli_fbase) off = (uintptr_t)g_swhist[h].by - (uintptr_t)di.dli_fbase;
        fprintf(stderr, "[dm] fault placed: swap %u of the last %u over it: %#lx-%#lx, %.1f s ago, run from libnxhost+%#lx\n", i + 1, n < NHIST ? n : NHIST,
                (unsigned long)g_swhist[h].lo, (unsigned long)g_swhist[h].hi, (now - g_swhist[h].end) / 1e9, (unsigned long)off);
        if (++shown >= 6) break;
    }
    if (!shown) fprintf(stderr, "[dm] fault placed: none of the last %u swaps (of %u) covered it\n", n < NHIST ? n : NHIST, n);
}
// The guest block's protections come from a cache (crates/rt-memory prot_cache.rs) that this library's own memory calls (mmap, mprotect, ... below) and the swaps keep current;
// the text of /proc/self/maps is read only for pages it does not know (DM_VK_MAPS=1,cache=0: for every answer), and some answers are checked against it.
typedef struct PnMemProtRun prun;
enum { MAXRUN = 64 };
static __attribute__((unused)) void prot_mark(uintptr_t a, size_t n) { pn_mem_prot_end(a, n, false, -2); }   // changed by a call that was not announced
// The swap's own memory calls (under g_swmu): the system calls alone, the swap tells the cache at its end. A failed one (a protection not put back, a range not mapped)
// sets g_sw_fail: the range's protections are not known then
static long sw_mprotect(uintptr_t a, size_t n, int prot) { long r = syscall(__NR_mprotect, a, n, prot); if (r) g_sw_fail = 1; return r; }
// Anonymous pages over [a, a + n) of the guest block with the block's flags and name (plat_guestmap.h): they merge with their neighbours. Without MAP_NORESERVE the map had
// VM_ACCOUNT and no VM_NORESERVE, so every give-back left a mapping of its own for the process's life
static void *sw_mmap_fixed(uintptr_t a, size_t n) { long r = syscall(__NR_mmap, a, n, PROT_READ | PROT_WRITE, PLAT_GUEST_MAP | MAP_FIXED, -1, 0); if (r == -1 || r != (long)a) { g_sw_fail = 1; return MAP_FAILED; } plat_mem_name_guest((void *)r, n); return (void *)r; }
static uint64_t g_maps_lines;   // lines of /proc/self/maps read (placement phases, below)
static int prot_runs_text(uintptr_t lo, uintptr_t hi, prun *out, int max) {
    return (int)pn_mem_prot_runs(lo, hi, out, (size_t)max, &g_maps_lines);
}
// Swap hole check and driver reservation learning (rt-memory mem_diag.rs).
static void mem_log(int lvl, const char *s);
static void sw_hole_check(uintptr_t lo, size_t n, int freed, const char *what) {
    if (pn_mem_sw_hole_check((uint64_t)lo, n, freed != 0, what, &g_maps_lines, mem_log)) g_sw_fail = 1;
}
// The memory calls of this library: announced to the cache, the system call, then settled with what the pages have now (-2: not known). The dirty tracker calls mprotect in its
// fault handler. (A failed MAP_FIXED mmap or MREMAP_FIXED mremap may have unmapped its target already)
#if !defined(__APPLE__)   // the macOS desktop replay keeps the system's calls: nothing reads /proc/self/maps there
void *mmap(void *a, size_t n, int prot, int fl, int fd, off_t off) {
    bool fixed = fl & MAP_FIXED, b = fixed && pn_mem_prot_begin((uintptr_t)a, n, prot & 7);
    long r = syscall(__NR_mmap, a, n, prot, fl, fd, off);
    if (fixed) pn_mem_prot_end((uintptr_t)a, n, b, r == -1 ? -2 : prot & 7); else if (r != -1) prot_mark((uintptr_t)r, n);
    return r == -1 ? MAP_FAILED : (void *)r;
}
void *mmap64(void *a, size_t n, int prot, int fl, int fd, off64_t off) { return mmap(a, n, prot, fl, fd, (off_t)off); }
int munmap(void *a, size_t n) {
    bool b = pn_mem_prot_begin((uintptr_t)a, n, -1);
    long r = syscall(__NR_munmap, a, n);
    pn_mem_prot_end((uintptr_t)a, n, b, r ? -2 : -1);
    return (int)r;
}
int mprotect(void *a, size_t n, int prot) {
    bool b = pn_mem_prot_begin((uintptr_t)a, n, prot & 7); long r = syscall(__NR_mprotect, a, n, prot);
    pn_mem_prot_end((uintptr_t)a, n, b, r ? -2 : prot & 7); return (int)r;
}
void *mremap(void *a, size_t n, size_t nn, int fl, ...) {
    void *to = NULL; if (fl & MREMAP_FIXED) { va_list ap; va_start(ap, fl); to = va_arg(ap, void *); va_end(ap); }
    bool b = pn_mem_prot_begin((uintptr_t)a, n, -2), t = to && pn_mem_prot_begin((uintptr_t)to, nn, -2);
    long r = syscall(__NR_mremap, a, n, nn, fl, to); pn_mem_prot_end((uintptr_t)a, n, b, -2);
    if (to) pn_mem_prot_end((uintptr_t)to, nn, t, -2); else if (r != -1) prot_mark((uintptr_t)r, nn);
    return r == -1 ? MAP_FAILED : (void *)r;
}
#endif
// [lo, hi) in order, without a gap; 0 = more than max runs, or not read. The cache answers only inside the guest block: memory outside it is the host allocator's (a game
// whose heap is the host's malloc, rt-horizon ue_malloc/heap.rs), which unmaps a pool the game frees while its segment still lingers, and no call of this library tells
static int prot_runs(uintptr_t lo, uintptr_t hi, prun *out, int max) {
    if (!MEM_LIVE_BOOL(maps_cache, 1)) return prot_runs_text(lo, hi, out, max);
    uint8_t *gb; size_t gs; void svc_guest_range(uint8_t **base, size_t *size); svc_guest_range(&gb, &gs);
    char note[512]; bool red = false;
    int n = (int)pn_mem_prot_cached_runs((uintptr_t)gb, gs, lo, hi, out, (size_t)max, &g_maps_lines, note, sizeof note, &red);
    if (note[0]) { if (red) VRED("%s", note); else VLOG("%s", note); }
    return n;
}
// The swap's protection changes (sw_mprotect: failures noted). A swap maps its whole range read-write, so it leaves the range with the runs it read only when every
// run was mapped (no -1 run, which the new map fills) and the runs were read at all (prot_known)
static void prot_apply(const prun *r, int n) { for (int i = 0; i < n; i++) if (r[i].prot >= 0 && r[i].prot != (PROT_READ | PROT_WRITE)) sw_mprotect(r[i].lo, r[i].hi - r[i].lo, r[i].prot); }
static void prot_readonly(const prun *r, int n) { for (int i = 0; i < n; i++) if (r[i].prot >= 0 && (r[i].prot & PROT_WRITE)) sw_mprotect(r[i].lo, r[i].hi - r[i].lo, r[i].prot & ~PROT_WRITE); }
// Place and unplace read the runs before swap_begin and put them back at the end, so a protection the dirty tracker (rt-memory dirty/host.rs) changed in the range in between would be
// undone (a page it unprotected made read-only again: state NONE, read-only, a writer spins; one it protected made writable: its writes missed). Placing, the tracker is
// held over the range (nvn_dirty_hold: its protected pages released, none protected until the swap ends), since a pool is placed when the GPU first gets an address in it
// (gpb_pool_need), and its textures may be tracked by then. Unplace waits for fences before holding the tracker (the replay thread protects pages while advancing fences),
// then holds nvn_dirty_hold across prot_runs..swap_end so a concurrent unprotect or pool reuse cannot be overwritten with a stale PROT_READ (#1444).
// Open (narrow): the guest's permission SVCs on pool memory (vka_mem_release over a live pool no longer unplaces: the segment stays as a hole, and the release waits for a give-back already running over its range)
static int prot_known(prun *r, int *n, uintptr_t lo, uintptr_t hi) {   // 1 = the runs were read and all are mapped; with none read, [lo, hi) read-write is assumed (0)
    if (!*n) { r[0] = (prun){lo, hi, PROT_READ | PROT_WRITE}; *n = 1; return 0; }
    for (int i = 0; i < *n; i++) if (r[i].prot < 0) return 0;
    return 1;
}
// ---------- Placing and giving back ----------
// The Vulkan side of a segment is crates/rt-vk-backend's (src/memory/segment.rs, alias.rs)
#define U64(handle) ((uint64_t)(uintptr_t)(handle))
static PnVkbSegDevice seg_dev(void) {
    PnVkbSegDevice d = vka_seg_device(&vk, V.pd, V.dev, &V.memp, V.guest_type, V.bda, V.fd_ahb);
    d.placed_range = V.placed_range != 0; d.unmap_reserve = V.unmap_reserve != 0;
    return d;
}
PnVkbShadowHost vka_shadow_host(void) { return (PnVkbShadowHost){.device = vka_seg_device(&vk, V.pd, V.dev, &V.memp, V.guest_type, V.bda, 0), .flush = (PnVkbFn)vk.vkFlushMappedMemoryRanges, .invalidate = (PnVkbFn)vk.vkInvalidateMappedMemoryRanges,
    .atom = V.props.limits.nonCoherentAtomSize, .guest_unmapped = dm_guest_unmapped, .guest_read = dm_guest_read_mapped, .guest_write = dm_guest_write_prepare}; }   // what the shadow pool lives on (rt-vk-backend memory/shadow/host.rs)
static void unmap_placed(VkDeviceMemory m) { const PnVkbSegDevice d = seg_dev(); pn_vkb_seg_unplace(&d, U64(m)); }
static void seg_destroy(VkBuffer b, VkDeviceMemory m) { const PnVkbSegDevice d = seg_dev(); pn_vkb_seg_free(&d, U64(b), U64(m)); }
// CPU-map retention diagnostic (#265) and placed-map prefault (rt-memory mem_diag.rs).
static void unmap_note(const void *p) { pn_mem_unmap_note(p); }
static void copy_readable(uint8_t *to, uintptr_t lo, const prun *r, int n) {   // the readable runs of [lo, ...) into to; the rest zero
    for (int i = 0; i < n; i++) { uint8_t *d = to + (r[i].lo - lo); size_t k = r[i].hi - r[i].lo; if (r[i].prot >= 0 && (r[i].prot & PROT_READ)) memcpy(d, (const void *)r[i].lo, k); else memset(d, 0, k); }
}
static void prefault_emit(const char *s) { VLOG("%s", s); }
static void prefault_line(void) { pn_mem_prefault_lines(prefault_emit); }   // (caller holds g_pl)
static void prefault(uintptr_t lo, uintptr_t hi) { pn_mem_prefault((uint64_t)lo, (uint64_t)hi, mono_ns); }
static int alias_submit(const void *info, uint64_t fence) {
    pthread_mutex_lock(&V.qmu);
    VkResult r = vk.vkQueueSubmit(V.q, 1, info, (VkFence)(uintptr_t)fence);
    pthread_mutex_unlock(&V.qmu);
    return r;
}
// The device asks it before the HAL is set up for the AHardwareBuffer alias (DM_VK_AHB_ALIAS), whose memory type is not marked coherent: any answer but 1 turns that alias off
static enum PnRamTier mem_ram_tier(void);
static uint64_t block_bytes(void) { return MEM_CFG_BOOL(mem.pool_blocks, 1) ? (1ull << 20) << mem_ram_tier() : 0; }   // of a block small pools share: 1 MiB below 6 GiB of RAM, 4 MiB from 10 on
int vka_fd_alias_gpu_ok(void) { const PnVkbSegDevice d = seg_dev(); return pn_vkb_alias_gpu_works(&d, V.qf, alias_submit, block_bytes() != 0); }
// Place [lo, hi) (no segment overlaps it; caller holds g_pl). 1 = placed, 0 = failed with the range as it was; *grow = the size the driver wants when it is larger than the range
__attribute__((weak)) int pn_hal_os_trim_level(void);
static enum PnMemChoice mem_strategy_kind(void);
static uint32_t mem_map_pressure_pct(void) { int n = atomic_load_explicit(&g_maps_n, memory_order_relaxed), mx = atomic_load_explicit(&g_maps_max, memory_order_relaxed); return n > 0 && mx > 0 ? (uint32_t)((int64_t)n * 100 / mx) : 0; }
static bool mem_linger_allowed(void) {
    return !V.fd_alias && !vka_shadow_on() && V.guest_type < 32 && (V.memp.memoryTypes[V.guest_type].propertyFlags & VK_MEMORY_PROPERTY_HOST_CACHED_BIT) != 0;
}
static struct PnSegLingerCfg mem_linger_cfg(void) {
    return (struct PnSegLingerCfg){(uint8_t)mem_strategy_kind(), (uint8_t)mem_ram_tier(), pn_hal_os_trim_level ? pn_hal_os_trim_level() : 0, mem_map_pressure_pct(), mem_linger_allowed()};
}
static void linger_sweep(int urgent);
static bool frees_late(void);
static bool gb_later(void);
static void gb_make(void);
static uint64_t spare_bytes(void) {   // of the segments that have gone, kept for the next pools of their size: where freeing them later takes nothing down, and vk-maps lets them age
    return pn_mem_linger_spare_bytes(frees_late(), MEM_CFG_I32(mem.giveback_async, -1), atomic_load(&g_maps_n) > 0, mem_linger_cfg().trim_level, mem_map_pressure_pct(), (uint8_t)mem_ram_tier());
}
static void sg_ref_inc(int k) { pthread_rwlock_wrlock(&g_rw); if (!g_sg[k].refs) pn_mem_linger_claim(g_sg[k].lo); g_sg[k].refs++; pthread_rwlock_unlock(&g_rw); }
static _Atomic(void *) g_rlc_tp;   // the replay thread (vka_mem_rec_thread)
static bool on_replay_thread(void) { return __builtin_thread_pointer() == atomic_load_explicit(&g_rlc_tp, memory_order_relaxed); }
static int linger_can_go(void) {   // giving a segment back waits for the GPU: the replay thread would wait for the submission it records
    uint32_t c = 0;
    if (!on_replay_thread()) pn_mem_linger_stats(NULL, NULL, NULL, &c);
    return c > 0;
}
static int linger_flush_unlock(int *flushed) { if (*flushed || !linger_can_go()) return 0; *flushed = 1; pthread_mutex_unlock(&g_pl); linger_sweep(1); pthread_mutex_lock(&g_pl); return 1; }
// Where a placement's time goes (logged every 256 placements): buffer and allocation, the protections read, the copy, the maps, the prefault, the protections put back
static uint64_t g_ph[6], g_ph_n;
static __thread uint64_t t_place_bytes, t_pend_ns;   // this thread's bytes placed and time in pend_wait (gpb_pool_add's attribution: other threads place while it waits)
static int place(uintptr_t lo, uintptr_t hi, VkDeviceSize *grow, int can_retry) {
    VkDeviceSize n = hi - lo; seg_t s = {lo, hi, .refs = 1}; VkResult r; uint64_t p0 = mono_ns(), p1, p2, p3, p4, p5;
    const PnVkbSegDevice d = seg_dev(); PnVkbAlias exported = {.fd = -1};
    PnVkbSeg gseg;
    int gmode = vka_shadow_on() ? 1 : pn_mem_gident_active() ? 2 : 0;
    if (gmode == 1 && !vka_shadow_alloc(lo, hi, &s.buf, &s.mem, &s.bda, &s.shadow)) return 0;
    if (gmode == 2 && !pn_vkb_gident_import(&d, lo, n, &gseg)) gmode = 0;
    if (gmode) {
        if (gmode == 2) s = (seg_t){lo, hi, (VkDeviceMemory)gseg.memory, (VkBuffer)gseg.buffer, lo, 1, 3};
        pthread_rwlock_wrlock(&g_rw); sg_insert(&s); g_placed_bytes += n; if (g_placed_bytes > g_placed_peak) g_placed_peak = g_placed_bytes; t_place_bytes += n; pthread_rwlock_unlock(&g_rw);
        vka_mem_grew(n); return 1;
    }
    if (g_nsg == g_sgcap) {   // the table's room first: the insert below comes after the range is replaced. Segments are added only under g_pl, which the caller holds, so the room stays
        pthread_rwlock_wrlock(&g_rw); int room = sg_room(); pthread_rwlock_unlock(&g_rw);
        if (!room) { VRED_FEW("pool memory %#lx+%#llx: no memory for the segment table: not placed", (unsigned long)lo, (unsigned long long)n); return 0; }
    }
    if (V.fd_alias) {
        vka_fd_alias_gpu_ok();   // (logged)
        r = pn_vkb_alias_new(&d, n, block_bytes(), &exported);
        if (r && can_retry) return -1;
        if (r) { VRED_FEW("pool memory %#lx+%#llx: exported allocation %d", (unsigned long)lo, (unsigned long long)n, r); return 0; }
        s.buf = (VkBuffer)exported.buffer; s.mem = (VkDeviceMemory)exported.memory;
        s.fd_alias = V.fd_ahb ? 2 : 1;
    } else {
        PnVkbSeg made;
        enum PnVkbSegMade how = pn_vkb_seg_again(&d, n, &made);
        r = made.result;
        if (how == PnVkbSegMade_NoMemory || how == PnVkbSegMade_NotBound) {
            if (can_retry) return -1;
            if (n <= V.max_alloc || !V.max_alloc) VRED_FEW("pool memory %#lx+%#llx: %s %d (%.2f GiB placed so far)", (unsigned long)lo, (unsigned long long)n, how == PnVkbSegMade_NotBound ? "vkBindBufferMemory" : "vkAllocateMemory", r, g_placed_bytes / 1073741824.0);
        }
        if (how == PnVkbSegMade_TooLarge && grow) *grow = made.wanted;
        if (how == PnVkbSegMade_NoBuffer) VRED_FEW("pool memory %#lx+%#llx: vkCreateBuffer failed", (unsigned long)lo, (unsigned long long)n);
        if (how == PnVkbSegMade_WrongType) VRED_FEW("pool memory %#lx+%#llx: the buffer takes types %#x, not the guest type %u", (unsigned long)lo, (unsigned long long)n, made.types, V.guest_type);
        if (how != PnVkbSegMade_Made) return 0;
        s.buf = (VkBuffer)made.buffer; s.mem = (VkDeviceMemory)made.memory;
    }
    p1 = mono_ns(); g_ph[0] += p1 - p0;
    nvn_dirty_hold((const void *)lo, n);   // (see the note above prot_known; released after swap_end)
    prun pr[MAXRUN]; int npr = prot_runs(lo, hi, pr, MAXRUN), exact = prot_known(pr, &npr, lo, hi);
    p2 = mono_ns(); g_ph[1] += p2 - p1; p1 = p2;
    void *p = NULL; int ok = 0, replaced = 0;
    swap_begin(lo, hi);
    prot_readonly(pr, npr);   // writers wait in the fault hook from here
    if ((p = s.fd_alias ? exported.mapped : pn_vkb_seg_map(&d, U64(s.mem)))) {
        copy_readable(p, lo, pr, npr);
        p3 = mono_ns(); g_ph[2] += p3 - p2; p2 = p3;
        replaced = 1;   // (from here the range's pages are replaced: the placed map, or anonymous pages with the bytes after a failed one)
        if (s.fd_alias) {
            void *q = (void *)syscall(__NR_mmap, lo, (size_t)n, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_FIXED, exported.fd, exported.offset);
            ok = q == (void *)lo; r = ok ? VK_SUCCESS : VK_ERROR_MEMORY_MAP_FAILED;
            if (!ok) { sw_hole_check(lo, n, 0, "exported pool memory"); if (sw_mmap_fixed(lo, n) != MAP_FAILED) memcpy((void *)lo, p, n); }
        } else {
            pn_vkb_seg_unmap(&d, U64(s.mem)); unmap_note(p);
            if (pn_vkb_seg_place(&d, U64(s.mem), lo, n, 1, &r)) ok = 1;   // (the driver's own mmap: see swap_end_ok below)
            else {   // the range may be gone now: put anonymous pages back with the bytes, which the memory still holds
                sw_hole_check(lo, n, 0, "pool memory");
                void *a = sw_mmap_fixed(lo, n);
                if (a != MAP_FAILED && (p = pn_vkb_seg_map(&d, U64(s.mem)))) { memcpy((void *)lo, p, n); pn_vkb_seg_unmap(&d, U64(s.mem)); }
            }
        }
    }
    pn_vkb_alias_placed(&exported, ok && spare_bytes() ? n : 0);
    static int pf = -1; if (pf < 0) { pf = MEM_CFG_BOOL(mem.prefault, 1); if (!pf) VLOG("DM_VK_PREFAULT=0: placed maps are not faulted in (a diagnostic: DM_VK_NANSCAN's placed memory test shows whether the driver needs it)"); }
    p3 = mono_ns();
    if (ok && pf) prefault(lo, hi);   // before any mprotect splits the mapping (see prefault)
    p4 = mono_ns();
    if (!ok) { for (int i = 0; i < npr; i++) if (pr[i].prot >= 0) sw_mprotect(pr[i].lo, pr[i].hi - pr[i].lo, pr[i].prot); }
    else prot_apply(pr, npr);   // the placed map is read-write: the protections the range had
    swap_end_ok(ok && exact, pr, npr);
    swap_end();
    nvn_dirty_unhold();
    if (ok && pf) prefault_line();
    if (replaced) fb_placed(lo, hi);   // (a file-backed piece under it: its pages were replaced with its bytes; its file range is punched)
    p5 = mono_ns();
    g_ph[3] += p3 - p2; g_ph[4] += p4 - p3; g_ph[5] += p5 - p4;
    if (pn_mem_format_place_phases(++g_ph_n,
            g_ph[0], g_ph[1], g_maps_lines, g_ph[2], g_ph[3], g_ph[4], g_ph[5], atomic_load(&g_maps_n), atomic_load(&g_maps_max), t_msg, sizeof t_msg)) {
        char dg[512];
        pn_mem_place_diag_line(atomic_load_explicit(&g_pend_n, memory_order_relaxed), atomic_load_explicit(&g_pend_ns, memory_order_relaxed), dg, sizeof dg);
        VLOG("%s%s", t_msg, dg);
    }
    if (!ok) { VRED_FEW("pool memory %#lx+%#llx: placed map %d at %p", (unsigned long)lo, (unsigned long long)n, r, p); if (s.fd_alias == 1) pn_vkb_seg_unmap(&d, U64(s.mem)); seg_destroy(s.buf, s.mem); return 0; }
    s.bda = pn_vkb_seg_address(&d, U64(s.buf));
    pn_mem_place_placed(lo, hi, p5);   // (a range given back at most 2 s ago placed again: counted for the "N placements" line)
    pthread_rwlock_wrlock(&g_rw);
    sg_insert(&s);   // (room made at the start)
    g_placed_bytes += n; if (g_placed_bytes > g_placed_peak) g_placed_peak = g_placed_bytes; t_place_bytes += n;
    pthread_rwlock_unlock(&g_rw);
    vka_mem_grew(n);   // (its log line outside the table's lock: no log line under a lock another logging thread may wait for)
    return 1;
}
// Segments taken out of the table, to be given back once the lock is dropped
typedef struct { seg_t *s; int n, cap; } segvec;
// Pending give-backs (rt-memory pending_givebacks.rs): lock order g_pl, g_rw, list lock; caller holds g_pl.
static int pend_wait_as(uintptr_t lo, uintptr_t hi, const char *what) {
    if (!pn_mem_pend_busy(lo, hi)) return 0;
    uint64_t t0 = mono_ns();
    pthread_mutex_unlock(&g_pl);
    pn_mem_pend_wait(lo, hi);
    pthread_mutex_lock(&g_pl);
    uint64_t dt = mono_ns() - t0;
    t_pend_ns += dt;
    atomic_fetch_add_explicit(&g_pend_n, 1, memory_order_relaxed); atomic_fetch_add_explicit(&g_pend_ns, dt, memory_order_relaxed);
    static _Atomic int nl; if (atomic_fetch_add(&nl, 1) < 8) VLOG("pool memory %#lx+%#lx: waited %.1f ms for the give-back of an overlapping segment %s", (unsigned long)lo, (unsigned long)(hi - lo), dt / 1e6, what);
    return 1;
}
// -1: the replay thread does not wait. The give-back waits for the GPU, maybe for the submission this thread records: what it needs is asked for again later (pools_late)
static __thread PnLateWhy t_late;   // why this thread's placement left something out
static int pend_wait(uintptr_t lo, uintptr_t hi) {
    if (!on_replay_thread()) return pend_wait_as(lo, hi, "before placing");
    if (!pn_mem_pend_busy(lo, hi)) return 0;
    t_late = PnLateWhy_GiveBack;
    return -1;
}
static _Atomic uint64_t g_lzgen; static pthread_cond_t g_lzcv;
static void pend_done(uintptr_t lo, uintptr_t hi) {
    pn_mem_pend_done(lo, hi);
    if (pn_mem_late_blocked()) atomic_fetch_add(&g_lzgen, 1);   // (the replay thread's next ask looks again)
}
static int detach(int i, segvec *v) {   // caller holds g_pl, g_pmu and g_rw for writing; 0 = no memory to list it: the segment stays placed (red line)
    if (v->n == v->cap) {
        int c = v->cap ? v->cap * 2 : 8; seg_t *t = realloc(v->s, (size_t)c * sizeof *t);
        if (!t) { VRED_ONCE("pool memory %#lx+%#lx: no memory to give it back: it stays placed", (unsigned long)g_sg[i].lo, (unsigned long)(g_sg[i].hi - g_sg[i].lo)); return 0; }
        v->s = t; v->cap = c;
    }
    if (!pn_mem_pend_add(g_sg[i].lo, g_sg[i].hi)) VRED_ONCE("pool memory %#lx+%#lx: no memory to note its give-back: a placement or a release over it does not wait for it", (unsigned long)g_sg[i].lo, (unsigned long)(g_sg[i].hi - g_sg[i].lo));
    pthread_cond_broadcast(&g_lzcv);   // (the replay thread does not wait for a placement now: pool_need)
    v->s[v->n++] = g_sg[i]; g_placed_bytes -= g_sg[i].hi - g_sg[i].lo;
    pn_mem_place_gone(g_sg[i].lo, g_sg[i].hi, mono_ns());   // (g_pl held)
    atomic_fetch_add(&g_sg_gen, 1);
    gs_out(g_sg[i].lo, g_sg[i].lo + 1, 1);
    memmove(&g_sg[i], &g_sg[i + 1], (size_t)(g_nsg - i - 1) * sizeof *g_sg); g_nsg--;
    return 1;
}
// Give a detached segment back: anonymous memory with its bytes and protection over its range. Called without g_rw (a submission being recorded may hold it while its fence is reserved). The Vulkan memory is
// freed before the anonymous pages move in: the Adreno driver's vkFreeMemory takes the placed range down even after an unmap with VK_MEMORY_UNMAP_RESERVE_BIT_EXT, so freeing it later (once the GPU was past
// it) unmapped the game's heap pages there and the next access faulted (DKB, after its accessibility screen). So the GPU is waited for first; the game finalizes a pool only once its GPU work is done, so the
// wait is short. It comes before the range turns read-only: the completion thread writes events and counter reports into pools, and one that faults on this range would wait for the swap while the swap waits
// for it. Memory the GPU is not known to be done with (the wait ran into the hang time, or a GPU hang was declared) is never freed: it stays allocated (leaked) behind the anonymous pages, since a free under
// work the GPU still runs faults the GPU (freed anyway after 2 s before, on the way to a system restart on the phone)
_Atomic uint32_t vka_seg_gen;   // bumped whenever a segment's buffer is destroyed: views made over segment buffers (rt-vk-backend texture/buffers.rs) are made again
static void seg_end(const seg_t *s) {   // the GPU is done with it, and no placed map is left
    const PnVkbSegDevice d = seg_dev();
    if (s->fd_alias == 1) pn_vkb_seg_unmap(&d, U64(s->mem));
    pn_vkb_seg_spare(&d, U64(s->buf), U64(s->mem), s->hi - s->lo, s->fd_alias != 0, spare_bytes());
}
static void seg_free(const seg_t *s, int waited, uint64_t fence) {
    atomic_fetch_add(&vka_seg_gen, 1);
    if (s->shadow) { vka_shadow_free_seg(s->lo, s->hi, s->buf, s->mem, s->shadow, waited); if (waited) return; }
    else if (waited) {
        seg_end(s);
        return;
    }
    static _Atomic int nk; if (atomic_fetch_add(&nk, 1) < 8) VRED("giving back pool memory %#lx+%#zx: the GPU is not known to be done with it (fence %llu%s): its Vulkan memory is kept, not freed",
                                                               (unsigned long)s->lo, (size_t)(s->hi - s->lo), (unsigned long long)fence, vka_hung() ? ", GPU hang" : " not reached in the hang time");
}
// Ranges given back inside placed memory (holes): arithmetic in crates/rt-memory/src/guest.rs (PnHoles); see peanuts-docs/reference/memory.md.
// g_hole is changed under g_pl and g_rw for writing, read under either; g_nhole is its count for the checks without a lock.
static PnHoles *g_hole; static _Atomic int g_nhole;   // (crates/rt-memory guest.rs: made at the first give-back; a null table has no hole; g_nhole, its count, is what the hot paths read)
static int release_part(void) { static int v = -1; if (v < 0) { v = MEM_CFG_BOOL(mem.release_part, 1); if (!v) VLOG("DM_VK_RELEASE_PART=0: guest memory given back under part of a placed segment takes the whole segment from the GPU"); } return v; }
// Per-hole protection run assembly (rt-memory mem_diag.rs).
static size_t hole_read_cb(void *ctx, uint64_t hlo, uint64_t hhi, prun *out, size_t max) {
    (void)ctx; return (size_t)prot_runs((uintptr_t)hlo, (uintptr_t)hhi, out, (int)max);
}
static prun *hole_runs(const PnMemRange *h, int nh, uintptr_t lo, uintptr_t hi, int gaps, int *n_out, int *bad) {
    size_t n = 0; bool b = false;
    prun *out = pn_mem_hole_runs_build(h, (size_t)nh, (uint64_t)lo, (uint64_t)hi, gaps != 0, hole_read_cb, NULL, &n, &b);
    *n_out = (int)n; *bad = b ? 1 : 0; return out;
}
static void holes_cut(uintptr_t lo, uintptr_t hi) {   // no address of [lo, hi) is a hole any more; caller holds g_pl
    if (!atomic_load_explicit(&g_nhole, memory_order_relaxed)) return;
    pthread_rwlock_wrlock(&g_rw);
    pn_mem_holes_cut(g_hole, lo, hi);
    atomic_store(&g_nhole, (int)pn_mem_holes_len(g_hole)); atomic_fetch_add(&g_sg_gen, 1);   // (the lookup caches hold parts between holes)
    pthread_rwlock_unlock(&g_rw);
}
static int compact(uintptr_t lo, uintptr_t hi);
static int defer_free_on(void) {
    static int v = -1;
    if (v < 0) {
        v = MEM_CFG_BOOL(mem.defer_free, 0);
        if (pn_mem_defer_free_first_log(v != 0))
            VLOG("DM_VK_DEFER_FREE=1: pool give-backs free their Vulkan memory once the GPU is past the last fence, without waiting, on a driver that keeps a pool's range reserved after vkFreeMemory");
    }
    return v;
}
static void seg_free_cb(void *arg) {
    if (!vka_hung()) seg_end(arg);   // (as seg_free: never under work the GPU may still run)
    free(arg);
}
static void seg_free_after(const seg_t *s, int defer, int waited, uint64_t fence) {   // defer: once the GPU is past the fence, else now
    seg_t *d = defer ? malloc(sizeof *d) : NULL;
    if (defer && !d) waited = vka_wait_done(fence, vka_hang_ns()) && !vka_hung();
    if (!d) {
        seg_free(s, waited, fence);
        return;
    }
    *d = *s;
    atomic_fetch_add(&vka_seg_gen, 1);
    vka_after(fence, seg_free_cb, d);
}
// Vulkan memory may be freed long after its range has other pages: the driver leaves the range alone, or its own map of an exported alias is elsewhere
static bool frees_late(void) { return pn_mem_frees_late(V.fd_alias != 0); }
static __thread bool t_gives;   // the give-back thread
static __thread bool t_needs;   // this thread waits for the GPU: it needs the memory of what lingers now (linger_sweep), or the bytes of a pool the GPU may have written (cover_evict_linger)
static void unplace(const seg_t *sp) {
    seg_t s = *sp; size_t n = s.hi - s.lo;
    const PnVkbSegDevice dev = seg_dev();
    uint64_t fence = vka_fence_last();
    if (s.shadow || s.fd_alias == 3) {
        int waited = vka_wait_done(fence, vka_hang_ns()) && !vka_hung();
        if (waited && s.shadow) vka_shadow_sync_post(fence);
        seg_free(&s, waited, fence);
        return;
    }
    bool want_defer_cfg = !(gb_later() && !t_needs) && !s.drop_pages && !s.fd_alias && defer_free_on() != 0;
    int defer = pn_mem_should_defer_free(gb_later(), t_needs, s.drop_pages != 0, s.fd_alias != 0, want_defer_cfg, frees_late(), vka_hung() != 0);
    uint64_t fw0 = mono_ns();
    int waited = defer ? 0 : (vka_wait_done(fence, vka_hang_ns()) && !vka_hung());
    atomic_fetch_add_explicit(&g_gb_fence_ns, mono_ns() - fw0, memory_order_relaxed);
    if (s.drop_pages) {
        const prun rw = {s.lo, s.hi, PROT_READ | PROT_WRITE};   // (a failed map or an intruder: g_sw_fail)
        swap_begin(s.lo, s.hi);
        if (!s.fd_alias) { unmap_placed(s.mem); seg_free_after(&s, defer, waited, fence); sw_hole_check(s.lo, n, waited, "giving back pool memory"); }
        if (sw_mmap_fixed(s.lo, n) == MAP_FAILED) VRED_ONCE("giving back pool memory %#lx+%#zx: fixed map failed (errno %d)", (unsigned long)s.lo, n, errno);
        swap_end_ok(1, &rw, 1); swap_end(); if (s.fd_alias) seg_free_after(&s, defer, waited, fence); return; }
    // PEANUTS begin: copy overlapping holes before nvn_dirty_hold (avoid g_rw under g_slot_mu), then hold the dirty tracker after vka_wait_done so unplace cannot snapshot or restore a stale PROT_READ (#1444)
    PnMemRange *h = NULL; int nh = 0;
    if (atomic_load(&g_nhole)) { pthread_rwlock_rdlock(&g_rw); nh = (int)pn_mem_holes_copy(g_hole, s.lo, s.hi, &h); pthread_rwlock_unlock(&g_rw); }
    nvn_dirty_hold((const void *)s.lo, n);
    t_logq_on = 1;   // lines from here to the unhold are printed after it (logq_flush)
    prun pr0[MAXRUN], *pr = pr0; int npr = prot_runs(s.lo, s.hi, pr, MAXRUN), nread = npr, exact = prot_known(pr, &npr, s.lo, s.hi);   // pr may be the list below
    // runs that were not read are taken as readable, and the copy below would fault on a hole the host holds inaccessible (a segment split by the
    // tracker and by holes has more runs than one read takes): then each hole's own runs, the placed parts between them read-write as before
    prun *hpr = NULL;
    size_t hpr_n = 0;
    int hbad = 0;
    if (!nread && nh > 0) {
        int k = 0;
        if ((hpr = hole_runs(h, nh, s.lo, s.hi, 1, &k, &hbad))) {
            pr = hpr;
            npr = k;
            hpr_n = (size_t)k;
        }
    }
    pn_mem_ranges_free(h, (size_t)nh);
    // PEANUTS end
    // PEANUTS begin: unplace sparse copy-back + single-pass read from placed memory
    uint64_t unp_t0 = mono_ns();
    size_t npages = n >> 12, nbm = (npages + 63) >> 6, nz_cnt = 0;
    uint64_t nz0[128], *nz = nbm <= 128 ? nz0 : calloc(nbm, sizeof *nz);
    if (nz == nz0) memset(nz0, 0, nbm * sizeof *nz0);
    uint8_t *t = mmap(NULL, n, PROT_READ | PROT_WRITE, PLAT_GUEST_MAP, -1, 0);
    swap_begin(s.lo, s.hi);
    prot_readonly(pr, npr);
    if (t != MAP_FAILED)
        nz_cnt = (size_t)pn_mem_unplace_copy_runs(s.lo, t, pr, (size_t)npr, !s.fd_alias && mem_linger_allowed(), nz, nz ? nbm : 0);
    if (!s.fd_alias) unmap_placed(s.mem);   // the exported alias is replaced below before its independent driver map is freed
    // DM_VK_UNPLACE_REMAP=1 (experiment, off): map the memory again where the driver likes, so that the address the driver keeps is outside the guest range, then move the
    // pages in before the free (no hole, if the driver's free takes down only its last map). Checked after the free: a range the free took down anyway is [RED]
    void *elsewhere = NULL;
    if (!s.fd_alias && waited && t != MAP_FAILED && MEM_LIVE_BOOL(unplace_remap, 0)) elsewhere = pn_vkb_seg_map(&dev, U64(s.mem));
    if (!s.fd_alias && !elsewhere) seg_free_after(&s, defer, waited, fence);
    // Note: brief unmap->mremap window between driver vkFreeMemory and remap; sw_hole_check logs unexpected overlapping maps (see peanuts-docs/reference/memory.md).
    if (!s.fd_alias && t != MAP_FAILED) sw_hole_check(s.lo, n, waited && !elsewhere, "giving back pool memory");
    if (t == MAP_FAILED) {
        VRED_ONCE("giving back pool memory %#lx+%#zx: no anonymous pages with its bytes: they are lost", (unsigned long)s.lo, n);
        sw_mmap_fixed(s.lo, n);
    } else {
        void *dst = MAP_FAILED;
#if defined(__NR_mremap) && defined(MREMAP_MAYMOVE) && defined(MREMAP_FIXED)
        long mr = syscall(__NR_mremap, t, n, n, MREMAP_MAYMOVE | MREMAP_FIXED, (void *)s.lo);
        dst = mr == -1 ? MAP_FAILED : (void *)mr;
#endif
        if (dst == (void *)s.lo) plat_mem_name_guest((void *)s.lo, n);
        else {
            g_sw_fail = 1;
            dst = sw_mmap_fixed(s.lo, n);
            if (dst == MAP_FAILED) {
                VRED_ONCE("giving back pool memory %#lx+%#zx: fixed map failed (errno %d)", (unsigned long)s.lo, n, errno);
            } else if (nz_cnt)   // copy only non-zero pages back into fresh anonymous memory
                pn_mem_unplace_copy_fallback(dst, t, n, nz, nz ? nbm : 0, nz_cnt);
            munmap(t, n);
        }
    }
    if (s.fd_alias) seg_free_after(&s, defer, waited, fence);
    if (elsewhere) {
        pn_vkb_seg_unmap(&dev, U64(s.mem)); seg_free(&s, waited, fence);
        if (msync((void *)s.lo, n, MS_ASYNC)) {   // the free took the range down after all: the bytes are lost
            static int nr; if (nr++ < 4) VRED("DM_VK_UNPLACE_REMAP: the driver's vkFreeMemory took down pool memory %#lx+%#zx after the anonymous pages moved in: the experiment fails on this driver (the bytes are lost)", (unsigned long)s.lo, n);
            sw_mmap_fixed(s.lo, n);
        } else { static int nl; if (!nl++) VLOG("DM_VK_UNPLACE_REMAP: pool memory %#lx+%#zx freed after the anonymous pages moved in, and the range stayed mapped", (unsigned long)s.lo, n); }
    }
    for (int k = 0; k < npr; k++) if (pr[k].prot >= 0 && pr[k].prot != (PROT_READ | PROT_WRITE)) sw_mprotect(pr[k].lo, pr[k].hi - pr[k].lo, pr[k].prot);
    swap_end_ok(t != MAP_FAILED && exact, pr, npr);
    swap_end();
    // release dirty-page hold after swap_end and log any hole-read warning outside the hold (#1444)
    nvn_dirty_unhold();
    logq_flush();
    if (!nread && nh > 0 && (hbad || !hpr)) VRED("giving back pool memory %#lx+%#zx: the protections of the ranges given back inside it (%d) could not be read: %s", (unsigned long)s.lo, n, nh,
                                                 hpr ? "they are taken as inaccessible (bytes the game wrote there since are lost)" : "the whole range is taken as readable");
    // free bitmap and log sparse give-back stats outside swap
    if (nz && nz != nz0) free(nz);
    if (pn_mem_format_giveback_stats(npages, nz_cnt, mono_ns() - unp_t0, !t_gives || !gb_later(), atomic_load_explicit(&g_gb_fence_ns, memory_order_relaxed), atomic_load_explicit(&g_gb_pl_ns, memory_order_relaxed), t_msg, sizeof t_msg))
        VLOG("%s", t_msg);
    pn_mem_hole_runs_free(hpr, hpr_n);
    uint64_t left = vka_mem_placed_bytes(NULL);
    static int nlog; if (nlog++ < 4) VLOG("pool memory %#lx+%#zx given back as anonymous memory (%.2f GiB placed)", (unsigned long)s.lo, n, left / 1073741824.0);
}
// the holes of a segment given back end with it (unplace reads them, so they stay until it is done; no placement comes to the range before pend_done)
static void holes_gone(uintptr_t lo, uintptr_t hi) {
    if (!atomic_load(&g_nhole)) return;
    uint64_t t0 = mono_ns(); pthread_mutex_lock(&g_pl); atomic_fetch_add_explicit(&g_gb_pl_ns, mono_ns() - t0, memory_order_relaxed);
    holes_cut(lo, hi); pthread_mutex_unlock(&g_pl);
}
static void unplace_all(segvec *v) { for (int i = 0; i < v->n; i++) { unplace(&v->s[i]); holes_gone(v->s[i].lo, v->s[i].hi); pend_done(v->s[i].lo, v->s[i].hi); } free(v->s); *v = (segvec){0}; }   // holes_gone
static pthread_mutex_t g_pmu;
static bool maybe_written(uintptr_t lo, uintptr_t hi);
static int heir_takes(int k, bool told);
// g_pmu and g_rw for writing (after g_pl): a segment and the pool it goes to
static void table_write(void) { pthread_mutex_lock(&g_pmu); pthread_rwlock_wrlock(&g_rw); }
static void table_written(void) { pthread_rwlock_unlock(&g_rw); pthread_mutex_unlock(&g_pmu); }
static int leaves(int k, segvec *v, bool told) { return heir_takes(k, told) ? 2 : detach(k, v); }   // a segment that lingers no more: 2 = a pool keeps it, else as detach
static void linger_gone(const uint64_t *lo, size_t n, segvec *v, bool told) {
    for (size_t i = 0; i < n; i++) {
        int k = sg_find((uintptr_t)lo[i]);
        if (k >= 0 && g_sg[k].lo == lo[i] && !g_sg[k].refs) leaves(k, v, told || !maybe_written(g_sg[k].lo, g_sg[k].hi));
    }
}
static void linger_sweep(int urgent) {
    struct PnSegLingerCfg cfg = mem_linger_cfg(); uint64_t now = mono_ns(), vic[64];
    const int trim = urgent ? PN_MEM_LINGER_TRIM_CUTOFF : cfg.trim_level;
    const bool waits = urgent || !gb_later();
    for (size_t most = urgent ? 64 : 1, nv = most; nv == most;) {   // (one at a time: a pool made meanwhile over the next one has it back)
        segvec v = {0}; pthread_mutex_lock(&g_pl); table_write();
        atomic_fetch_add(&g_sg_gen, 1);   // before the entries go: who finds none lingering looks the segment up anew, and waits for g_rw
        nv = pn_mem_linger_sweep(now, trim, cfg.map_pressure_pct, vic, most);
        linger_gone(vic, nv, &v, waits);   // (else the bytes move while the GPU may still write some for a pool over them: that pool has the segment)
        table_written(); pthread_mutex_unlock(&g_pl);
        t_needs = waits;
        unplace_all(&v);
        t_needs = false;
    }
}
// The segments one pool holds references on (by start)
typedef struct { uintptr_t *lo; int n, cap; } seglist;
static int sl_room(seglist *l) {   // room for one more; 0 = no memory (red line, the list as it was)
    if (l->n < l->cap) return 1;
    int c = l->cap ? l->cap * 2 : 2; uintptr_t *t = realloc(l->lo, (size_t)c * sizeof *t);
    if (!t) { VRED_ONCE("pool memory: no memory to list the segments a pool holds (%d listed)", l->n); return 0; }
    l->lo = t; l->cap = c; return 1;
}
static int sl_add(seglist *l, uintptr_t lo) { if (!sl_room(l)) return 0; l->lo[l->n++] = lo; return 1; }
static int sl_has(const seglist *l, uintptr_t lo) { for (int i = 0; i < l->n; i++) if (l->lo[i] == lo) return 1; return 0; }
// Keep active segment lists visible to joins across pend_wait and delete (register under g_pmu; touch under g_pl).
typedef struct sl_work { seglist *list; struct sl_work *next; } sl_work;
static sl_work *g_sl_work;
static void sl_begin(sl_work *w, seglist *l) {
    *w = (sl_work){l, g_sl_work};
    g_sl_work = w;
}
static void sl_end(sl_work *w) {
    sl_work **p = &g_sl_work;
    while (*p != w) p = &(*p)->next;
    *p = w->next;
}
static int place_ref(uintptr_t lo, uintptr_t hi, VkDeviceSize *grow, seglist *l, int *flushed) {
    if (!sl_room(l)) return 0;
    int r = place(lo, hi, grow, !*flushed && linger_can_go());
    if (r > 0) sl_add(l, lo);
    return r < 0 && linger_flush_unlock(flushed) ? -1 : r;
}
// Evict lingering segment k when it overlaps [lo, hi) non-exact (caller holds g_pl; drops g_pl during unplace).
static int cover_evict_linger(int k, uintptr_t lo, uintptr_t hi) {
    if (k < 0 || k >= g_nsg || g_sg[k].refs) return 0;
    bool sup = !g_sg[k].fd_alias && MEM_CFG_I32(mem.giveback_async, -1) != 0;
    if (!pn_mem_linger_evict_for_cover_bounded(g_sg[k].lo, g_sg[k].hi, lo, hi, (uint8_t)mem_ram_tier(), sup)) return 0;
    if (on_replay_thread()) return 0;   // (as linger_can_go: the ask takes it as it is)
    segvec v = {0};
    uintptr_t slo = g_sg[k].lo, shi = g_sg[k].hi;
    table_write();
    int det = leaves(k, &v, true);
    bool written = maybe_written(slo, shi);
    if (det) pn_mem_linger_remove_range(slo, shi);
    table_written();
    if (!det) return 0;
    if (det == 2) return 1;
    pthread_mutex_unlock(&g_pl);
    t_needs = written;
    unplace_all(&v);
    t_needs = false;
    pthread_mutex_lock(&g_pl);
    return 1;
}
// Make [lo, hi) GPU-visible with segment refs in l (caller holds g_pl except in pend_wait); returns 0 if any part is unplaced.
static int cover(uintptr_t lo, uintptr_t hi, seglist *l) {
    int ok = 1, flushed = 0;
    for (uintptr_t a = lo; a < hi;) {
        int k = sg_find(a);
        if (k >= 0 && a < g_sg[k].hi) {
            if (cover_evict_linger(k, lo, hi))
                continue;
            // PEANUTS begin: a range given back inside this segment lies in the ask: its CPU pages are the host's, not the GPU's, until the segment's map is made whole
            if (atomic_load_explicit(&g_nhole, memory_order_relaxed) && pn_mem_holes_over(g_hole, a, hi < g_sg[k].hi ? hi : g_sg[k].hi) && !compact(g_sg[k].lo, g_sg[k].hi)) {
                VRED_FEW("pool memory %#lx+%#lx: a range given back inside placed memory %#lx+%#lx lies in it and could not be placed again (%s): the GPU does not see that range",
                    (unsigned long)a, (unsigned long)(hi - a), (unsigned long)g_sg[k].lo, (unsigned long)(g_sg[k].hi - g_sg[k].lo), g_sg[k].fd_alias ? "an exported alias" : "its protections were not read, or no memory");
                ok = 0;
            }
            if (!sl_has(l, g_sg[k].lo)) {
                if (!sl_room(l)) ok = 0;   // (no reference taken: the pool does not hold this segment)
                else { sg_ref_inc(k); sl_add(l, g_sg[k].lo); }
            }
            a = g_sg[k].hi; continue;
        }
        if (k + 1 < g_nsg && g_sg[k + 1].lo < hi && cover_evict_linger(k + 1, lo, hi))
            continue;
        uintptr_t e = k + 1 < g_nsg && g_sg[k + 1].lo < hi ? g_sg[k + 1].lo : hi;   // the gap up to the next segment
        VkDeviceSize grow = 0;
        int pr = pend_wait(a, e);
        if (pr < 0) { ok = 0; a = e; }
        if (pr) continue;
        pr = place_ref(a, e, &grow, l, &flushed);
        if (pr) { if (pr > 0) a = e; continue; }
        if (grow) {   // the driver wants more than the gap: take the bytes after it too, when nothing placed is there
            uintptr_t g = a + ((grow + pg_align() - 1) & ~(VkDeviceSize)(pg_align() - 1));
            if (k + 1 >= g_nsg || g_sg[k + 1].lo >= g) {
                if ((pr = pend_wait(a, g)) < 0) { ok = 0; a = e; }
                if (pr || (pr = place_ref(a, g, NULL, l, &flushed)) < 0) continue;
                if (pr > 0) { a = g; continue; }
            }
            VRED_FEW("pool memory %#lx+%#lx: the driver wants %llu bytes, which would overlap placed memory: not placed", (unsigned long)a, (unsigned long)(e - a), (unsigned long long)grow);
            ok = 0; a = e; continue;
        }
        uintptr_t piece = V.max_alloc ? (uintptr_t)V.max_alloc & ~(pg_align() - 1) : 0;
        if (piece && e - a > piece) {   // larger than one allocation can be: pieces of maxMemoryAllocationSize (a lookup answers within one piece)
            VLOG("pool memory %#lx+%#lx is larger than one allocation: placed in pieces of %lu MiB", (unsigned long)a, (unsigned long)(e - a), (unsigned long)(piece >> 20));
            for (uintptr_t b = a; b < e; b += piece) {
                if ((pr = place_ref(b, b + piece < e ? b + piece : e, NULL, l, &flushed)) < 0) break;
                ok &= pr > 0; }
            if (pr < 0) continue;
            a = e; continue;
        }
        ok = 0; a = e;
    }
    return ok;
}
// Drop a pool's references; segments no pool needs any more linger or are given back. Caller holds g_pl, g_pmu and g_rw for writing
static void uncover(seglist *l, segvec *v) {
    struct PnSegLingerCfg cfg = mem_linger_cfg(); uint64_t vic[64], now = mono_ns();
    for (int j = 0; j < l->n; j++) {
        int k = sg_find(l->lo[j]); if (k < 0 || g_sg[k].lo != l->lo[j] || --g_sg[k].refs > 0) continue;
        if (heir_takes(k, false)) continue;
        if ((g_sg[k].fd_alias && !gb_later()) || g_sg[k].shadow || (atomic_load_explicit(&g_nhole, memory_order_relaxed) && pn_mem_holes_over(g_hole, g_sg[k].lo, g_sg[k].hi))) {
            if (!g_sg[k].fd_alias && !g_sg[k].shadow)
                pn_mem_linger_remove_range(g_sg[k].lo, g_sg[k].hi);
            detach(k, v);
            continue;
        }
        if (gb_later()) { if (!pn_mem_linger_later(g_sg[k].lo, g_sg[k].hi, now, &cfg)) detach(k, v); continue; }
        struct PnSegLingerDecision d = pn_mem_linger_on_release(g_sg[k].lo, g_sg[k].hi, now, &cfg, vic, 64);
        if (!d.keep) detach(k, v);
        linger_gone(vic, d.evict_count, v, true); }
    free(l->lo); *l = (seglist){0}; }
// Without placed maps (an emulator's driver), host memory mapped as a permanent segment for the selftest only.
void *vka_mem_mapped(size_t n) {
    if (!vka_init()) return NULL;
    const PnVkbSegDevice d = seg_dev(); seg_t s = {.refs = 1 << 30}; PnVkbSeg made;
    if (pn_vkb_seg_new(&d, n, false, &made) != PnVkbSegMade_Made) return NULL;
    void *p = pn_vkb_seg_map(&d, made.memory);
    if (!p) { pn_vkb_seg_free(&d, made.buffer, made.memory); return NULL; }
    s.buf = (VkBuffer)made.buffer; s.mem = (VkDeviceMemory)made.memory;
    memset(p, 0, n);
    s.lo = (uintptr_t)p; s.hi = s.lo + n;
    s.bda = pn_vkb_seg_address(&d, made.buffer);
    pthread_mutex_lock(&g_pl); pthread_rwlock_wrlock(&g_rw); int in = sg_insert(&s); pthread_rwlock_unlock(&g_rw); pthread_mutex_unlock(&g_pl);
    if (!in) { VRED("mapped memory %p+%#zx: no memory for the segment table", p, n); pn_vkb_seg_unmap(&d, made.memory); seg_destroy(s.buf, s.mem); return NULL; }
    return p;
}
// Host gives [lo, hi) back (heap shrink, UnmapPhysicalMemory): see peanuts-docs/reference/memory.md and vka_mem.c.tsv (#1334).
// DM_VK_RELEASE_PART=0 takes every touched segment from the GPU; default records holes while pools remain referenced.
static void lazy_release_note(uintptr_t lo, uintptr_t hi);
int vka_mem_release(uintptr_t lo, uintptr_t hi) {
    if (!vka_ok() || hi <= lo) return 0;
    segvec v = {0};
    struct { uintptr_t lo, hi, slo, shi; int whole; } part[4]; int npart = 0, nholes = 0; uint64_t hbytes = 0;   // the holes this call made (the first 4, for its lines)
    pthread_mutex_lock(&g_pl);
    while (pend_wait_as(lo, hi, "before the host gives the range back")) {}   // (detach runs under g_pl: none starts over the range after this but ours)
    table_write();
    if (!g_hole) g_hole = pn_mem_holes_new();   // (the one place holes are added: under g_pl and g_rw)
    int k = sg_find(lo); if (k < 0 || g_sg[k].hi <= lo) k++;
    while (k < g_nsg && g_sg[k].lo < hi) {
        if (!g_sg[k].refs) {
            int full = lo <= g_sg[k].lo && hi >= g_sg[k].hi; pn_mem_linger_remove_range(g_sg[k].lo, g_sg[k].hi);
            if (heir_takes(k, !gb_later() || !maybe_written(g_sg[k].lo, g_sg[k].hi))) continue;   // (a hole in it, below)
            if (!detach(k, &v)) k++; else if (full) v.s[v.n - 1].drop_pages = 1; continue;
        }
        uint64_t clo, chi; int plan = pn_mem_holes_release(g_hole, g_sg[k].lo, g_sg[k].hi, lo, hi, release_part(), &clo, &chi);
        if (plan == PN_MEM_HOLE_NONE) { k++; continue; }
        if (plan == PN_MEM_HOLE_ADDED) {
            if (npart < 4) part[npart++] = (typeof(part[0])){(uintptr_t)clo, (uintptr_t)chi, g_sg[k].lo, g_sg[k].hi, pn_mem_holes_covers(g_hole, g_sg[k].lo, g_sg[k].hi)};
            atomic_fetch_add(&g_sg_gen, 1);   // (the lookup caches hold the segment, or its parts between the holes it had)
            k++; continue;
        }
        VRED_FEW("guest memory %#lx+%#lx is given back under pool memory %#lx+%#lx (%s): that memory leaves the GPU, and a later finalize of its pool finds the segment gone",
                                                                          (unsigned long)lo, (unsigned long)(hi - lo), (unsigned long)g_sg[k].lo, (unsigned long)(g_sg[k].hi - g_sg[k].lo), release_part() ? "no memory to note it as a range given back" : "DM_VK_RELEASE_PART=0");
        if (!detach(k, &v))
            k++;   // (no memory to give it back: it stays, and the walk goes on past it)
    }
    atomic_store(&g_nhole, (int)pn_mem_holes_len(g_hole)); nholes = (int)pn_mem_holes_len(g_hole); hbytes = pn_mem_holes_bytes(g_hole);   // PEANUTS
    table_written();
    // The pages go before g_pl does: a finalize that came between the two read the old protections, then pages that had gone (SIGSEGV in unplace), or made them read-write
    // again. What this call has to give back itself goes first, then it looks once more (at its end)
    const int again = v.n;
    int taken = 0;
    if (!again) {
        fb_gone(lo, hi, 0);          // file-backed pieces there: dropped (fresh pages are mapped over the range next)
        taken = mmap((void *)lo, hi - lo, PROT_NONE, PLAT_GUEST_MAP | MAP_FIXED, -1, 0) != MAP_FAILED;   // (as hle_svc.c guest_release, which tries again after a 0)
        if (taken) plat_mem_name_guest((void *)lo, hi - lo);
        else mprotect((void *)lo, hi - lo, PROT_NONE);
    }
    pthread_mutex_unlock(&g_pl);
    unplace_all(&v);
    // the lines of the holes made (outside the table's lock). Under a pool that is still live the game gave back memory its pool still names: the segment stays until the pool is finalized (counted); with no live
    // pool there it is the range of a finalized pool that a joined segment still held, or of a pool being finalized right now
    for (int i = 0; i < npart; i++) {
        uint64_t pm = 0; uint64_t psz = 0;
        int live = part[i].whole ? pn_mem_pool_over(part[i].slo, part[i].shi, &pm, &psz) : pn_mem_pool_over(part[i].lo, part[i].hi, &pm, &psz);
        if (pn_mem_format_release_hole(live != 0, part[i].whole != 0, lo, hi - lo, pm, psz, part[i].lo, part[i].hi - part[i].lo, part[i].slo, part[i].shi - part[i].slo, nholes, hbytes, t_msg, sizeof t_msg))
            VLOG("%s", t_msg);
    }
    if (again) return vka_mem_release(lo, hi);
    lazy_release_note(lo, hi);   // pools not placed yet over the range: their storage leaves the guest too
    pn_mem_bounds_remove_range((uint64_t)lo, (uint64_t)hi);   // strict leaf lock: all host locks released
    return taken;
}
enum { NLC = 1024 };   // direct-mapped by 64 KiB block of the address: the level's ~8,000 draws read buffers in ~1,000 segments
typedef struct { uint64_t gen; unsigned last; seg_t s[NLC]; uintptr_t ng[NLC][2]; } lcache;
_Static_assert(NLC == 1 << (64 - 54), "lookup hashes into the top 10 bits");
static __thread lcache *t_lc;   // goes to the next new thread when this one ends (crates/rt-memory thread_blocks.rs)
static lcache g_rlc;   // The first recording thread avoids dynamic TLS resolution (DM_VK_LC_GLOBAL=0 uses TLS for all).
void vka_mem_rec_thread(void) {
    void *tp = __builtin_thread_pointer(), *none = NULL;
    if (!atomic_load_explicit(&g_rlc_tp, memory_order_relaxed) && MEM_CFG_BOOL(mem.lc_global, 1)) atomic_compare_exchange_strong(&g_rlc_tp, &none, tp);
}
// After seedds, nup2android cd9a698 (MIT). Keep the lock and search outside the hit path.
static __attribute__((noinline)) const seg_t *lookup_miss(uintptr_t a, seg_t *tmp, lcache *c, unsigned li) {
    if (pthread_rwlock_tryrdlock(&g_rw)) {   // contended: a table edit holds it
        uint64_t t0 = mono_ns(); pthread_rwlock_rdlock(&g_rw);
        atomic_fetch_add_explicit(c == &g_rlc ? &g_lkw_rec_ns : &g_lkw_oth_ns, mono_ns() - t0, memory_order_relaxed);
    }
    uint64_t gen = atomic_load_explicit(&g_sg_gen, memory_order_relaxed);
    if (c && c->gen != gen) { memset(c, 0, sizeof *c); c->gen = gen; }
    PnMemGsAnswer g;   // The guest map returns only the part around a without holes, or the gap containing a.
    uint32_t k = pn_mem_gs_lookup(atomic_load_explicit(&g_nhole, memory_order_relaxed) ? g_hole : NULL, a, &g);
    if (k == PN_MEM_GS_PART) {
        *tmp = (seg_t){.lo = (uintptr_t)g.lo, .hi = (uintptr_t)g.hi, .mem = (VkDeviceMemory)(uintptr_t)g.mem, .buf = (VkBuffer)(uintptr_t)g.buf,
                       .bda = g.bda, .boff = g.boff, .shadow = (uint8_t *)(uintptr_t)g.shadow};
        if (c) {
            c->s[li] = *tmp;
            c->last = li;
        }
    } else if (k == PN_MEM_GS_GAP && c) {   // in no segment: the gap from the segment before a to the one after it
        c->ng[li][0] = (uintptr_t)g.lo; c->ng[li][1] = (uintptr_t)g.hi;
    }
    pthread_rwlock_unlock(&g_rw);
    return k == PN_MEM_GS_PART ? tmp : NULL;
}
static inline const seg_t *lookup(uintptr_t a, seg_t *tmp) {
    lcache *c = on_replay_thread() ? &g_rlc : t_lc;
    if (!c) c = pn_mem_thread_block((void **)&t_lc, sizeof *c);
    unsigned li = (unsigned)((uint64_t)(a >> 16) * 0x9E3779B97F4A7C15ull >> 54);
    if (c && c->gen == atomic_load_explicit(&g_sg_gen, memory_order_acquire)) {
        const seg_t *e = &c->s[li];
        if (a >= e->lo && a < e->hi) return e;
        if (a >= c->ng[li][0] && a < c->ng[li][1]) return NULL;
        e = &c->s[c->last];   // adjacent blocks in the same hole-free part
        if (a >= e->lo && a < e->hi) return e;
    }
    return lookup_miss(a, tmp, c, li);
}
int vka_addr(uint64_t addr, uint64_t len, VkBuffer *buf, VkDeviceSize *off, VkDeviceAddress *bda) {
    if (buf) MEM_LOOKED(addr, len);
    seg_t tmp; const seg_t *g = lookup((uintptr_t)addr, &tmp);
    if (!g || len > g->hi - addr) return 0;
    if (buf) { *buf = g->buf; if (g->shadow) vka_shadow_note_read(addr, len); }
    if (off) *off = addr - g->lo + g->boff;
    if (bda) *bda = g->bda ? g->bda + (addr - g->lo) : 0;
    return 1;
}
// Diagnostics (DM_VK_NANSCAN): the segment holding addr and its neighbours
void vka_mem_describe(uint64_t addr, char *out, size_t n) {
    PnMemDescSeg segs[3]; size_t cnt = 0; int hit = -1;
    pthread_rwlock_rdlock(&g_rw);
    int i = sg_find((uintptr_t)addr), nsg = g_nsg;
    for (int k = i - 1; k <= i + 1; k++) if (k >= 0 && k < nsg) {
        if (k == i) hit = (int)cnt;
        segs[cnt++] = (PnMemDescSeg){g_sg[k].lo, g_sg[k].hi, g_sg[k].refs, (uint64_t)(uintptr_t)g_sg[k].mem};
    }
    pthread_rwlock_unlock(&g_rw);
    pn_mem_format_describe(nsg, hit, segs, cnt, out, n);
}
uint64_t vka_addr_run(uint64_t addr, uint64_t len, VkBuffer *buf, VkDeviceSize *off) {
    MEM_LOOKED(addr, len);
    seg_t tmp; const seg_t *g = lookup((uintptr_t)addr, &tmp); uint64_t n = 0;
    if (g) { n = g->hi - addr; if (n > len) n = len; *buf = g->buf; *off = addr - g->lo + g->boff; if (g->shadow) vka_shadow_note_read(addr, n); }   // PEANUTS: boff
    return n;
}
// GPU bindings resolve NVN virtual pools, queue targeted cross-pool segment joins, and support CPU reads through virtual-pool mappings
static void rjoin_queue(uintptr_t a, uintptr_t e, const char *why);
uint64_t nvn_sparse_run(uint64_t addr, uint64_t len, uint64_t *physical);
static void rjoin_contig(uintptr_t addr, uint64_t len, uint64_t run, const char *why) {
    seg_t tmp;
    if (run && run < len && addr <= UINTPTR_MAX - len && lookup(addr + run, &tmp))
        rjoin_queue(addr, addr + len, why);
}
static bool has_lazy_pools(void);
void vka_mem_buf_join(uint64_t addr, uint64_t len) {
    seg_t tmp;
    const seg_t *g = len ? lookup((uintptr_t)addr, &tmp) : NULL;
    if (!g) return;
    uint64_t run = g->hi - addr;
    if (!run || run >= len || addr > UINTPTR_MAX - len) return;
    uintptr_t tail_lo = (uintptr_t)(addr + run);
    uintptr_t tail_hi = (uintptr_t)(addr + len);
    bool next_placed = lookup(tail_lo, &tmp) != NULL;
    bool hole_over = !next_placed && atomic_load_explicit(&g_nhole, memory_order_relaxed) != 0;
    if (hole_over) {
        pthread_rwlock_rdlock(&g_rw);
        hole_over = pn_mem_holes_over(g_hole, tail_lo, tail_hi);
        pthread_rwlock_unlock(&g_rw);
    }
    bool has_lazy = has_lazy_pools();
    bool pool_over = !next_placed && (hole_over || has_lazy) && pn_mem_pool_over(tail_lo, tail_hi, NULL, NULL);
    enum PnBufTailAction act = pn_mem_buf_tail_action(addr, len, run, next_placed, hole_over, pool_over, has_lazy);
    if (act == PnBufTailAction_PlacePool) {
        gpb_pool_need((const void *)tail_lo, tail_hi - tail_lo, "a storage buffer across a pool boundary");
        if (lookup(tail_lo, &tmp)) rjoin_queue((uintptr_t)addr, tail_hi, "non-virtual buffer across segments");
    } else if (act == PnBufTailAction_CompactHole && !pn_mem_pend_busy(tail_lo, tail_hi)) {
        pthread_mutex_lock(&g_pl);
        int k = sg_find(tail_lo);
        if (k >= 0 && tail_lo < g_sg[k].hi) compact(g_sg[k].lo, g_sg[k].hi);
        pthread_mutex_unlock(&g_pl);
        if (lookup(tail_lo, &tmp)) rjoin_queue((uintptr_t)addr, tail_hi, "non-virtual buffer across segments");
    } else if (act == PnBufTailAction_QueueJoin) {
        rjoin_queue((uintptr_t)addr, tail_hi, "non-virtual buffer across segments");
    }
}
static uint64_t gpu_addr_run(uint64_t addr, uint64_t len, VkBuffer *buf, VkDeviceSize *off) {
    uint64_t run = vka_addr_run(addr, len, buf, off);
    if (run || !len) {
        if (len < V.sb_range && len <= (1ull << 24))
            rjoin_contig((uintptr_t)addr, len, run, "non-virtual buffer across segments");
        return run;
    }
    uint64_t physical = 0;
    uint64_t mapped = nvn_sparse_run(addr, len, &physical);
    if (!mapped) return 0;
    // placement only when a piece is not placed yet: a range over several placed buffers otherwise takes pool_need's locked scan on every lookup (DOOM Eternal's job threads, ~36k a second)
    run = vka_addr_run(physical, mapped, buf, off);
    uint64_t cov = run;
    for (VkBuffer cb; cov && cov < mapped;) {
        VkDeviceSize co;
        uint64_t r = vka_addr_run(physical + cov, mapped - cov, &cb, &co);
        if (!r) break;
        cov += r;
    }
    if (cov < mapped) {
        gpb_pool_need((const void *)(uintptr_t)physical, mapped, "a buffer in an NVN virtual pool");
        run = vka_addr_run(physical, mapped, buf, off);
    }
    rjoin_contig((uintptr_t)physical, mapped, run, "virtual pool buffer");
    static _Atomic int logged;
    if (!atomic_exchange(&logged, 1)) VLOG("virtual pool buffer %#llx resolves to %#llx (%llu of %llu bytes placed)",
                                           (unsigned long long)addr, (unsigned long long)physical, (unsigned long long)run, (unsigned long long)mapped);
    return run;
}
static struct gar_ent { uint64_t addr, len, sg, vp, run; VkBuffer buf; VkDeviceSize off; } g_gar[512];
uint64_t vka_gpu_addr_run(uint64_t addr, uint64_t len, VkBuffer *buf, VkDeviceSize *off) {
    MEM_LOOKED(addr, len);
    if (!vka_shadow_on() && !pn_mem_vp_maybe_contains(addr, len)) {
        uint64_t r = vka_addr_run(addr, len, buf, off);
        if (r == len || (len >= V.sb_range && r > 0)) return r;
    }
    if (!len || __builtin_thread_pointer() != atomic_load_explicit(&g_rlc_tp, memory_order_relaxed) || !MEM_LIVE_BOOL(gar_memo, 1)) return gpu_addr_run(addr, len, buf, off);
    uint64_t sg = atomic_load_explicit(&g_sg_gen, memory_order_acquire), vp = nvn_sparse_gen();
    struct gar_ent *e = &g_gar[(addr ^ (len << 32 | len >> 32)) * 0x9E3779B97F4A7C15ull >> 55];
    if (e->addr == addr && e->len == len && e->sg == sg && e->vp == vp) { *buf = e->buf; *off = e->off; return e->run; }
    uint64_t run = gpu_addr_run(addr, len, buf, off);
    if (run) *e = (struct gar_ent){addr, len, sg, vp, run, *buf, *off};
    return run;
}
static uint32_t ub_segment(uint64_t addr, PnMemGsAnswer *answer) {
    pthread_rwlock_rdlock(&g_rw);
    uint32_t kind = pn_mem_gs_lookup(atomic_load_explicit(&g_nhole, memory_order_relaxed) ? g_hole : NULL, addr, answer);
    pthread_rwlock_unlock(&g_rw);
    return kind;
}
uint64_t vka_ubo_addr_run(int st, int reg, uint64_t addr, uint64_t len, VkBuffer *buf, VkDeviceSize *off) {
    if (reg < 0 || !len || !MEM_LIVE_BOOL(ub_slot_memo, 0) || !MEM_LIVE_BOOL(gar_memo, 1) || !on_replay_thread() || vka_shadow_on()) return vka_gpu_addr_run(addr, len, buf, off);
    vka_gmem_gen_t gen = vka_gmem_gen();
    uint64_t b;
    if (pn_vkb_ubo_slot_find(st, reg, addr, len, gen.seg, gen.sparse, &b, off)) {
        MEM_LOOKED(addr, len);
        *buf = (VkBuffer)(uintptr_t)b;
        return len;
    }
    uint64_t run = vka_gpu_addr_run(addr, len, buf, off);
    if (run == len && vka_gmem_gen_eq(gen, vka_gmem_gen()))
        pn_vkb_ubo_remember(st, reg, addr, len, (uintptr_t)*buf, *off, gen.seg, gen.sparse, ub_segment, nvn_sparse_run);
    return run;
}
static void win_generations(uint64_t *segments, uint64_t *pools) {
    vka_gmem_gen_t g = vka_gmem_gen();
    *segments = g.seg; *pools = g.sparse;
}
static bool win_placed(uint64_t addr, PnVkbPlaced *out) {
    seg_t tmp; const seg_t *g = lookup((uintptr_t)addr, &tmp);
    if (!g) return false;
    *out = (PnVkbPlaced){(uint64_t)(uintptr_t)g->mem, (uint64_t)(uintptr_t)g->buf, addr - g->lo + g->boff, g->hi - g->lo + g->boff, g->shadow != NULL};
    return true;
}
static bool win_in_one(uint64_t addr, uint64_t len) { return vka_addr(addr, len, NULL, NULL, NULL); }
static bool vw_sparse_ok(void) {
    static int sparse = -1;
    if (sparse < 0)
        sparse = V.sparse_buf && MEM_CFG_BOOL(mem.vwin, 1) && vks_timeline();
    return sparse && V.fd_alias == 0 && !vka_shadow_on();
}
static void *win_batch_begin(void) {
    vka_enc_sync();
    return vka_scr_up ? NULL : vka_up_begin();
}
static uint32_t win_guest_type(void) { return V.guest_type; }
static const PnVkbMemHost g_win_host = {
    .generations = win_generations, .placed = win_placed, .in_one = win_in_one, .pool_run = nvn_sparse_run, .need = gpb_pool_need, .reads = vka_shadow_note_read,
    .sparse_bind = (int (*)(uint64_t, uint64_t, uint64_t, uint64_t, uint64_t))vks_buf_bind, .sparse_ok = vw_sparse_ok, .batch_begin = win_batch_begin, .batch_end = vka_up_end,
    .hung = vka_hung, .on_replay_thread = on_replay_thread, .strategy = mem_strategy_kind, .ram_tier = mem_ram_tier, .guest_type = win_guest_type,
};
int vka_vwin_any_dirty(void) { return pn_vkb_win_any_dirty(); }
void pn_mem_vw_invalidate_gathered(void) { pn_vkb_win_outdated(); }
void vka_vwin_flush_dirty(VkCommandBuffer cb) { pn_vkb_win_flush(&g_win_host, cb); }
int vka_vwin_prep(VkCommandBuffer cb, uint64_t addr, uint64_t len, int is_rw, int *need_gather) {
    int need = pn_vkb_win_prepare(&g_win_host, cb, addr, len, is_rw != 0);
    if (need_gather) *need_gather = need;
    return need;
}
// [addr, addr + len) of a virtual pool as one range of a window's buffer (*buf at *off), len bytes of it; 0: not possible (the caller keeps what vka_gpu_addr_run gave)
uint64_t vka_vwin_run(uint64_t addr, uint64_t len, int is_rw, VkBuffer *buf, VkDeviceSize *off) {
    return pn_vkb_win_run(&g_win_host, addr, len, is_rw != 0, (uint64_t *)buf, off);
}
static void mem_log(int lvl, const char *s) {
    if (lvl == 1) VLOG("%s", s);
    else if (lvl == 2) VRED("%s", s);
}
int plat_mem_read(uint64_t addr, void *buf, size_t len);
static bool cpu_read_placed(void *ctx, uint64_t a, uint64_t len) { (void)ctx; return vka_addr(a, len, NULL, NULL, NULL) != 0; }
static uint64_t cpu_read_sparse(void *ctx, uint64_t a, uint64_t len, uint64_t *phys) { (void)ctx; return nvn_sparse_run(a, len, phys); }
static int cpu_read_plat(void *ctx, uint64_t phys, uint8_t *dst, size_t len) { (void)ctx; return plat_mem_read(phys, dst, len); }
static bool cpu_read_unmapped(void *ctx, uint64_t phys, uint64_t len) { (void)ctx; return dm_guest_unmapped((uintptr_t)phys, len) != 0; }
int vka_cpu_read_gpu(uint64_t addr, uint64_t n, void *out) {
    return pn_mem_cpu_read_gpu(addr, n, out, cpu_read_placed, cpu_read_sparse, cpu_read_plat, cpu_read_unmapped, NULL) ? 1 : 0;
}

// Raw global memory's sink (dmsh_abi.h DMSH_GMEM_MAP_*, entry 0's words 6 and 7; vk_android_spv.py gmem_sink): the device address of a buffer of its own that the library's
// branchless helpers load from and store to when an address lies in no pool, so such an access touches no guest memory (the translator's helpers skipped it in a branch).
// The buffer is 16 KiB, the sink the 8 KiB-aligned address in it. Made once; 0 without buffer device addresses or when it could not be made (logged)
uint64_t vka_mem_sink(void) {
    static uint64_t bda; static int tried;
    if (tried || !V.bda) return bda;
    tried = 1;
    const PnVkbSegDevice d = seg_dev();
    bda = pn_mem_gmem_sink_at(pn_vkb_seg_sink(&d, 2 * PN_MEM_GMEM_SINK_ALIGN));   // 8 KiB aligned inside the buffer: its low word never reads as a hint (crates/rt-memory/src/gmem_table.rs)
    return bda;   // (kept for the process's life)
}

// The placed segments in address order (raw global memory's table, vka_draw.c gmem_map): at most max, the count returned
// The list changes only with the segment table (holes included: g_sg_gen) or the virtual pools' maps (nvn_sparse_gen), and the draws and the write logs ask for it several
// times a frame: the last answer is kept per generation pair and max. The generations are read before the walk, so a change during it leaves a stale key and the next call walks again
static int chunks_walk(uint64_t *lo, uint64_t *hi, uint64_t *bda, int max);
int vka_mem_chunks(uint64_t *lo, uint64_t *hi, uint64_t *bda, int max) {
    static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
    static struct { uint64_t sg, sp, *v; size_t cap; int max, n; } c = {.max = -1};
    uint64_t sg = atomic_load_explicit(&g_sg_gen, memory_order_acquire), sp = nvn_sparse_gen();
    pthread_mutex_lock(&mu);
    int n;
    if (c.max == max && c.sg == sg && c.sp == sp) {
        n = c.n; size_t k = n > 0 ? (size_t)n : 0;
        if (k) { memcpy(lo, c.v, k * sizeof *lo); memcpy(hi, c.v + k, k * sizeof *hi); memcpy(bda, c.v + 2 * k, k * sizeof *bda); }
    } else {
        n = chunks_walk(lo, hi, bda, max); size_t k = n > 0 ? (size_t)n : 0;
        if (3 * k > c.cap) { uint64_t *v = realloc(c.v, 3 * k * sizeof *v); if (v) { c.v = v; c.cap = 3 * k; } }
        if (3 * k <= c.cap) {
            if (k) { memcpy(c.v, lo, k * sizeof *lo); memcpy(c.v + k, hi, k * sizeof *hi); memcpy(c.v + 2 * k, bda, k * sizeof *bda); }
            c.sg = sg; c.sp = sp; c.max = max; c.n = n;
        } else c.max = -1;   // (no memory for the copy: the next call walks again)
    }
    pthread_mutex_unlock(&mu);
    return n;
}
static int chunks_walk(uint64_t *lo, uint64_t *hi, uint64_t *bda, int max) {
    int vcap = (max > 0 && nvn_sparse_has()) ? (max > 4096 ? 4096 : max) : 0;
    uint64_t *vbuf = vcap > 0 ? malloc((size_t)vcap * 3 * sizeof(uint64_t)) : NULL;
    int nvr = vbuf ? nvn_sparse_runs(vbuf, vbuf + vcap, vbuf + 2 * vcap, vcap) : 0;
    PnChunksExport info = {0};
    pthread_rwlock_rdlock(&g_rw);
    int has_holes = atomic_load_explicit(&g_nhole, memory_order_relaxed) != 0;
    int n = pn_mem_gs_export_chunks(has_holes ? g_hole : NULL,
                                    vbuf, vbuf ? vbuf + vcap : NULL, vbuf ? vbuf + 2 * vcap : NULL, nvr,
                                    lo, hi, bda, max, &info);
    pthread_rwlock_unlock(&g_rw);
    free(vbuf);
    if (info.n_virt > 0) {
        static _Atomic int vlogged;
        if (!atomic_exchange(&vlogged, 1))
            VLOG("gmem virtual pools: %d placed runs (%.1f MiB) merged into gmem_map (%d direct)", info.n_virt, info.virt_bytes / (1024.0 * 1024.0), info.n_direct);
    }
    if (info.truncated || (vcap && nvr == vcap))
        VRED_ONCE("more than %d placed segments or %d virtual-pool runs (at most 4096): raw global memory sees the first %d segments and %d runs", max, vcap, n, nvr);
    if (n > 0 && vka_shadow_on()) vka_shadow_note_read_all();
    return n;
}

// ---------- Pools ----------
// Pools stay anonymous until first GPU address lookup (gpb_pool_need); large pools (>= part_min) are placed in 16 MiB granules and joined on demand (see peanuts-docs/reference/memory.md).
typedef struct { uintptr_t mem; uint64_t size; seglist segs; int lazy, part, told; uint64_t id, pbytes; uint32_t nparts, nspan; uint64_t *gmap; seglist *held; int waits; uint64_t born; } pool_ent;   // gmap: a pool placed by parts, one bit a granule placed (under g_pmu)   // lazy: 1 not (wholly) placed yet, 2 being placed (gpb_pool_need); part: placed by parts (pbytes placed so far, in nparts placements); born: the last fence when it was made; waits: it found no memory in that round (-1: in none), and only pools_late tries again; id: unique (two pools may share a start); held: its segments while it is being placed; told: the replay thread was told that what lingers under it is placed
static pool_ent *g_pool; static int g_npool, g_poolcap;
static pthread_mutex_t g_pmu = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t g_lzcv = PTHREAD_COND_INITIALIZER;   // g_lzcv: a placement by gpb_pool_need ended
static _Atomic int g_nlazy; static uint64_t g_lazy_bytes, g_pool_id;   // pools not (wholly) placed yet and their bytes not placed (g_lazy_bytes, g_pool_id under g_pmu)
static _Atomic uint64_t g_lzgen = 1;   // bumped when a pool not placed yet comes (gpb_pool_add): gpb_pool_need's per-thread record of ranges with nothing left to place holds while it stands
static bool has_lazy_pools(void) { return atomic_load_explicit(&g_nlazy, memory_order_relaxed) != 0; }
// The default is 1024
static uint64_t part_min(void) {
    static int64_t v = -1;
    if (v < 0) {
        uint32_t cfg_mb = (uint32_t)MEM_CFG_I64(mem.place_part_mb, 1024);
        v = (int64_t)pn_mem_pool_part_min(cfg_mb, cfg_mb != 1024, mem_ram_tier());
        if (!v) VLOG("DM_VK_PLACE_PART_MB=0: every memory pool is placed whole");
    }
    return (uint64_t)v;
}
static uint64_t part_gran(void) {
    static int64_t v = -1;
    if (v < 0) { v = (int64_t)16 << 20; uintptr_t al = pg_align(); v = (v + (int64_t)al - 1) & ~(int64_t)(al - 1); }
    return (uint64_t)v;
}
static int can_place(uint64_t size) { return size && vka_ok() && placed_on() && (V.placed || V.fd_alias || vka_shadow_on() || pn_mem_gident_active()); }
// Deferred pool materialization policy helpers (crates/rt-memory pool_policy.rs).
static uint64_t mem_total_mb_cached(void) { return pn_mem_total_mb_cached(); }
static enum PnRamTier mem_ram_tier(void) {
    return pn_mem_pool_ram_tier(mem_total_mb_cached());
}
static enum PnMemChoice mem_strategy_kind(void) {
    if (vka_shadow_on()) return PnMemChoice_ShadowBufferPool;
    if (V.fd_alias) return V.fd_ahb ? PnMemChoice_AhbAlias : PnMemChoice_ExportedAlias;
    return PnMemChoice_PlacedMap;
}
static struct PnPoolPolicyCfg mem_pool_policy_cfg(void) {
    return (struct PnPoolPolicyCfg){
        .strategy = mem_strategy_kind(),
        .ram_tier = mem_ram_tier(),
        .gmem_active = pn_mem_pool_gmem_active(),
        .defer_ordinary = true,
        .gate_tex_on_gmem = true,
        .part_min_bytes = part_min(),
        .part_gran_bytes = part_gran(),
    };
}
// Deferred texture-address coalescing queue lives in crates/rt-memory (tex_defer.rs).
static void tex_defer_drain(void) {
    struct PnTexDeferRange local[PN_MEM_TEX_DEFER_CAP]; size_t n;
    while ((n = pn_mem_tex_defer_drain(local, PN_MEM_TEX_DEFER_CAP)) > 0)
        for (size_t i = 0; i < n; i++) gpb_pool_need((const void *)(uintptr_t)local[i].lo, local[i].hi - local[i].lo, "a deferred texture's address (gmem_map active)"); }
void vka_mem_tex_pool_defer_note(uint64_t addr, uint64_t size) {
    if (!addr) return;
    uint64_t len = size ? size : 1, hi = len > UINT64_MAX - addr ? UINT64_MAX : addr + len; int active = pn_mem_pool_gmem_active();
    if (active || !pn_mem_tex_defer_push(addr, hi)) { gpb_pool_need((const void *)(uintptr_t)addr, hi - addr, active ? "a texture's address (gmem_map active)" : "a deferred texture's address (overflow)"); return; }
    if (pn_mem_pool_gmem_active()) tex_defer_drain(); }
void vka_mem_set_gmem_active(int active) {
    if (active) {
        int first = pn_mem_pool_mark_gmem_active();
        if (first) {
            VLOG("pool policy: gmem_map became active; addressed texture-only pools may now materialize");
        }
        if (first || pn_mem_tex_defer_any()) {
            tex_defer_drain();
        }
    } else {
        pn_mem_pool_set_gmem_active(false);
    }
}
int vka_mem_gmem_active(void) { return pn_mem_pool_gmem_active() ? 1 : 0; }
int vka_mem_tex_pool_deferred(uint64_t size) {
    struct PnPoolPolicyCfg pc = mem_pool_policy_cfg();
    struct PnPoolPlan pp = pn_mem_pool_decide_init(PnPoolKind_TextureOnly, size, &pc);
    return pp.stay_staging ? 1 : 0;
}
// Tier-1 leaf-locked buffer bounds table wrappers (crates/rt-memory bounds.rs). Never call while holding g_pl, g_rw, or g_pmu.
int vka_mem_bounds_insert(uint64_t handle, uint64_t addr, uint64_t len, uint64_t pool_base) {
    uint64_t gen = atomic_load_explicit(&g_lzgen, memory_order_relaxed);
    return pn_mem_bounds_insert(handle, addr, len, pool_base, gen) ? 1 : 0;
}
int vka_mem_bounds_remove(uint64_t handle) {
    return pn_mem_bounds_remove(handle) ? 1 : 0;
}
size_t vka_mem_bounds_remove_range(uint64_t lo, uint64_t hi) {
    return pn_mem_bounds_remove_range(lo, hi);
}
// Place [mem, mem+size) (page aligned out): its segments into *l (which may list some already: they take no second reference). Caller holds g_pl. *lg: the placed total
// crossed a 256 MiB step since the last line (*tot). *mine: the bytes this call placed
static int place_pool(uintptr_t mem, uint64_t size, seglist *l, int *lg, uint64_t *tot, uint64_t *mine_out) {
    uintptr_t al = pg_align(), lo = mem & ~(al - 1), hi = (mem + size + al - 1) & ~(al - 1);
    // The placement's own time and bytes: from here (not the wait for another placement), less the time cover waited for give-backs (pend_wait, which lets other
    // placements run: their bytes are theirs)
    uint64_t b0 = t_place_bytes, tw = mono_ns(); t_pend_ns = 0;
    int placed = cover(lo, hi, l); *tot = g_placed_bytes;
    uint64_t mine = t_place_bytes - b0, waitns = t_pend_ns;
    if (*tot >= g_placed_logged + (256ull << 20) || *tot + (256ull << 20) <= g_placed_logged) { g_placed_logged = *tot; *lg = 1; }
    if (mine) { atomic_fetch_add(&g_place_bytes, mine); atomic_fetch_add(&g_place_n, 1); }
    atomic_fetch_add(&g_place_ns, mono_ns() - tw - waitns);
    if (mine_out) *mine_out = mine;
    return placed;
}
static void placed_line(uint64_t tot) {
    pthread_mutex_lock(&g_pmu);
    int n = g_npool, nl = atomic_load(&g_nlazy), np = 0; uint64_t lb = g_lazy_bytes;
    for (int i = 0; i < g_npool; i++) if (g_pool[i].lazy && g_pool[i].pbytes) np++;
    pthread_mutex_unlock(&g_pmu);
    pn_mem_format_placed_line(tot, n - nl, np, nl, lb, t_msg, sizeof t_msg);
    VLOG("%s", t_msg);
}
static void maps_start(void);
void gpb_pool_add(const void *mem, uint64_t size) {
    vka_init(); swap_hooks(); maps_start();
    gb_make();   // (before any lock)
    int placed = 0, lazy = 0, part = 0; uint64_t t0 = mono_ns(); seglist l = {0};
    if (can_place(size)) {
        struct PnPoolPolicyCfg pc = mem_pool_policy_cfg();
        struct PnPoolPlan pp = pn_mem_pool_decide_init(PnPoolKind_Ordinary, size, &pc);
        lazy = !pp.should_materialize;
        part = pp.use_parts && pn_mem_pool_by_parts(size, part_min(), part_gran());
    }
    else placed = vka_addr((uintptr_t)mem, size, NULL, NULL, NULL);   // the selftest's mapped allocation
    pthread_mutex_lock(&g_pmu);
    if (g_npool == g_poolcap) {
        int c = g_poolcap ? g_poolcap * 2 : 64; pool_ent *t = realloc(g_pool, (size_t)c * sizeof *t);
        if (!t) { pthread_mutex_unlock(&g_pmu); VRED("memory pool %p+%#llx: no memory to note it: the GPU does not see it", mem, (unsigned long long)size); return; }
        g_pool = t; g_poolcap = c;
    }
    pn_mem_pool_came(g_npool, (uintptr_t)mem, size);
    g_pool[g_npool++] = (pool_ent){(uintptr_t)mem, size, l, lazy, part, 0, ++g_pool_id, 0, 0, 0, part ? calloc((size_t)(size / part_gran() / 64 + 1), 8) : NULL};
    g_pool[g_npool - 1].born = vka_fence_last();
    if (lazy) { atomic_fetch_add(&g_nlazy, 1); g_lazy_bytes += size; atomic_fetch_add(&g_lzgen, 1); }
    static int nlog; int first = nlog++ < 8;
    pthread_mutex_unlock(&g_pmu);
    if (lazy) {
        static _Atomic int once, oncep;
        if (!atomic_exchange(&once, 1)) VLOG("memory pool %p+%#llx: placed when the GPU is first given an address in it", mem, (unsigned long long)size);
        if (part && !atomic_exchange(&oncep, 1)) VLOG("memory pool %p+%#llx: placed by parts of %llu MiB, those the GPU is given an address in (pools of %llu MiB and more; DM_VK_PLACE_PART_MB)",
                                                      mem, (unsigned long long)size, (unsigned long long)(part_gran() >> 20), (unsigned long long)(part_min() >> 20));
        return;
    }
    VkDeviceAddress bda = 0; vka_addr((uintptr_t)mem, 1, NULL, NULL, &bda);
    if (!placed) { static _Atomic int nred; if (size && atomic_fetch_add(&nred, 1) < 8) VRED("memory pool %p+%#llx is not in placed memory: the GPU does not see it", mem, (unsigned long long)size); }
    else if (first) VLOG("memory pool %p+%#llx placed at device address %#llx (%.1f ms)", mem, (unsigned long long)size, (unsigned long long)bda, (mono_ns() - t0) / 1e6);
}
// Places any deferred pools/granules overlapping [addr, addr+len) and waits for completion.
// Negative lookup cache (direct-mapped by 4 KiB page hash, invalidated on g_lzgen) skips repeated pool scans.
enum { NNEG = 1024, NDONE = 8 };
_Static_assert(NNEG == 1 << (64 - 54), "pool_need hashes into the top 10 bits");
// [a, e) of pool p (placed by parts) lies in granules all placed already: nothing to place, and no wait for a placement of another part (caller holds g_pmu)
static int parts_placed(const pool_ent *p, uintptr_t a, uintptr_t e) { return pn_mem_parts_placed(p->gmap, p->mem, p->size, part_gran(), a, e); }
// Joining parts: ranges queued in crates/rt-memory (join_queue.rs).
static int64_t join_mode(void) {
    char e[32] = "";
    int set = 0;
#if defined(PN_HAS_RT_CONFIG) && PN_HAS_RT_CONFIG
    set = vka_rt_live_str(PnConfigStrId_PlaceJoinMb, e, sizeof e) > 0 && e[0];
#endif
    return pn_mem_join_mode(set, set ? strtod(e, NULL) : 0);
}
static PnJoinCap join_cap_now(void) { static const PnJoinHost host = {join_mode, vka_tex_join_mem, mem_ram_tier}; return pn_mem_join_cap_now(&host); }
static uint64_t join_cap(void) { return join_cap_now().cap; }
static int join_queue(uint64_t id, uintptr_t a, uintptr_t e, const char *why) { return pn_mem_joinq_push(id, a, e, why, join_cap()); }
// targeted cross-pool segment joins for virtual-pool buffers spanning contiguous physical pools (with gen-keyed refusal cache)
_Static_assert(sizeof(uintptr_t) == 8 && offsetof(seg_t, lo) == 0 && offsetof(seg_t, hi) == 8, "PnSegTable: a segment's bounds are two uint64_t");
static PnSegTable sg_table(void) { return (PnSegTable){g_sg, sizeof *g_sg, offsetof(seg_t, fd_alias), offsetof(seg_t, refs), offsetof(seg_t, shadow), g_nsg}; }
static PnJoinRefusals g_rjoin_neg;
static int joinq_pool_state(void *ctx, uint64_t id) {
    (void)ctx;
    for (int i = 0; i < g_npool; i++) if (g_pool[i].id == id) return g_pool[i].lazy;
    return -1;
}
static int joinq_pool_find(void *ctx, uint64_t id, int *idx) {
    (void)ctx;
    for (int i = 0; i < g_npool; i++) if (g_pool[i].id == id) { *idx = i; return g_pool[i].lazy; }
    return -1;
}
static void rjoin_queue(uintptr_t a, uintptr_t e, const char *why) {
    PnJoinCap jm = join_cap_now();
    uint64_t cap = jm.cap;
    if (!cap || e <= a || e - a > cap || (V.max_alloc && e - a > V.max_alloc)) return;
    uint64_t gen = atomic_load_explicit(&g_sg_gen, memory_order_acquire);
    pthread_mutex_lock(&g_pmu);
    int skip = pn_mem_rjoinq_covered(a, e) || pn_mem_join_refused(&g_rjoin_neg, gen, a, e);
    pthread_mutex_unlock(&g_pmu);
    if (skip) return;
    pthread_rwlock_rdlock(&g_rw);
    gen = atomic_load_explicit(&g_sg_gen, memory_order_relaxed);
    int k0 = 0, k1 = 0, plan = pn_mem_seg_join_plan(sg_table(), a, e, cap, V.max_alloc, &k0, &k1);
    for (int k = k0; plan > 0 && k <= k1; k++) if (!g_sg[k].refs) { plan = 0; break; }
    pthread_rwlock_unlock(&g_rw);
    if (plan == 0) return;   // already in one segment
    if (plan < 0) {
        pthread_mutex_lock(&g_pmu);
        pn_mem_join_refuse(&g_rjoin_neg, gen, a, e);
        pthread_mutex_unlock(&g_pmu);
        static _Atomic int nref;
        if (atomic_fetch_add(&nref, 1) < 8)
            VRED("virtual pool range %#lx+%#lx (%s): cross-pool join refused (%s)", (unsigned long)a, (unsigned long)(e - a), why, pn_mem_rjoin_reason(plan, jm.measured, jm.pressed, jm.cap));
        return;
    }
    pthread_mutex_lock(&g_pmu); pn_mem_rjoinq_push(a, e, why); pthread_mutex_unlock(&g_pmu);
}
static __thread PnPoolAsk t_neg[NNEG]; static __thread int t_round;   // t_round: in pools_late, which one
// [a, e) lies in parts of pool *p placed earlier (may span two segments): queue join without locks.
static void join_placed(const pool_ent *p, uintptr_t a, uintptr_t e, const char *why) {
    uintptr_t sa = a > p->mem ? a : p->mem, se = e < p->mem + p->size ? e : p->mem + p->size;
    if (se <= sa || vka_addr(sa, se - sa, NULL, NULL, NULL)) return;
    pthread_mutex_lock(&g_pmu); int q = join_queue(p->id, sa, se, why); pthread_mutex_unlock(&g_pmu);
    static _Atomic int n; int k = atomic_fetch_add(&n, 1);
    if (q && (k < 4 || !(k & 63))) VLOG("memory pool %#lx+%#llx (placed by parts): the GPU is given %#lx+%#lx (%s) across parts placed earlier: they are joined into one at the replay's next submission",
                                        (unsigned long)p->mem, (unsigned long long)p->size, (unsigned long)a, (unsigned long)(e - a), why);
    else if (!q && k < 8) VRED("memory pool %#lx+%#llx (placed by parts): the GPU is given %#lx+%#lx (%s) across parts placed earlier, which are not joined (%s): lookups over the whole range fail (draws that need it in one piece are skipped)",
                               (unsigned long)p->mem, (unsigned long long)p->size, (unsigned long)a, (unsigned long)(e - a), why, join_cap() ? "more than 32 joins waiting" : "DM_VK_PLACE_JOIN_MB=0");
}
// placed for the GPU, joined only for one that needs the range in one piece. A texture's own storage is never looked up in one piece (vka_tex.c reads it on the CPU through staging; raw global memory finds each address's segment on its own; a linear texture's write-back and a buffer texture ask for themselves, rt-nvn host/textures.rs), so its ask places the parts and queues no join: Kirby and the Forgotten Land's 1.4 GiB shader-code pool grew one segment to 352 MiB by joins for textures, each join longer than the last (17 to 84 ms of a frame), until one more was past DM_VK_PLACE_JOIN_MB and refused ([RED] … which are not joined). A command that names an address in the range still asks with join (gpb_pool_need), and joins its own range then
static void pool_need(const void *addr, uint64_t len, const char *why, int join);
void gpb_pool_need(const void *addr, uint64_t len, const char *why) { pool_need(addr, len, why, 1); }
void gpb_pool_place(const void *addr, uint64_t len, const char *why) { pool_need(addr, len, why, 0); }
// Whether a segment that only lingers lies in [a, e): it is no pool's, so the pool made over it has to take it. The replay thread does not: that can wait for the submission
// it is recording. Its pool is noted, and takes the segment when it would go (heir_takes)
static bool lingers(uintptr_t a, uintptr_t e) {
    if (!pn_mem_linger_over(a, e)) return false;
    if (!on_replay_thread()) return true;
    pthread_mutex_lock(&g_pmu);
    for (int i = 0; i < g_npool; i++) if (g_pool[i].lazy && g_pool[i].mem < e && a < g_pool[i].mem + g_pool[i].size) g_pool[i].told = 1;
    pthread_mutex_unlock(&g_pmu);
    return false;
}
static void pool_need(const void *addr, uint64_t len, const char *why, int join) {
    if (!atomic_load_explicit(&g_nlazy, memory_order_relaxed)) return;
    uintptr_t a = (uintptr_t)addr, e = a + (len ? len : 1);
    if (e < a) e = UINTPTR_MAX;
    if (!t_round && (len == UINT64_MAX || e - a > (1ull << 20))) {
        struct PnBoundHit bh;
        if (pn_mem_bounds_narrow((uint64_t)a, len, 0, &bh) && bh.lo <= (uint64_t)a && bh.hi > (uint64_t)a && (uintptr_t)bh.hi < e)
            e = (uintptr_t)bh.hi;   // strict leaf lock: narrow unknown or oversized ranges without widening
    }
    if (!t_round   // (a round is about what is not placed of a pool, and the scan below ends its wait)
        && !lingers(a, e) && vka_addr(a, e - a, NULL, NULL, NULL)) return;   // placed already (the common case: one lookup, cached per thread); a segment that only lingers is no pool's, so the pool made over it takes it below
    PnPoolAsk *ng = &t_neg[(uint64_t)(a >> 12) * 0x9E3779B97F4A7C15ull >> 54];   // (54: the top 10 bits, NNEG slots)
    uint64_t gen = atomic_load_explicit(&g_lzgen, memory_order_acquire);
    PnPoolAsk ask = {gen, a, e, join};
    if (!t_round
        && pn_mem_ask_answers(ng, &ask)) return;   // a record left by gpb_pool_place does not answer a joining ask
    uint64_t done[NDONE]; int ndone = 0;   // pools placed by parts this call has placed its part of (each is still not wholly placed: the scan skips it)
    for (;;) {
        pthread_mutex_lock(&g_pmu);
        int k = -1, busy = 0; pool_ent cp = {0};   // cp: a pool whose parts [a, e) lies in are all placed (one segment, or a join to queue)
        for (int i = 0; i < g_npool; i++) if (g_pool[i].lazy && g_pool[i].mem < e && a < g_pool[i].mem + (g_pool[i].size ? g_pool[i].size : 1)) {
            int skip = 0; for (int j = 0; j < ndone; j++) if (done[j] == g_pool[i].id) skip = 1;
            if (skip) continue;
            if (parts_placed(&g_pool[i], a, e)) { if (!cp.id && g_pool[i].lazy == 1) cp = g_pool[i]; continue; }
            if (g_pool[i].waits && (!t_round || g_pool[i].waits == t_round)) {   // once in a round; (one that is placed whole is asked for already)
                uint64_t lo = g_pool[i].mem, hi = lo + g_pool[i].size;
                if (!g_pool[i].part || pn_mem_pool_part(lo, hi - lo, a, e, part_gran(), &lo, &hi)) pn_mem_late_push(lo, hi, join, PnLateWhy_PoolWaits, g_pool[i].id);
                continue;
            }
            if (g_pool[i].lazy == 2) busy = 1; else { k = i; break; }
        }
        if (k < 0 && busy && on_replay_thread() && pn_mem_pend_busy(0, UINT64_MAX)) {   // (who places there may wait for a give-back, and that for the GPU: pend_wait)
            *ng = ask; pthread_mutex_unlock(&g_pmu);
            pn_mem_late_push(a, e, join, PnLateWhy_GiveBack, 0);
            return;
        }
        if (k < 0 && busy) { pthread_cond_wait(&g_lzcv, &g_pmu); pthread_mutex_unlock(&g_pmu); continue; }
        if (k < 0) { *ng = ask; pthread_mutex_unlock(&g_pmu); if (cp.id && join) join_placed(&cp, a, e, why); return; }   // join   // (gen read before the scan: a pool added since bumped it)
        if (ndone == NDONE) { pthread_mutex_unlock(&g_pmu); static _Atomic int nr; if (!atomic_fetch_add(&nr, 1)) VRED("the GPU is given %#lx+%#lx across more than %d memory pools placed by parts: the rest is not placed", (unsigned long)a, (unsigned long)(e - a), NDONE); return; }
        pool_ent pe = g_pool[k]; g_pool[k].lazy = 2;
        seglist l = pe.segs;
        g_pool[k].segs = (seglist){0};
        g_pool[k].held = &l;
        pthread_mutex_unlock(&g_pmu);
        uint64_t plo = pe.mem, phi = pe.mem + pe.size;
        int whole = !(pe.part && pn_mem_pool_part(pe.mem, pe.size, a, e, part_gran(), &plo, &phi));
        int lg = 0, span = 0, joinq = 0; uint64_t tot = 0, t0 = mono_ns(), mine = 0;   // (l: the parts it holds already)
        uintptr_t sa = a > pe.mem ? a : pe.mem, se = e < pe.mem + pe.size ? e : pe.mem + pe.size;   // the ask in the pool
        pthread_mutex_lock(&g_pl);
        t_late = PnLateWhy_NoMemory;
        int placed = place_pool(plo, phi - plo, &l, &lg, &tot, &mine);
        pn_mem_place_asked(why, mine);   // (g_pl held)
        if (placed && !whole && join) span = !vka_addr(sa, se - sa, NULL, NULL, NULL);   // join (no ask to join, nothing to report)
        pthread_mutex_unlock(&g_pl);
        pthread_mutex_lock(&g_pmu);   // (gpb_pool_del waits while the pool is being placed: it is still in the table)
        uint32_t nparts = 0, nspan = 0;
        for (int i = 0; i < g_npool; i++) if (g_pool[i].id == pe.id) {
            pool_ent *p = &g_pool[i]; p->segs = l;
            p->held = NULL;
            p->waits = placed || t_late == PnLateWhy_GiveBack ? 0 : t_round ? t_round : -1;
            if (whole && placed) { g_lazy_bytes -= pe.size - (pe.pbytes < pe.size ? pe.pbytes : pe.size); p->lazy = 0; atomic_fetch_sub(&g_nlazy, 1); }
            else {   // a part, or not all of it could be placed: it stays not wholly placed, what was placed counted
                uint64_t m = mine < pe.size - p->pbytes ? mine : pe.size - p->pbytes; p->pbytes += m; g_lazy_bytes -= m; p->lazy = 1;
                if (placed && !whole) pn_mem_parts_mark(p->gmap, p->mem, part_gran(), plo, phi);
            }
            if (mine) p->nparts++;
            if (span) { p->nspan++; joinq = join_queue(pe.id, sa, se, why); }
            nparts = p->nparts; nspan = span ? p->nspan : 0;
            break;
        }
        if ((!whole || pe.part || !placed) && ndone < NDONE) done[ndone++] = pe.id;
        pthread_cond_broadcast(&g_lzcv);
        static int nlog; int first = nlog++ < 8 || (whole && pe.pbytes);
        pthread_mutex_unlock(&g_pmu);
        if (!placed) pn_mem_late_push(plo, phi, join, t_late, pe.id);
        if (placed || t_late == PnLateWhy_NoMemory)
            mem_log(pn_mem_format_pool_need(placed != 0, whole != 0, first != 0, pe.mem, pe.size, pe.pbytes, nparts, plo, phi, mine, a, e - a, why, (mono_ns() - t0) / 1e6, t_msg, sizeof t_msg), t_msg);
        if (span)
            mem_log(pn_mem_format_pool_span(joinq != 0, pe.mem, pe.size, a, e - a, why, nspan, join_cap() != 0, t_msg, sizeof t_msg), t_msg);
        if (lg) placed_line(tot);
    }
}
// At a submission's start (replay thread): the asks that could not be answered once more (crates/rt-memory pool_late.rs)
static void pools_late(void) {
    static int rounds;
    t_round = rounds = rounds % INT32_MAX + 1;
    pn_mem_late_round(pool_need);
    t_round = 0;
}
// A segment no pool references any more goes to a pool over it that was told "placed already" (crates/rt-memory pool_heir.rs; told: only if while it lingered). 1 = taken.
// Caller holds g_pl, g_pmu and g_rw for writing
static int heir_takes(int k, bool told) {
    PnPoolTable t = {g_pool, sizeof *g_pool, offsetof(pool_ent, lazy), offsetof(pool_ent, told)};
    int i = pn_mem_pool_heir(t, g_hole, g_sg[k].lo, g_sg[k].hi, told);
    if (i < 0 || !sl_add(g_pool[i].held ? g_pool[i].held : &g_pool[i].segs, g_sg[k].lo)) return 0;
    g_sg[k].refs = 1;
    return 1;
}
// Whether a pool over [lo, hi) that is not placed has seen a submission: the replay may have written a texture of its there, through the segment that lingers. Caller holds g_pmu
static bool maybe_written(uintptr_t lo, uintptr_t hi) {
    uint64_t last = vka_fence_last();
    for (int i = 0; i < g_npool; i++)
        if (g_pool[i].lazy && g_pool[i].born != last && g_pool[i].mem < hi && lo < g_pool[i].mem + g_pool[i].size)
            return true;
    return false;
}
static void lazy_release_note(uintptr_t lo, uintptr_t hi) {
    pthread_mutex_lock(&g_pmu);   // pools not placed yet over the range: their storage leaves the guest too
    for (int i = 0; i < g_npool; i++) if (g_pool[i].lazy && g_pool[i].mem < hi && lo < g_pool[i].mem + g_pool[i].size) {
        VRED_FEW("guest memory %#lx+%#lx is given back under live pool memory %#lx+%#llx (not placed): its textures read zeros there", (unsigned long)lo, (unsigned long)(hi - lo), (unsigned long)g_pool[i].mem, (unsigned long long)g_pool[i].size);
    }
    pthread_mutex_unlock(&g_pmu);
}
// The give-back thread: a segment no pool holds any more stays placed until this thread comes to it (crates/rt-memory seg_linger.rs). The game's thread that finalized the pool waited for the GPU and the copy before (Shin Megami Tensei V: 10 s of copies in 1,952 give-backs). Without it (DM_VK_GIVEBACK_ASYNC, the HAL's default): on the game's thread
static bool g_gb_ok;
static void gb_sweep(void) {
    t_gives = true;
    linger_sweep(0);
}
static void gb_start(void) {
    static const PnLingerHost host = {mono_ns, vka_fence_last, vka_done, vka_hung, gb_sweep};
    const int set = MEM_CFG_I32(mem.giveback_async, -1);
    g_gb_ok = pn_mem_giveback_async_enabled(set, vka_hal_defaults()->pool_giveback_thread) && pn_mem_linger_start(&host);
}
static void gb_make(void) { static pthread_once_t once = PTHREAD_ONCE_INIT; pthread_once(&once, gb_start); }
static bool gb_later(void) { return g_gb_ok && frees_late(); }   // (a driver not known yet, or one that takes the range down: on the game's thread, which waits)
void gpb_pool_del(const void *mem, uint64_t size) {   // (the size: a new pool may share its start with the one that ends. Two alike are the same range: either entry goes)
    pool_ent e = {0};
    sl_work work = {0};
    pthread_mutex_lock(&g_pmu);
    for (int i = 0; i < g_npool; i++) if (g_pool[i].mem == (uintptr_t)mem && g_pool[i].size == size) {
        if (g_pool[i].lazy == 2) { pthread_cond_wait(&g_lzcv, &g_pmu); i = -1; continue; }   // being placed (gpb_pool_need): its segments are given back below once it is
        e = g_pool[i]; g_pool[i] = g_pool[--g_npool];
        pn_mem_pool_left(i, e.mem, e.size, g_npool, g_pool[i].mem, g_pool[i].size);
        if (e.segs.n) sl_begin(&work, &e.segs);
        if (e.lazy == 1) { atomic_fetch_sub(&g_nlazy, 1); g_lazy_bytes -= e.size - (e.pbytes < e.size ? e.pbytes : e.size); }   // (a pool placed by parts: its parts are in segs)
        break;
    }
    pthread_mutex_unlock(&g_pmu);
    free(e.gmap);
    if (!work.list) {
        free(e.segs.lo);
        fb_gone((uintptr_t)mem, (uintptr_t)mem + e.size, 1);
        if (e.size) pn_mem_bounds_remove_range((uint64_t)(uintptr_t)mem, (uint64_t)(uintptr_t)mem + e.size);
        return;
    }
    segvec v = {0}; uint64_t t0 = mono_ns();
    pthread_mutex_lock(&g_pl); atomic_fetch_add_explicit(&g_gb_pl_ns, mono_ns() - t0, memory_order_relaxed);
    pthread_mutex_lock(&g_pmu);   // until the references are gone: a pool that comes later finds what lingers, or nothing
    sl_end(&work);
    pthread_rwlock_wrlock(&g_rw);
    atomic_fetch_add(&g_sg_gen, 1);   // (as in linger_sweep)
    uncover(&e.segs, &v);
    table_written(); pthread_mutex_unlock(&g_pl);
    unplace_all(&v);
    atomic_fetch_add(&g_give_ns, mono_ns() - t0);
    fb_gone((uintptr_t)mem, (uintptr_t)mem + e.size, 1);
    if (e.size) pn_mem_bounds_remove_range((uint64_t)(uintptr_t)mem, (uint64_t)(uintptr_t)mem + e.size);
}
// Join contiguous segments k0..k1 into one placed allocation (caller holds g_pl on replay thread with queue idle); 1 = joined.
static void join_finish(seg_t *sp, seg_t *old, int cnt);
static int join(int k0, int k1) {
    uintptr_t lo = g_sg[k0].lo, hi = g_sg[k1].hi; size_t n = hi - lo; int cnt = k1 - k0 + 1;
    seg_t s = {lo, hi, .refs = 1}; VkResult r; const PnVkbSegDevice d = seg_dev(); PnVkbSeg made;
    enum PnVkbSegMade how = pn_vkb_seg_new(&d, n, true, &made);
    if (how == PnVkbSegMade_NoBuffer) return 0;
    if (how != PnVkbSegMade_Made) {
        VRED("joining pool memory %#lx+%#zx: no allocation for it (%.2f GiB placed): its %d parts stay apart", (unsigned long)lo, n, g_placed_bytes / 1073741824.0, cnt);
        return 0;
    }
    s.buf = (VkBuffer)made.buffer; s.mem = (VkDeviceMemory)made.memory;
    void *p = pn_vkb_seg_map(&d, made.memory);
    if (!p) { VRED("joining pool memory %#lx+%#zx: vkMapMemory failed", (unsigned long)lo, n); seg_destroy(s.buf, s.mem); return 0; }
    seg_t *old = malloc((size_t)cnt * sizeof *old); if (!old) { pn_vkb_seg_unmap(&d, made.memory); seg_destroy(s.buf, s.mem); return 0; }
    memcpy(old, &g_sg[k0], (size_t)cnt * sizeof *old);
    nvn_dirty_hold((const void *)lo, n);   // (as place: no protection of the tracker's in the range until the swap ends)
    prun pr[MAXRUN]; int npr = prot_runs(lo, hi, pr, MAXRUN);
    if (!prot_known(pr, &npr, lo, hi)) {   // every page is placed memory, so every run is mapped: runs not known are not copied blind (a page with no access would fault here)
        nvn_dirty_unhold(); free(old); pn_vkb_seg_unmap(&d, made.memory); seg_destroy(s.buf, s.mem);
        VRED("joining pool memory %#lx+%#zx: its protections could not be read: its %d parts stay apart", (unsigned long)lo, n, cnt); return 0;
    }
    // Out of the table first: a lookup meanwhile misses (and a CPU access waits in the swap's fault hook) rather than taking a buffer about to be freed
    pthread_rwlock_wrlock(&g_rw);
    atomic_fetch_add(&g_sg_gen, 1);
    gs_out(g_sg[k0].lo, g_sg[k1].hi, cnt);
    memmove(&g_sg[k0], &g_sg[k1 + 1], (size_t)(g_nsg - k1 - 1) * sizeof *g_sg); g_nsg -= cnt;
    if (atomic_load(&g_nhole)) { pn_mem_holes_cut(g_hole, lo, hi); atomic_store(&g_nhole, (int)pn_mem_holes_len(g_hole)); }   // PEANUTS: ranges given back inside the parts end here: the new memory gets the CPU's bytes for the whole range, zeros from pages with no access
    pthread_rwlock_unlock(&g_rw);
    swap_begin(lo, hi);
    prot_readonly(pr, npr);   // writers wait in the fault hook from here
    for (int i = 0; i < npr; i++) if (!(pr[i].prot & PROT_READ)) sw_mprotect(pr[i].lo, pr[i].hi - pr[i].lo, PROT_READ);   // (a page with no access: its bytes are the GPU's too)
    memcpy(p, (const void *)lo, n);
    pn_vkb_seg_unmap(&d, made.memory); unmap_note(p);
    // The old memory freed before the new is mapped over its range: the Adreno driver's vkFreeMemory takes the placed range down even after an unmap with
    // VK_MEMORY_UNMAP_RESERVE_BIT_EXT (unplace), so freed later it would take the new map down. The queue is idle: nothing on the GPU uses it
    atomic_fetch_add(&vka_seg_gen, 1);   // (views over the old buffers are made again, rt-vk-backend texture/buffers.rs)
    for (int i = 0; i < cnt; i++) { unmap_placed(old[i].mem); seg_destroy(old[i].buf, old[i].mem); }
    sw_hole_check(lo, n, 1, "joining pool memory");
    // The parts are freed and the bytes are only in the new memory: without its map the CPU would lose them (as compact)
    if (!pn_vkb_seg_place(&d, made.memory, lo, n, 2, &r)) die("joining pool memory %#lx+%#zx: the placed map failed (%d) after its parts were freed", (unsigned long)lo, n, r);
    prefault(lo, hi);   // before any protection splits it (see prefault)
    prot_apply(pr, npr);
    swap_end_ok(1, pr, npr);
    swap_end();
    nvn_dirty_unhold();
    prefault_line();
    join_finish(&s, old, cnt);
    return 1;
}
// The table and the pools' lists after a join: the new segment in, every pool that referenced a part referencing it instead (caller holds g_pl; frees old)
static void join_finish(seg_t *sp, seg_t *old, int cnt) {
    seg_t s = *sp; uintptr_t lo = s.lo;
    const PnVkbSegDevice d = seg_dev(); s.bda = pn_vkb_seg_address(&d, U64(s.buf));
    pthread_mutex_lock(&g_pmu);
    int nrefs = 0;
    sl_work *wip = g_sl_work;
    for (int p = 0; p < g_npool || wip; p++) {
        seglist *sl;
        if (p < g_npool) {
            sl = g_pool[p].held ? g_pool[p].held : &g_pool[p].segs;
        } else {
            sl = wip->list;
            wip = wip->next;
        }
        int hit = 0, w = 0;
        for (int j = 0; j < sl->n; j++) {
            int gone = 0;
            for (int i = 0; i < cnt; i++) if (sl->lo[j] == old[i].lo) { gone = 1; hit = 1; break; }
            if (!gone) sl->lo[w++] = sl->lo[j];
        }
        sl->n = w;
        if (hit) {
            if (sl_add(sl, lo)) {
                nrefs++;
            } else {
                VRED_ONCE("joined pool memory %#lx+%#lx: not listed for a referencing pool: it stays placed after that pool is finalized", (unsigned long)lo, (unsigned long)(s.hi - lo));
            }
        }
    }
    pthread_mutex_unlock(&g_pmu);
    s.refs = nrefs > 0 ? nrefs : 1;
    pn_mem_linger_remove_range(lo, s.hi);
    pthread_rwlock_wrlock(&g_rw); sg_insert(&s); pthread_rwlock_unlock(&g_rw);   // (the placed bytes are the same)
    free(old);
}
// Joining parts on a driver without placed maps (the exported alias, crates/rt-vk-backend src/memory/alias.rs: the host maps the memory's fd at the guest address itself): one new exported allocation over the
// range, the bytes copied into its driver map, its fd mapped over the range (MAP_FIXED replaces the parts' own maps), then the parts freed (their driver maps live elsewhere, so freeing them takes nothing in
// the guest range down). The swap as in join. Before this, a range the GPU is given across two parts of a pool placed by parts stayed apart on such a driver: Kirby and the Forgotten Land on the Adreno 740's
// system driver skipped the draws of textures in its 1.4 GiB pool that lie across a 16 MiB part's end (missing background textures; `which are not joined (a part is an exported alias)`, 2026-11-13)
static int join_alias(int k0, int k1) {
    uintptr_t lo = g_sg[k0].lo, hi = g_sg[k1].hi; size_t n = hi - lo; int cnt = k1 - k0 + 1;
    const PnVkbSegDevice d = seg_dev(); PnVkbAlias ex; VkResult r = pn_vkb_alias_new(&d, n, 0, &ex);
    if (r) { VRED("joining pool memory %#lx+%#zx (exported alias): no allocation for it (%d; %.2f GiB placed): its %d parts stay apart", (unsigned long)lo, n, r, g_placed_bytes / 1073741824.0, cnt); return 0; }
    seg_t s = {lo, hi, .mem = (VkDeviceMemory)ex.memory, .buf = (VkBuffer)ex.buffer, .refs = 1, .fd_alias = V.fd_ahb ? 2 : 1};
    seg_t *old = malloc((size_t)cnt * sizeof *old); if (!old) { pn_vkb_alias_end(&d, &ex); return 0; }
    memcpy(old, &g_sg[k0], (size_t)cnt * sizeof *old);
    nvn_dirty_hold((const void *)lo, n);
    prun pr[MAXRUN]; int npr = prot_runs(lo, hi, pr, MAXRUN);
    if (!prot_known(pr, &npr, lo, hi)) {
        nvn_dirty_unhold(); free(old); pn_vkb_alias_end(&d, &ex);
        VRED("joining pool memory %#lx+%#zx (exported alias): its protections could not be read: its %d parts stay apart", (unsigned long)lo, n, cnt); return 0;
    }
    pthread_rwlock_wrlock(&g_rw);
    atomic_fetch_add(&g_sg_gen, 1);
    gs_out(g_sg[k0].lo, g_sg[k1].hi, cnt);
    memmove(&g_sg[k0], &g_sg[k1 + 1], (size_t)(g_nsg - k1 - 1) * sizeof *g_sg); g_nsg -= cnt;
    pthread_rwlock_unlock(&g_rw);
    swap_begin(lo, hi);
    prot_readonly(pr, npr);   // writers wait in the fault hook from here
    for (int i = 0; i < npr; i++) if (!(pr[i].prot & PROT_READ)) sw_mprotect(pr[i].lo, pr[i].hi - pr[i].lo, PROT_READ);
    memcpy(ex.mapped, (const void *)lo, n);
    void *q = (void *)syscall(__NR_mmap, lo, n, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_FIXED, ex.fd, 0);
    // A failed MAP_FIXED may have taken the parts' maps down already, and the bytes are in the new memory only: as join, the host stops rather than lose them
    if (q != (void *)lo) die("joining pool memory %#lx+%#zx (exported alias): the map of the new memory over the range failed (errno %d)", (unsigned long)lo, n, errno);
    pn_vkb_alias_placed(&ex, spare_bytes() ? n : 0);
    for (int i = 0; i < cnt; i++) seg_free(&old[i], 1, 0);   // (the queue is idle: vka_mem_join_due)
    prefault(lo, hi);
    prot_apply(pr, npr);
    swap_end_ok(1, pr, npr);
    swap_end();
    nvn_dirty_unhold();
    prefault_line();
    join_finish(&s, old, cnt);
    return 1;
}
// Contiguous segments coalesce only when map count reaches DM_VK_COALESCE_PCT (default 40%) of vm.max_map_count (0 = always).
static int join_shadow(int k0, int k1) {
    uintptr_t lo = g_sg[k0].lo, hi = g_sg[k1].hi;
    int cnt = k1 - k0 + 1;
    seg_t s = {lo, hi, .refs = 1};
    if (!vka_shadow_alloc(lo, hi, &s.buf, &s.mem, &s.bda, &s.shadow)) return 0;
    seg_t *old = malloc((size_t)cnt * sizeof *old);
    if (!old) { vka_shadow_free_seg(lo, hi, s.buf, s.mem, s.shadow, 1); return 0; }
    memcpy(old, &g_sg[k0], (size_t)cnt * sizeof *old);
    pthread_rwlock_wrlock(&g_rw);
    atomic_fetch_add(&g_sg_gen, 1);
    gs_out(g_sg[k0].lo, g_sg[k1].hi, cnt);
    memmove(&g_sg[k0], &g_sg[k1 + 1], (size_t)(g_nsg - k1 - 1) * sizeof *g_sg); g_nsg -= cnt;
    pthread_rwlock_unlock(&g_rw);
    for (int i = 0; i < cnt; i++) seg_free(&old[i], 1, 0);
    join_finish(&s, old, cnt);
    return 1;
}
static int coalesce_pressure(void) {
    if (vka_shadow_on()) return 0;
    int pct = MEM_LIVE_I32(coalesce_pct, 40); if (pct <= 0) return 1;
    int n = atomic_load(&g_maps_n), mx = atomic_load(&g_maps_max);
    return n > 0 && mx > 0 && (int64_t)n * 100 >= (int64_t)mx * pct;
}
static int contiguous_segs_due(void) {
    if (!coalesce_pressure()) return 0;
    pthread_rwlock_rdlock(&g_rw);
    int k0, k1, due = pn_mem_seg_contiguous(sg_table(), UINT64_MAX, 0, &k0, &k1);
    pthread_rwlock_unlock(&g_rw);
    return due;
}
// Cumulative ns vka_mem_join_due waited for the queue (upload flush + vka_queue_idle), kept apart from join work.
static uint64_t g_join_idle_ns;
void vka_mem_join_stats(uint64_t *idle_ns) { *idle_ns = g_join_idle_ns; }
// At submission start (replay thread), run queued joins after one queue idle wait; pools in lazy==2 wait for the next submission.
void vka_mem_join_due(void) {
    pools_late();
    int has_join = pn_mem_joinq_count();
    int has_rjoin = pn_mem_rjoinq_count();   // targeted cross-pool virtual-pool joins
    int has_contig = contiguous_segs_due();
    if (!has_join && !has_rjoin && !has_contig) return;
    if (has_join) {
        pthread_mutex_lock(&g_pmu);
        int any = pn_mem_joinq_prune(joinq_pool_state, NULL);
        pthread_mutex_unlock(&g_pmu);
        if (!any && !has_rjoin && !has_contig) return;
    }
    uint64_t t0 = mono_ns();
    vka_up_flush();   // an open upload batch to the queue: it may name a part's buffer
    int idle = vka_queue_idle(); g_join_idle_ns += mono_ns() - t0;
    if (!idle) return;   // (a GPU hang, or not idle in the hang time: tried again at the next submission)
    vka_shadow_sync_post(UINT64_MAX);   // a joined slab is filled from the guest's memory: all the GPU wrote has to be there first
    uint64_t t1 = mono_ns();
    for (;;) {
        PnJoinPop pop = {0};
        pthread_mutex_lock(&g_pmu);
        if (!pn_mem_joinq_pop_ready(joinq_pool_find, NULL, &pop)) { pthread_mutex_unlock(&g_pmu); break; }
        PnJoinReq q = pop.req, next = pop.has_next ? pop.next : pop.req;
        pool_ent pe = g_pool[pop.pool_idx]; g_pool[pop.pool_idx].lazy = 2;   // (as a placement: gpb_pool_need and gpb_pool_del wait for it)
        pthread_mutex_unlock(&g_pmu);
        uintptr_t jlo = 0, jhi = 0; int k0 = 0, k1 = 0, c, done = 0, shared = 0, across = 0, alias = 0; uint64_t tj = mono_ns();
        PnJoinCap jm = join_cap_now();
        uint64_t cap = jm.cap;   // read once: the decision and the [RED] reason below are the same reading
        pthread_mutex_lock(&g_pl);
        c = pn_mem_seg_run(sg_table(), q.a, q.e, &k0, &k1);
        for (int k = k0; c > 1 && k <= k1; k++) if (!g_sg[k].refs) { c = 0; break; }
        // Combine adjacent private requests that share the middle segment so we allocate and copy once.
        int can_comb = c > 1
            && pn_mem_join_can_combine(q.id, next.id, next.a, next.e, g_sg[k1].lo, g_sg[k1].hi);
        if (can_comb) {
            int a = 0, b = 0;
            if (pn_mem_seg_run(sg_table(), next.a, next.e, &a, &b) > 1 && a == k1) {
                uintptr_t lo = g_sg[k0].lo, hi = g_sg[b].hi;
                int own = hi - lo <= cap && (!V.max_alloc || hi - lo <= V.max_alloc);
                int sh0 = g_sg[k0].shadow != NULL;
                for (int k = k0; own && k <= b; k++) {
                    own = g_sg[k].fd_alias < 3 && g_sg[k].fd_alias == g_sg[k0].fd_alias
                        && (g_sg[k].shadow != NULL) == sh0
                        && g_sg[k].refs == 1
                        && sl_has(&pe.segs, g_sg[k].lo);
                }
                if (own && (sh0 ? join_shadow(k0, b) : g_sg[k0].fd_alias ? join_alias(k0, b) : join(k0, b))) {
                    done = 1;
                    c = b - k0 + 1;
                    jlo = lo;
                    jhi = hi;
                }
            }
        }
        if (c > 1 && !done) {
            jlo = g_sg[k0].lo; jhi = g_sg[k1].hi;
            int nalias = 0, nshadow = 0, fa_mix = 0;
            for (int k = k0; k <= k1; k++) {
                nalias += g_sg[k].fd_alias != 0;
                nshadow += (g_sg[k].shadow != NULL);
                if (g_sg[k].fd_alias != g_sg[k0].fd_alias) fa_mix = 1;
                if (g_sg[k].refs != 1 || !sl_has(&pe.segs, g_sg[k].lo)) shared = 1;
            }
            PnJoinEval ev = pn_mem_join_eval(jlo, jhi, cap, V.max_alloc, jm.measured, nalias, nshadow, c, fa_mix != 0, shared != 0);
            alias = ev.alias_mixed;
            if (ev.big_measured_notice && pn_mem_join_big_note(pe.mem, pe.size, jhi - jlo, jm.avail, jm.reserve, t_msg, sizeof t_msg)) VLOG("%s", t_msg);
            if (!ev.alias_mixed && ev.fits) { done = ev.use_shadow ? join_shadow(k0, k1) : ev.use_alias ? join_alias(k0, k1) : join(k0, k1); across = done && ev.shared; }
        }
        pthread_mutex_unlock(&g_pl);
        pthread_mutex_lock(&g_pmu);
        for (int i = 0; i < g_npool; i++) if (g_pool[i].id == pe.id) { g_pool[i].lazy = 1; break; }   // join_finish updated live segs
        pthread_cond_broadcast(&g_lzcv);
        pthread_mutex_unlock(&g_pmu);
        const char *jwhy = pn_mem_join_reason(alias != 0, jhi - jlo > cap, V.max_alloc && jhi - jlo > V.max_alloc, jm.measured, jm.pressed, jm.cap);
        mem_log(pn_mem_format_join_result(done != 0, across != 0, c, pe.mem, pe.size, jlo, jhi - jlo, q.a, q.e - q.a, q.why, (t1 - t0) / 1e6, (mono_ns() - tj) / 1e6, jwhy, t_msg, sizeof t_msg), t_msg);
    }
    // process targeted cross-pool joins queued for virtual-pool buffers (placed or exported-alias; record refusals by segment gen)
    if (has_rjoin) {
        PnRjoinReq rq;
        while (pn_mem_rjoinq_pop(&rq)) {
            pthread_mutex_lock(&g_pl);
            int k0 = 0, k1 = 0, done = 0, cnt = 0, neg = 0;
            uintptr_t clo = 0, chi = 0;
            PnJoinCap jm = join_cap_now();
            uint64_t cap = jm.cap;
            int plan = pn_mem_seg_join_plan(sg_table(), rq.a, rq.e, cap, V.max_alloc, &k0, &k1);
            for (int k = k0; plan > 0 && k <= k1; k++) {
                if (!g_sg[k].refs) { neg = 1; plan = 0; break; }
            }
            if (plan > 0) {
                cnt = k1 - k0 + 1; clo = g_sg[k0].lo; chi = g_sg[k1].hi;
                int all_shadow = 1;
                for (int k = k0; k <= k1; k++) if (!g_sg[k].shadow) { all_shadow = 0; break; }
                done = plan == 2 ? join_alias(k0, k1) : all_shadow ? join_shadow(k0, k1) : join(k0, k1);
            }
            uint64_t gen = atomic_load_explicit(&g_sg_gen, memory_order_acquire);
            pthread_mutex_unlock(&g_pl);
            if (neg) {
                pthread_mutex_lock(&g_pmu); pn_mem_join_refuse(&g_rjoin_neg, gen, rq.a, rq.e); pthread_mutex_unlock(&g_pmu);
            }
            if (done || plan != 0) {
                if (!done) {
                    pthread_mutex_lock(&g_pmu);
                    pn_mem_join_refuse(&g_rjoin_neg, gen, rq.a, rq.e);
                    pthread_mutex_unlock(&g_pmu);
                }
                mem_log(pn_mem_format_rjoin_result(done != 0, cnt, clo, chi - clo, rq.a, rq.e - rq.a, rq.why, pn_mem_rjoin_reason(plan, jm.measured, jm.pressed, jm.cap), t_msg, sizeof t_msg), t_msg);
            }
        }
    }
    if (contiguous_segs_due()) {
        pthread_mutex_lock(&g_pl);
        for (int it = 0; it < 32 && g_nsg > 1; it++) {
            int k0 = -1, k1 = -1;
            if (!pn_mem_seg_contiguous(sg_table(), join_cap(), V.max_alloc, &k0, &k1)) break;
            uintptr_t clo = g_sg[k0].lo, chi = g_sg[k1].hi; int ccnt = k1 - k0 + 1;
            if (!join(k0, k1)) break;
            if (pn_mem_cjoin_log_line(ccnt, clo, chi - clo, t_msg, sizeof t_msg)) VLOG("%s", t_msg);
        }
        pthread_mutex_unlock(&g_pl);
    }
}
// The live memory pools (the frame capture's regions, rt-vk-backend diag/host/capture.rs): at most max of them, the count returned
int vka_pools(uint64_t *lo, uint64_t *size, int max) {
    pthread_mutex_lock(&g_pmu);
    int n = g_npool; for (int i = 0; i < n && i < max; i++) { lo[i] = g_pool[i].mem; size[i] = g_pool[i].size; }
    pthread_mutex_unlock(&g_pmu);
    return n;
}
int vka_pool_bda(uint64_t addr, VkDeviceAddress *bda) { VkDeviceAddress b = 0; if (!vka_addr(addr, 1, NULL, NULL, &b) || !b) return 0; *bda = b; return 1; }
void gpb_alias_drop_pool(const void *pool) { vka_tex_drop_pool(pool); }
int gpb_addr(uint64_t addr, uint64_t len, void **buf, uint64_t *off) {
    VkBuffer b; VkDeviceSize o;
    if (!vka_addr(addr, len, &b, &o, NULL)) { if (off) *off = 0; return 0; }
    if (buf) *buf = (void *)b; if (off) *off = o; return 1;
}
uint64_t vka_mem_placed_nolock(void) { return g_placed_bytes; }
uint64_t vka_mem_placed_bytes(uint64_t *peak) { pthread_rwlock_rdlock(&g_rw); uint64_t n = g_placed_bytes; if (peak) *peak = g_placed_peak; pthread_rwlock_unlock(&g_rw); return n; }
void vka_mem_unmap_stats(uint64_t *total, uint64_t *kept) { pn_mem_unmap_stats(total, kept); }

// ---------- The process's memory maps ----------
// Monitors vm.max_map_count pressure every 5s (crates/rt-memory/src/mapbudget.rs).
static uint64_t *g_ms_lo, *g_ms_hi; static int *g_ms_pc, *g_ms_fa, g_ms_cap;
static PnMemMbHist g_ms_hist;
static int maps_scan(PnMemMbScan *o, int nseg, uintptr_t glo, uintptr_t ghi, PnMemMbHist *hist) {
    return pn_mem_mb_scan(o, g_ms_lo, g_ms_hi, g_ms_pc, nseg, (uint64_t)glo, (uint64_t)ghi, hist);
}
// One segment's CPU map made again in one piece (see above). Caller holds g_pl. 1 = done, 0 = the segment is no longer there as the scan saw it
// it also ends the ranges given back inside the segment ("Ranges given back inside placed memory"): the map taken down and made again puts the Vulkan memory
// back under them, so the bytes the CPU has there (the host's pages: what the game wrote since it mapped them again, nothing where they are still given back) are
// kept aside first and written into the memory after, zeros where the CPU had no access. 0 as well when the holes' protections could not be read or there is no memory for their bytes (the segment and its holes as they were)
static int compact(uintptr_t lo, uintptr_t hi) {
    int k = sg_find(lo); if (k < 0 || g_sg[k].lo != lo || g_sg[k].hi != hi) return 0;   // given back (or placed again) since the scan
    // An exported alias is the host's own mmap of the memory's fd, and the driver's map of it lives elsewhere: unmap_placed would take that map
    // down and a placed map is not what the alias is (on a driver without placed maps it lands elsewhere and the host stops). The maps thread never picks one
    if (g_sg[k].fd_alias || g_sg[k].shadow) return 0;
    VkDeviceMemory mem = g_sg[k].mem; size_t n = hi - lo;
    nvn_dirty_hold((const void *)lo, n);   // (as place: no protection of the tracker's in the range until the swap ends)
    prun pr[MAXRUN]; int npr = prot_runs(lo, hi, pr, MAXRUN), exact = prot_known(pr, &npr, lo, hi);
    // PEANUTS begin: the holes, their protections and room for their bytes (hsave: the holes end to end, zero pages where nothing is copied)
    PnMemRange *h = NULL; prun *hr = NULL; uint8_t *hsave = MAP_FAILED; size_t hbytes = 0; uint64_t ht0 = mono_ns();
    int nh = atomic_load(&g_nhole) ? (int)pn_mem_holes_copy(g_hole, lo, hi, &h) : 0, nhr = 0, hbad = 0;
    if (nh) {
        for (int i = 0; i < nh; i++) hbytes += h[i].hi - h[i].lo;
        if (nh > 0) hr = hole_runs(h, nh, lo, hi, 0, &nhr, &hbad);
        if (hr && !hbad) hsave = mmap(NULL, hbytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (hsave == MAP_FAILED) { nvn_dirty_unhold(); pn_mem_ranges_free(h, (size_t)nh); pn_mem_hole_runs_free(hr, hr ? (size_t)nhr : 0); return 0; }
    }

    swap_begin(lo, hi);
    // the holes read-only (a writer waits in the fault hook from here, as in place), then their readable bytes aside; a run lies in one hole
    for (int i = 0, j = 0; i < nhr; i++) {
        size_t off = 0; while (j < nh && hr[i].lo >= h[j].hi) j++;
        for (int q = 0; q < j; q++) off += h[q].hi - h[q].lo;
        if (hr[i].prot < 0 || j == nh) continue;
        if (hr[i].prot & PROT_WRITE) sw_mprotect(hr[i].lo, hr[i].hi - hr[i].lo, hr[i].prot & ~PROT_WRITE);
        if (hr[i].prot & PROT_READ) memcpy(hsave + off + (hr[i].lo - h[j].lo), (const void *)hr[i].lo, hr[i].hi - hr[i].lo);
    }

    unmap_placed(mem);   // (the bytes stay in the memory: nothing to copy, and a write before this is not lost)
    sw_hole_check(lo, n, 0, "compacting pool memory");
    VkResult r; const PnVkbSegDevice d = seg_dev();
    // The memory was mapped at this address before; without its map the GPU and the CPU would see different bytes (the segment's lookups still name it)
    if (!pn_vkb_seg_place(&d, U64(mem), lo, n, 2, &r)) die("compacting pool memory %#lx+%#zx: the placed map at the same address failed (%d)", (unsigned long)lo, n, r);
    { size_t off = 0; for (int i = 0; i < nh; i++) { memcpy((void *)(uintptr_t)h[i].lo, hsave + off, h[i].hi - h[i].lo); off += h[i].hi - h[i].lo; } }   // the holes' bytes into the memory (the map is whole and read-write here)
    prefault(lo, hi);   // before any protection splits it (see prefault)
    prot_apply(pr, npr);
    if (nh) prot_apply(hr, nhr);   // the holes' protections (the segment's runs may not have been read: more than one read takes)
    swap_end_ok(exact && !nh, pr, npr);     // marked with holes (their read-only pass is in no snapshot)
    swap_end();
    nvn_dirty_unhold();
    // no hole in the segment any more (lines after the swap, see prefault)
    if (nh) {
        holes_cut(lo, hi); munmap(hsave, hbytes); pn_mem_ranges_free(h, (size_t)nh); pn_mem_hole_runs_free(hr, hr ? (size_t)nhr : 0);
        static _Atomic int nlog; int c = atomic_fetch_add(&nlog, 1);
        if (c < 8 || !(c & 63)) VLOG("placed memory %#lx+%#zx: %d ranges given back inside it (%.1f MiB) are placed again with the bytes the CPU had there (%.1f ms; %d left elsewhere)", (unsigned long)lo, n, nh, hbytes / 1048576.0, (mono_ns() - ht0) / 1e6, atomic_load(&g_nhole));
    }

    return 1;
}
static void maps_hist_emit_line(const char *s) { VLOG("%s", s); }
static void maps_hist_log(const PnMemMbScan *m, int pct, int step, int hist_pct, uint64_t now) {
    if (pn_mem_mb_hist_emit(&g_ms_hist, m, pct, step, hist_pct, now, maps_hist_emit_line)) {
        void pn_vkb_builds_log(void); pn_vkb_builds_log();
    }
}
static void fb_sweep_aged_holes(void);
static void maps_tick(int *line_due) {
    const PnVkbSegDevice d = seg_dev();
    pn_vkb_seg_spares_age(&d, !spare_bytes());
    static uint64_t last_compact_ns, last_line_ns; static int last_step = -1, nred_read;
    int mx = 0; plat_maps_count(&mx);   // (vm.max_map_count, read once)
    uint8_t *gb; size_t gs; void svc_guest_range(uint8_t **base, size_t *size); svc_guest_range(&gb, &gs);
    pthread_rwlock_rdlock(&g_rw);
    int nseg = g_nsg;
    if (nseg > g_ms_cap) {   // (an array that grew keeps its new size; the capacity moves only when all four did)
        int c = nseg + nseg / 2 + 64;
        uint64_t *lo2 = realloc(g_ms_lo, (size_t)c * 8); if (lo2) g_ms_lo = lo2;
        uint64_t *hi2 = realloc(g_ms_hi, (size_t)c * 8); if (hi2) g_ms_hi = hi2;
        int *pc2 = realloc(g_ms_pc, (size_t)c * sizeof *g_ms_pc); if (pc2) g_ms_pc = pc2;
        int *fa2 = realloc(g_ms_fa, (size_t)c * sizeof *g_ms_fa); if (fa2) g_ms_fa = fa2;
        if (!lo2 || !hi2 || !pc2 || !fa2) { pthread_rwlock_unlock(&g_rw); VRED_ONCE("memory maps: no memory for the list of %d segments: the maps budget skips this check", nseg); return; }
        g_ms_cap = c;
    }
    for (int i = 0; i < nseg; i++) { g_ms_lo[i] = g_sg[i].lo; g_ms_hi[i] = g_sg[i].hi; g_ms_fa[i] = g_sg[i].fd_alias; }
    pthread_rwlock_unlock(&g_rw);
    int hist_pct = MEM_LIVE_I32(maps_hist_pct, 40);
    PnMemMbScan m; uint64_t t0 = mono_ns();
    if (!maps_scan(&m, nseg, (uintptr_t)gb, (uintptr_t)gb + gs, hist_pct > 0 ? &g_ms_hist : NULL) || !m.total) { if (!nred_read++) VRED("memory maps: /proc/self/maps could not be read: the maps budget is off"); return; }
    double scan_ms = (mono_ns() - t0) / 1e6;
    atomic_store(&g_maps_max, mx); atomic_store(&g_maps_n, (int)m.total);
    int pct = (int)(m.total * 100 / mx), step = pct / 10, act = 0;
    size_t want = pn_mem_mb_block(m.total, mx, 64 << 10), had = nvn_dirty_block_bytes();
    if (want > had) { nvn_dirty_block_at_least(want); act = 1; }
    long shed = pn_mem_mb_shed(m.total, mx, MEM_LIVE_I32(maps_budget_pct, PN_MEM_MB_BUDGET_PCT), PN_MEM_MB_TARGET_PCT);
    int npieced = 0; int64_t inseg = 0; pn_mem_mb_count_pieced(g_ms_pc, nseg, &npieced, &inseg);
    if (shed > 0 && MEM_LIVE_I32(maps_mode, 1) < 2 && mono_ns() - last_compact_ns >= 20000000000ull) {
        enum { maxn = 8 };
        int idx[maxn]; int64_t covered = 0, shed_done = 0; int k = pn_mem_mb_pick(g_ms_pc, g_ms_fa, nseg, shed, idx, maxn, &covered), done = 0;
        uint64_t c0 = mono_ns(), bytes = 0;
        for (int j = 0; j < k; j++) {
            pthread_mutex_lock(&g_pl);
            if (compact((uintptr_t)g_ms_lo[idx[j]], (uintptr_t)g_ms_hi[idx[j]])) { done++; shed_done += g_ms_pc[idx[j]] - 1; bytes += g_ms_hi[idx[j]] - g_ms_lo[idx[j]]; }
            pthread_mutex_unlock(&g_pl);
        }
        last_compact_ns = mono_ns(); act = 1;
        if (pn_mem_mb_compact_report(m.total, mx, pct, done, bytes, shed_done, last_compact_ns - c0, shed, covered, m.placed, m.guest, mem_log))
            nvn_dirty_release_all();
    }
    uint64_t now = mono_ns();
    if (*line_due || act || step != last_step || now - last_line_ns >= 60000000000ull) {
        uint64_t um_tot = 0, um_kept = 0; pn_mem_unmap_stats(&um_tot, &um_kept);
        pn_mem_format_maps_summary(
            m.total, mx, pct, m.placed, nseg, npieced, inseg, m.guest - m.placed, m.total - m.guest, m.out_kgsl,
            nvn_dirty_block_bytes(), (size_t)getpagesize(), scan_ms, um_kept, um_tot, t_msg, sizeof t_msg);
        VLOG("%s", t_msg);
        last_line_ns = now; last_step = step; *line_due = 0;
    }
    maps_hist_log(&m, pct, step, hist_pct, now);
    linger_sweep(0);
    fb_sweep_aged_holes();
}
static void *maps_main(void *arg) {
    (void)arg; pthread_setname_np(pthread_self(), "vk-maps");
    int line_due = 1;
    for (;;) {
        sleep(5);
        maps_tick(&line_due);
    }
    return NULL;
}
static void maps_start_once(void) {
    if (!MEM_LIVE_I32(maps_mode, 1)) { VLOG("DM_VK_MAPS=0: the memory maps are not counted (no budget for the dirty tracker, no compaction)"); return; }
    pthread_t th; if (pthread_create(&th, NULL, maps_main, NULL)) { VRED("memory maps: the counting thread did not start"); return; }
    pthread_detach(th);
}
static void maps_start(void) { static pthread_once_t o = PTHREAD_ONCE_INIT; pthread_once(&o, maps_start_once); }

// The hook hle_svc.c calls when it gives guest memory back (weak no-op there for the Apple builds; its region and open hooks stay the weak no-ops)   // the open hook is below
int dm_gfx_guest_release(uintptr_t lo, uintptr_t hi) { return vka_mem_release(lo, hi); }
// the open hook (hle_svc.c calls it before it makes [lo, lo + n) accessible: MapPhysicalMemory, a growing heap). A range given back inside a placed
// segment that the game maps again under a pool that is still live becomes placed again here: that pool counts as placed, so no ask of gpb_pool_need would do it,
// and the game's buffers there would stay unseen. With no live pool over it the hole stays (plain guest memory, as any memory outside a pool) until the GPU is given
// an address in it (cover). Without holes it is one load. The host holds its map lock here, as when it calls the release hook, which takes g_pl too
void dm_gfx_guest_open(void *lo, size_t n) {
    if (!n || !atomic_load_explicit(&g_nhole, memory_order_relaxed)) return;
    uintptr_t a = (uintptr_t)lo, e = a + n;
    pthread_rwlock_rdlock(&g_rw); int over = pn_mem_holes_over(g_hole, a, e); pthread_rwlock_unlock(&g_rw);
    if (!over) return;   // (the usual map, somewhere else: it does not wait behind a placement for g_pl)
    pthread_mutex_lock(&g_pl);
    // A segment with holes being given back keeps them until unplace ends (holes_gone): the host must not map pages there that unplace then replaces (as vka_mem_release)
    while (pend_wait_as(a, e, "before the host maps the range again")) {}
    for (uintptr_t at = a; at < e;) {
        size_t i = pn_mem_holes_find(g_hole, at); uint64_t hl, he;
        if (!pn_mem_holes_next_hole(g_hole, at, e, &i, &hl, &he)) break;
        at = (uintptr_t)he;
        int k = sg_find((uintptr_t)hl);
        if (k < 0 || hl >= g_sg[k].hi) continue;   // (its segment is being given back)
        if (he > g_sg[k].hi) he = g_sg[k].hi;      // (a hole across two segments: the rest at the next turn)
        at = (uintptr_t)he;
        if (pn_mem_pool_over((uintptr_t)hl, (uintptr_t)he, NULL, NULL) && !compact(g_sg[k].lo, g_sg[k].hi)) { VRED_FEW("guest memory %#lx+%#lx is mapped again under a live pool, inside placed memory %#lx+%#lx, and could not be placed again: the GPU does not see it",
                                                               (unsigned long)hl, (unsigned long)(he - hl), (unsigned long)g_sg[k].lo, (unsigned long)(g_sg[k].hi - g_sg[k].lo)); }
    }
    mprotect(lo, n, PROT_READ | PROT_WRITE);   // (before g_pl goes, as in vka_mem_release: a finalize from here on keeps the pages open. The host's own call follows, and says what failed)
    pthread_mutex_unlock(&g_pl);
}

// A guest code address as module and offset (log lines; vka_draw.c's dispatch census): 0 = in no module
int vka_mod_off(uint64_t addr, const char **name, uint64_t *off) {
    module_t *m = addr ? module_of((const void *)(uintptr_t)addr) : NULL;
    if (!m) return 0;
    *name = m->name; *off = addr - (uint64_t)(uintptr_t)m->base; return 1;
}
// ---------- File-backed pools (DM_MEM_FILEBACK; crates/rt-memory/src/fileback_ctl.rs) ----------
static void fb_cb_lock_pl(void *ctx) { (void)ctx; pthread_mutex_lock(&g_pl); }
static void fb_cb_unlock_pl(void *ctx) { (void)ctx; pthread_mutex_unlock(&g_pl); }
static bool fb_cb_range_placed(void *ctx, uint64_t lo, uint64_t hi) { (void)ctx; int si = sg_find((uintptr_t)(hi - 1)); return si >= 0 && g_sg[si].hi > (uintptr_t)lo; }
static bool fb_cb_runs(void *ctx, uint64_t lo, uint64_t hi, prun *pr, int *npr, int max) { (void)ctx; *npr = prot_runs((uintptr_t)lo, (uintptr_t)hi, pr, max); return prot_known(pr, npr, (uintptr_t)lo, (uintptr_t)hi) != 0; }
static void fb_cb_dirty_hold(void *ctx, uint64_t lo, uint64_t size) { (void)ctx; nvn_dirty_hold((const void *)(uintptr_t)lo, (size_t)size); }
static void fb_cb_dirty_unhold(void *ctx) { (void)ctx; nvn_dirty_unhold(); }
static void fb_cb_swap_begin(void *ctx, uint64_t lo, uint64_t hi) { (void)ctx; swap_begin((uintptr_t)lo, (uintptr_t)hi); }
static void fb_cb_prot_ro(void *ctx, const prun *pr, int npr) { (void)ctx; prot_readonly(pr, npr); }
static void fb_cb_prot_apply(void *ctx, const prun *pr, int npr) { (void)ctx; prot_apply(pr, npr); }
static void fb_cb_prot_restore(void *ctx, const prun *pr, int npr) {
    (void)ctx;
    for (int i = 0; i < npr; i++) {
        sw_mprotect(pr[i].lo, pr[i].hi - pr[i].lo, pr[i].prot);
    }
}
static void fb_cb_swap_end(void *ctx, bool ok, const prun *pr, int npr) {
    (void)ctx;
    swap_end_ok(ok ? 1 : 0, pr, npr);
    swap_end();
}
static void fb_cb_name_guest(void *ctx, uint64_t lo, uint64_t size) { (void)ctx; plat_mem_name_guest((void *)(uintptr_t)lo, (size_t)size); }
static uint64_t fb_cb_mono_ns(void *ctx) { (void)ctx; return mono_ns(); }
static int fb_cb_trim_level(void *ctx) { (void)ctx; return pn_hal_os_trim_level ? pn_hal_os_trim_level() : 0; }
static void fb_cb_log(void *ctx, int lvl, const char *s) { (void)ctx; mem_log(lvl, s); }
static const PnFbHost g_fb_host = {
    .lock_pl = fb_cb_lock_pl, .unlock_pl = fb_cb_unlock_pl, .range_placed = fb_cb_range_placed,
    .fb_runs = fb_cb_runs, .dirty_hold = fb_cb_dirty_hold, .dirty_unhold = fb_cb_dirty_unhold,
    .swap_begin = fb_cb_swap_begin, .prot_readonly = fb_cb_prot_ro, .prot_apply = fb_cb_prot_apply,
    .prot_restore = fb_cb_prot_restore, .swap_end = fb_cb_swap_end, .name_guest = fb_cb_name_guest,
    .mono_ns = fb_cb_mono_ns, .trim_level = fb_cb_trim_level, .log = fb_cb_log,
};
static int fb_kinds(void) {
    static int v = -1;
    if (v >= 0) return v;
    int lvl = 0;
    v = pn_mem_fb_kinds(MEM_CFG_I32(mem.mem_fileback, -1), mem_fileback_kinds_str(), DM_GAME_MEM_FILEBACK != 0,
                        mem_total_mb_cached(), MEM_CFG_I64(mem.mem_fileback_ram_gb, 9), nvn_shader_pools_deferred() != 0, mem_tmpdir_str(), t_msg, sizeof t_msg, &lvl);
    mem_log(lvl, t_msg);
    return v;
}
static void fb_sweep_aged_holes(void) { pn_mem_fb_sweep_aged_holes(&g_fb_host); }
int dm_gfx_fileback_line(char *b, size_t n) { return pn_mem_fb_stats_line(b, n) ? 1 : 0; }
uint64_t vka_fileback_bytes(void) { return pn_mem_fb_active_bytes(); }
void dm_gfx_pool_fileback(const void *mem, uint64_t size, int kind) { pn_mem_fb_pool_move(&g_fb_host, (uint64_t)(uintptr_t)mem, size, kind, fb_kinds(), mem_tmpdir_str()); }
static void fb_placed(uintptr_t lo, uintptr_t hi) { pn_mem_fb_placed(&g_fb_host, (uint64_t)lo, (uint64_t)hi); }
static void fb_gone(uintptr_t lo, uintptr_t hi, int back) { pn_mem_fb_gone(&g_fb_host, (uint64_t)lo, (uint64_t)hi, back != 0); }
