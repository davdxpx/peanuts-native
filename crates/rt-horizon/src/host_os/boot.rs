// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Host bootstrap, fastboot environment filtering, argument setup, early preload thread, and
//! `nn::init::Start` entry sequence moved from `engine/host/main.c`.

/// Pure fastboot parser/filter shared by Android boot and host tests.
///
/// Refuses online-play keys (`PN_ONLINE*`, `PN_NEXTENDO_*`) so only the launcher may supply them.
pub(crate) fn parse_fastboot_pairs(spec: &str) -> Vec<(&str, &str, bool)> {
    let mut out = Vec::new();
    for kv in spec.split(' ').filter(|s| !s.is_empty()) {
        let Some((k, v)) = kv.split_once('=') else {
            continue;
        };
        let refused = k.starts_with("PN_ONLINE") || k.starts_with("PN_NEXTENDO_");
        out.push((k, v, refused));
    }
    out
}

#[cfg(target_os = "android")]
mod android {
    use super::parse_fastboot_pairs;
    use core::ffi::{CStr, CString, c_char, c_int, c_void};
    use core::ptr::{null, null_mut};
    use core::sync::atomic::{AtomicBool, Ordering::*};
    use rt_config::log::log;

    /// Matches `struct dm_flags` in `engine/host/dm.h`.
    #[repr(C)]
    pub struct DmFlags {
        pub thr: c_int,
        pub svc: c_int,
        pub fs: c_int,
        pub dbg: c_int,
        pub imports: c_int,
        pub bootprof: c_int,
    }

    /// Profile values passed from the thin `engine/host/main.c` macro shim.
    #[repr(C)]
    pub struct PnBootProfile {
        pub runtime_profile: c_int,
        pub mod_libs: *const c_char,
        pub dmsh_chain: *const c_char,
        pub game_id: *const c_char,
        pub game_env: *const c_char,
        pub game_romfs_subst: *const c_char,
        pub game_args: *const c_char,
        pub fastboot_env: *const c_char,
        pub game_program_id: u64,
        pub app_pool: u64,
        pub shader_key_skip_off: u32,
        pub shader_key_skip_len: u32,
        pub tex_flush_upload: c_int,
        pub render_cond: c_int,
        pub fps_hold: c_int,
        pub present_display: c_int,
        pub opmode: c_int,
        pub perf_boost: c_int,
        pub fps_target: c_int,
        pub fps_limit: c_int,
        pub ue_fps_cvar: *const c_char,
        pub fps_steps: *const c_void,
        pub nfps_steps: u32,
        pub display_versions: *const c_void,
        pub ndisplay_versions: u32,
        pub ikb_appear_delay: c_int,
        pub ikb_word_guard: c_int,
        pub avc_low_latency: c_int,
        pub movie_nv12_colorspace: c_int,
        pub audio_clock_own: i32,
        pub alloc_big_align: c_int,
        pub ue_texture_pool: u32,
        pub nmod: u32,
        pub modules: *const *const c_char,
        pub flags_out: *mut DmFlags,
        pub t0_ns_out: *mut u64,
        pub decoder_run: Option<unsafe extern "C" fn(c_int)>,
        pub ue_cvar_install: Option<unsafe extern "C" fn()>,
        pub ue_malloc_install: Option<unsafe extern "C" fn()>,
        pub fill_profile: Option<unsafe extern "C" fn(*mut PnBootProfile)>,
        pub env_str: Option<unsafe extern "C" fn(*const c_char, *mut c_char, usize) -> c_int>,
    }

    #[repr(C)]
    struct PnNvnProfileC {
        app_pool: u64,
        key_skip_offset: u32,
        key_skip_length: u32,
        flushed_textures: c_int,
        render_condition: c_int,
        hold_frames: c_int,
        every_tick: c_int,
    }

    #[repr(C)]
    struct PnAppProfileC {
        opmode: c_int,
        perf_boost: bool,
        fps_target: c_int,
        fps_limit: c_int,
        present_display: bool,
        ue_fps_cvar: *const c_char,
        fps_steps: *const c_void,
        nfps_steps: u32,
        display_versions: *const c_void,
        ndisplay_versions: u32,
    }

