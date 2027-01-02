// Thin profile-macro bridge to crates/rt-horizon/src/host_os/boot.rs.
#include "dm.h"
#include "../include/pn_memory.h"
#include "../include/pn_nvn.h"
#include "../gfx/nvn/dmsh_chain.h"
#ifndef DM_MOD_LIBS
#define DM_MOD_LIBS ""
#endif

struct dm_flags g_flag;
uint64_t g_t0_ns;

typedef struct PnBootProfile {
    int runtime_profile;
    const char *mod_libs;
    const char *dmsh_chain;
    const char *game_id;
    const char *game_env;
    const char *game_romfs_subst;
    const char *game_args;
    const char *fastboot_env;
    uint64_t game_program_id;
    uint64_t app_pool;
    uint32_t shader_key_skip_off;
    uint32_t shader_key_skip_len;
    int tex_flush_upload;
    int render_cond;
    int fps_hold;
    int present_display;
    int opmode;
    int perf_boost;
    int fps_target;
    int fps_limit;
    const char *ue_fps_cvar;
    const void *fps_steps;
    uint32_t nfps_steps;
    const void *display_versions;
    uint32_t ndisplay_versions;
    int ikb_appear_delay;
    int ikb_word_guard;
    int avc_low_latency;
    int movie_nv12_colorspace;
    int32_t audio_clock_own;
    int alloc_big_align;
    uint32_t ue_texture_pool;
    uint32_t nmod;
    const char *const *modules;
    struct dm_flags *flags_out;
    uint64_t *t0_ns_out;
    void (*decoder_run)(int after_init);
    void (*ue_cvar_install)(void);
    void (*ue_malloc_install)(void);
    void (*fill_profile)(struct PnBootProfile *p);
    int (*env_str)(const char *key, char *out, size_t n);
} PnBootProfile;

void pn_hz_boot_preload_start(int argc, char **argv, PnBootProfile *profile);
int pn_hz_boot_main(int argc, char **argv, PnBootProfile *profile);

static void boot_decoder_run(int after_init) {
    module_t *m = g_mod;
    module_t *end = g_mod + g_nmod;
    while (m < end && strcmp(m->name, "main")) m++;
    const PnDecoderMain *dec = m == end ? NULL : &(PnDecoderMain){
        {m->base, m->text_end, m->ro_off, m->data_off},
        module_sym(m, "LZ5_decompress_safe"),
    };
    pn_hz_decoder_run(dec, after_init != 0);
}

static void boot_ue_cvar_install(void) {
    for (int i = 0; i < g_nmod; i++) {
        if (!strcmp(g_mod[i].name, "main")) {
            pn_hz_ue_cvar_main(
                g_mod[i].base,
                g_mod[i].ue_cvar,
                (size_t)g_mod[i].n_ue_cvar,
                DM_GAME_UE_TEXTURE_POOL,
                pn_mem_ue_pool_target_mb(DM_GAME_UE_TEXTURE_POOL, false),
                plat_mem_read,
                dm_guest_write_prepare);
        }
    }
}

static void boot_ue_malloc_install(void) {
    int dm_guest_as_contains(uintptr_t a);
    int dm_map_source_overlap(uint64_t addr, uint64_t size, uint64_t *s, uint64_t *n);
    static const PnUeHost ue_host = {
        plat_zone_create, plat_zone_malloc, plat_zone_memalign, plat_zone_realloc,
        plat_zone_free, plat_malloc_size, plat_malloc_good_size, plat_mem_region,
        dm_guest_as_contains, dm_map_source_overlap, guest_sym,
        gate_obs_present, gate_obs_set, OBS_UE_MALLOC,
    };
    const module_t *m = g_mod;
    const module_t *end = g_mod + g_nmod;
    while (m < end && strcmp(m->name, "main")) m++;
    const PnUeModule *mod = m == end ? NULL : &(PnUeModule){
        m->base, m->build_id, {m->text_end, m->ro_off, m->data_off, m->size},
        m->ue_malloc_vt, m->ue_malloc_slot, m->ue_malloc_self, m->ue_malloc_self_ptr,
        m->ue_tls_alloc, m->ue_tls_free, m->ue3_gmalloc_obj, m->ue3_gmalloc_vt,
        m->ue3_gmalloc_cut,
    };
    dm_ue_malloc_install(mod, &ue_host);
}

