// Horizon kernel memory SVCs (thin wrapper over crates/rt-horizon/src/svc_mem/).
// Host syscalls (mmap/mprotect/getpagesize/process_vm_readv/abort), g_map_lock, and weak GPU hooks stay here so host tests keep wrapping libc directly.
#include "dm.h"
#include "../include/pn_rt_env.h"
#include <sys/mman.h>
#include "plat/plat_guestmap.h"
#include "../include/pn_memory.h"
#include <errno.h>
#include <unistd.h>
#include <stdatomic.h>
#include <sys/uio.h>

typedef PnGuestAlias guest_alias_t;
#ifndef DM_GAME_ADDRESS_SPACE
#define DM_GAME_ADDRESS_SPACE 0
#endif
#define RESERVE DM_GAME_MEM_RESERVE
#ifndef DM_SWITCH_APP_POOL
#define DM_SWITCH_APP_POOL PN_MEM_SWITCH_APP_POOL
#endif
#define APP_POOL DM_GAME_APP_POOL
#define REP_LIFT_MARGIN (UINT64_C(64) << 20)
#define MAX_MAP 4096

static uint8_t *g_as;
static size_t g_reserve;
static uint8_t *g_heap;
static _Atomic size_t g_heap_cur;
static size_t g_heap_cap;
static uint8_t *g_alias;
static size_t g_alias_cap;
static _Atomic uint64_t *g_alias_bits;
static uint64_t *g_alias_exposed;
static _Atomic int64_t g_alias_mapped;
static uint8_t *g_stack;
static size_t g_stack_cap;
static PnMapLimit g_ml;
static _Atomic uint64_t g_rep_total;
static PnMapEntry g_map[MAX_MAP];
static int g_nmap;
static int g_npmap;
static pthread_mutex_t g_map_lock = PTHREAD_MUTEX_INITIALIZER;

enum {
    I_CoreMask = 0, I_PriorityMask = 1, I_AliasAddr = 2, I_AliasSize = 3, I_HeapAddr = 4, I_HeapSize = 5,
    I_TotalMem = 6, I_UsedMem = 7, I_DebuggerAttached = 8, I_ResourceLimit = 9, I_IdleTick = 10, I_RandomEntropy = 11,
    I_AslrAddr = 12, I_AslrSize = 13, I_StackAddr = 14, I_StackSize = 15, I_SysResTotal = 16, I_SysResUsed = 17,
    I_ProgramId = 18, I_InitProcIdRange = 19, I_UserExcAddr = 20, I_TotalNonSys = 21, I_UsedNonSys = 22, I_IsApplication = 23,
    I_FreeThreadCount = 24, I_ThreadTickCount = 25, I_IsSvcPermitted = 26, I_IoRegionHint = 27, I_AliasExtraSize = 28,
    I_RemoteAddr = 29, I_RemoteSize = 30, I_RemoteUsage0 = 31, I_RemoteUsage1 = 32, I_PageSize = 33
};

static void map_lock_cb(void) { pthread_mutex_lock(&g_map_lock); }
static void map_unlock_cb(void) { pthread_mutex_unlock(&g_map_lock); }
static uint64_t mod_base_cb(uint64_t src) { module_t *m = module_of((void *)(uintptr_t)src); return m ? (uint64_t)(uintptr_t)m->base : 0; }
static uint64_t mod_text_end_cb(uint64_t src) { module_t *m = module_of((void *)(uintptr_t)src); return m ? m->text_end : 0; }

static PnModuleSpan mod_span(const module_t *m) {
    return (PnModuleSpan){
        .base = (uint64_t)(uintptr_t)m->base, .size = m->size, .text_end = m->text_end,
        .ro_off = m->ro_off, .data_off = m->data_off, .patch_off = m->patch_off, .patch_len = m->patch_len,
        .back_off = m->back_off, .back_len = m->back_len, .key_page_off = m->key_page_off,
        .key_page_size = m->key_page_size, .file_image_len = m->file_image_len,
        .nro = m->nro != 0, .loaded = atomic_load(&m->loaded) != 0, .hook = m->hook != 0,
    };
}
static PnModuleSpan *pack_mods(PnModuleSpan *buf, int cap, int *need_free) {
    *need_free = 0;
    if (g_nmod <= 0) return buf;
    PnModuleSpan *out = g_nmod <= cap ? buf : malloc(sizeof *out * (size_t)g_nmod);
    if (!out) die("module span array malloc");
    *need_free = out != buf;
    for (int i = 0; i < g_nmod; i++) out[i] = mod_span(&g_mod[i]);
    return out;
}