    unsafe extern "C" {
        fn pn_rt_env_refresh();
        fn pn_rt_env_get(key: *const c_char) -> *const c_char;
        fn pn_rt_env_set_override(key: *const c_char, val: *const c_char);
        fn profile_rt_load(path: *const c_char) -> *const c_char;
        fn profile_rt_env_overrides(out: *mut c_char, n: usize);
        fn profile_rt_load_seed(path: *const c_char) -> *const c_char;
        fn pn_hz_host_os_init(
            env: *const c_char,
            program_id: u64,
            game_id: *const c_char,
            romfs_subst: *const c_char,
        );
        fn pn_hz_ikb_profile(appear_delay: c_int, word_guard: c_int);
        fn pn_hz_movie_profile(low_latency: c_int, nv12_cs: c_int);
        fn pn_nvn_profile(p: *const PnNvnProfileC);
        fn pn_hz_app_profile(p: *const PnAppProfileC);
        fn pn_companion_profile(program_id: u64, audio_clock_own: i32);
        fn pn_mem_sa_init(big_align: c_int);
        fn now_ns() -> u64;
        fn plat_process_age_ns() -> i64;
        fn plat_build_commit(out: *mut c_char, n: usize);
        fn crash_install();
        fn crash_thread_init();
        fn crash_set_dump_hook(f: unsafe extern "C" fn());
        fn crash_set_thread_line(f: unsafe extern "C" fn(*mut c_char, usize) -> c_int);
        fn svc_thread_dump();
        fn svc_thread_crashed(b: *mut c_char, n: usize) -> c_int;
        fn dm_term_install();
        fn pn_hz_pack_modules(
            dir: *const c_char,
            buf: *mut c_char,
            cap: usize,
            names: *mut *const c_char,
            max: usize,
        ) -> c_int;
        fn load_modules(dir: *const c_char, names: *const *const c_char, n: c_int);
        fn dm_main_build() -> *const c_char;
        fn pn_pnk_tune_init_from_env(build_id: *const c_char);
        fn dm_cheats_init(program_id: u64);
        fn dm_sdk_major() -> c_int;
        fn probe_install();
        fn hid_keys_init();
        fn stubs_report();
        fn loader_hash_log();
        fn dm_mod_load(libs: *const c_char, live: *const c_void) -> *const c_void;
        fn dm_fps_state_apply();
        fn front_run(guest: unsafe extern "C" fn());
        fn guest_thread_init();
        fn guest_gate_stack(own_stack: c_int);
        fn guest_sym(name: *const c_char) -> *mut c_void;
        fn svc_thread_main_init() -> u32;
        fn dm_legacy_stack_region();
        fn run_module_inits();
        fn dm_guest_spawn_selftest();
    }

    type Fn0 = unsafe extern "C" fn();
    type Fn2 = unsafe extern "C" fn(u64, u64);
    type FnP = unsafe extern "C" fn(*mut c_void);

    static mut G_ARGV: [*mut c_char; 64] = [null_mut(); 64];
    static mut G_ARGC: c_int = 1;
    static mut G_PM: [u8; 512] = [0; 512];
    static mut G_RACE_KEYS: [libc::pthread_key_t; 512] = [0; 512];
    static mut G_RACE_N: usize = 0;
    static mut G_RACE_WANT: usize = 0;
    static mut G_BOOTPROF: bool = false;

    static PRE_STARTED: AtomicBool = AtomicBool::new(false);
    static mut PRE_ARGC: c_int = 0;
    static mut PRE_ARGV: *mut *mut c_char = null_mut();
    static mut PRE_TH: libc::pthread_t = 0;
    static mut PRE_PROFILE: *mut PnBootProfile = null_mut();

    fn append_args(spec: &str, split_tabs: bool) {
        let iter = if split_tabs {
            spec.split([' ', '\t']).collect::<Vec<_>>()
        } else {
            spec.split(' ').collect::<Vec<_>>()
        };
        for tok in iter.into_iter().filter(|s| !s.is_empty()) {
            let argc = unsafe { G_ARGC };
            if argc >= 63 {
                break;
            }
            if let Ok(cs) = CString::new(tok) {
                unsafe {
                    G_ARGV[argc as usize] = cs.into_raw();
                    G_ARGC = argc + 1;
                }
            }
        }
    }

