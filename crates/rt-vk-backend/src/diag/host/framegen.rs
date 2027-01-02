// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 davdxpx
//! Frame generation host controller (retired `engine/gfx/vk_android/vka_framegen.c`).
//!
//! Runs on the present thread: selects a backend (`lsfg`, `lsfg4`, `zerofg`, or `auto`), manages
//! output images and command-buffer slots, paces generated frames through `rt-framegen`, submits
//! with Turnip/KGSL timeline pre-wait strictly before taking `V.qmu`, and dumps debug PNGs when
//! `DM_LSFG_DUMP` is active.

use super::readiness::answers::{Answer, FEATURES, FEATURES_12, FEATURES_13, PROPERTIES};
use super::readiness::answers::{PROPERTIES_11, PROPERTIES_13};
use super::replay::{
    now_ns, vka_hang_ns, vka_hung, vka_mem_type, vka_replay_device, vka_rs_q, vka_rt_live,
    vka_tex_acquire, vka_tex_drop,
};
use super::vk::{
    self, ACCESS_HOST_READ, ASPECT_COLOR, AllocateInfo, BeginInfo, BufferImageCopy, BufferInfo,
    CommandBufferInfo, FenceInfo, FormatProperties, Handle, ImageBlit, ImageCopy, ImageInfo,
    ImageViewInfo, LAYOUT_GENERAL, MemoryBarrier, MemoryRequirements, ONE_TIME_SUBMIT, Range,
    STAGE_ALL, STAGE_HOST, vka_fn,
};
use super::{lock, red, say};
use crate::framegen::{
    PnVkbFgBackend, PnVkbFgDebugImage, PnVkbFgDevice, PnVkbFgDumpImg, PnVkbFgSettings, PnVkbFgSize,
    pn_vkb_fg_backend_ask_live, pn_vkb_fg_backend_name, pn_vkb_fg_clamp_period, pn_vkb_fg_device,
    pn_vkb_fg_dump_plan, pn_vkb_fg_dump_take, pn_vkb_fg_dump_write_all, pn_vkb_fg_eff_flow,
    pn_vkb_fg_format_status, pn_vkb_fg_image_usable, pn_vkb_fg_load_log, pn_vkb_fg_out_period_step,
    pn_vkb_fg_own_fmt, pn_vkb_fg_own_fmt_usable, pn_vkb_fg_reason_get, pn_vkb_fg_reason_set,
    pn_vkb_fg_settings_init, pn_vkb_fg_settings_set, pn_vkb_fg_submit_failed,
    pn_vkb_fg_throttle_log, pn_vkb_fg_want_period, pn_vkb_lsfg31_check, pn_vkb_lsfg31_load,
    pn_vkb_lsfg31_ready, pn_vkb_zfg_device, resolve_crop, should_prewait, teardown_can_run,
    vka_fg_lsfg4,
};
use crate::texture::{PnVkbFn, formats::pn_vkb_tex_format, pn_vkb_slot_begin, pn_vkb_slot_create};
use rt_config::env_store::pn_rt_env_get;
use rt_framegen::backend::{
    PN_FG_ASK_LSFG, PN_FG_ASK_LSFG4, PN_FG_ASK_UNKNOWN, PN_FG_ASK_ZEROFG, PN_FG_BACKEND_LSFG,
    PN_FG_BACKEND_LSFG4, PN_FG_BACKEND_ZEROFG, PN_FG_NBACKENDS, pn_fg_backend_ask,
    pn_fg_backend_ask_name, pn_fg_backend_gives_way, pn_fg_backend_order,
    pn_fg_backend_state_when_off, pn_fg_backend_switch,
};
use rt_framegen::pacer::{
    PN_LSFG_MAX_GENERATIONS, PnFgPaceInput, PnFgPaceOutput, PnFgPacer, pn_fg_pacer_init,
    pn_fg_pacer_step, pn_fg_wait_bounded,
};
use rt_framegen::{PN_LSFG_NMODULES, PnLsfgShaderArchive, PnLsfgShaderModule};
use rt_gpu_hal::live::{vka_hal_live_lsfg_flow_pct, vka_hal_live_lsfg_paused};
use rt_gpu_hal::state::vka_hal_recommended_flow_pct;
use rt_texture::format::{PnFormatPlan, PnTexDecode, vk as fmt_vk};
use rt_texture::image::{PnTexImg, VkDeviceMemory_T, VkImage_T};
use rt_texture::res_scale::pn_tex_rs_region;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::{size_of, transmute};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

const NFG: usize = 4;
const NVN_TEXTURE_TARGET_2D: i32 = 1;
const STAGE_TRANSFER: u32 = 0x1000;
const ACCESS_TRANSFER_WRITE: u32 = 0x1000;
const USAGE_TRANSFER_SRC: u32 = 1;
const USAGE_TRANSFER_DST: u32 = 2;
const USAGE_SAMPLED: u32 = 4;
const USAGE_STORAGE: u32 = 8;
const VIEW_2D: i32 = 1;
const VK_API_VERSION_1_0: u32 = 1 << 22;
const VK_SUCCESS: i32 = 0;
const VK_TIMEOUT: i32 = 2;
const VK_ERROR_OUT_OF_DEVICE_MEMORY: i32 = -2;
const VK_ERROR_DEVICE_LOST: i32 = -4;
const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 1;
const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 2;
const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 4;
const VK_BUFFER_USAGE_TRANSFER_DST_BIT: u32 = 2;
const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: i32 = 7;
const VK_FILTER_NEAREST: i32 = 0;
const VK_WHOLE_SIZE: u64 = !0;
const VK_STRUCTURE_TYPE_SUBMIT_INFO: i32 = 4;
const VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO: i32 = 1_000_207_003;
const VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO: i32 = 12;
const VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO: i32 = 5;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: i32 = 40;
const VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO: i32 = 42;
const VK_STRUCTURE_TYPE_FENCE_CREATE_INFO: i32 = 8;
const VK_STRUCTURE_TYPE_MEMORY_BARRIER: i32 = 46;
const VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO: i32 = 14;
const VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO: i32 = 15;
const VK_IMAGE_TILING_OPTIMAL: i32 = 0;
const VK_SAMPLE_COUNT_1_BIT: u32 = 1;
const VK_IMAGE_TYPE_2D: i32 = 1;

unsafe extern "C" {
    fn vka_fg_handles(
        inst: *mut Handle,
        tl: *mut u64,
        get_inst_proc: *mut PnVkbFn,
        enum_inst_ver: *mut PnVkbFn,
    );
    safe fn vka_queue_idle() -> c_int;
    fn vka_fence_queued() -> u64;
    fn vka_tl_wait(sem: u64, val: u64, timeout_ns: u64) -> i32;
    fn vka_gpu_stuck(r: c_int, what: *const c_char);
    fn vka_gate_host_stall(on: c_int);
    fn vka_img_barrier(cb: Handle, img: u64, aspect: u32, from: i32, to: i32);
    fn vka_png_rgb(path: *const c_char, rgb: *const u8, w: c_int, h: c_int) -> c_int;
    fn vka_ctl_dir() -> *const c_char;
    fn vka_refresh_ns() -> u64;
    fn vka_fps_fg(state: c_int, mult: c_int);
    fn vka_rt_force_no_null_desc() -> c_int;
    fn vka_rt_lsfg_env(enabled: *mut c_int, mult: *mut c_int, target: *mut c_int, flow: *mut c_int);
    fn lsfg_chain_set_force_dummy(force: c_int);
    fn lsfg_chain_new(
        mods: *const PnLsfgShaderArchive,
        ext: PnVkbFgSize,
        flow_scale: f32,
        outs: *const u64,
        out_views: *const u64,
    ) -> *mut c_void;
    fn lsfg_chain_free(c: *mut c_void);
    fn lsfg_chain_input(c: *mut c_void, count: u64) -> u64;
    fn lsfg_chain_prepare_input(c: *mut c_void, cb: Handle, count: u64);
    fn lsfg_chain_debug_images(c: *mut c_void, out: *mut PnVkbFgDebugImage, max: c_int) -> c_int;
    fn lsfg_chain_shared(c: *mut c_void, cb: Handle, count: u64);
    fn lsfg_chain_generate(c: *mut c_void, cb: Handle, count: u64, ngen: usize, gen_idx: usize);
    static vka_fg_zerofg: PnVkbFgBackend;
}