int dm_guest_heap_readable(uint64_t a, size_t n) {
    return g_heap && pn_mem_region_contains((uint64_t)(uintptr_t)g_heap, atomic_load(&g_heap_cur), a, n);
}
void dm_guest_heap_range(uint64_t *base, size_t *open_len) {
    if (base) *base = (uint64_t)(uintptr_t)g_heap;
    if (open_len) *open_len = g_heap ? atomic_load(&g_heap_cur) : 0;
}
void dm_guest_alias_range(uint64_t *base, size_t *cap) {
    if (base) *base = (uint64_t)(uintptr_t)g_alias;
    if (cap) *cap = g_alias ? g_alias_cap : 0;
}
int dm_guest_as_contains(uintptr_t a) { uintptr_t b = (uintptr_t)g_as; return g_as && a >= b && a - b < g_reserve; }
void svc_guest_range(uint8_t **base, size_t *size) { *base = g_as; *size = g_reserve; }

__attribute__((weak)) void dm_gfx_guest_region(void *base, size_t size, const char *name) { (void)base; (void)size; (void)name; }
__attribute__((weak)) void dm_gfx_guest_open(void *lo, size_t n) { (void)lo; (void)n; }
__attribute__((weak)) int dm_gfx_guest_release(uintptr_t lo, uintptr_t hi) { (void)lo; (void)hi; return 0; }

static guest_alias_t guest_alias(uint64_t reserve, uint64_t alias, unsigned bits, bool ios, const char *env, uint64_t pg) {
    return pn_mem_guest_alias(reserve, alias, bits, ios, env, pg);
}

static void mem_init_once(void) {
    size_t pg = (size_t)getpagesize();
    bool bad_layout = !pn_hz_svc_validate_layout(RESERVE, DM_GAME_MEM_ALIAS, DM_GAME_MEM_STACK, pg);
    if (bad_layout)
        die("guest address-space profile has invalid native boundaries");
    const char *as = pn_env_get("DM_ALIAS_SIZE");
    guest_alias_t ga = guest_alias(RESERVE, DM_GAME_MEM_ALIAS, DM_GAME_ADDRESS_SPACE, PLAT_IOS, as, pg);
    if (ga.from == PnGuestAliasFrom_BadEnv) die("DM_ALIAS_SIZE %s: at least 256 MB, in whole host pages", as);
    size_t stack = (size_t)pn_mem_stack_region(DM_GAME_MEM_STACK, PLAT_IOS);
    g_reserve = (size_t)ga.reserve + (stack > DM_GAME_MEM_STACK ? stack : 0);
    g_as = plat_mem_reserve(g_reserve);
    if (!g_as) die("reserve guest AS (%#llx bytes, errno %d)", (unsigned long long)g_reserve, errno);
    g_alias = g_as + 0x10000000;
    g_alias_cap = (size_t)ga.alias;
    g_stack = g_alias + g_alias_cap;
    g_stack_cap = stack;
    g_heap = g_stack + DM_GAME_MEM_STACK;
    g_heap_cap = (size_t)ga.reserve - (size_t)(g_heap - g_as);
    if (stack > DM_GAME_MEM_STACK) g_stack = g_as + ga.reserve;
    if (!(g_alias_bits = calloc((g_alias_cap >> 18) + 1, sizeof *g_alias_bits))) die("alias region page bitmap calloc");
    if (!(g_alias_exposed = calloc(g_alias_cap / pg / 64 + 1, sizeof *g_alias_exposed))) die("alias exposure bitmap calloc");
    LOG("guest AS %p +%#llx  heap %p alias %p stack %p +%#llx", g_as, (unsigned long long)g_reserve,
        g_heap, g_alias, g_stack, (unsigned long long)g_stack_cap);
    dm_gfx_guest_region(g_heap, g_heap_cap, "heap");
    dm_gfx_guest_region(g_alias, g_alias_cap, "alias");
    g_ml = pn_mem_map_limit(DM_GAME_MEM_MAP_LIMIT, pn_env_get("DM_MEM_MAP_LIMIT"), PLAT_IOS, DM_GAME_APP_POOL, DM_SWITCH_APP_POOL);
    pn_hz_svc_log_mem_init(ga.from, g_alias_cap, DM_GAME_MEM_ALIAS, g_heap_cap, g_stack_cap, g_ml.mode, g_ml.from, g_ml.pool, DM_GAME_APP_POOL);
    const char *aw = pn_env_get("DM_ALIAS_WINDOWS");
    if (aw && atoi(aw) > 0)
        pn_hz_svc_start_alias_windows((uint64_t)atoi(aw), (uintptr_t)g_alias, g_alias_cap, (const uint64_t *)g_alias_bits, map_lock_cb, map_unlock_cb);
    const char *rf = pn_env_get("DM_REGIONS");
    if (rf && *rf)
        pn_hz_svc_start_regions_thread(rf, g_alias_cap, pg, (const uint64_t *)g_alias_bits, g_alias_exposed, map_lock_cb, map_unlock_cb);
}
static void mem_init(void) {
    static pthread_once_t once = PTHREAD_ONCE_INIT;
    pthread_once(&once, mem_init_once);
}