static void fill_boot_profile(PnBootProfile *p) {
#ifdef DM_RUNTIME_PROFILE
    static const char *mod_names[64];
    p->fps_steps = g_profile.fps_steps;
    p->display_versions = g_profile.display_versions;
    p->ndisplay_versions = g_profile.ndisplay_versions;
    for (uint32_t k = 0; k < (uint32_t)DM_GAME_NMOD && k < 64; k++) mod_names[k] = g_profile.modules[k];
    p->modules = mod_names;
#else
    static const PnFpsStepsRow steps[] = DM_GAME_FPS_STEPS;
    static const PnDisplayVersion versions[] = {DM_GAME_DISPLAY_VERSIONS};
    static const char *def_mods[] = DM_GAME_MODULES;
    p->fps_steps = steps;
    p->display_versions = versions;
    p->ndisplay_versions = (uint32_t)(sizeof versions / sizeof *versions);
    p->modules = def_mods;
#endif
    p->game_id = DM_GAME_ID;
    p->game_env = DM_GAME_ENV;
    p->game_romfs_subst = DM_GAME_ROMFS_SUBST;
    p->game_args = DM_GAME_ARGS;
    p->fastboot_env = DM_GAME_FASTBOOT_ENV;
    p->game_program_id = DM_GAME_PROGRAM_ID;
    p->app_pool = DM_GAME_APP_POOL;
    p->shader_key_skip_off = DM_GAME_SHADER_KEY_SKIP_OFF;
    p->shader_key_skip_len = DM_GAME_SHADER_KEY_SKIP_LEN;
    p->tex_flush_upload = DM_GAME_TEX_FLUSH_UPLOAD;
    p->render_cond = DM_GAME_RENDER_COND;
    p->fps_hold = DM_GAME_FPS_HOLD;
    p->present_display = DM_GAME_PRESENT_DISPLAY;
    p->opmode = (int)DM_GAME_OPMODE;
    p->perf_boost = DM_GAME_PERF_BOOST != 0;
    p->fps_target = (int)DM_GAME_FPS_TARGET;
    p->fps_limit = (int)DM_GAME_FPS_LIMIT;
    p->ue_fps_cvar = DM_GAME_UE_FPS_CVAR;
    p->nfps_steps = (uint32_t)DM_GAME_NFPS_STEPS;
    p->ikb_appear_delay = DM_GAME_IKB_APPEAR_DELAY;
    p->ikb_word_guard = DM_GAME_IKB_WORD_GUARD;
    p->avc_low_latency = DM_GAME_AVC_LOW_LATENCY;
    p->movie_nv12_colorspace = DM_GAME_MOVIE_NV12_COLORSPACE;
    p->audio_clock_own = DM_GAME_AUDIO_CLOCK_OWN;
    p->alloc_big_align = DM_GAME_ALLOC_BIG_ALIGN;
    p->ue_texture_pool = DM_GAME_UE_TEXTURE_POOL;
    p->nmod = (uint32_t)DM_GAME_NMOD;
}

static PnBootProfile *boot_profile(void) {
    static PnBootProfile p;
#ifdef DM_RUNTIME_PROFILE
    p.runtime_profile = 1;
#else
    p.runtime_profile = 0;
#endif
    p.mod_libs = DM_MOD_LIBS;
    p.dmsh_chain = DMSH_CHAIN;
    p.flags_out = &g_flag;
    p.t0_ns_out = &g_t0_ns;
    p.decoder_run = boot_decoder_run;
    p.ue_cvar_install = boot_ue_cvar_install;
    p.ue_malloc_install = boot_ue_malloc_install;
    int nxhost_env_str(const char *, char *, size_t) __attribute__((weak));
    p.fill_profile = fill_boot_profile;
    p.env_str = nxhost_env_str;
    return &p;
}

void dm_host_preload_start(int argc, char **argv) {
    pn_hz_boot_preload_start(argc, argv, boot_profile());
}

int main(int argc, char **argv) {
    return pn_hz_boot_main(argc, argv, boot_profile());
}