// Weak optional symbols: `zfg_*` (absent when built with -DNX_ZEROFG=OFF), `nxhost_fps_*`
// (defined by rt-horizon on Android; weak on standalone non-Android `c-host` builds), and
// `pn_fg_lsfg_off` (defined via --defsym when -DNX_LSFG=OFF).
#[cfg(target_os = "android")]
std::arch::global_asm!(
    ".pushsection .data.rel.ro.pn_fg_weak,\"aw\"",
    ".balign 8",
    ".irp name, zfg_create, zfg_resize, zfg_interpolate, zfg_destroy, pn_fg_lsfg_off",
    ".weak \\name",
    ".endr",
    ".globl pn_fg_weak_syms",
    ".hidden pn_fg_weak_syms",
    "pn_fg_weak_syms:",
    ".quad zfg_create",
    ".quad zfg_resize",
    ".quad zfg_interpolate",
    ".quad zfg_destroy",
    ".quad nxhost_fps_limit_get",
    ".quad nxhost_fps_decoupled",
    ".quad pn_fg_lsfg_off",
    ".popsection",
);
#[cfg(all(not(target_vendor = "apple"), not(target_os = "android")))]
std::arch::global_asm!(
    ".pushsection .data.rel.ro.pn_fg_weak,\"aw\"",
    ".balign 8",
    ".irp name, zfg_create, zfg_resize, zfg_interpolate, zfg_destroy",
    ".weak \\name",
    ".endr",
    ".irp name, nxhost_fps_limit_get, nxhost_fps_decoupled, pn_fg_lsfg_off",
    ".weak \\name",
    ".endr",
    ".globl pn_fg_weak_syms",
    ".hidden pn_fg_weak_syms",
    "pn_fg_weak_syms:",
    ".quad zfg_create",
    ".quad zfg_resize",
    ".quad zfg_interpolate",
    ".quad zfg_destroy",
    ".quad nxhost_fps_limit_get",
    ".quad nxhost_fps_decoupled",
    ".quad pn_fg_lsfg_off",
    ".popsection",
);

#[repr(C)]
struct WeakSyms {
    zfg_create: PnVkbFn,
    zfg_resize: PnVkbFn,
    zfg_interpolate: PnVkbFn,
    zfg_destroy: PnVkbFn,
    fps_limit_get: Option<unsafe extern "C" fn() -> c_int>,
    fps_decoupled: Option<unsafe extern "C" fn() -> c_int>,
    lsfg_off: *const c_void,
}

#[cfg(not(target_vendor = "apple"))]
unsafe extern "C" {
    static pn_fg_weak_syms: WeakSyms;
}

#[cfg(not(target_vendor = "apple"))]
fn weak() -> &'static WeakSyms {
    // SAFETY: static table emitted in `.data.rel.ro.pn_fg_weak`.
    unsafe { &pn_fg_weak_syms }
}

#[cfg(target_vendor = "apple")]
fn weak() -> &'static WeakSyms {
    static EMPTY: WeakSyms = WeakSyms {
        zfg_create: None,
        zfg_resize: None,
        zfg_interpolate: None,
        zfg_destroy: None,
        fps_limit_get: None,
        fps_decoupled: None,
        lsfg_off: null(),
    };
    &EMPTY
}

fn lsfg_built() -> bool {
    weak().lsfg_off.is_null()
}