void dm_legacy_stack_region(void) {
    for (int i = 0; i < g_nmod; i++) {
        module_t *sdk = &g_mod[i];
        if (strcmp(sdk->name, "sdk")) continue;
        uint64_t *stack = pn_mem_legacy_stack(sdk->base, sdk->data_off, sdk->key_page_off, module_sym(sdk, "_ZN2nn2os6detail26g_OsResourceManagerStorageE"));
        if (!stack) return;
        mem_init();
        stack[1] = (uint64_t)(uintptr_t)g_stack / 0x1000;
        stack[2] = stack[1] + g_stack_cap / 0x1000 + stack[3];
        LOG("legacy SDK stack allocator uses the host's stack region");
        return;
    }
}

static uint64_t reported_total(void) {
    uint64_t t = atomic_load(&g_rep_total);
    if (t) return t;
    const char *e = pn_env_get("DM_APP_POOL_MB");
    uint64_t exp = 0;
    t = pn_hz_svc_parse_pool_mb(e, APP_POOL);
    if (atomic_compare_exchange_strong(&g_rep_total, &exp, t) && e && atoll(e) > 0)
        LOG("[mem] reported total %.2f GB, application pool %.2f GB (DM_APP_POOL_MB)", t / 1073741824.0, APP_POOL / 1073741824.0);
    return atomic_load(&g_rep_total);
}
static void mod_accounting(size_t *out_image, size_t *out_bss) {
    PnModuleSpan buf[32];
    int nf = 0;
    PnModuleSpan *sp = pack_mods(buf, 32, &nf);
    size_t n = g_nmod > 0 ? (size_t)g_nmod : 0;
    if (out_image) *out_image = (size_t)pn_hz_svc_image_bytes(sp, n);
    if (out_bss) *out_bss = (size_t)pn_hz_svc_big_bss_bytes(sp, n);
    if (nf) free(sp);
}
static size_t image_bytes(void) { size_t out = 0; mod_accounting(&out, NULL); return out; }
static uint64_t used_for_bss(size_t bss) {
    return pn_hz_svc_used_beside_heap(DM_GAME_MEM_USED, bss, g_ml.mode, atomic_load(&g_alias_mapped));
}
static uint64_t used_beside_heap(void) {
    size_t bss = 0;
    mod_accounting(NULL, &bss);
    return used_for_bss(bss);
}

int dm_guest_heap_write(uint64_t addr, const void *src, size_t len) {
    pthread_mutex_lock(&g_map_lock);
    int out = !dm_guest_heap_readable(addr, len);
    if (!out) { dm_guest_write_prepare((void *)(uintptr_t)addr, len); memcpy((void *)(uintptr_t)addr, src, len); }
    pthread_mutex_unlock(&g_map_lock);
    return out;
}
int dm_guest_heap_read(uint64_t addr, void *out, size_t len) {
    pthread_mutex_lock(&g_map_lock);
    int bad = !dm_guest_heap_readable(addr, len);
    if (!bad) memcpy(out, (void *)(uintptr_t)addr, len);
    pthread_mutex_unlock(&g_map_lock);
    return bad;
}
int dm_map_source_overlap(uint64_t addr, uint64_t size, uint64_t *s, uint64_t *n) {
    pthread_mutex_lock(&g_map_lock);
    int r = pn_hz_svc_map_source_overlap(g_map, (size_t)g_nmap, addr, size, s, n);
    pthread_mutex_unlock(&g_map_lock);
    return r;
}
int svc_nro_deactivate(module_t *m) {
    pthread_mutex_lock(&g_map_lock);
    if (pn_hz_svc_map_source_busy(g_map, (size_t)g_nmap, (uintptr_t)m->base, m->size)) { pthread_mutex_unlock(&g_map_lock); return 0; }
    m->loaded = 0;
    pthread_mutex_unlock(&g_map_lock);
    return 1;
}

static void maps_red(const char *what, uintptr_t a, size_t n, int err) {
    if (err != ENOMEM) return;
    int mx = 0;
    int c = plat_maps_count(&mx);
    pn_hz_svc_log_maps_red(what, a, n, c, mx);
}
static int guest_release(uintptr_t lo, uintptr_t hi) {
    if (dm_gfx_guest_release(lo, hi)) return 1;
    if (mmap((void *)lo, hi - lo, PROT_NONE, PLAT_GUEST_MAP | MAP_FIXED, -1, 0) != MAP_FAILED) { plat_mem_name_guest((void *)lo, hi - lo); return 1; }
    int err = errno;
    pn_hz_svc_log_release_red(lo, hi - lo, err);
    maps_red("guest_release mmap", lo, hi - lo, err);
    if (mprotect((void *)lo, hi - lo, PROT_NONE)) {
        err = errno;
        maps_red("guest_release mprotect", lo, hi - lo, err);
        die("guest_release mprotect %#lx+%#lx errno=%d", (unsigned long)lo, (unsigned long)(hi - lo), err);
    }
    return 0;
}
static void alias_initialize(uint64_t off, size_t size) {
    size_t pg = (size_t)getpagesize();
    uint64_t cur = off >> 12, end = (off + size) >> 12;
    PnSvcRange clear;
    while (pn_hz_svc_alias_init_next((const uint64_t *)g_alias_bits, g_alias_exposed, g_alias_cap, pg, &cur, end, &clear))
        memset(g_alias + clear.start, 0, (size_t)clear.len);
    pn_hz_svc_alias_mark_exposed(g_alias_exposed, g_alias_cap, off, size, pg);
}