    fn cstr_opt<'a>(p: *const c_char) -> Option<&'a CStr> {
        if p.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(p) })
        }
    }

    fn die(msg: &str) -> ! {
        log(format_args!("FATAL {msg}"));
        unsafe { libc::abort() };
    }

    fn req(name: &CStr) -> *mut c_void {
        let p = unsafe { guest_sym(name.as_ptr()) };
        if p.is_null() {
            die(&format!("missing symbol {}", name.to_string_lossy()));
        }
        p
    }

    unsafe extern "C" fn keyrace_thread(_unused: *mut c_void) -> *mut c_void {
        let want = unsafe { G_RACE_WANT };
        for _ in 0..want {
            let n = unsafe { G_RACE_N };
            if unsafe { libc::pthread_key_create(&raw mut G_RACE_KEYS[n], None) } != 0 {
                break;
            }
            unsafe { G_RACE_N = n + 1 };
        }
        null_mut()
    }

    fn fastboot_apply(spec_ptr: *const c_char) {
        let e = cstr_opt(unsafe { pn_rt_env_get(c"DM_FASTBOOT".as_ptr()) });
        let Some(e) = e else {
            return;
        };
        if e.to_bytes() == b"0" {
            return;
        }
        let spec = cstr_opt(spec_ptr)
            .and_then(|s| s.to_str().ok())
            .unwrap_or("");
        if spec.is_empty() {
            log(format_args!(
                "[RED] DM_FASTBOOT: the game profile has no fastboot_env"
            ));
            return;
        }
        for (k, v, refused) in parse_fastboot_pairs(spec) {
            if refused {
                log(format_args!(
                    "[RED] DM_FASTBOOT: {k}: online play's keys are the launcher's, not taken"
                ));
                continue;
            }
            let (Ok(ck), Ok(cv)) = (CString::new(k), CString::new(v)) else {
                continue;
            };
            let existing = cstr_opt(unsafe { pn_rt_env_get(ck.as_ptr()) });
            if let Some(had) = existing {
                log(format_args!(
                    "DM_FASTBOOT: {k}={} (set by the environment, kept)",
                    had.to_string_lossy()
                ));
            } else {
                unsafe {
                    libc::setenv(ck.as_ptr(), cv.as_ptr(), 0);
                    pn_rt_env_set_override(ck.as_ptr(), cv.as_ptr());
                }
                log(format_args!("DM_FASTBOOT: {k}={v}"));
            }
        }
    }

    unsafe extern "C" fn guest_main() {
        let profile = unsafe { PRE_PROFILE };
        let dec = if profile.is_null() {
            None
        } else {
            unsafe { (*profile).decoder_run }
        };
        unsafe {
            guest_thread_init();
            guest_gate_stack(0);
            if let Some(f) = dec {
                f(0);
            }
            let hmain = svc_thread_main_init();
            let init_libc0: Fn0 = core::mem::transmute(req(c"_init_libc0"));
            init_libc0();
            log(format_args!(">>> nnosInitialize"));
            let nnos_init: Fn2 = core::mem::transmute(req(c"nnosInitialize"));
            nnos_init(u64::from(hmain), 0);
            dm_legacy_stack_region();
            let init_libc1: Fn0 = core::mem::transmute(req(c"_init_libc1"));
            init_libc1();
            log(format_args!(">>> nninitInitializeSdkModule"));
            let init_sdk: Fn0 = core::mem::transmute(req(c"nninitInitializeSdkModule"));
            init_sdk();
            let set_argc: FnP = core::mem::transmute(req(c"_ZN2nn2os11SetHostArgcEi"));
            set_argc(G_ARGC as usize as *mut c_void);
            let set_argv: FnP = core::mem::transmute(req(c"_ZN2nn2os11SetHostArgvEPPc"));
            set_argv((&raw mut G_ARGV).cast());
            log(format_args!(">>> nninitStartup"));
            let startup: Fn0 = core::mem::transmute(req(c"nninitStartup"));
            startup();
            let init_libc2: Fn0 = core::mem::transmute(req(c"_init_libc2"));
            init_libc2();
            run_module_inits();
            dm_guest_spawn_selftest();
            if let Some(f) = dec {
                f(1);
            }
            log(format_args!(">>> nnMain"));
            let nn_main: Fn2 = core::mem::transmute(req(c"nnMain"));
            nn_main(G_ARGC as u64, (&raw mut G_ARGV) as u64);
            log(format_args!("nnMain returned"));
        }
    }

    fn host_preload(argc: c_int, argv: *mut *mut c_char, p_ptr: *mut PnBootProfile) {
        unsafe { pn_rt_env_refresh() };
        let mut p = unsafe { &mut *p_ptr };
        if p.runtime_profile != 0 {
            let pp = cstr_opt(unsafe { pn_rt_env_get(c"DM_PROFILE_PATH".as_ptr()) });
            let Some(pp) = pp.filter(|s| !s.is_empty()) else {
                die(
                    "[RED] DM_RUNTIME_PROFILE build with no DM_PROFILE_PATH: the generic host has no game profile to load",
                );
            };
            let err = cstr_opt(unsafe { profile_rt_load(pp.as_ptr()) });
            if let Some(e) = err {
                die(&format!(
                    "[RED] profile: {} ({})",
                    e.to_string_lossy(),
                    pp.to_string_lossy()
                ));
            }
            let mut ov = [0u8; 256];
            unsafe { profile_rt_env_overrides(ov.as_mut_ptr().cast(), ov.len()) };
            if ov[0] != 0 {
                let end = ov.iter().position(|&b| b == 0).unwrap_or(ov.len());
                log(format_args!(
                    "profile: environment overrides {}",
                    String::from_utf8_lossy(&ov[..end])
                ));
            }
            let seed = unsafe { pn_rt_env_get(c"DM_PROFILE_SEED".as_ptr()) };
            if let Some(sw) = cstr_opt(unsafe { profile_rt_load_seed(seed) }) {
                log(format_args!("[RED] {}", sw.to_string_lossy()));
            }
        }
        // Populate DM_GAME_* / g_profile fields strictly after profile_rt_load().
        if let Some(fill) = p.fill_profile {
            unsafe { fill(p_ptr) };
            p = unsafe { &mut *p_ptr };
        }
        let mono = unsafe { now_ns() };
        let age = unsafe { plat_process_age_ns() };
        let t0 = if age > 0 {
            mono.wrapping_sub(age as u64)
        } else {
            mono
        };
        if !p.t0_ns_out.is_null() {
            unsafe { *p.t0_ns_out = t0 };
        }
        fastboot_apply(p.fastboot_env);
        unsafe {
            pn_hz_host_os_init(p.game_env, p.game_program_id, p.game_id, p.game_romfs_subst);
            pn_hz_ikb_profile(p.ikb_appear_delay, p.ikb_word_guard);
            pn_hz_movie_profile(p.avc_low_latency, p.movie_nv12_colorspace);
            pn_nvn_profile(&PnNvnProfileC {
                app_pool: p.app_pool,
                key_skip_offset: p.shader_key_skip_off,
                key_skip_length: p.shader_key_skip_len,
                flushed_textures: p.tex_flush_upload,
                render_condition: p.render_cond,
                hold_frames: p.fps_hold,
                every_tick: p.present_display,
            });
            pn_hz_app_profile(&PnAppProfileC {
                opmode: p.opmode,
                perf_boost: p.perf_boost != 0,
                fps_target: p.fps_target,
                fps_limit: p.fps_limit,
                present_display: p.present_display != 0,
                ue_fps_cvar: p.ue_fps_cvar,
                fps_steps: p.fps_steps,
                nfps_steps: p.nfps_steps,
                display_versions: p.display_versions,
                ndisplay_versions: p.ndisplay_versions,
            });
            pn_companion_profile(p.game_program_id, p.audio_clock_own);
            pn_mem_sa_init(p.alloc_big_align);
        }
        let env_set = |k: &CStr| !unsafe { pn_rt_env_get(k.as_ptr()) }.is_null();
        let bootprof = env_set(c"DM_BOOTPROF");
        unsafe { G_BOOTPROF = bootprof };
        if !p.flags_out.is_null() {
            unsafe {
                *p.flags_out = DmFlags {
                    thr: c_int::from(env_set(c"DM_THR")),
                    svc: c_int::from(env_set(c"DM_SVC")),
                    fs: c_int::from(env_set(c"DM_FS")),
                    dbg: c_int::from(env_set(c"DM_DBG")),
                    imports: c_int::from(env_set(c"DM_IMPORTS")),
                    bootprof: c_int::from(bootprof),
                };
            }
        }
        if argc < 2 {
            die("usage: dmhost <dir> [mod...] [-- game arguments...]");
        }
        if env_set(c"DM_FIXED_TIME") {
            unsafe { libc::setenv(c"TZ".as_ptr(), c"UTC".as_ptr(), 1) };
        }
        let mut rl = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut rl) } == 0 && rl.rlim_cur < 4096 {
            let was = rl.rlim_cur;
            rl.rlim_cur = rl.rlim_max.min(4096);
            if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &rl) } != 0 {
                log(format_args!("open file limit {was} could not be raised"));
            }
        }
        unsafe {
            crash_install();
            let mut cs = [0u8; 64];
            cs[..b"not recorded".len()].copy_from_slice(b"not recorded");
            plat_build_commit(cs.as_mut_ptr().cast(), cs.len());
            let cs_end = cs.iter().position(|&b| b == 0).unwrap_or(cs.len());
            let gid = cstr_opt(p.game_id)
                .and_then(|s| s.to_str().ok())
                .unwrap_or("");
            let chain = cstr_opt(p.dmsh_chain)
                .and_then(|s| s.to_str().ok())
                .unwrap_or("");
            log(format_args!(
                "build: commit {}, shader chain {chain}, profile {gid}",
                String::from_utf8_lossy(&cs[..cs_end])
            ));
        }
        if let Some(race) = cstr_opt(unsafe { pn_rt_env_get(c"DM_TEST_KEYRACE".as_ptr()) }) {
            if let Ok(s) = race.to_str() {
                if !s.is_empty() {
                    let want = s.parse::<usize>().unwrap_or(0).min(512);
                    unsafe { G_RACE_WANT = want };
                    let mut th: libc::pthread_t = 0;
                    if unsafe { libc::pthread_create(&mut th, null(), keyrace_thread, null_mut()) }
                        != 0
                    {
                        die("DM_TEST_KEYRACE cannot start its thread");
                    }
                    unsafe { libc::pthread_detach(th) };
                }
            }
        }
        unsafe {
            dm_term_install();
            crash_set_dump_hook(svc_thread_dump);
            crash_set_thread_line(svc_thread_crashed);
            G_ARGV[0] = c"game".as_ptr().cast_mut();
            G_ARGC = 1;
        }
        let mut names: Vec<*const c_char> = Vec::with_capacity(argc as usize + p.nmod as usize);
        let mut i = 2isize;
        while i < argc as isize {
            let arg = unsafe { *argv.offset(i) };
            if unsafe { libc::strcmp(arg, c"--".as_ptr()) } == 0 {
                break;
            }
            names.push(arg);
            i += 1;
        }
        if i < argc as isize && unsafe { libc::strcmp(*argv.offset(i), c"--".as_ptr()) } == 0 {
            i += 1;
            while i < argc as isize && unsafe { G_ARGC } < 63 {
                unsafe {
                    G_ARGV[G_ARGC as usize] = *argv.offset(i);
                    G_ARGC += 1;
                }
                i += 1;
            }
        } else if let Some(ga) = cstr_opt(p.game_args).filter(|s| !s.is_empty()) {
            if let Ok(s) = ga.to_str() {
                append_args(s, false);
            }
            log(format_args!(
                "game arguments from the game profile: {}",
                ga.to_string_lossy()
            ));
        }
        if let Some(add) = cstr_opt(unsafe { pn_rt_env_get(c"DM_GAME_ARGS_ADD".as_ptr()) }) {
            if !add.is_empty() {
                if let Ok(s) = add.to_str() {
                    append_args(s, true);
                }
                log(format_args!(
                    "game arguments added: {}",
                    add.to_string_lossy()
                ));
            }
        }
        let dir = unsafe { *argv.offset(1) };
        if names.is_empty() {
            names.resize(p.nmod as usize, null());
            let got = unsafe {
                pn_hz_pack_modules(
                    dir,
                    (&raw mut G_PM).cast(),
                    512,
                    names.as_mut_ptr(),
                    p.nmod as usize,
                )
            };
            names.truncate(got.max(0) as usize);
        }
        if names.is_empty() && !p.modules.is_null() {
            for k in 0..p.nmod as usize {
                names.push(unsafe { *p.modules.add(k) });
            }
        }
        unsafe {
            load_modules(dir, names.as_ptr(), names.len() as c_int);
            pn_pnk_tune_init_from_env(dm_main_build());
            if let Some(f) = p.ue_cvar_install {
                f();
            }
            dm_cheats_init(p.game_program_id);
            dm_sdk_major();
            let ta = now_ns();
            probe_install();
            hid_keys_init();
            let tb = now_ns();
            stubs_report();
            if G_BOOTPROF {
                log(format_args!(
                    "breakdown (after loading): probes / keys {:.1} ms, stub report {:.1} ms",
                    (tb.wrapping_sub(ta)) as f64 / 1e6,
                    (now_ns().wrapping_sub(tb)) as f64 / 1e6
                ));
            }
            loader_hash_log();
            if let Some(f) = p.ue_malloc_install {
                f();
            }
            let live = match p.env_str {
                Some(f) => f as *const () as *const c_void,
                None => null(),
            };
            dm_mod_load(p.mod_libs, live);
        }
    }

    unsafe extern "C" fn preload_thread(_arg: *mut c_void) -> *mut c_void {
        host_preload(unsafe { PRE_ARGC }, unsafe { PRE_ARGV }, unsafe {
            PRE_PROFILE
        });
        null_mut()
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn pn_hz_boot_preload_start(
        argc: c_int,
        argv: *mut *mut c_char,
        profile: *mut PnBootProfile,
    ) {
        if profile.is_null() || PRE_STARTED.swap(true, AcqRel) {
            return;
        }
        unsafe {
            PRE_PROFILE = profile;
            PRE_ARGC = argc;
            PRE_ARGV = libc::calloc(argc as usize + 1, core::mem::size_of::<*mut c_char>()).cast();
            for i in 0..argc as isize {
                *PRE_ARGV.offset(i) = libc::strdup(*argv.offset(i));
            }
            let mut attr: libc::pthread_attr_t = core::mem::zeroed();
            libc::pthread_attr_init(&mut attr);
            libc::pthread_attr_setstacksize(&mut attr, 8 << 20);
            if libc::pthread_create(&mut PRE_TH, &attr, preload_thread, null_mut()) != 0 {
                die("dm_host_preload_start: cannot start the thread");
            }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn pn_hz_boot_main(
        argc: c_int,
        argv: *mut *mut c_char,
        profile: *mut PnBootProfile,
    ) -> c_int {
        if profile.is_null() {
            die("missing boot profile");
        }
        unsafe { PRE_PROFILE = profile };
        if !unsafe { pn_rt_env_get(c"DM_PRELOAD".as_ptr()) }.is_null() {
            unsafe { pn_hz_boot_preload_start(argc, argv, profile) };
        }
        if PRE_STARTED.load(Acquire) {
            unsafe { libc::pthread_join(PRE_TH, null_mut()) };
            let mut same = argc == unsafe { PRE_ARGC };
            let mut i = 0isize;
            while same && i < argc as isize {
                same = unsafe { libc::strcmp(*argv.offset(i), *PRE_ARGV.offset(i)) } == 0;
                i += 1;
            }
            if !same {
                die("[RED] dm_host_preload_start arguments differ from main's");
            }
            unsafe { crash_thread_init() };
            log(format_args!(
                "host loading already finished early in the background (dm_host_preload_start)"
            ));
        } else {
            host_preload(argc, argv, profile);
        }
        unsafe {
            dm_fps_state_apply();
            front_run(guest_main);
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fastboot_refuses_online_and_nextendo_keys() {
        let got = parse_fastboot_pairs(
            "DM_VK_ENC=1 PN_ONLINE=1 PN_ONLINE_UNVERIFIED=1 PN_NEXTENDO_SERVER=x PN_NEXTENDO_TOKEN=secret DM_FPS=60",
        );
        assert_eq!(
            got,
            vec![
                ("DM_VK_ENC", "1", false),
                ("PN_ONLINE", "1", true),
                ("PN_ONLINE_UNVERIFIED", "1", true),
                ("PN_NEXTENDO_SERVER", "x", true),
                ("PN_NEXTENDO_TOKEN", "secret", true),
                ("DM_FPS", "60", false),
            ]
        );
    }

    #[test]
    fn fastboot_skips_malformed_tokens_and_empty_spacing() {
        let got = parse_fastboot_pairs("  NOEQ  A=1  B=x=y  ");
        assert_eq!(got, vec![("A", "1", false), ("B", "x=y", false)]);
    }
}