fn zerofg_built() -> bool {
    weak().zfg_create.is_some()
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ZfgConfig {
    instance: Handle,
    physical_device: Handle,
    device: Handle,
    get_instance_proc_addr: PnVkbFn,
    api_version: u32,
    synchronization2: c_int,
    extended_formats: c_int,
    shader_float16: c_int,
    subgroup_size: u32,
    subgroup_min_size: u32,
    subgroup_max_size: u32,
    subgroup_stages: u32,
    subgroup_operations: u32,
    frame_contexts: u32,
    economy: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct QueueFamilyProps {
    flags: u32,
    count: u32,
    timestamp_valid_bits: u32,
    min_granularity: [u32; 3],
}

#[repr(C)]
struct TimelineSubmitInfo {
    s_type: i32,
    p_next: *const c_void,
    wait_count: u32,
    wait_values: *const u64,
    signal_count: u32,
    signal_values: *const u64,
}

#[repr(C)]
struct FgSubmitInfo {
    s_type: i32,
    p_next: *const c_void,
    wait_count: u32,
    wait_sems: *const u64,
    wait_stages: *const u32,
    cmd_count: u32,
    cmds: *const Handle,
    signal_count: u32,
    signal_sems: *const u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FgSlot {
    cb: Handle,
    fence: u64,
    held: *mut PnTexImg,
    submitted: bool,
}

impl FgSlot {
    const fn empty() -> Self {
        Self {
            cb: null_mut(),
            fence: 0,
            held: null_mut(),
            submitted: false,
        }
    }
}

struct FgState {
    state: c_int,
    ask: c_int,
    be: Option<&'static PnVkbFgBackend>,
    built: bool,
    ext: PnVkbFgSize,
    flow: c_int,
    out: [*mut PnTexImg; PN_LSFG_MAX_GENERATIONS],
    out_view: [u64; PN_LSFG_MAX_GENERATIONS],
    pool: u64,
    fr: [FgSlot; NFG],
    fi: usize,
    pacer: PnFgPacer,
    refused: c_int,
    out_period: f64,
    longer_since: f64,
    retry_teardown: u64,
    dump_cb: Handle,
    dump_last: c_int,
    dump_left: c_int,
    was_thr: c_int,
    nthr: c_int,
    was_capped: bool,
    ncap: u32,
    first_logged: bool,
    own_fmt_logged: bool,
}

// SAFETY: `FgState` is mutated exclusively on the present thread under `FG`.
unsafe impl Send for FgState {}

impl FgState {
    const fn new() -> Self {
        Self {
            state: 0,
            ask: 0,
            be: None,
            built: false,
            ext: PnVkbFgSize {
                width: 0,
                height: 0,
            },
            flow: 0,
            out: [null_mut(); PN_LSFG_MAX_GENERATIONS],
            out_view: [0; PN_LSFG_MAX_GENERATIONS],
            pool: 0,
            fr: [FgSlot::empty(); NFG],
            fi: 0,
            pacer: PnFgPacer {
                last_frame: 0.0,
                stable_until: 0.0,
                probe_until: 0.0,
                next_probe: 0.0,
                deficit_since: 0.0,
                smoothed_interval: 0.0,
                output_credit: 0.0,
                probe_base_rate: 0.0,
                unloaded_base_rate: 0.0,
                issued: 0,
                probe_previous_limit: 0,
                limit: 0,
                probe_failures: 0,
                burst_streak: 0,
                below_since: 0.0,
                min_base: 0.0,
                decoupled: false,
                frame_count: 0,
                warm_streak: 0,
                prev_ng: 0,
            },
            refused: 0,
            out_period: 0.0,
            longer_since: 0.0,
            retry_teardown: 0,
            dump_cb: null_mut(),
            dump_last: 0,
            dump_left: 0,
            was_thr: 0,
            nthr: 0,
            was_capped: false,
            ncap: 0,
            first_logged: false,
            own_fmt_logged: false,
        }
    }
}

struct LsfgState {
    mods: PnLsfgShaderArchive,
    chain: *mut c_void,
}

// SAFETY: accessed only from the present thread.
unsafe impl Send for LsfgState {}

static G_ON: AtomicI32 = AtomicI32::new(-1);
static G_MULT: AtomicI32 = AtomicI32::new(2);
static G_TARGET: AtomicI32 = AtomicI32::new(0);
static G_FLOW: AtomicI32 = AtomicI32::new(0);
static G_STATE: AtomicI32 = AtomicI32::new(0);
static G_FORCE_NO_NULL_DESC: AtomicI32 = AtomicI32::new(-1);
static G_BACKEND: AtomicI32 = AtomicI32::new(-1);
static G_LIVE_ASK: AtomicI32 = AtomicI32::new(-1);

static FG: Mutex<FgState> = Mutex::new(FgState::new());
static LSFG_STATE: Mutex<LsfgState> = Mutex::new(LsfgState {
    mods: PnLsfgShaderArchive {
        count: 0,
        modules: [PnLsfgShaderModule {
            id: 0,
            nwords: 0,
            words: null_mut(),
        }; PN_LSFG_NMODULES],
    },
    chain: null_mut(),
});

unsafe extern "C" fn settings_sync(s: *const PnVkbFgSettings) {
    // SAFETY: `pn_vkb_fg_settings_*` passes a live snapshot pointer.
    let s = unsafe { &*s };
    if s.apply_force {
        G_FORCE_NO_NULL_DESC.store(s.force_no_null, Ordering::SeqCst);
    }
    if !s.apply_env {
        return;
    }
    G_MULT.store(s.mult, Ordering::SeqCst);
    G_TARGET.store(s.target, Ordering::SeqCst);
    G_FLOW.store(s.flow, Ordering::SeqCst);
    G_ON.store(s.on, Ordering::SeqCst);
}

fn settings_init() {
    // SAFETY: callbacks are valid static extern "C" functions.
    let force = unsafe {
        pn_vkb_fg_settings_init(
            null_mut(),
            Some(vka_rt_force_no_null_desc),
            Some(vka_rt_lsfg_env),
            Some(settings_sync),
        )
    };
    if lsfg_built() && force {
        // SAFETY: safe setter on atomic dummy flag.
        unsafe { lsfg_chain_set_force_dummy(1) };
    }
}

fn mono_s() -> f64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid writable timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 / 1e9
}

fn reason_set_str(s: &str) {
    if let Ok(c) = CString::new(s) {
        // SAFETY: NUL-terminated string outlives the call.
        unsafe { pn_vkb_fg_reason_set(c.as_ptr()) };
    }
}

fn device_lost(what: &CStr) {
    // SAFETY: static C string lives forever.
    unsafe { vka_gpu_stuck(VK_ERROR_DEVICE_LOST, what.as_ptr()) };
}

fn queue_idle() -> bool {
    vka_queue_idle() != 0
}

fn vka_env(name: &CStr) -> *const c_char {
    // SAFETY: valid static C string name.
    unsafe { pn_rt_env_get(name.as_ptr()) }
}

unsafe extern "C" fn fn_queue_family_props(
    pd: Handle,
    count: *mut u32,
    props: *mut QueueFamilyProps,
) {
    // SAFETY: lookup in `vka_dev.c` table.
    let f = unsafe {
        transmute::<
            *mut c_void,
            Option<unsafe extern "C" fn(Handle, *mut u32, *mut QueueFamilyProps)>,
        >(vka_fn(c"vkGetPhysicalDeviceQueueFamilyProperties".as_ptr()))
    };
    if let Some(call) = f {
        // SAFETY: caller's physical device and output buffers.
        unsafe { call(pd, count, props) };
    }
}

unsafe extern "C" fn fn_fg_queue_submit(
    q: Handle,
    count: u32,
    info: *const FgSubmitInfo,
    fence: u64,
) -> i32 {
    // SAFETY: lookup in `vka_dev.c` table.
    let f = unsafe {
        transmute::<
            *mut c_void,
            Option<unsafe extern "C" fn(Handle, u32, *const FgSubmitInfo, u64) -> i32>,
        >(vka_fn(c"vkQueueSubmit".as_ptr()))
    };
    // SAFETY: caller holds `V.qmu`.
    f.map_or(-3, |call| unsafe { call(q, count, info, fence) })
}

fn fg_device(ask: c_int) {
    let dev = vka_replay_device();
    let mut inst_h: Handle = null_mut();
    let mut _tl: u64 = 0;
    let mut gipa: PnVkbFn = None;
    let mut eiv: PnVkbFn = None;
    // SAFETY: valid writable pointers.
    unsafe { vka_fg_handles(&mut inst_h, &mut _tl, &mut gipa, &mut eiv) };

    let mut f2 = Answer::new(FEATURES);
    let mut f12 = Answer::new(FEATURES_12);
    let mut f13 = Answer::new(FEATURES_13);
    f12.next(f13.structure());
    f2.next(f12.structure());
    // SAFETY: `dev.physical` is live; `Answer` matches `VkPhysicalDeviceFeatures2` layout.
    unsafe { vk::vkGetPhysicalDeviceFeatures2(dev.physical, f2.structure().cast()) };
    let float16 = f12.on("shaderFloat16");
    let ext_fmts = f2.on("shaderStorageImageExtendedFormats");
    let sync2 = f13.on("synchronization2");
    let write_no_fmt = f2.on("shaderStorageImageWriteWithoutFormat");

    let mut p2 = Answer::new(PROPERTIES);
    let mut p11 = Answer::new(PROPERTIES_11);
    let mut p13 = Answer::new(PROPERTIES_13);
    p11.next(p13.structure());
    p2.next(p11.structure());
    // SAFETY: `dev.physical` is live; `Answer` matches `VkPhysicalDeviceProperties2` layout.
    unsafe { vk::vkGetPhysicalDeviceProperties2(dev.physical, p2.structure()) };

    if zerofg_built() && ask != PN_FG_ASK_LSFG && ask != PN_FG_ASK_LSFG4 {
        let mut inst_ver = VK_API_VERSION_1_0;
        if let Some(f) = eiv {
            // SAFETY: `vkEnumerateInstanceVersion` takes `*mut u32`.
            let call: unsafe extern "C" fn(*mut u32) -> i32 = unsafe { transmute(f) };
            unsafe {
                let _ = call(&mut inst_ver);
            }
        }
        let sg = p11.word("subgroupSize");
        let sg_ctrl = f13.on("subgroupSizeControl");
        let cfg = ZfgConfig {
            instance: inst_h,
            physical_device: dev.physical,
            device: dev.device,
            get_instance_proc_addr: gipa,
            api_version: p2.word("apiVersion"),
            synchronization2: c_int::from(sync2),
            extended_formats: c_int::from(ext_fmts),
            shader_float16: c_int::from(float16),
            subgroup_size: sg,
            subgroup_min_size: if sg_ctrl {
                p13.word("minSubgroupSize")
            } else {
                sg
            },
            subgroup_max_size: if sg_ctrl {
                p13.word("maxSubgroupSize")
            } else {
                sg
            },
            subgroup_stages: p11.word("subgroupSupportedStages"),
            subgroup_operations: p11.word("subgroupSupportedOperations"),
            frame_contexts: 0,
            economy: 0,
        };
        let w = weak();
        // SAFETY: `vka_fg_image_new` and `vka_img_barrier` match ZeroFG's expected signatures.
        unsafe {
            pn_vkb_zfg_device(
                (&raw const cfg).cast(),
                inst_ver,
                w.zfg_create,
                w.zfg_resize,
                w.zfg_interpolate,
                w.zfg_destroy,
                Some(transmute::<
                    unsafe extern "C" fn(PnVkbFgSize, c_int, *mut u64) -> *mut PnTexImg,
                    unsafe extern "C" fn(),
                >(vka_fg_image_new)),
                Some(transmute::<
                    unsafe extern "C" fn(Handle, u64, u32, i32, i32),
                    unsafe extern "C" fn(),
                >(vka_img_barrier)),
            );
        }
    }
    if ask == PN_FG_ASK_ZEROFG {
        return;
    }
    let (mut rgba8, mut r8, mut rgba16f) = (
        FormatProperties::default(),
        FormatProperties::default(),
        FormatProperties::default(),
    );
    // SAFETY: `dev.physical` is live; output structs are writable.
    unsafe {
        vk::vkGetPhysicalDeviceFormatProperties(dev.physical, fmt_vk::R8G8B8A8_UNORM, &mut rgba8);
        vk::vkGetPhysicalDeviceFormatProperties(dev.physical, fmt_vk::R8_UNORM, &mut r8);
        vk::vkGetPhysicalDeviceFormatProperties(
            dev.physical,
            fmt_vk::R16G16B16A16_SFLOAT,
            &mut rgba16f,
        );
    }
    let mut qf = [QueueFamilyProps::default(); 16];
    let mut nq = 16u32;
    // SAFETY: `qf` holds 16 entries.
    unsafe { fn_queue_family_props(dev.physical, &mut nq, qf.as_mut_ptr()) };
    let dummy = G_FORCE_NO_NULL_DESC.load(Ordering::SeqCst) > 0
        || unsafe { vka_rt_force_no_null_desc() != 0 };
    if ask != PN_FG_ASK_LSFG4 && dummy {
        // SAFETY: safe atomic setter.
        unsafe { lsfg_chain_set_force_dummy(1) };
    }
    let get_proc_ptr = unsafe { vka_fn(c"vkGetDeviceProcAddr".as_ptr()) };
    let get_proc = if get_proc_ptr.is_null() {
        None
    } else {
        // SAFETY: exact `vkGetDeviceProcAddr` signature.
        Some(unsafe {
            transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *const c_char) -> PnVkbFn>(
                get_proc_ptr,
            )
        })
    };
    let fg_dev = PnVkbFgDevice {
        get_proc,
        dll: vka_env(c"DM_LSFG_DLL"),
        halves: float16 && vka_env(c"DM_LSFG_FP32").is_null(),
        float16,
        extended_formats: ext_fmts,
        null_descriptor: dev.null_descriptors != 0,
        force_dummy: dummy,
        formats: r8.optimal & rgba8.optimal & rgba16f.optimal,
        any_format_writes: write_no_fmt,
        group_threads: p2.word("maxComputeWorkGroupInvocations"),
        shared_bytes: p2.word("maxComputeSharedMemorySize"),
        storage_images: p2.word("maxPerStageDescriptorStorageImages"),
        uniform_align: p2.wide("minUniformBufferOffsetAlignment"),
        timestamp_ns: f32::from_bits(p2.word("timestampPeriod")),
        timestamp_bits: if (dev.family as usize) < nq as usize {
            qf[dev.family as usize].timestamp_valid_bits
        } else {
            0
        },
    };
    // SAFETY: `fg_dev` is live for the duration of the call.
    unsafe { pn_vkb_fg_device(&fg_dev) };
}

unsafe extern "C" fn lsfg_load(why: *mut c_char, n: c_int) -> c_int {
    // SAFETY: caller provides writable `why[..n]`.
    if unsafe { pn_vkb_lsfg31_check(why, n) } == 0 {
        return 0;
    }
    if lock(&LSFG_STATE).mods.count != 0 {
        return 1;
    }
    // SAFETY: caller provides writable `why[..n]`.
    unsafe { pn_vkb_lsfg31_load(why, n) }
}

unsafe extern "C" fn lsfg_ready(why: *mut c_char, n: c_int) -> c_int {
    let mut l = lock(&LSFG_STATE);
    if l.mods.count != 0 {
        return 1;
    }
    // SAFETY: caller provides writable `why[..n]`.
    unsafe { pn_vkb_lsfg31_ready(&mut l.mods, why, n) }
}

unsafe extern "C" fn lsfg_build(
    e: PnVkbFgSize,
    flow: c_int,
    outs: *const *const PnTexImg,
    views: *const u64,
) -> c_int {
    let mut imgs = [0u64; PN_LSFG_MAX_GENERATIONS];
    for (i, dst) in imgs.iter_mut().enumerate() {
        // SAFETY: caller guarantees `PN_LSFG_MAX_GENERATIONS` live image pointers.
        let im = unsafe { *outs.add(i) };
        *dst = unsafe { (*im).img as u64 };
    }
    let t0 = now_ns();
    let eff_flow = if flow > 0 {
        flow
    } else {
        vka_hal_recommended_flow_pct() as c_int
    };
    let mut l = lock(&LSFG_STATE);
    // SAFETY: `l.mods` and `views` stay valid during chain construction.
    l.chain = unsafe { lsfg_chain_new(&l.mods, e, eff_flow as f32 / 100.0, imgs.as_ptr(), views) };
    if l.chain.is_null() {
        return 0;
    }
    say!(
        "frame generation: chain for {}x{} made in {:.1} ms",
        e.width,
        e.height,
        (now_ns().saturating_sub(t0)) as f64 / 1e6
    );
    1
}

unsafe extern "C" fn lsfg_input(count: u64) -> u64 {
    let c = lock(&LSFG_STATE).chain;
    // SAFETY: `c` is live while `built` is true.
    unsafe { lsfg_chain_input(c, count) }
}

unsafe extern "C" fn lsfg_record(
    cb: Handle,
    _slot: u32,
    count: u64,
    warm: c_int,
    ng: usize,
) -> usize {
    let c = lock(&LSFG_STATE).chain;
    if warm != 0 {
        // SAFETY: `c` is live and `cb` is recording.
        unsafe { lsfg_chain_shared(c, cb, count) };
    }
    for g in 0..ng {
        // SAFETY: `c` is live and `cb` is recording.
        unsafe { lsfg_chain_generate(c, cb, count, ng, g) };
    }
    ng
}

unsafe extern "C" fn lsfg_free() {
    let mut l = lock(&LSFG_STATE);
    // SAFETY: caller guarantees GPU idle before teardown.
    unsafe { lsfg_chain_free(l.chain) };
    l.chain = null_mut();
}

unsafe extern "C" fn lsfg_debug(out: *mut PnVkbFgDebugImage, max: c_int) -> c_int {
    let c = lock(&LSFG_STATE).chain;
    // SAFETY: caller provides room for `max` entries.
    unsafe { lsfg_chain_debug_images(c, out, max) }
}

static LSFG_BACKEND: PnVkbFgBackend = PnVkbFgBackend {
    name: c"lsfg".as_ptr(),
    slots: NFG as c_int,
    uses_flow: 1,
    load: lsfg_load,
    ready: Some(lsfg_ready),
    build: lsfg_build,
    begin: None,
    input: lsfg_input,
    record: lsfg_record,
    free: lsfg_free,
    debug_images: Some(lsfg_debug),
};

fn backend_ref(id: usize) -> Option<&'static PnVkbFgBackend> {
    match id as c_int {
        PN_FG_BACKEND_LSFG => Some(&LSFG_BACKEND),
        PN_FG_BACKEND_LSFG4 => Some(&vka_fg_lsfg4),
        // SAFETY: linked whenever `NX_ZEROFG=ON`, checked via `zerofg_built()`.
        PN_FG_BACKEND_ZEROFG if zerofg_built() => Some(unsafe { &vka_fg_zerofg }),
        _ => None,
    }
}