uint64_t dm_guest_unmapped(uintptr_t a, size_t n) {
    return pn_hz_svc_guest_unmapped(a, n, (uintptr_t)g_alias, g_alias_cap, (const uint64_t *)g_alias_bits,
                                    (uintptr_t)g_heap, g_heap_cap, atomic_load(&g_heap_cur));
}
static size_t guest_copy(void *d, const void *s, size_t n) {
    struct iovec l = {d, n}, r = {(void *)s, n};
    ssize_t got = process_vm_readv(getpid(), &l, 1, &r, 1, 0);
    if (got >= 0) return (size_t)got;
    if (errno == EFAULT) return 0;
    pn_hz_svc_log_proc_vm_red(errno);
    memcpy(d, s, n);
    return n;
}
uint64_t dm_guest_read_mapped(void *dst, uintptr_t a, size_t n) {
    uint64_t c = 0, pos = 0;
    uint8_t *d = dst;
    PnSvcReadStep step;
    while (pn_hz_svc_read_step(a, n, pos, (uintptr_t)g_alias, g_alias_cap, (const uint64_t *)g_alias_bits,
                               (uintptr_t)g_heap, g_heap_cap, atomic_load(&g_heap_cur), &step)) {
        if (!step.mapped) { memset(d + pos, 0, (size_t)step.len); c++; pos += step.len; continue; }
        size_t got = guest_copy(d + pos, (const void *)(a + pos), (size_t)step.len);
        if (got == (size_t)step.len) { pos += got; continue; }
        uint64_t zero_end = pn_hz_svc_page_ceil(a + pos + got, a + n);
        memset(d + pos + got, 0, (size_t)(zero_end - (a + pos + got)));
        c++;
        pos = zero_end - a;
    }
    return c;
}

static int map_source_backed(uint64_t src, uint64_t size) {
    int dm_ue_heap_owns(uint64_t a, uint64_t n);
    if (pn_mem_region_contains((uintptr_t)g_heap, atomic_load(&g_heap_cur), src, size)) return 1;
    if (dm_ue_heap_owns(src, size)) return 1;
    if (pn_mem_region_contains((uintptr_t)g_alias, g_alias_cap, src, size))
        return !pn_hz_svc_alias_unmapped((const uint64_t *)g_alias_bits, g_alias_cap, src - (uintptr_t)g_alias, size);
    module_t *m = module_of((void *)(uintptr_t)src);
    if (!m) return 0;
    PnModuleSpan s = mod_span(m);
    return pn_hz_svc_module_source_backed(&s, src, size);
}

static void guest_caller(const uint64_t *r, char *buf, size_t n, uint64_t *via) {
    uint64_t lr = ((const uint64_t *)(uintptr_t)r[99])[1], fp = r[29];
    module_t *m = module_of((void *)(uintptr_t)lr);
    *via = 0;
    for (int i = 0; i < 32 && m && !strcmp(m->name, "sdk"); i++) {
        *via = lr - (uint64_t)(uintptr_t)m->base;
        uint64_t rec[2];
        if (!fp || (fp & 15) || plat_mem_read(fp, rec, sizeof rec)) break;
        lr = rec[1]; fp = rec[0]; m = module_of((void *)(uintptr_t)lr);
    }
    if (m) snprintf(buf, n, "%s+%#llx", m->name, (unsigned long long)(lr - (uint64_t)(uintptr_t)m->base));
    else snprintf(buf, n, "%#llx", (unsigned long long)lr);
}
static void region_ask(uint64_t *r, int param) {
    (void)param;
    char who[40];
    uint64_t via;
    guest_caller(r, who, sizeof who, &via);
    pn_hz_svc_region_ask(r[2], who, via);
}
static void region_got(uint64_t *r, int param) {
    mem_init();
    uint64_t a = param >= 0 && param < 31 ? r[param] : 0;
    pn_hz_svc_region_got(a, (uintptr_t)g_alias, g_alias_cap);
}
static void region_free(uint64_t *r, int param) {
    (void)param;
    pn_hz_svc_region_free(r[1], (uintptr_t)g_alias);
}
static void stdalloc_init(uint64_t *r, int param) {
    (void)param;
    if (r[1]) return;
    mem_init();
    char who[40];
    uint64_t via;
    guest_caller(r, who, sizeof who, &via);
    uint64_t next = pn_hz_svc_stdalloc_init(r[2], DM_GAME_STDALLOC_CAP, g_alias_cap, who);
    r[2] = next;
}
static void ue_region(uint64_t *r, int param) {
    if (param < 1 || param > 28 || param == 18) return;
    mem_init();
    uint64_t cap = pn_hz_svc_ue_region(r[param], g_alias_cap);
    if (cap) {
        r[param] = cap;
        r[1] = cap;
    }
}
__attribute__((constructor)) static void regions_attach(void) {
    gate_obs_set(OBS_REGION_ASK, region_ask);
    gate_obs_set(OBS_REGION_GOT, region_got);
    gate_obs_set(OBS_REGION_FREE, region_free);
    gate_obs_set(OBS_STDALLOC_INIT, stdalloc_init);
    gate_obs_set(OBS_UE_REGION, ue_region);
}