fn set_unavailable(fg: &mut FgState, msg: &str) {
    fg.state = -1;
    G_BACKEND.store(-1, Ordering::SeqCst);
    reason_set_str(msg);
    G_STATE.store(-1, Ordering::SeqCst);
    red!("frame generation unavailable: {msg}");
}

fn load_backend(fg: &mut FgState) -> bool {
    if fg.state != 0 {
        return fg.state > 0;
    }
    let mut env = vka_env(c"DM_FG_BACKEND");
    let live = G_LIVE_ASK.load(Ordering::SeqCst);
    // SAFETY: `env` is null or a valid C string.
    let mut ask = unsafe { pn_fg_backend_ask(env) };
    if live >= 0 {
        ask = live;
        env = pn_fg_backend_ask_name(live);
    }
    fg.ask = ask;
    let mut built = [0 as c_int; PN_FG_NBACKENDS];
    for (b, slot) in built.iter_mut().enumerate() {
        *slot = c_int::from(backend_ref(b).is_some());
    }
    if ask == PN_FG_ASK_UNKNOWN {
        // SAFETY: `env` is valid or null.
        let s = unsafe { super::text(env) };
        red!("frame generation: DM_FG_BACKEND={s} is not lsfg4, lsfg, zerofg or auto: auto");
    }
    fg_device(ask);
    let mut order = [0 as c_int; PN_FG_NBACKENDS];
    // SAFETY: arrays have `PN_FG_NBACKENDS` entries.
    let n = unsafe { pn_fg_backend_order(ask, built.as_ptr(), order.as_mut_ptr()) };
    if n <= 0 {
        // SAFETY: `env` is valid or null.
        let s = unsafe { super::text(env) };
        set_unavailable(fg, &format!("DM_FG_BACKEND={s}: not in this build"));
        return false;
    }
    let mut why = [[0 as c_char; 200]; PN_FG_NBACKENDS];
    for i in 0..n as usize {
        let id = order[i] as usize;
        let Some(b) = backend_ref(id) else {
            continue;
        };
        why[i][0] = 0;
        // SAFETY: `why[i]` holds 200 writable bytes.
        if unsafe { (b.load)(why[i].as_mut_ptr(), 200) } == 0 {
            continue;
        }
        let first_name = backend_ref(order[0] as usize).map_or(c"".as_ptr(), |fb| fb.name);
        let mut msg = [0 as c_char; 320];
        // SAFETY: valid C string pointers and output buffer.
        unsafe {
            pn_vkb_fg_load_log(
                ask,
                i as c_int,
                order[i],
                env,
                b.name,
                first_name,
                why[0].as_ptr(),
                msg.as_mut_ptr(),
                msg.len(),
            );
            say!("{}", super::text(msg.as_ptr()));
        }
        fg.be = Some(b);
        fg.state = 1;
        G_BACKEND.store(order[i], Ordering::SeqCst);
        return true;
    }
    if n == 1 {
        // SAFETY: `why[0]` is NUL-terminated.
        let w0 = unsafe { super::text(why[0].as_ptr()) };
        set_unavailable(fg, &w0);
        return false;
    }
    let n0 = backend_ref(order[0] as usize).map_or("?", |b| {
        // SAFETY: static ASCII backend name.
        unsafe { CStr::from_ptr(b.name) }.to_str().unwrap_or("?")
    });
    let n1 = backend_ref(order[1] as usize).map_or("?", |b| {
        // SAFETY: static ASCII backend name.
        unsafe { CStr::from_ptr(b.name) }.to_str().unwrap_or("?")
    });
    // SAFETY: `why[0]` and `why[1]` are NUL-terminated.
    let w0 = unsafe { super::text(why[0].as_ptr()) };
    let w1 = unsafe { super::text(why[1].as_ptr()) };
    set_unavailable(fg, &format!("{n0}: {w0}; {n1}: {w1}"));
    false
}

fn teardown(fg: &mut FgState) -> bool {
    let has_state = fg.built || !fg.out[0].is_null();
    if !teardown_can_run(has_state, now_ns(), &mut fg.retry_teardown, queue_idle) {
        return false;
    }
    for slot in &mut fg.fr {
        if !slot.held.is_null() {
            // SAFETY: held image was acquired for this slot.
            unsafe { vka_tex_drop(slot.held) };
            slot.held = null_mut();
        }
    }
    if let Some(b) = fg.be {
        // SAFETY: queue is idle before backend free.
        unsafe { (b.free)() };
    }
    fg.built = false;
    let device = vka_replay_device().device;
    for i in 0..PN_LSFG_MAX_GENERATIONS {
        if fg.out_view[i] != 0 {
            // SAFETY: queue is idle; view belongs to `device`.
            unsafe { vk::vkDestroyImageView(device, fg.out_view[i], null()) };
            fg.out_view[i] = 0;
        }
        if !fg.out[i].is_null() {
            // SAFETY: drops last ref owned by frame generation.
            unsafe { vka_tex_drop(fg.out[i]) };
            fg.out[i] = null_mut();
        }
    }
    // SAFETY: `fg.pacer` is valid writable storage.
    unsafe { pn_fg_pacer_init(&mut fg.pacer) };
    fg.out_period = 0.0;
    fg.longer_since = 0.0;
    true
}

fn own_fmt(im: &PnTexImg, format: c_int) -> i32 {
    let mut wf = PnFormatPlan::default();
    let ok = format != 0 && unsafe { pn_vkb_tex_format(format, &mut wf) != 0 };
    // SAFETY: `im.fl` is valid inside `im`.
    unsafe { pn_vkb_fg_own_fmt(im.f.vk, &im.fl, ok, if ok { wf.vk } else { 0 }) }
}

fn rebuild(fg: &mut FgState, e: PnVkbFgSize, flow: c_int) -> bool {
    // SAFETY: pauses gate timeouts while present thread rebuilds chain.
    unsafe { vka_gate_host_stall(1) };
    let ok = rebuild_now(fg, e, flow);
    // SAFETY: resumes gate timeouts.
    unsafe { vka_gate_host_stall(0) };
    ok
}

fn rebuild_now(fg: &mut FgState, e: PnVkbFgSize, flow: c_int) -> bool {
    if !teardown(fg) {
        return false;
    }
    for i in 0..PN_LSFG_MAX_GENERATIONS {
        // SAFETY: `fg.out_view[i]` is writable.
        let im = unsafe { vka_fg_image_new(e, i as c_int, &mut fg.out_view[i]) };
        if im.is_null() {
            teardown(fg);
            return false;
        }
        fg.out[i] = im;
    }
    let Some(b) = fg.be else {
        teardown(fg);
        return false;
    };
    let outs: [*const PnTexImg; PN_LSFG_MAX_GENERATIONS] = fg.out.map(|p| p.cast_const());
    // SAFETY: `outs` and `fg.out_view` hold `PN_LSFG_MAX_GENERATIONS` valid items.
    if unsafe { (b.build)(e, flow, outs.as_ptr(), fg.out_view.as_ptr()) } == 0 {
        teardown(fg);
        return false;
    }
    fg.built = true;
    fg.ext = e;
    fg.flow = flow;
    true
}

unsafe extern "C" fn fence_step(f: *mut c_void) -> c_int {
    let dev = vka_replay_device().device;
    // SAFETY: `f` points to a live `u64` VkFence handle.
    unsafe { vk::vkWaitForFences(dev, 1, f.cast::<u64>(), 1, 100_000_000) }
}

fn wait_private_fence(fence: u64, what: &CStr) -> bool {
    let dev = vka_replay_device().device;
    // SAFETY: `fence` belongs to `dev`.
    let r = unsafe { vk::vkWaitForFences(dev, 1, &fence, 1, vka_hang_ns()) };
    if r != VK_SUCCESS {
        // SAFETY: static description.
        unsafe { vka_gpu_stuck(r, what.as_ptr()) };
    }
    r == VK_SUCCESS && vka_hung() == 0
}

fn fg_dump(fg: &mut FgState, k: usize, count: u64, ng: usize) {
    let mut im: [PnVkbFgDebugImage; 16] = std::array::from_fn(|_| PnVkbFgDebugImage {
        image: 0,
        size: PnVkbFgSize {
            width: 0,
            height: 0,
        },
        format: 0,
        layout: 0,
        name: null(),
    });
    let mut n = match fg.be.and_then(|b| b.debug_images) {
        Some(f) => {
            // SAFETY: room for 12 debug images.
            unsafe { f(im.as_mut_ptr(), 12) }.clamp(0, 12) as usize
        }
        None => 0,
    };
    const GEN_NAMES: [&CStr; 3] = [c"gen0", c"gen1", c"gen2"];
    for g in 0..ng {
        if n >= 16 {
            break;
        }
        // SAFETY: `fg.out[g]` is live while built.
        let img_h = unsafe { (*fg.out[g]).img as u64 };
        im[n] = PnVkbFgDebugImage {
            image: img_h,
            size: fg.ext,
            format: fmt_vk::R8G8B8A8_UNORM,
            layout: LAYOUT_GENERAL,
            name: GEN_NAMES[g].as_ptr(),
        };
        n += 1;
    }
    let mut di = [PnVkbFgDumpImg {
        width: 0,
        height: 0,
        fmt: 0,
        name: null(),
    }; 16];
    for i in 0..n {
        di[i] = PnVkbFgDumpImg {
            width: im[i].size.width,
            height: im[i].size.height,
            fmt: im[i].format,
            name: im[i].name,
        };
    }
    let mut off = [0u64; 16];
    let mut tot = 0u64;
    // SAFETY: arrays hold `n <= 16` items.
    if unsafe { !pn_vkb_fg_dump_plan(di.as_ptr(), n, off.as_mut_ptr(), &mut tot) } {
        return;
    }
    if !wait_private_fence(fg.fr[k].fence, c"frame generation before dump") {
        return;
    }
    let dev = vka_replay_device();
    let (mut buf, mut mem, mut fe) = (0u64, 0u64, 0u64);
    let mut map: *mut c_void = null_mut();
    let bi = BufferInfo {
        stype: VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
        size: tot,
        usage: VK_BUFFER_USAGE_TRANSFER_DST_BIT,
        ..Default::default()
    };
    // SAFETY: standard transient host-visible staging buffer for debug dump.
    let mut r = unsafe { vk::vkCreateBuffer(dev.device, &bi, null(), &mut buf) };
    let mut mr = MemoryRequirements::default();
    if r == VK_SUCCESS {
        unsafe { vk::vkGetBufferMemoryRequirements(dev.device, buf, &mut mr) };
    }
    let t = unsafe {
        vka_mem_type(
            mr.types,
            VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT,
            0,
        )
    };
    if r == VK_SUCCESS && t == u32::MAX {
        r = VK_ERROR_OUT_OF_DEVICE_MEMORY;
    }
    if r == VK_SUCCESS {
        let ai = AllocateInfo {
            stype: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            size: mr.size,
            memory_type: t,
            ..Default::default()
        };
        r = unsafe { vk::vkAllocateMemory(dev.device, &ai, null(), &mut mem) };
    }
    if r == VK_SUCCESS {
        r = unsafe { vk::vkBindBufferMemory(dev.device, buf, mem, 0) };
    }
    if r == VK_SUCCESS {
        r = unsafe { vk::vkMapMemory(dev.device, mem, 0, VK_WHOLE_SIZE, 0, &mut map) };
    }
    if r == VK_SUCCESS && fg.dump_cb.is_null() {
        let ca = CommandBufferInfo {
            stype: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            pool: fg.pool,
            count: 1,
            ..Default::default()
        };
        r = unsafe { vk::vkAllocateCommandBuffers(dev.device, &ca, &mut fg.dump_cb) };
    }
    let cb = fg.dump_cb;
    if r == VK_SUCCESS {
        unsafe {
            let _ = vk::vkResetCommandBuffer(cb, 0);
        }
    }
    if r == VK_SUCCESS {
        let fi = FenceInfo {
            stype: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
            ..Default::default()
        };
        r = unsafe { vk::vkCreateFence(dev.device, &fi, null(), &mut fe) };
    }
    if r == VK_SUCCESS {
        let cbi = BeginInfo {
            stype: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
            flags: ONE_TIME_SUBMIT,
            ..Default::default()
        };
        unsafe {
            let _ = vk::vkBeginCommandBuffer(cb, &cbi);
            super::replay::barrier(cb, c"framegen.rs", line!());
            for i in 0..n {
                let c = BufferImageCopy {
                    buffer_offset: off[i],
                    row_length: 0,
                    image_height: 0,
                    aspect: ASPECT_COLOR,
                    level: 0,
                    layer: 0,
                    layers: 1,
                    offset: [0, 0, 0],
                    extent: [im[i].size.width, im[i].size.height, 1],
                };
                vk::vkCmdCopyImageToBuffer(cb, im[i].image, im[i].layout, buf, 1, &c);
            }
            let mb = MemoryBarrier {
                stype: VK_STRUCTURE_TYPE_MEMORY_BARRIER,
                src_access: ACCESS_TRANSFER_WRITE,
                dst_access: ACCESS_HOST_READ,
                ..Default::default()
            };
            vk::vkCmdPipelineBarrier(
                cb,
                STAGE_TRANSFER,
                STAGE_HOST,
                0,
                1,
                &mb,
                0,
                null(),
                0,
                null(),
            );
            let _ = vk::vkEndCommandBuffer(cb);
        }
        let si = FgSubmitInfo {
            s_type: VK_STRUCTURE_TYPE_SUBMIT_INFO,
            p_next: null(),
            wait_count: 0,
            wait_sems: null(),
            wait_stages: null(),
            cmd_count: 1,
            cmds: &cb,
            signal_count: 0,
            signal_sems: null(),
        };
        let qmu = dev.queue_lock.cast::<libc::pthread_mutex_t>();
        // SAFETY: `V.qmu` protects `V.q`.
        unsafe {
            libc::pthread_mutex_lock(qmu);
            r = fn_fg_queue_submit(dev.queue, 1, &si, fe);
            libc::pthread_mutex_unlock(qmu);
        }
        if r == VK_SUCCESS && !wait_private_fence(fe, c"frame generation dump") {
            return;
        }
    }
    if r != VK_SUCCESS {
        say!("frame generation: dump of game frame {count} failed ({r})");
    } else {
        // SAFETY: staging buffer is mapped and GPU copy has completed.
        unsafe {
            pn_vkb_fg_dump_write_all(
                vka_ctl_dir(),
                count,
                ng,
                fg.ext.width,
                fg.ext.height,
                fg.flow,
                di.as_ptr(),
                off.as_ptr(),
                n,
                map.cast::<u8>(),
                Some(vka_png_rgb),
            );
        }
    }
    unsafe {
        if fe != 0 {
            vk::vkDestroyFence(dev.device, fe, null());
        }
        if buf != 0 {
            vk::vkDestroyBuffer(dev.device, buf, null());
        }
        if mem != 0 {
            vk::vkFreeMemory(dev.device, mem, null());
        }
    }
}