static int view_place(uint64_t dst, uint64_t size) {
    return pn_hz_svc_view_place((uintptr_t)g_as, (uintptr_t)g_alias, g_alias_cap, (uintptr_t)g_heap, (uintptr_t)g_stack, g_stack_cap, dst, size);
}
static uint32_t process_view(int num, uint64_t *regs) {
    uint64_t dst = regs[0], src = regs[2], size = regs[3], pg = (uint64_t)getpagesize();
    uint32_t bad = pn_hz_svc_validate_view_args((uint32_t)regs[1], dst, src, size);
    if (bad) return bad;
    module_t *m = module_of((void *)(uintptr_t)src);
    if (!m || m->nro || !pn_mem_region_contains((uintptr_t)m->base, m->size, src, size)) return 0xD401;
    uint32_t r = 0; char why[160] = "";
    pthread_mutex_lock(&g_map_lock);
    if (num == 0x74) {
        PnModuleSpan mbuf[32];
        int nf = 0;
        PnModuleSpan *sp = pack_mods(mbuf, 32, &nf);
        r = pn_hz_svc_view_check_map((uintptr_t)g_as, (uintptr_t)g_alias, g_alias_cap, (uintptr_t)g_heap, g_heap_cap,
                                     (uintptr_t)g_stack, g_stack_cap, (uintptr_t)g_rtld, 3 * RTLD_PAGE,
                                     g_map, (size_t)g_nmap, sp, g_nmod > 0 ? (size_t)g_nmod : 0,
                                     dst, src, size, pg, m->name, src - (uintptr_t)m->base);
        if (nf) free(sp);
        if (r) { pthread_mutex_unlock(&g_map_lock); return r; }
        if (plat_mem_alias_at((void *)(uintptr_t)dst, (void *)(uintptr_t)src, size)) {
            r = 0xD401;
            snprintf(why, sizeof why, "no writable view of %s (errno %d; the module arena is not shared memory)", m->name, errno);
            (void)guest_release(dst, dst + size);
        } else {
            int n = pn_hz_svc_view_add(dst, size, src, src - (uintptr_t)m->base, m->text_end, !strcmp(m->name, "main"));
            if (n < 0) r = 0xCE01;
            else g_npmap = n;
        }
    } else {
        int n = pn_hz_svc_view_remove(dst, size, src, dm_main_dir(), dm_main_build(), (uintptr_t)m->base, m->text_end);
        if (n < 0) r = 0xD401;
        else { plat_icache_invalidate((void *)(uintptr_t)src, size); (void)guest_release(dst, dst + size); g_npmap = n; }
    }
    pthread_mutex_unlock(&g_map_lock);
    pn_hz_svc_log_view(num == 0x74, g_flag.svc, dst, m->name, src - (uintptr_t)m->base, size, r, why);
    return r;
}
void svc_hook_views_check(void) {
    pthread_mutex_lock(&g_map_lock);
    pn_hz_svc_view_check_all(dm_main_dir(), dm_main_build(), mod_base_cb, mod_text_end_cb);
    pthread_mutex_unlock(&g_map_lock);
}
static uint32_t process_perm(uint64_t *regs) {
    uint64_t addr = regs[1], size = regs[2], perm = regs[3], pg = (uint64_t)getpagesize();
    uint32_t bad = pn_hz_svc_validate_perm_args((uint32_t)regs[0], addr, size, perm);
    if (bad) return bad;
    module_t *m = module_of((void *)(uintptr_t)addr);
    if (!m || m->nro || !pn_mem_region_contains((uintptr_t)m->base, m->size, addr, size) || ((addr | size) & (pg - 1))) return 0xD401;
    if (!m->hook) { pn_hz_svc_log_perm_refused(m->name, addr - (uintptr_t)m->base); return 0xD401; }
    if (mprotect((void *)(uintptr_t)addr, size, PROT_READ | (perm & 2 ? PROT_WRITE : 0) | (perm & 4 ? PROT_EXEC : 0))) return 0xD401;
    if (perm & 4) plat_icache_invalidate((void *)(uintptr_t)addr, size);
    pn_hz_svc_log_perm_ok(m->name, addr - (uintptr_t)m->base, size, perm);
    return 0;
}