fn live_int(get: impl FnOnce(&rt_config::PnLiveControls) -> c_int, def: c_int) -> c_int {
    // SAFETY: `vka_rt_live()` returns null or the process's live atomic controls.
    match unsafe { vka_rt_live().as_ref() } {
        Some(l) => get(l),
        None => def,
    }
}

fn live_bool(get: impl FnOnce(&rt_config::PnLiveControls) -> bool, def: bool) -> bool {
    // SAFETY: `vka_rt_live()` returns null or the process's live atomic controls.
    match unsafe { vka_rt_live().as_ref() } {
        Some(l) => get(l),
        None => def,
    }
}

/// Returns whether frame generation is requested (independent of rendering warm-up).
#[unsafe(no_mangle)]
pub extern "C" fn nxhost_framegen_enabled() -> c_int {
    settings_init();
    c_int::from(G_ON.load(Ordering::SeqCst) > 0)
}

/// Updates requested frame generation settings from the in-game panel.
#[unsafe(no_mangle)]
pub extern "C" fn nxhost_framegen_set(
    on: c_int,
    multiplier: c_int,
    target_rate: c_int,
    flow_pct: c_int,
) {
    // SAFETY: static `settings_sync` callback.
    unsafe {
        pn_vkb_fg_settings_set(
            on,
            multiplier,
            target_rate,
            flow_pct,
            null_mut(),
            Some(settings_sync),
        );
    }
}

/// Reports the current frame generation state and copies its reason string into `buf[..n]`.
///
/// # Safety
/// `buf` must be null or writable for `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nxhost_framegen_status(buf: *mut c_char, n: c_int) -> c_int {
    settings_init();
    let st = G_STATE.load(Ordering::SeqCst);
    // SAFETY: caller's buffer.
    unsafe { pn_vkb_fg_reason_get(buf, n) };
    st
}

/// Returns the active frame generation backend name (`"lsfg"`, `"lsfg4"`, `"zerofg"`, or `""`).
#[unsafe(no_mangle)]
pub extern "C" fn nxhost_framegen_backend() -> *const c_char {
    if !lsfg_built() {
        return c"".as_ptr();
    }
    pn_vkb_fg_backend_name(G_BACKEND.load(Ordering::SeqCst))
}

/// Requests a live frame generation backend switch at the next game frame.
///
/// # Safety
/// `name` must be null or a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nxhost_framegen_backend_set(name: *const c_char) {
    if !lsfg_built() {
        return;
    }
    // SAFETY: caller's C string.
    let ask = unsafe { pn_vkb_fg_backend_ask_live(name) };
    if ask >= 0 {
        G_LIVE_ASK.store(ask, Ordering::SeqCst);
    }
}

/// Allocates a standalone RGBA8 storage image usable by frame generation backends and present.
///
/// # Safety
/// `view` must point to a writable `u64` Vulkan image-view handle slot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_fg_image_new(
    e: PnVkbFgSize,
    i: c_int,
    view: *mut u64,
) -> *mut PnTexImg {
    // SAFETY: allocated with `calloc` to match `vka_tex_drop`'s `free`.
    let im = unsafe { libc::calloc(1, size_of::<PnTexImg>()) }.cast::<PnTexImg>();
    if im.is_null() {
        return null_mut();
    }
    let dev = vka_replay_device().device;
    let usage = USAGE_STORAGE | USAGE_SAMPLED | USAGE_TRANSFER_SRC | USAGE_TRANSFER_DST;
    let mut img_h = 0u64;
    let mut mem_h = 0u64;
    // SAFETY: populates fresh zeroed `PnTexImg` and creates image + view.
    let r = unsafe {
        let imr = &mut *im;
        imr.serial = 0xF600_0000 + i as u64;
        imr.refs = 1;
        imr.inited = 1;
        imr.gpu_owned = 1;
        imr.f = PnFormatPlan {
            vk: fmt_vk::R8G8B8A8_UNORM,
            view: fmt_vk::R8G8B8A8_UNORM,
            kind: 0,
            srgb: 0,
            bpb: 4,
            bw: 1,
            bh: 1,
            decode: PnTexDecode::Native,
        };
        imr.d.target = NVN_TEXTURE_TARGET_2D;
        imr.d.width = e.width;
        imr.d.height = e.height;
        imr.usage = usage;
        imr.aspect = ASPECT_COLOR;
        imr.w = e.width;
        imr.h = e.height;
        imr.depth = 1;
        imr.layers = 1;
        imr.levels = 1;
        imr.samples = 1;
        let ci = ImageInfo {
            stype: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
            image_type: VK_IMAGE_TYPE_2D,
            format: imr.f.vk,
            extent: [e.width, e.height, 1],
            levels: 1,
            layers: 1,
            samples: VK_SAMPLE_COUNT_1_BIT,
            tiling: VK_IMAGE_TILING_OPTIMAL,
            usage,
            ..Default::default()
        };
        let mut res = vk::vkCreateImage(dev, &ci, null(), &mut img_h);
        imr.img = img_h as *mut VkImage_T;
        let mut mr = MemoryRequirements::default();
        if res == VK_SUCCESS {
            vk::vkGetImageMemoryRequirements(dev, img_h, &mut mr);
        }
        let mt = vka_mem_type(mr.types, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT, 0);
        if res == VK_SUCCESS && mt == u32::MAX {
            res = VK_ERROR_OUT_OF_DEVICE_MEMORY;
        }
        if res == VK_SUCCESS {
            let ai = AllocateInfo {
                stype: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                size: mr.size,
                memory_type: mt,
                ..Default::default()
            };
            res = vk::vkAllocateMemory(dev, &ai, null(), &mut mem_h);
            imr.m.dm = mem_h as *mut VkDeviceMemory_T;
        }
        if res == VK_SUCCESS {
            res = vk::vkBindImageMemory(dev, img_h, mem_h, 0);
        }
        if res == VK_SUCCESS {
            let vi = ImageViewInfo {
                stype: VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO,
                image: img_h,
                view_type: VIEW_2D,
                format: imr.f.vk,
                range: Range {
                    aspect: ASPECT_COLOR,
                    level: 0,
                    levels: 1,
                    layer: 0,
                    layers: 1,
                },
                ..Default::default()
            };
            res = vk::vkCreateImageView(dev, &vi, null(), view);
        }
        res
    };
    if r != VK_SUCCESS {
        red!(
            "frame generation: output image {}x{}: {r}",
            e.width,
            e.height
        );
        // SAFETY: frees partial allocation via `vka_tex_drop`.
        unsafe { vka_tex_drop(im) };
        return null_mut();
    }
    im
}

/// Generates up to `LSFG_MAX_GENERATIONS` interpolated frames for the game frame being presented.
///
/// # Safety
/// `crop` is null or holds 4 `c_int` values; `gen` holds `PN_LSFG_MAX_GENERATIONS` writable
/// pointers; `hold`, `out_period`, and `wait_ns` are valid writable pointers.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_fg_frame(
    serial: u64,
    crop: *const c_int,
    mut period: f64,
    fence: u64,
    format: c_int,
    acq_s: f64,
    game_wait_s: f64,
    gen_out: *mut *mut PnTexImg,
    hold: *mut f64,
    out_period: *mut f64,
    wait_ns: *mut u64,
) -> c_int {
    settings_init();
    // SAFETY: caller supplies writable output pointers.
    unsafe {
        *hold = 0.0;
        *out_period = 0.0;
        *wait_ns = 0;
    }
    if !lsfg_built() {
        if G_ON.load(Ordering::SeqCst) > 0 {
            G_STATE.store(-1, Ordering::SeqCst);
            reason_set_str("not in this build (built without NX_LSFG)");
            unsafe { vka_fps_fg(-1, 1) };
        }
        return 0;
    }
    if vka_hung() != 0 {
        return 0;
    }
    let mut fg = lock(&FG);
    let raw_flow = G_FLOW.load(Ordering::SeqCst);
    let is_lsfg4 = fg
        .be
        .is_some_and(|b| core::ptr::eq(b, &raw const vka_fg_lsfg4));
    let hal_flow = if raw_flow > 0 {
        0
    } else {
        vka_hal_live_lsfg_flow_pct() as c_int
    };
    let flow = pn_vkb_fg_eff_flow(
        raw_flow,
        hal_flow,
        is_lsfg4,
        fg.pacer.smoothed_interval as f64,
    );
    let on = G_ON.load(Ordering::SeqCst) > 0;
    let mult = G_MULT.load(Ordering::SeqCst);
    let target = G_TARGET.load(Ordering::SeqCst);
    let live = G_LIVE_ASK.load(Ordering::SeqCst);
    if fg.retry_teardown != 0 && !teardown(&mut fg) {
        return 0;
    }
    if fg.state != 0 && pn_fg_backend_switch(live, fg.ask) != 0 {
        let ask_name = unsafe { super::text(pn_fg_backend_ask_name(live)) };
        let prev_name = fg.be.map_or_else(
            || "unavailable".to_owned(),
            |b| unsafe { super::text(b.name) },
        );
        say!("frame generation: {ask_name} chosen in game (was {prev_name})");
        if !teardown(&mut fg) {
            return 0;
        }
        fg.state = 0;
        fg.be = None;
        G_BACKEND.store(-1, Ordering::SeqCst);
    }
    if !on {
        if fg.built && teardown(&mut fg) {
            say!("frame generation off");
        }
        if fg.state < 0 {
            fg.state = pn_fg_backend_state_when_off(fg.state);
            fg.be = None;
            G_BACKEND.store(-1, Ordering::SeqCst);
        }
        G_STATE.store(0, Ordering::SeqCst);
        reason_set_str("off");
        unsafe { vka_fps_fg(0, 1) };
        return 0;
    }
    if !load_backend(&mut fg) {
        unsafe { vka_fps_fg(-1, 1) };
        return 0;
    }
    let mut why = [0 as c_char; 200];
    let ready = match fg.be.and_then(|b| b.ready) {
        Some(f) => unsafe { f(why.as_mut_ptr(), 200) },
        None => 1,
    };
    if ready < 0
        && backend_ref(PN_FG_BACKEND_ZEROFG as usize).is_some()
        && pn_fg_backend_gives_way(fg.ask)
    {
        let w = unsafe { super::text(why.as_ptr()) };
        say!("frame generation: ZeroFG instead (auto: {w})");
        G_LIVE_ASK.store(PN_FG_ASK_ZEROFG, Ordering::SeqCst);
        return 0;
    }
    if ready < 0 {
        let w = unsafe { super::text(why.as_ptr()) };
        set_unavailable(&mut fg, &w);
        unsafe { vka_fps_fg(-1, 1) };
        return 0;
    }
    if ready == 0 {
        unsafe { pn_vkb_fg_reason_set(why.as_ptr()) };
        G_STATE.store(3, Ordering::SeqCst);
        unsafe { vka_fps_fg(2, 1) };
        return 0;
    }
    if vka_hal_live_lsfg_paused() != 0 {
        fg.pacer.warm_streak = 0;
        fg.pacer.prev_ng = 0;
        if G_STATE.swap(2, Ordering::SeqCst) != 2 {
            reason_set_str("paused (thermal or memory pressure)");
            say!("frame generation: paused by adaptive controller (thermal or memory pressure)");
        }
        unsafe { vka_fps_fg(2, 1) };
        return 0;
    }
    let fps_limit = weak().fps_limit_get.map_or(0, |f| unsafe { f() });
    period = pn_vkb_fg_clamp_period(period, fps_limit);
    let want = pn_vkb_fg_want_period(period, mult, target);
    unsafe {
        *out_period =
            pn_vkb_fg_out_period_step(&mut fg.out_period, &mut fg.longer_since, want, mono_s());
    }
    let im = vka_tex_acquire(serial);
    if im.is_null() {
        return 0;
    }
    let imr = unsafe { &*im };
    let crop_arr = if crop.is_null() {
        None
    } else {
        Some(unsafe { crop.cast::<[c_int; 4]>().read() })
    };
    let [cx, cy, cw, ch] =
        resolve_crop(crop_arr, imr.w, imr.h, imr.rsc != 0, |x, y, w, h| unsafe {
            pn_tex_rs_region(x, w, imr.d.width, vka_rs_q) != 0
                && pn_tex_rs_region(y, h, imr.d.height, vka_rs_q) != 0
        });
    let dev = vka_replay_device();
    let mut fp = FormatProperties::default();
    unsafe { vk::vkGetPhysicalDeviceFormatProperties(dev.physical, imr.f.vk, &mut fp) };
    if !pn_vkb_fg_image_usable(
        imr.inited,
        imr.aspect,
        imr.f.kind as c_int,
        imr.samples,
        fp.optimal,
        cw,
        ch,
    ) {
        red!(
            "frame generation: window texture serial {} (format {:#x}) cannot be copied into \
             the chain: not generating",
            imr.serial,
            imr.d.format
        );
        unsafe { vka_tex_drop(im) };
        fg.pacer.warm_streak = 0;
        G_STATE.store(2, Ordering::SeqCst);
        unsafe { vka_fps_fg(2, 1) };
        return 0;
    }
    let wv = own_fmt(imr, format);
    if wv != 0 && !pn_vkb_fg_own_fmt_usable(wv, fp.optimal, imr.usage) {
        red!(
            "frame generation: window texture serial {serial} (NVN format {format:#x}, \
             VkFormat {wv}) shares an image of VkFormat {} (owner serial {}): not generating",
            imr.f.vk,
            imr.serial
        );
        unsafe { vka_tex_drop(im) };
        fg.pacer.warm_streak = 0;
        G_STATE.store(2, Ordering::SeqCst);
        unsafe { vka_fps_fg(2, 1) };
        return 0;
    }
    if wv != 0 && !fg.own_fmt_logged {
        fg.own_fmt_logged = true;
        say!(
            "frame generation: window texture serial {serial} (NVN format {format:#x}, \
             VkFormat {wv}) shares an image of VkFormat {} (owner serial {}): copied in its \
             own format",
            imr.f.vk,
            imr.serial
        );
    }
    let ext = PnVkbFgSize {
        width: cw as u32,
        height: ch as u32,
    };
    let uses_flow = fg.be.is_some_and(|b| b.uses_flow != 0);
    if !fg.built
        || fg.ext.width != ext.width
        || fg.ext.height != ext.height
        || (uses_flow && fg.flow != flow)
    {
        let rebuilt = rebuild(&mut fg, ext, flow);
        if fg.retry_teardown != 0 {
            unsafe { vka_tex_drop(im) };
            return 0;
        }
        if !rebuilt {
            unsafe { vka_tex_drop(im) };
            set_unavailable(
                &mut fg,
                "the frame generation chain could not be made (see the [RED] lines)",
            );
            unsafe { vka_fps_fg(-1, 1) };
            return 0;
        }
    }
    fg.pacer.decoupled = weak().fps_decoupled.is_some_and(|f| unsafe { f() != 0 });
    fg.pacer.min_base = live_int(|l| l.lsfg_min_fps.load(Ordering::Relaxed) as c_int, 30) as f32;
    let rns = if live_bool(|l| l.fg_refresh_cap.load(Ordering::Relaxed), true) {
        unsafe { vka_refresh_ns() }
    } else {
        0
    };
    let count = fg.pacer.frame_count;
    let pi = PnFgPaceInput {
        capacity: PN_LSFG_MAX_GENERATIONS,
        multiplier: mult,
        target_rate: target,
        period_s: period,
        refresh_ns: rns,
        now_s: mono_s(),
        acq_s,
        game_wait_s,
    };
    let mut po = PnFgPaceOutput::default();
    unsafe { pn_fg_pacer_step(&mut fg.pacer, &pi, &mut po) };
    let (warm, capped) = (po.warm, po.capped);
    let mut ng = po.ng;
    let mut tbuf = [0 as c_char; 256];
    if unsafe {
        pn_vkb_fg_throttle_log(
            &mut fg.was_thr,
            &mut fg.nthr,
            c_int::from(po.throttled),
            acq_s,
            game_wait_s,
            fg.pacer.smoothed_interval as f64,
            po.interval_s,
            period,
            tbuf.as_mut_ptr(),
            tbuf.len(),
        )
    } {
        say!("{}", unsafe { super::text(tbuf.as_ptr()) });
    }
    let slots = fg.be.map_or(1, |b| b.slots.max(1) as usize);
    let k = fg.fi % slots;
    fg.fi = fg.fi.wrapping_add(1);
    if fg.fr[k].cb.is_null() {
        let ok = unsafe {
            pn_vkb_slot_create(
                (&raw mut fg.pool).cast(),
                (&raw mut fg.fr[k].cb).cast(),
                (&raw mut fg.fr[k].fence).cast(),
                null_mut(),
                null_mut(),
                transmute::<*mut c_void, PnVkbFn>(vka_fn(c"vkDestroyCommandPool".as_ptr())),
                transmute::<*mut c_void, PnVkbFn>(vka_fn(c"vkDestroyFence".as_ptr())),
                transmute::<*mut c_void, PnVkbFn>(vka_fn(c"vkCreateSemaphore".as_ptr())),
                transmute::<*mut c_void, PnVkbFn>(vka_fn(c"vkDestroySemaphore".as_ptr())),
            )
        };
        if !ok {
            red!("framegen slot allocation failed");
            unsafe { vka_tex_drop(im) };
            fg.pacer.frame_count = count;
            fg.pacer.warm_streak = 0;
            fg.pacer.issued = 0;
            fg.pacer.prev_ng = 0;
            return 0;
        }
    }
    if fg.fr[k].submitted {
        let wait = unsafe {
            pn_fg_wait_bounded(
                Some(fence_step),
                Some(vka_hung),
                (&raw mut fg.fr[k].fence).cast(),
                VK_TIMEOUT,
            )
        };
        if wait != VK_SUCCESS {
            if wait == VK_ERROR_DEVICE_LOST {
                device_lost(c"vkWaitForFences on a frame generation submission");
            }
            unsafe { vka_tex_drop(im) };
            fg.pacer.frame_count = count;
            fg.pacer.warm_streak = 0;
            fg.pacer.issued = 0;
            fg.pacer.prev_ng = 0;
            return 0;
        }
    }
    if !fg.fr[k].held.is_null() {
        unsafe { vka_tex_drop(fg.fr[k].held) };
        fg.fr[k].held = null_mut();
    }
    let cb = fg.fr[k].cb;
    let mut r = unsafe { pn_vkb_slot_begin(cb, fg.fr[k].fence, null_mut(), None) };
    if r == VK_SUCCESS {
        unsafe { super::replay::barrier(cb, c"framegen.rs", line!()) };
        if let Some(begin) = fg.be.and_then(|b| b.begin) {
            unsafe { begin(cb) };
        }
        let mut dst_lay = LAYOUT_GENERAL;
        let is_lsfg = fg
            .be
            .is_some_and(|b| core::ptr::eq(b, &raw const LSFG_BACKEND));
        if is_lsfg {
            let chain = lock(&LSFG_STATE).chain;
            if !chain.is_null() {
                unsafe { lsfg_chain_prepare_input(chain, cb, count) };
                dst_lay = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
            }
        }
        let input_img = match fg.be {
            Some(b) => unsafe { (b.input)(count) },
            None => 0,
        };
        if wv != 0 {
            let c = ImageCopy {
                from: vk::Layers {
                    aspect: ASPECT_COLOR,
                    level: 0,
                    layer: 0,
                    layers: 1,
                },
                from_at: [cx, cy, 0],
                to: vk::Layers {
                    aspect: ASPECT_COLOR,
                    level: 0,
                    layer: 0,
                    layers: 1,
                },
                to_at: [0, 0, 0],
                extent: [cw as u32, ch as u32, 1],
            };
            unsafe {
                vk::vkCmdCopyImage(
                    cb,
                    imr.img as u64,
                    LAYOUT_GENERAL,
                    input_img,
                    dst_lay,
                    1,
                    &c,
                );
            }
        } else {
            let b = ImageBlit {
                from: vk::Layers {
                    aspect: ASPECT_COLOR,
                    level: 0,
                    layer: 0,
                    layers: 1,
                },
                from_box: [[cx, cy, 0], [cx + cw, cy + ch, 1]],
                to: vk::Layers {
                    aspect: ASPECT_COLOR,
                    level: 0,
                    layer: 0,
                    layers: 1,
                },
                to_box: [[0, 0, 0], [cw, ch, 1]],
            };
            unsafe {
                vk::vkCmdBlitImage(
                    cb,
                    imr.img as u64,
                    LAYOUT_GENERAL,
                    input_img,
                    dst_lay,
                    1,
                    &b,
                    VK_FILTER_NEAREST,
                );
            }
        }
        if let Some(be) = fg.be {
            ng = unsafe { (be.record)(cb, k as u32, count, c_int::from(warm), ng) };
        }
        unsafe { super::replay::barrier(cb, c"framegen.rs", line!()) };
        r = unsafe { vk::vkEndCommandBuffer(cb) };
    }
    if r == VK_SUCCESS {
        let mut inst_h: Handle = null_mut();
        let mut tl: u64 = 0;
        let mut gipa: PnVkbFn = None;
        let mut eiv: PnVkbFn = None;
        unsafe { vka_fg_handles(&mut inst_h, &mut tl, &mut gipa, &mut eiv) };
        let st = STAGE_ALL;
        let ti = TimelineSubmitInfo {
            s_type: VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO,
            p_next: null(),
            wait_count: 1,
            wait_values: &fence,
            signal_count: 0,
            signal_values: null(),
        };
        let si = FgSubmitInfo {
            s_type: VK_STRUCTURE_TYPE_SUBMIT_INFO,
            p_next: (&raw const ti).cast(),
            wait_count: u32::from(fence != 0),
            wait_sems: &tl,
            wait_stages: &st,
            cmd_count: 1,
            cmds: &cb,
            signal_count: 0,
            signal_sems: null(),
        };
        let prewait_cfg = live_int(|l| l.present_prewait.load(Ordering::Relaxed), -1);
        let tl_queued = unsafe { vka_fence_queued() };
        // Pre-wait strictly before taking `V.qmu` so Turnip/KGSL cannot stall under the lock.
        if should_prewait(fence, vka_hung() != 0, prewait_cfg, tl_queued) {
            let t0 = now_ns();
            unsafe {
                let _ = vka_tl_wait(tl, fence, vka_hang_ns());
                *wait_ns = now_ns().saturating_sub(t0);
            }
        }
        if vka_hung() != 0 {
            unsafe { vka_tex_drop(im) };
            fg.fr[k].submitted = false;
            fg.pacer.frame_count = count;
            fg.pacer.warm_streak = 0;
            fg.pacer.issued = 0;
            fg.pacer.prev_ng = 0;
            return 0;
        }
        let qmu = dev.queue_lock.cast::<libc::pthread_mutex_t>();
        unsafe {
            libc::pthread_mutex_lock(qmu);
            r = fn_fg_queue_submit(dev.queue, 1, &si, fg.fr[k].fence);
            libc::pthread_mutex_unlock(qmu);
        }
    }
    fg.fr[k].submitted = r == VK_SUCCESS;
    fg.fr[k].held = im;
    if r == VK_ERROR_DEVICE_LOST {
        device_lost(c"a frame generation submission");
        return 0;
    }
    if r != VK_SUCCESS {
        red!("frame generation submission {r}");
        teardown(&mut fg);
        if unsafe { pn_vkb_fg_submit_failed(&mut fg.refused) } {
            set_unavailable(
                &mut fg,
                "the driver refused the work of generated frames three times in a row",
            );
            unsafe { vka_fps_fg(-1, 1) };
        }
        return 0;
    }
    fg.refused = 0;
    let dump_cfg = live_int(|l| l.lsfg_dump.load(Ordering::Relaxed), 0);
    if unsafe { pn_vkb_fg_dump_take(&mut fg.dump_last, &mut fg.dump_left, dump_cfg, ng) } {
        fg_dump(&mut fg, k, count, ng);
    }
    for (g, &out_img) in fg.out.iter().enumerate().take(ng) {
        unsafe { *gen_out.add(g) = out_img };
    }
    fg.pacer.prev_ng = ng;
    let interval = po.interval_s;
    if ng != 0 {
        unsafe { *hold = po.hold_s };
    }
    let st2: c_int = if ng != 0 { 1 } else { 2 };
    if G_STATE.swap(st2, Ordering::SeqCst) != st2 || (st2 == 2 && capped != fg.was_capped) {
        unsafe { pn_vkb_fg_format_status(st2, capped, rns, why.as_mut_ptr(), why.len()) };
        unsafe { pn_vkb_fg_reason_set(why.as_ptr()) };
        if st2 == 2 && capped && fg.ncap < 4 {
            fg.ncap += 1;
            let s = unsafe { super::text(why.as_ptr()) };
            let tail = s.get(4..).unwrap_or(&s);
            say!(
                "frame generation: not generating, {tail} (game frame period {:.1} ms, \
                 measured {:.1} ms)",
                period * 1e3,
                fg.pacer.smoothed_interval as f64 * 1e3
            );
        }
        if st2 == 1 && !fg.first_logged {
            fg.first_logged = true;
            say!(
                "frame generation: first {ng} generated frame(s), game frame interval {:.1} ms",
                interval * 1e3
            );
        }
    }
    fg.was_capped = st2 == 2 && capped;
    unsafe { vka_fps_fg(st2, ng as c_int + 1) };
    ng as c_int
}