int svc_thread(int num, uint64_t *regs);
uint64_t svc_dispatch(int num, uint64_t *regs, uint64_t orig_addr) {
    { void pn_hz_count_svc(int); pn_hz_count_svc(num); }
    mem_init();
    if (svc_thread(num, regs)) return regs[0];
    switch (num) {
    case 0x01: {
        size_t size = regs[1];
        if (size > g_heap_cap) { pn_hz_svc_log_heap_error(1, size, g_heap_cap, 0); regs[0] = 0xD001; return 0; }
        pthread_mutex_lock(&g_map_lock);
        size_t previous = atomic_load(&g_heap_cur);
        bool busy = size < previous && pn_hz_svc_map_source_busy(g_map, (size_t)g_nmap, (uintptr_t)g_heap + size, previous - size);
        size_t image = 0, bss = 0;
        mod_accounting(&image, &bss);
        uint32_t bad_heap = pn_hz_svc_heap_prepare(size, g_heap_cap, previous, busy, image, bss, APP_POOL, used_for_bss(bss), g_ml.mode, g_ml.pool);
        if (bad_heap) {
            pthread_mutex_unlock(&g_map_lock);
            regs[0] = bad_heap;
            return 0;
        }
        int rc = 0;
        if (size > previous) {
            dm_gfx_guest_open(g_heap + previous, size - previous);
            rc = mprotect(g_heap + previous, size - previous, PROT_READ | PROT_WRITE);
        } else if (size < previous) {
            atomic_store(&g_heap_cur, size);
            (void)guest_release((uintptr_t)g_heap + size, (uintptr_t)g_heap + previous);
        }
        if (rc) {
            int err = errno;
            maps_red("SetHeapSize mprotect", (uintptr_t)g_heap + previous, size - previous, err);
            die("SetHeapSize mprotect failed: req=%#zx errno=%d", size, err);
        }
        pn_hz_svc_log_heap_done(g_flag.svc, size, previous, (uintptr_t)g_heap, g_heap_cap, rc, errno);
        atomic_store(&g_heap_cur, size);
        pthread_mutex_unlock(&g_map_lock);
        regs[0] = 0;
        regs[1] = (uint64_t)g_heap;
        return 0;
    }
    case 0x02: case 0x03: {
        uint64_t addr = regs[0], size = regs[1];
        pthread_mutex_lock(&g_map_lock);
        int busy = size > UINT64_MAX - addr || (size && pn_hz_svc_map_source_busy(g_map, (size_t)g_nmap, addr, size));
        pthread_mutex_unlock(&g_map_lock);
        regs[0] = busy ? 0xD401 : 0;
        return 0;
    }
    case 0x04: {
        uint64_t dst = regs[0], src = regs[1], size = regs[2];
        uint32_t result = pn_mem_map_arguments(dst, src, size, (uintptr_t)g_stack, g_stack_cap);
        if (result) { regs[0] = result; return 0; }
        pthread_mutex_lock(&g_map_lock);
        bool dst_busy = pn_hz_svc_map_find(g_map, (size_t)g_nmap, dst, size) || pn_hz_svc_pmap_find_live(dst, size);
        bool src_busy = !dst_busy && pn_hz_svc_map_source_busy(g_map, (size_t)g_nmap, src, size);
        bool backed = dst_busy || src_busy || map_source_backed(src, size);
        char h[160] = "";
        if (!backed) {
            void dm_ue_heap_why(uint64_t a, uint64_t n, char *buf, size_t len);
            dm_ue_heap_why(src, size, h, sizeof h);
        }
        result = pn_hz_svc_map_mem_prepare(dst_busy, src_busy, backed, g_nmap, MAX_MAP, dst, src, size, h);
        if (result) {
            pthread_mutex_unlock(&g_map_lock);
            regs[0] = result;
            return 0;
        }
        uint64_t mask = (size_t)getpagesize() - 1, lo = dst & ~mask, hi = (dst + size + mask) & ~mask;
        if (mprotect((void *)lo, hi - lo, PROT_READ | PROT_WRITE)) die("MapMemory mprotect errno=%d", errno);
        dm_guest_write_prepare((void *)lo, hi - lo);
        memcpy((void *)dst, (void *)src, size);
        g_map[g_nmap++] = (PnMapEntry){dst, size, src, 0x0B};
        pthread_mutex_unlock(&g_map_lock);
        pn_hz_svc_log_map_mem(true, g_flag.svc, dst, src, size);
        regs[0] = 0;
        return 0;
    }
    case 0x05: {
        uint64_t dst = regs[0], src = regs[1], size = regs[2];
        uint32_t result = pn_mem_map_arguments(dst, src, size, (uintptr_t)g_stack, g_stack_cap);
        if (result) { regs[0] = result; return 0; }
        pthread_mutex_lock(&g_map_lock);
        int k = pn_hz_svc_map_find(g_map, (size_t)g_nmap, dst, size);
        if (!k || g_map[k - 1].base != dst || g_map[k - 1].size != size || g_map[k - 1].src != src) {
            pthread_mutex_unlock(&g_map_lock);
            LOG("UnmapMemory does not match a mapping %#llx+%#llx", dst, size);
            regs[0] = 0xD401;
            return 0;
        }
        dm_guest_write_prepare((void *)src, size);
        memcpy((void *)src, (void *)dst, size);
        pn_hz_svc_map_del(g_map, &g_nmap, (size_t)(k - 1));
        PnHostBounds b = pn_hz_svc_map_unmap_host_bounds(g_map, (size_t)g_nmap, dst, size, (uint64_t)getpagesize());
        if (b.hi > b.lo) (void)guest_release((uintptr_t)b.lo, (uintptr_t)b.hi);
        pthread_mutex_unlock(&g_map_lock);
        pn_hz_svc_log_map_mem(false, g_flag.svc, dst, src, size);
        regs[0] = 0;
        return 0;
    }
    case 0x06: {
        uint64_t mi = regs[0];
        uint64_t addr = regs[2];
        pthread_mutex_lock(&g_map_lock);
        uint64_t top = 0;
        uint64_t ssz = 0;
        plat_thread_stack(&top, &ssz);
        module_t *hit = module_of((void *)(uintptr_t)addr);
        PnModuleSpan hit_span;
        if (hit) hit_span = mod_span(hit);
        PnModuleSpan mbuf[32];
        int nf = 0;
        PnModuleSpan *sp = pack_mods(mbuf, 32, &nf);
        PnSvcQueryCtx qctx = {
            .addr = addr, .as_base = (uintptr_t)g_as, .as_size = g_reserve,
            .heap_base = (uintptr_t)g_heap, .heap_cur = atomic_load(&g_heap_cur),
            .alias_base = (uintptr_t)g_alias, .alias_cap = g_alias_cap,
            .alias_bits = (const uint64_t *)g_alias_bits,
            .maps = g_map, .nmap = (size_t)g_nmap,
            .rtld = (uintptr_t)g_rtld, .rtld_page = RTLD_PAGE,
            .stack_top = top, .stack_size = ssz,
            .hit_mod = hit ? &hit_span : NULL,
            .mods = sp, .nmod = g_nmod > 0 ? (size_t)g_nmod : 0,
        };
        PnSvcMemoryInfo out = pn_hz_svc_query_memory(&qctx);
        if (nf) free(sp);
        pthread_mutex_unlock(&g_map_lock);
        if (mi) {
            _Static_assert(sizeof out == 40, "MemoryInfo ABI size");
            memcpy((void *)(uintptr_t)mi, &out, sizeof out);
        }
        regs[0] = 0;
        regs[1] = 0;
        return 0;
    }
    case 0x2C: case 0x2D: {
        uintptr_t a = regs[0]; size_t size = regs[1];
        if (!size || ((a | size) & 0xfff) || !pn_mem_region_contains((uintptr_t)g_alias, g_alias_cap, a, size)) {
            LOG("SVC %#x outside the alias region %p+%#zx", num, (void *)a, size);
            regs[0] = 0xD401;
            return 0;
        }
        pthread_mutex_lock(&g_map_lock);
        if (num == 0x2D && pn_hz_svc_map_source_busy(g_map, (size_t)g_nmap, a, size)) { pthread_mutex_unlock(&g_map_lock); regs[0] = 0xD401; return 0; }
        uint64_t off = a - (uintptr_t)g_alias;
        int64_t need = pn_hz_svc_alias_unmapped((const uint64_t *)g_alias_bits, g_alias_cap, off, size) * 4096;
        if (num == 0x2C && pn_hz_svc_phys_map_over_limit(g_ml.mode, g_ml.pool, atomic_load(&g_heap_cur), used_beside_heap(), need)) {
            pthread_mutex_unlock(&g_map_lock);
            pn_hz_svc_log_phys_refused(size, atomic_load(&g_alias_mapped));
            regs[0] = 0x10801; return 0;
        }
        uintptr_t pg = (uintptr_t)getpagesize();
        int commit = num == 0x2C;
        PnSvcPhysPlan plan = pn_hz_svc_phys_plan(commit, (const uint64_t *)g_alias_bits, (uintptr_t)g_alias, g_alias_cap, a, size, need, pg);
        PnHostBounds hb = plan.bounds;
        int64_t d = 0;
        if (plan.changed && hb.hi > hb.lo) {
            if (commit) {
                dm_gfx_guest_open((void *)(uintptr_t)hb.lo, (size_t)(hb.hi - hb.lo));
                if (mprotect((void *)(uintptr_t)hb.lo, (size_t)(hb.hi - hb.lo), PROT_READ | PROT_WRITE)) {
                    int err = errno;
                    maps_red("MapPhysicalMemory mprotect", (uintptr_t)hb.lo, (size_t)(hb.hi - hb.lo), err);
                    die("SVC %#x mprotect %p+%#zx errno=%d", num, (void *)a, size, err);
                }
                dm_guest_write_prepare((void *)(uintptr_t)hb.lo, (size_t)(hb.hi - hb.lo));
            } else {
                d = pn_hz_svc_alias_pages((uint64_t *)g_alias_bits, g_alias_cap, off, size, false) * 4096;
                if (guest_release((uintptr_t)hb.lo, (uintptr_t)hb.hi))
                    pn_hz_svc_alias_clear_exposed(g_alias_exposed, (uintptr_t)g_alias, g_alias_cap, hb.lo, hb.hi, pg);
            }
        }
        if (commit && plan.changed) alias_initialize(off, size);
        if (g_flag.svc) LOG("%sPhysicalMemory %p+%#zx", commit ? "Map" : "Unmap", (void *)a, size);
        if (commit) pn_hz_svc_note_alias_hw(off + size, g_alias_cap);
        if (commit || !plan.changed || hb.hi <= hb.lo)
            d = pn_hz_svc_alias_pages((uint64_t *)g_alias_bits, g_alias_cap, off, size, commit != 0) * 4096;
        int64_t before = atomic_fetch_add(&g_alias_mapped, d), after = before + d;
        pthread_mutex_unlock(&g_map_lock);
        pn_hz_svc_log_alias_mapped(before, after, APP_POOL, g_ml.mode, g_ml.pool, reported_total());
        regs[0] = 0;
        return 0;
    }
    case 0x26: {
        uint32_t res = (regs[1] && regs[2] >= 4) ? *(uint32_t *)regs[1] : 0;
        module_t *mm = module_of((void *)regs[30]);
        pn_hz_svc_log_break(regs[0], res, mm ? mm->name : NULL, orig_addr);
        dm_backtrace(regs[29]);
        if (regs[0] & 0x80000000ull) return 0;
        { void pn_compile_ended(void); pn_compile_ended(); }
        _exit(42);
    }
    case 0x1E: guest_clock_read_wait(); regs[1] = guest_ticks_given(); regs[0] = g_hook_pack ? regs[1] : 0; return 0;
    case 0x27:
        if (g_flag.dbg) fprintf(stderr, "[guest] %.*s\n", (int)regs[1], (char *)regs[0]);
        regs[0] = 0;
        return 0;
    case 0x29: {
        uint64_t id = regs[1], v = 0;
        if (id == I_TotalMem || id == I_TotalNonSys || id == I_UsedMem || id == I_UsedNonSys) {
            pthread_mutex_lock(&g_map_lock);
            uint64_t used = atomic_load(&g_heap_cur) + used_beside_heap();
            uint64_t rt = reported_total(), nt = pn_mem_map_limit_lift(rt, used, REP_LIFT_MARGIN, APP_POOL, g_ml.pool);
            if (nt != rt) {
                atomic_store(&g_rep_total, nt);
                pn_hz_svc_log_rep_lift(id, rt, nt, APP_POOL, used);
            }
            v = id == I_TotalMem || id == I_TotalNonSys ? reported_total() : used;
            pthread_mutex_unlock(&g_map_lock);
        } else {
            uint64_t dm_entropy64(void);
            int thr_limit_used(void);
            PnSvcInfoSnapshot snap = {
                .ounce = dm_sdk_ounce() != 0, .hook_pack = g_hook_pack != 0,
                .alias_addr = (uint64_t)g_alias, .alias_size = g_alias_cap,
                .heap_addr = (uint64_t)g_heap, .heap_size = g_heap_cap,
                .aslr_addr = (uint64_t)g_as, .aslr_size = g_reserve,
                .stack_addr = (uint64_t)g_stack, .stack_size = g_stack_cap,
                .sys_resource = DM_GAME_SYS_RESOURCE, .threads_used = thr_limit_used(),
            };
            uint32_t rc = pn_hz_svc_getinfo_dispatch(id, snap, id == I_RandomEntropy ? dm_entropy64() : 0,
                                                     pn_env_get("DM_PROGRAM_ID"), DM_GAME_PROGRAM_ID, &regs[1]);
            regs[0] = rc;
            return 0;
        }
        regs[0] = 0;
        regs[1] = v;
        return 0;
    }
    case 0x07: {
        int dm_program_return(int index);
        if (pn_hz_svc_exit_return_to_zero(pn_hz_svc_parse_hex_u64(pn_env_get("DM_PROGRAM_ID"), DM_GAME_PROGRAM_ID)) && dm_program_return(0))
            for (;;) sleep(1);
        pn_hz_svc_log_unhandled(num, false, regs[0], regs[1], regs[2]);
        regs[0] = 0;
        return 0;
    }
    case 0x73: case 0x74: case 0x75:
        if (g_hook_pack) { regs[0] = num == 0x73 ? process_perm(regs) : process_view(num, regs); return 0; }
        __attribute__((fallthrough));
    default:
        pn_hz_svc_log_unhandled(num, true, regs[0], regs[1], regs[2]);
        regs[0] = 0;
        return 0;
    }
}
