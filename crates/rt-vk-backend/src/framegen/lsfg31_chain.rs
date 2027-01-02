// Peanuts Native - LSFG 3.1 Compute Chain (AFBC-Friendly Scoped Barriers)
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 davdxpx
// Ported from the retired engine/gfx/vk_android/lsfg/lsfg_chain.c (Eden / lsfg-vk).
#![cfg_attr(
    not(any(target_os = "android", feature = "c-host", test)),
    allow(dead_code)
)]

use super::vk::*;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub const LSFG_FORMAT: i32 = FORMAT_R8G8B8A8_UNORM;
pub const LSFG_FLOW_FORMAT: i32 = FORMAT_R8_UNORM;
pub const LSFG_MOTION_FORMAT: i32 = 97; // VK_FORMAT_R16G16B16A16_SFLOAT

pub const LSFG_SH_MIPMAPS: u32 = 255;
pub const LSFG_SH_GENERATE: u32 = 256;
pub const LSFG_NMODULES: usize = 25;
pub const LSFG_MAX_GENERATIONS: usize = 3;
pub const LSFG_GENERATION_SLOTS: usize = LSFG_MAX_GENERATIONS * (LSFG_MAX_GENERATIONS + 1) / 2;

const HIST: usize = 3;
const MIPS: usize = 7;
const ALPHA_STAGES: usize = 4;
const BETA_STAGES: usize = 5;
const BETA_OUTPUTS: usize = 6;
const GAMMA_STAGES: usize = 5;
const DELTA_STAGES: usize = 10;
const DELTA_N: usize = 3;
const FIRST_DELTA_LEVEL: usize = 4;
const MAX_IMAGES: usize = 192;
const MAX_SLABS: usize = 16;
const MAX_UBO: usize = 48;
const DESCRIPTORS_PER_TYPE: u32 = 4096;
const FIXED_SETS: u32 = 64;
const SETS_PER_SLOT: u32 = 112;
const LSFG_SLAB_BYTES: u64 = 16 * 1024 * 1024;
const LBAR_MAX: usize = 32;

const LAYOUT_SHADER_READ_ONLY_OPTIMAL: i32 = 5;
const LAYOUT_TRANSFER_DST_OPTIMAL: i32 = 7;
const ACCESS_SHADER_READ: u32 = 0x20;
const ACCESS_MEMORY_READ: u32 = 0x8000;
const ACCESS_MEMORY_WRITE: u32 = 0x1_0000;
const QUEUE_FAMILY_IGNORED: u32 = !0;
const ONE_TIME_SUBMIT: u32 = 1;
const WRAP_CLAMP_TO_EDGE: i32 = 2;
const WRAP_CLAMP_TO_BORDER: i32 = 3;
const COMPARE_NEVER: i32 = 0;
const COMPARE_ALWAYS: i32 = 7;
const BORDER_TRANSPARENT_BLACK: i32 = 0;
const BORDER_OPAQUE_WHITE: i32 = 4;
const VK_TIMEOUT: i32 = 2;
const VK_ERROR_OUT_OF_DEVICE_MEMORY: i32 = -2;
const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;

const S_UBO: i32 = DESCRIPTOR_UNIFORM_BUFFER;
const S_SMP: i32 = DESCRIPTOR_SAMPLER;
const S_TEX: i32 = DESCRIPTOR_SAMPLED_IMAGE;
const S_STO: i32 = DESCRIPTOR_STORAGE_IMAGE;

const IMG_USAGE_BASE: u32 = USAGE_TRANSFER_SRC | USAGE_TRANSFER_DST | USAGE_SAMPLED;
const IMG_USAGE_RW: u32 = IMG_USAGE_BASE | USAGE_STORAGE;

const DEBUG_NAMES: [&CStr; 7] = [
    c"in0",
    c"in1",
    c"flow_mip0",
    c"gamma_coarse",
    c"gamma_fine",
    c"delta_out1",
    c"delta_out2",
];

structures! {
    PipelineCacheInfo = 17 { flags: u32, initial_size: usize, initial_data: *const c_void, }
    CommandPoolInfo = 39 { flags: u32, queue_family: u32, }
    CommandBufferInfo = 40 { pool: u64, level: i32, count: u32, }
    BeginInfo = 42 { flags: u32, inheritance: *const c_void, }
    SubmitInfo = 4 {
        wait_count: u32,
        wait_semaphores: *const u64,
        wait_stages: *const u32,
        command_count: u32,
        command_buffers: *const Handle,
        signal_count: u32,
        signal_semaphores: *const u64,
    }
}

const _: () = {
    assert!(size_of::<PipelineCacheInfo>() == 40);
    assert!(size_of::<CommandPoolInfo>() == 24);
    assert!(size_of::<CommandBufferInfo>() == 32);
    assert!(size_of::<BeginInfo>() == 32);
    assert!(size_of::<SubmitInfo>() == 72);
    assert!(size_of::<Lconst>() == 48);
    assert!(LSFG_GENERATION_SLOTS == 6);
};

/// `VkExtent2D`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent2D {
    pub width: u32,
    pub height: u32,
}

/// `lsfg_module` (`engine/gfx/vk_android/lsfg/lsfg.h`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LsfgModule {
    pub id: u32,
    pub nwords: u32,
    pub words: *mut u32,
}

/// `lsfg_modules` (`engine/gfx/vk_android/lsfg/lsfg.h`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LsfgModules {
    pub n: c_int,
    pub m: [LsfgModule; LSFG_NMODULES],
}

/// `lsfg_dbg_img` (`engine/gfx/vk_android/lsfg/lsfg.h`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LsfgDbgImg {
    pub img: u64,
    pub ext: Extent2D,
    pub fmt: i32,
    pub layout: i32,
    pub name: *const c_char,
}

/// Eden's `LsfgConstants` (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Lconst {
    input_offset: [u32; 2],
    first_iter: u32,
    first_iter_s: u32,
    advanced_color_kind: u32,
    hdr_support: u32,
    resolution_inv_scale: f32,
    timestamp: f32,
    ui_threshold: f32,
    pad: [u32; 3],
}

#[derive(Clone, Copy, Debug, Default)]
struct Limg {
    img: u64,
    mem: u64,
    view: u64,
    ext: Extent2D,
    fmt: i32,
    layout: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Lslab {
    mem: u64,
    size: u64,
    used: u64,
    type_idx: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Lpass {
    dsl: u64,
    pl: u64,
    pipe: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct LuboKey {
    ts: f32,
    fi: bool,
    fis: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Lubo {
    key: LuboKey,
    off: u64,
}

#[derive(Clone, Copy, Debug)]
struct Lbind {
    n: usize,
    t: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct AlphaLevel {
    input: usize,
    t1: usize,
    t2: usize,
    t3: [usize; 2],
    out: [[usize; 2]; HIST],
    sets: [u64; ALPHA_STAGES - 1],
    last: [u64; HIST],
}

#[derive(Clone, Copy, Debug, Default)]
struct GammaSlot {
    first: [u64; HIST],
    sets: [u64; GAMMA_STAGES - 1],
}

#[derive(Clone, Copy, Debug, Default)]
struct GammaLevel {
    t1: [usize; 3],
    t2: [usize; 2],
    out: usize,
    g: [GammaSlot; LSFG_GENERATION_SLOTS],
}

#[derive(Clone, Copy, Debug, Default)]
struct DeltaSlot {
    first: [u64; HIST],
    sixth: [u64; HIST],
    sets: [u64; DELTA_STAGES - 2],
}

#[derive(Clone, Copy, Debug, Default)]
struct DeltaLevel {
    t1: [usize; 3],
    t2: [usize; 2],
    out1: usize,
    out2: usize,
    g: [DeltaSlot; LSFG_GENERATION_SLOTS],
}

/// Device functions used by the LSFG 3.1 compute chain.
#[derive(Clone, Copy)]
pub(crate) struct ChainVk {
    pub create_pipeline_cache: Create<PipelineCacheInfo>,
    pub destroy_pipeline_cache: Destroy,
    pub create_compute_pipelines: unsafe extern "C" fn(
        Handle,
        u64,
        u32,
        *const ComputePipelineInfo,
        *const c_void,
        *mut u64,
    ) -> i32,
    pub destroy_pipeline: Destroy,
    pub destroy_pipeline_layout: Destroy,
    pub destroy_set_layout: Destroy,
    pub create_descriptor_pool: Create<DescriptorPoolInfo>,
    pub destroy_descriptor_pool: Destroy,
    pub allocate_sets: unsafe extern "C" fn(Handle, *const SetInfo, *mut u64) -> i32,
    pub update_sets: unsafe extern "C" fn(Handle, u32, *const WriteSet, u32, *const c_void),
    pub create_sampler: Create<SamplerInfo>,
    pub destroy_sampler: Destroy,
    pub create_buffer: Create<BufferInfo>,
    pub destroy_buffer: Destroy,
    pub buffer_requirements: unsafe extern "C" fn(Handle, u64, *mut MemoryRequirements),
    pub bind_buffer_memory: unsafe extern "C" fn(Handle, u64, u64, u64) -> i32,
    pub map_memory: unsafe extern "C" fn(Handle, u64, u64, u64, u32, *mut *mut c_void) -> i32,
    pub create_image: Create<ImageInfo>,
    pub destroy_image: Destroy,
    pub image_requirements: unsafe extern "C" fn(Handle, u64, *mut MemoryRequirements),
    pub bind_image_memory: unsafe extern "C" fn(Handle, u64, u64, u64) -> i32,
    pub create_image_view: Create<ImageViewInfo>,
    pub destroy_image_view: Destroy,
    pub allocate_memory: Create<AllocateInfo>,
    pub free_memory: Destroy,
    pub create_set_layout: Create<SetLayoutInfo>,
    pub create_pipeline_layout: Create<PipelineLayoutInfo>,
    pub create_shader: Create<ShaderInfo>,
    pub destroy_shader: Destroy,
    pub create_command_pool: Create<CommandPoolInfo>,
    pub destroy_command_pool: Destroy,
    pub allocate_command_buffers:
        unsafe extern "C" fn(Handle, *const CommandBufferInfo, *mut Handle) -> i32,
    pub begin_command_buffer: unsafe extern "C" fn(Handle, *const BeginInfo) -> i32,
    pub end_command_buffer: unsafe extern "C" fn(Handle) -> i32,
    pub cmd_pipeline_barrier: unsafe extern "C" fn(
        Handle,
        u32,
        u32,
        u32,
        u32,
        *const MemoryBarrier,
        u32,
        *const c_void,
        u32,
        *const ImageBarrier,
    ),
    pub cmd_clear_color_image:
        unsafe extern "C" fn(Handle, u64, i32, *const [f32; 4], u32, *const Range),
    pub cmd_bind_pipeline: unsafe extern "C" fn(Handle, i32, u64),
    pub cmd_bind_sets:
        unsafe extern "C" fn(Handle, i32, u64, u32, u32, *const u64, u32, *const u32),
    pub cmd_dispatch: unsafe extern "C" fn(Handle, u32, u32, u32),
    #[allow(dead_code)]
    pub queue_submit: unsafe extern "C" fn(Handle, u32, *const SubmitInfo, u64) -> i32,
}

/// Host environment hooks for chain creation and destruction.
pub(crate) trait ChainHost {
    fn device(&self) -> Handle;
    fn queue(&self) -> Handle;
    fn queue_family(&self) -> u32;
    fn ub_align(&self) -> u64;
    fn null_desc(&self) -> bool;
    fn env_no_null(&self) -> bool;
    fn mem_type(&self, bits: u32, want: u32, avoid: u32) -> u32;
    fn submit_and_wait(&self, vk: &ChainVk, queue: Handle, info: &SubmitInfo) -> i32;
    fn log(&self, line: &str);
    fn red(&self, line: &str);
}

#[derive(Clone, Copy)]
struct PcacheState {
    handle: u64,
    device: Handle,
}

// SAFETY: `Handle` is an opaque Vulkan device handle synchronized by the enclosing `Mutex`.
unsafe impl Send for PcacheState {}

impl PcacheState {
    const fn empty() -> Self {
        Self {
            handle: 0,
            device: null_mut(),
        }
    }

    fn obtain(&mut self, vk: &ChainVk, device: Handle) -> (u64, i32) {
        if self.handle != 0 && self.device == device {
            return (self.handle, 1);
        }
        if self.handle != 0 && !self.device.is_null() {
            // SAFETY: cache was created on `self.device` and is replaced under mutex.
            unsafe { (vk.destroy_pipeline_cache)(self.device, self.handle, null()) };
            self.handle = 0;
            self.device = null_mut();
        }
        let info = PipelineCacheInfo::default();
        let mut handle = 0u64;
        // SAFETY: `info` is valid for the duration of the call.
        let r = unsafe { (vk.create_pipeline_cache)(device, &info, null(), &mut handle) };
        if r == 0 {
            self.handle = handle;
            self.device = device;
        } else {
            self.handle = 0;
            self.device = null_mut();
        }
        (self.handle, 0)
    }

    fn destroy(&mut self, vk: &ChainVk) {
        if self.handle != 0 && !self.device.is_null() {
            // SAFETY: caller ensures no chain is actively compiling with this cache.
            unsafe { (vk.destroy_pipeline_cache)(self.device, self.handle, null()) };
        }
        self.handle = 0;
        self.device = null_mut();
    }
}

struct DummyState {
    force: AtomicI32,
    env_no_null: AtomicI32,
}

impl DummyState {
    const fn new() -> Self {
        Self {
            force: AtomicI32::new(-1),
            env_no_null: AtomicI32::new(-1),
        }
    }

    fn set_force(&self, force: i32) {
        self.force.store(force, Ordering::SeqCst);
    }

    fn active(&self, null_desc: bool, read_env: impl FnOnce() -> bool) -> bool {
        let f = self.force.load(Ordering::SeqCst);
        if f >= 0 {
            return f > 0;
        }
        if !null_desc {
            return true;
        }
        let cached = self.env_no_null.load(Ordering::SeqCst);
        if cached != -1 {
            return cached != 0;
        }
        let parsed = i32::from(read_env());
        let _ = self
            .env_no_null
            .compare_exchange(-1, parsed, Ordering::SeqCst, Ordering::SeqCst);
        self.env_no_null.load(Ordering::SeqCst) != 0
    }
}

fn lock_unpoison<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn gen_slot(count: usize, gen_idx: usize) -> usize {
    (count - 1) * count / 2 + gen_idx
}

fn slot_timestamp(slot: usize) -> f32 {
    let mut count = 1usize;
    while gen_slot(count + 1, 0) <= slot {
        count += 1;
    }
    (slot - gen_slot(count, 0) + 1) as f32 / (count + 1) as f32
}

fn groups(size: u32, shift: u32) -> u32 {
    (size + (1u32 << shift) - 1) >> shift
}

fn halve(e: Extent2D) -> Extent2D {
    Extent2D {
        width: (e.width + 1) >> 1,
        height: (e.height + 1) >> 1,
    }
}

fn module_get(mods: &LsfgModules, id: u32) -> Option<&LsfgModule> {
    let n = mods.n.max(0) as usize;
    let n = n.min(LSFG_NMODULES);
    mods.m[..n].iter().find(|m| m.id == id)
}

struct DescWriter {
    set: u64,
    n: usize,
    writes: [WriteSet; 32],
    imgs: [ImageUse; 32],
    bufs: [BufferPart; 32],
}

impl DescWriter {
    fn new(set: u64) -> Self {
        Self {
            set,
            n: 0,
            writes: [const {
                WriteSet {
                    kind: 35,
                    next: null(),
                    set: 0,
                    binding: 0,
                    element: 0,
                    count: 0,
                    descriptor: 0,
                    images: null(),
                    buffers: null(),
                    texel_views: null(),
                }
            }; 32],
            imgs: [ImageUse::default(); 32],
            bufs: [BufferPart::default(); 32],
        }
    }

    fn image(&mut self, desc_type: i32, sampler: u64, view: u64, dummy_view: u64) {
        if self.n >= 32 {
            return;
        }
        let resolved = if view == 0 && desc_type != S_SMP && dummy_view != 0 {
            dummy_view
        } else {
            view
        };
        let layout = if resolved != 0 {
            if desc_type == S_TEX {
                LAYOUT_SHADER_READ_ONLY_OPTIMAL
            } else {
                LAYOUT_GENERAL
            }
        } else {
            LAYOUT_UNDEFINED
        };
        let i = self.n;
        self.imgs[i] = ImageUse {
            sampler,
            view: resolved,
            layout,
        };
        self.writes[i] = WriteSet {
            set: self.set,
            binding: i as u32,
            count: 1,
            descriptor: desc_type,
            ..Default::default()
        };
        self.n += 1;
    }

    fn samp(&mut self, sampler: u64, dummy_view: u64) {
        self.image(S_SMP, sampler, 0, dummy_view);
    }

    fn tex(&mut self, view: u64, dummy_view: u64) {
        self.image(S_TEX, 0, view, dummy_view);
    }

    fn store(&mut self, view: u64, dummy_view: u64) {
        self.image(S_STO, 0, view, dummy_view);
    }

    fn ubo(&mut self, buffer: u64, offset: u64) {
        if self.n >= 32 {
            return;
        }
        let i = self.n;
        self.bufs[i] = BufferPart {
            buffer,
            offset,
            range: size_of::<Lconst>() as u64,
        };
        self.writes[i] = WriteSet {
            set: self.set,
            binding: i as u32,
            count: 1,
            descriptor: S_UBO,
            ..Default::default()
        };
        self.n += 1;
    }

    fn flush(&mut self, vk: &ChainVk, device: Handle, bad: bool) {
        if bad || self.n == 0 {
            return;
        }
        // Populate self-referential pointers only after arrays reach their final stack slot.
        for i in 0..self.n {
            if self.writes[i].descriptor == S_UBO {
                self.writes[i].buffers = &self.bufs[i];
            } else {
                self.writes[i].images = &self.imgs[i];
            }
        }
        // SAFETY: `self.writes`, `self.imgs`, and `self.bufs` stay alive through the call.
        unsafe {
            (vk.update_sets)(device, self.n as u32, self.writes.as_ptr(), 0, null());
        }
    }
}

struct BarBatch {
    bars: [ImageBarrier; LBAR_MAX],
    n: usize,
    src_stage: u32,
    dst_stage: u32,
}

impl BarBatch {
    fn new(src_stage: u32, dst_stage: u32) -> Self {
        Self {
            bars: [const {
                ImageBarrier {
                    kind: 45,
                    next: null(),
                    src_access: 0,
                    dst_access: 0,
                    from: 0,
                    to: 0,
                    src_family: 0,
                    dst_family: 0,
                    image: 0,
                    range: WHOLE,
                }
            }; LBAR_MAX],
            n: 0,
            src_stage,
            dst_stage,
        }
    }

    fn flush(&mut self, vk: &ChainVk, cb: Handle) {
        if self.n == 0 {
            return;
        }
        // SAFETY: `cb` is recording and `self.bars[..self.n]` are initialized barriers.
        unsafe {
            (vk.cmd_pipeline_barrier)(
                cb,
                self.src_stage,
                self.dst_stage,
                0,
                0,
                null(),
                0,
                null(),
                self.n as u32,
                self.bars.as_ptr(),
            );
        }
        self.n = 0;
    }

    #[allow(clippy::too_many_arguments)]
    fn raw(
        &mut self,
        vk: &ChainVk,
        cb: Handle,
        image: u64,
        from: i32,
        to: i32,
        src_access: u32,
        dst_access: u32,
    ) {
        if image == 0 {
            return;
        }
        if self.n >= LBAR_MAX {
            self.flush(vk, cb);
        }
        self.bars[self.n] = ImageBarrier {
            src_access,
            dst_access,
            from,
            to,
            src_family: QUEUE_FAMILY_IGNORED,
            dst_family: QUEUE_FAMILY_IGNORED,
            image,
            range: WHOLE,
            ..Default::default()
        };
        self.n += 1;
    }

    #[allow(clippy::wrong_self_convention)]
    fn to_ro(&mut self, vk: &ChainVk, cb: Handle, img: &mut Limg, src_access: u32) {
        if img.layout == LAYOUT_SHADER_READ_ONLY_OPTIMAL
            && (src_access & ACCESS_TRANSFER_WRITE) == 0
        {
            return;
        }
        self.raw(
            vk,
            cb,
            img.img,
            img.layout,
            LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            src_access,
            ACCESS_SHADER_READ,
        );
        img.layout = LAYOUT_SHADER_READ_ONLY_OPTIMAL;
    }

    #[allow(clippy::wrong_self_convention)]
    fn to_gen(&mut self, vk: &ChainVk, cb: Handle, img: &mut Limg) {
        self.raw(
            vk,
            cb,
            img.img,
            img.layout,
            LAYOUT_GENERAL,
            ACCESS_SHADER_READ,
            ACCESS_SHADER_WRITE,
        );
        img.layout = LAYOUT_GENERAL;
    }
}

fn img_barrier_all(vk: &ChainVk, cb: Handle, image: u64, from: i32, to: i32) {
    let b = ImageBarrier {
        src_access: ACCESS_MEMORY_WRITE,
        dst_access: ACCESS_MEMORY_READ | ACCESS_MEMORY_WRITE,
        from,
        to,
        src_family: QUEUE_FAMILY_IGNORED,
        dst_family: QUEUE_FAMILY_IGNORED,
        image,
        range: EVERY,
        ..Default::default()
    };
    // SAFETY: matches `vka_img_barrier` on a recording command buffer.
    unsafe {
        (vk.cmd_pipeline_barrier)(cb, STAGE_ALL, STAGE_ALL, 0, 0, null(), 0, null(), 1, &b);
    }
}

fn run_pass(vk: &ChainVk, cb: Handle, pass: &Lpass, set: u64, gx: u32, gy: u32) {
    // SAFETY: `cb` is recording; `pass` and `set` belong to the same layout.
    unsafe {
        (vk.cmd_bind_pipeline)(cb, BIND_COMPUTE, pass.pipe);
        (vk.cmd_bind_sets)(cb, BIND_COMPUTE, pass.pl, 0, 1, &set, 0, null());
        (vk.cmd_dispatch)(cb, gx, gy, 1);
    }
}

fn pass_free(vk: &ChainVk, device: Handle, pass: &Lpass) {
    // SAFETY: handles created by this device; no submission references them.
    unsafe {
        if pass.pipe != 0 {
            (vk.destroy_pipeline)(device, pass.pipe, null());
        }
        if pass.pl != 0 {
            (vk.destroy_pipeline_layout)(device, pass.pl, null());
        }
        if pass.dsl != 0 {
            (vk.destroy_set_layout)(device, pass.dsl, null());
        }
    }
}

pub(crate) struct LsfgChain {
    bad: bool,
    dummy_active: i32,
    pcache_hit: i32,
    pcache: u64,
    pool: u64,
    cpool: u64,
    samp: u64,
    samp_border: u64,
    samp_edge: u64,
    ubuf: u64,
    umem: u64,
    umap: *mut u8,
    ustride: u64,
    ubo: Vec<Lubo>,
    slabs: Vec<Lslab>,
    imgs: Vec<Limg>,
    dummy: Option<usize>,
    frames: [usize; 2],
    outs: [u64; LSFG_MAX_GENERATIONS],
    mip_pass: Lpass,
    mip_sets: [u64; 2],
    flow_ext: Extent2D,
    mip: [usize; MIPS],
    alpha_pass: [Lpass; ALPHA_STAGES],
    alpha: [AlphaLevel; MIPS],
    beta_pass: [Lpass; BETA_STAGES],
    beta_first: [u64; HIST],
    beta_sets: [u64; BETA_STAGES - 1],
    beta_t1: [usize; 2],
    beta_t2: [usize; 2],
    beta_out: [usize; BETA_OUTPUTS],
    gamma_pass: [Lpass; GAMMA_STAGES],
    gamma: [GammaLevel; MIPS],
    delta_pass: [Lpass; DELTA_STAGES],
    delta: [DeltaLevel; DELTA_N],
    gen_pass: Lpass,
    gen_sets: [[[u64; 2]; LSFG_MAX_GENERATIONS]; LSFG_GENERATION_SLOTS],
    out_ext: Extent2D,
}

// SAFETY: accessed under caller's synchronization on the present thread, matching C `lsfg_chain`.
unsafe impl Send for LsfgChain {}

impl LsfgChain {
    #[allow(clippy::too_many_arguments)]
    fn new_with(
        vk: &ChainVk,
        host: &dyn ChainHost,
        dummy_state: &DummyState,
        pcache_state: &Mutex<PcacheState>,
        mods: &LsfgModules,
        ext: Extent2D,
        flow_scale: f32,
        outs: [u64; LSFG_MAX_GENERATIONS],
        out_views: [u64; LSFG_MAX_GENERATIONS],
    ) -> Option<Box<Self>> {
        let device = host.device();
        let dummy_active = dummy_state.active(host.null_desc(), || host.env_no_null());
        let (pcache, pcache_hit) = lock_unpoison(pcache_state).obtain(vk, device);

        let mut c = Box::new(Self {
            bad: false,
            dummy_active: i32::from(dummy_active),
            pcache_hit,
            pcache,
            pool: 0,
            cpool: 0,
            samp: 0,
            samp_border: 0,
            samp_edge: 0,
            ubuf: 0,
            umem: 0,
            umap: null_mut(),
            ustride: 0,
            ubo: Vec::with_capacity(MAX_UBO),
            slabs: Vec::with_capacity(MAX_SLABS),
            imgs: Vec::with_capacity(MAX_IMAGES),
            dummy: None,
            frames: [0; 2],
            outs,
            mip_pass: Lpass::default(),
            mip_sets: [0; 2],
            flow_ext: Extent2D::default(),
            mip: [0; MIPS],
            alpha_pass: [Lpass::default(); ALPHA_STAGES],
            alpha: [AlphaLevel::default(); MIPS],
            beta_pass: [Lpass::default(); BETA_STAGES],
            beta_first: [0; HIST],
            beta_sets: [0; BETA_STAGES - 1],
            beta_t1: [0; 2],
            beta_t2: [0; 2],
            beta_out: [0; BETA_OUTPUTS],
            gamma_pass: [Lpass::default(); GAMMA_STAGES],
            gamma: [GammaLevel::default(); MIPS],
            delta_pass: [Lpass::default(); DELTA_STAGES],
            delta: [DeltaLevel::default(); DELTA_N],
            gen_pass: Lpass::default(),
            gen_sets: [[[0; 2]; LSFG_MAX_GENERATIONS]; LSFG_GENERATION_SLOTS],
            out_ext: ext,
        });

        c.init_pool_and_ubo(vk, host, dummy_active);
        if !c.bad {
            c.init_mipmaps(vk, host, mods, ext, flow_scale);
        }
        if !c.bad {
            c.init_alpha(vk, host, mods);
        }
        if !c.bad {
            c.init_beta(vk, host, mods, flow_scale);
        }
        if !c.bad {
            c.init_gamma_and_delta(vk, host, mods, flow_scale);
        }
        if !c.bad {
            c.init_generate(vk, host, mods, flow_scale, out_views);
        }
        if !c.bad {
            c.init_layouts(vk, host);
        }

        if c.bad {
            c.free(vk, device);
            return None;
        }
        host.log(&format!(
            "lsfg: chain {}x{}, flow {}x{} (scale {flow_scale:.2}): {} images, {} constant blocks",
            ext.width,
            ext.height,
            c.flow_ext.width,
            c.flow_ext.height,
            c.imgs.len(),
            c.ubo.len(),
        ));
        Some(c)
    }

    fn dummy_view(&self) -> u64 {
        self.dummy.map_or(0, |idx| self.imgs[idx].view)
    }

    fn view_of(&self, idx: Option<usize>) -> u64 {
        idx.map_or(0, |i| self.imgs[i].view)
    }

    fn init_pool_and_ubo(&mut self, vk: &ChainVk, host: &dyn ChainHost, dummy_active: bool) {
        let device = host.device();
        let pool_sizes = [
            PoolSize {
                descriptor: S_UBO,
                count: DESCRIPTORS_PER_TYPE,
            },
            PoolSize {
                descriptor: S_SMP,
                count: DESCRIPTORS_PER_TYPE,
            },
            PoolSize {
                descriptor: S_TEX,
                count: DESCRIPTORS_PER_TYPE,
            },
            PoolSize {
                descriptor: S_STO,
                count: DESCRIPTORS_PER_TYPE,
            },
        ];
        let pool_info = DescriptorPoolInfo {
            sets: FIXED_SETS + SETS_PER_SLOT * LSFG_GENERATION_SLOTS as u32,
            sizes: pool_sizes.len() as u32,
            size: pool_sizes.as_ptr(),
            ..Default::default()
        };
        if let Ok(pool) = make(device, vk.create_descriptor_pool, &pool_info) {
            self.pool = pool;
        } else {
            host.red("lsfg: descriptor pool");
            self.bad = true;
        }

        self.samp = self.sampler_new(vk, host, WRAP_CLAMP_TO_BORDER, COMPARE_NEVER, false);
        self.samp_border = self.sampler_new(vk, host, WRAP_CLAMP_TO_BORDER, COMPARE_NEVER, true);
        self.samp_edge = self.sampler_new(vk, host, WRAP_CLAMP_TO_EDGE, COMPARE_ALWAYS, false);

        let al = if host.ub_align() != 0 {
            host.ub_align()
        } else {
            256
        };
        let ksize = size_of::<Lconst>() as u64;
        self.ustride = ksize.div_ceil(al) * al;
        let bi = BufferInfo {
            size: self.ustride * MAX_UBO as u64,
            usage: BUFFER_UNIFORM,
            ..Default::default()
        };
        let mut r = match make(device, vk.create_buffer, &bi) {
            Ok(b) => {
                self.ubuf = b;
                0
            }
            Err(err) => err,
        };
        let mut mr = MemoryRequirements::default();
        if r == 0 {
            // SAFETY: `self.ubuf` was created above.
            unsafe { (vk.buffer_requirements)(device, self.ubuf, &mut mr) };
        }
        let mtype = host.mem_type(mr.types, MEMORY_HOST_VISIBLE_COHERENT, 0);
        if r == 0 && mtype == u32::MAX {
            r = VK_ERROR_OUT_OF_DEVICE_MEMORY;
        }
        if r == 0 {
            let ai = AllocateInfo {
                size: mr.size,
                memory_type: mtype,
                ..Default::default()
            };
            match make(device, vk.allocate_memory, &ai) {
                Ok(mem) => self.umem = mem,
                Err(err) => r = err,
            }
        }
        if r == 0 {
            // SAFETY: binding newly allocated buffer memory at offset 0.
            r = unsafe { (vk.bind_buffer_memory)(device, self.ubuf, self.umem, 0) };
        }
        let mut map = null_mut();
        if r == 0 {
            // SAFETY: mapping host-visible buffer memory for lifetime of the chain.
            r = unsafe { (vk.map_memory)(device, self.umem, 0, !0, 0, &mut map) };
        }
        if r != 0 {
            host.red(&format!("lsfg: uniform buffer: {r}"));
            self.bad = true;
        } else {
            self.umap = map.cast::<u8>();
        }

        if dummy_active {
            self.dummy = self.img_new(
                vk,
                host,
                Extent2D {
                    width: 1,
                    height: 1,
                },
                LSFG_FORMAT,
            );
        }
        for i in 0..2 {
            // Omit STORAGE_BIT on inputs so drivers keep Mali AFBC and Adreno UBWC compression.
            if let Some(idx) =
                self.img_new_usage(vk, host, self.out_ext, LSFG_FORMAT, IMG_USAGE_BASE)
            {
                self.frames[i] = idx;
            }
        }
    }

    fn init_mipmaps(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        mods: &LsfgModules,
        ext: Extent2D,
        flow_scale: f32,
    ) {
        self.mip_pass = self.pass_new(
            vk,
            host,
            mods,
            LSFG_SH_MIPMAPS,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 1, t: S_TEX },
                Lbind { n: MIPS, t: S_STO },
            ],
        );
        self.flow_ext = Extent2D {
            width: ((ext.width as f32) * flow_scale) as u32,
            height: ((ext.height as f32) * flow_scale) as u32,
        };
        if self.flow_ext.width == 0 {
            self.flow_ext.width = 1;
        }
        if self.flow_ext.height == 0 {
            self.flow_ext.height = 1;
        }
        for i in 0..MIPS {
            let level_ext = Extent2D {
                width: self.flow_ext.width >> i,
                height: self.flow_ext.height >> i,
            };
            if let Some(idx) = self.img_new(vk, host, level_ext, LSFG_FLOW_FORMAT) {
                self.mip[i] = idx;
            }
        }
        if self.bad {
            return;
        }
        let dummy = self.dummy_view();
        for i in 0..2 {
            self.mip_sets[i] = self.set_new(vk, host, self.mip_pass.dsl);
            let ub = self.ubo_get(host, flow_scale, 0.0, false, false);
            let mut w = DescWriter::new(self.mip_sets[i]);
            w.ubo(self.ubuf, ub);
            w.samp(self.samp, dummy);
            w.tex(self.imgs[self.frames[i]].view, dummy);
            for &m in &self.mip {
                w.store(self.imgs[m].view, dummy);
            }
            w.flush(vk, host.device(), self.bad);
        }
    }

    fn init_alpha(&mut self, vk: &ChainVk, host: &dyn ChainHost, mods: &LsfgModules) {
        self.alpha_pass[0] = self.pass_new(
            vk,
            host,
            mods,
            290,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 1, t: S_TEX },
                Lbind { n: 1, t: S_STO },
            ],
        );
        self.alpha_pass[1] = self.pass_new(
            vk,
            host,
            mods,
            291,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 1, t: S_TEX },
                Lbind { n: 1, t: S_STO },
            ],
        );
        self.alpha_pass[2] = self.pass_new(
            vk,
            host,
            mods,
            292,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 1, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        self.alpha_pass[3] = self.pass_new(
            vk,
            host,
            mods,
            293,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 2, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        let dummy = self.dummy_view();
        for l in 0..MIPS {
            if self.bad {
                break;
            }
            let input = self.mip[l];
            let half = halve(self.imgs[input].ext);
            let quarter = halve(half);
            let t1 = match self.img_new(vk, host, half, LSFG_FORMAT) {
                Some(i) => i,
                None => break,
            };
            let t2 = match self.img_new(vk, host, half, LSFG_FORMAT) {
                Some(i) => i,
                None => break,
            };
            let mut t3 = [0usize; 2];
            let mut out = [[0usize; 2]; HIST];
            for i in 0..2 {
                t3[i] = match self.img_new(vk, host, quarter, LSFG_FORMAT) {
                    Some(idx) => idx,
                    None => break,
                };
                for row in &mut out {
                    row[i] = match self.img_new(vk, host, quarter, LSFG_FORMAT) {
                        Some(idx) => idx,
                        None => break,
                    };
                }
            }
            let mut sets = [0u64; ALPHA_STAGES - 1];
            for s in 0..ALPHA_STAGES - 1 {
                sets[s] = self.set_new(vk, host, self.alpha_pass[s].dsl);
            }
            let mut last = [0u64; HIST];
            for slot in &mut last {
                *slot = self.set_new(vk, host, self.alpha_pass[3].dsl);
            }
            self.alpha[l] = AlphaLevel {
                input,
                t1,
                t2,
                t3,
                out,
                sets,
                last,
            };
            if self.bad {
                break;
            }
            let mut w = DescWriter::new(sets[0]);
            w.samp(self.samp, dummy);
            w.tex(self.imgs[input].view, dummy);
            w.store(self.imgs[t1].view, dummy);
            w.flush(vk, host.device(), self.bad);

            let mut w = DescWriter::new(sets[1]);
            w.samp(self.samp, dummy);
            w.tex(self.imgs[t1].view, dummy);
            w.store(self.imgs[t2].view, dummy);
            w.flush(vk, host.device(), self.bad);

            let mut w = DescWriter::new(sets[2]);
            w.samp(self.samp, dummy);
            w.tex(self.imgs[t2].view, dummy);
            w.store(self.imgs[t3[0]].view, dummy);
            w.store(self.imgs[t3[1]].view, dummy);
            w.flush(vk, host.device(), self.bad);

            for h in 0..HIST {
                let mut w = DescWriter::new(last[h]);
                w.samp(self.samp, dummy);
                w.tex(self.imgs[t3[0]].view, dummy);
                w.tex(self.imgs[t3[1]].view, dummy);
                w.store(self.imgs[out[h][0]].view, dummy);
                w.store(self.imgs[out[h][1]].view, dummy);
                w.flush(vk, host.device(), self.bad);
            }
        }
    }

    fn init_beta(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        mods: &LsfgModules,
        flow_scale: f32,
    ) {
        self.beta_pass[0] = self.pass_new(
            vk,
            host,
            mods,
            298,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 6, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        for i in 1..BETA_STAGES - 1 {
            self.beta_pass[i] = self.pass_new(
                vk,
                host,
                mods,
                298 + i as u32,
                &[
                    Lbind { n: 1, t: S_SMP },
                    Lbind { n: 2, t: S_TEX },
                    Lbind { n: 2, t: S_STO },
                ],
            );
        }
        self.beta_pass[4] = self.pass_new(
            vk,
            host,
            mods,
            302,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 2, t: S_TEX },
                Lbind {
                    n: BETA_OUTPUTS,
                    t: S_STO,
                },
            ],
        );
        if self.bad {
            return;
        }
        let alpha_out = self.alpha[0].out;
        let e = self.imgs[alpha_out[0][0]].ext;
        for i in 0..2 {
            if let Some(idx) = self.img_new(vk, host, e, LSFG_FORMAT) {
                self.beta_t1[i] = idx;
            }
            if let Some(idx) = self.img_new(vk, host, e, LSFG_FORMAT) {
                self.beta_t2[i] = idx;
            }
        }
        for i in 0..BETA_OUTPUTS {
            let ext = Extent2D {
                width: e.width >> i,
                height: e.height >> i,
            };
            if let Some(idx) = self.img_new(vk, host, ext, LSFG_FLOW_FORMAT) {
                self.beta_out[i] = idx;
            }
        }
        for h in 0..HIST {
            self.beta_first[h] = self.set_new(vk, host, self.beta_pass[0].dsl);
        }
        for s in 0..BETA_STAGES - 1 {
            self.beta_sets[s] = self.set_new(vk, host, self.beta_pass[s + 1].dsl);
        }
        if self.bad {
            return;
        }
        let dummy = self.dummy_view();
        for h in 0..HIST {
            let mut w = DescWriter::new(self.beta_first[h]);
            w.samp(self.samp_border, dummy);
            for offset in [1, 2, 0] {
                let pair = alpha_out[(h + offset) % HIST];
                w.tex(self.imgs[pair[0]].view, dummy);
                w.tex(self.imgs[pair[1]].view, dummy);
            }
            w.store(self.imgs[self.beta_t1[0]].view, dummy);
            w.store(self.imgs[self.beta_t1[1]].view, dummy);
            w.flush(vk, host.device(), self.bad);
        }
        let mut w = DescWriter::new(self.beta_sets[0]);
        w.samp(self.samp, dummy);
        w.tex(self.imgs[self.beta_t1[0]].view, dummy);
        w.tex(self.imgs[self.beta_t1[1]].view, dummy);
        w.store(self.imgs[self.beta_t2[0]].view, dummy);
        w.store(self.imgs[self.beta_t2[1]].view, dummy);
        w.flush(vk, host.device(), self.bad);

        let mut w = DescWriter::new(self.beta_sets[1]);
        w.samp(self.samp, dummy);
        w.tex(self.imgs[self.beta_t2[0]].view, dummy);
        w.tex(self.imgs[self.beta_t2[1]].view, dummy);
        w.store(self.imgs[self.beta_t1[0]].view, dummy);
        w.store(self.imgs[self.beta_t1[1]].view, dummy);
        w.flush(vk, host.device(), self.bad);

        let mut w = DescWriter::new(self.beta_sets[2]);
        w.samp(self.samp, dummy);
        w.tex(self.imgs[self.beta_t1[0]].view, dummy);
        w.tex(self.imgs[self.beta_t1[1]].view, dummy);
        w.store(self.imgs[self.beta_t2[0]].view, dummy);
        w.store(self.imgs[self.beta_t2[1]].view, dummy);
        w.flush(vk, host.device(), self.bad);

        let ub = self.ubo_get(host, flow_scale, 0.5, false, false);
        let mut w = DescWriter::new(self.beta_sets[3]);
        w.ubo(self.ubuf, ub);
        w.samp(self.samp, dummy);
        w.tex(self.imgs[self.beta_t2[0]].view, dummy);
        w.tex(self.imgs[self.beta_t2[1]].view, dummy);
        for &o in &self.beta_out {
            w.store(self.imgs[o].view, dummy);
        }
        w.flush(vk, host.device(), self.bad);
    }

    fn init_gamma_and_delta(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        mods: &LsfgModules,
        flow_scale: f32,
    ) {
        self.gamma_pass[0] = self.pass_new(
            vk,
            host,
            mods,
            280,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 2, t: S_SMP },
                Lbind { n: 5, t: S_TEX },
                Lbind { n: 3, t: S_STO },
            ],
        );
        self.gamma_pass[1] = self.pass_new(
            vk,
            host,
            mods,
            282,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 3, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        self.gamma_pass[2] = self.pass_new(
            vk,
            host,
            mods,
            283,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 2, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        self.gamma_pass[3] = self.pass_new(
            vk,
            host,
            mods,
            284,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 2, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        self.gamma_pass[4] = self.pass_new(
            vk,
            host,
            mods,
            285,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 2, t: S_SMP },
                Lbind { n: 4, t: S_TEX },
                Lbind { n: 1, t: S_STO },
            ],
        );

        self.delta_pass[0] = self.pass_new(
            vk,
            host,
            mods,
            280,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 2, t: S_SMP },
                Lbind { n: 5, t: S_TEX },
                Lbind { n: 3, t: S_STO },
            ],
        );
        self.delta_pass[1] = self.pass_new(
            vk,
            host,
            mods,
            286,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 3, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        self.delta_pass[2] = self.pass_new(
            vk,
            host,
            mods,
            287,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 2, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        self.delta_pass[3] = self.pass_new(
            vk,
            host,
            mods,
            288,
            &[
                Lbind { n: 1, t: S_SMP },
                Lbind { n: 2, t: S_TEX },
                Lbind { n: 2, t: S_STO },
            ],
        );
        self.delta_pass[4] = self.pass_new(
            vk,
            host,
            mods,
            289,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 2, t: S_SMP },
                Lbind { n: 4, t: S_TEX },
                Lbind { n: 1, t: S_STO },
            ],
        );
        self.delta_pass[5] = self.pass_new(
            vk,
            host,
            mods,
            281,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 2, t: S_SMP },
                Lbind { n: 6, t: S_TEX },
                Lbind { n: 1, t: S_STO },
            ],
        );
        for i in 6..DELTA_STAGES - 1 {
            self.delta_pass[i] = self.pass_new(
                vk,
                host,
                mods,
                294 + (i - 6) as u32,
                &[
                    Lbind { n: 1, t: S_SMP },
                    Lbind { n: 1, t: S_TEX },
                    Lbind { n: 1, t: S_STO },
                ],
            );
        }
        self.delta_pass[9] = self.pass_new(
            vk,
            host,
            mods,
            297,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 2, t: S_SMP },
                Lbind { n: 2, t: S_TEX },
                Lbind { n: 1, t: S_STO },
            ],
        );

        let dummy = self.dummy_view();
        for i in 0..MIPS {
            if self.bad {
                break;
            }
            let level = MIPS - 1 - i;
            let alpha_out = self.alpha[level].out;
            let flow = self.beta_out[level.min(BETA_OUTPUTS - 1)];
            let prev = if i == 0 {
                None
            } else {
                Some(self.gamma[i - 1].out)
            };
            let e = self.imgs[alpha_out[0][0]].ext;

            let mut t1 = [0usize; 3];
            let mut t2 = [0usize; 2];
            for item in &mut t1 {
                if let Some(idx) = self.img_new(vk, host, e, LSFG_FORMAT) {
                    *item = idx;
                }
            }
            for item in &mut t2 {
                if let Some(idx) = self.img_new(vk, host, e, LSFG_FORMAT) {
                    *item = idx;
                }
            }
            let out = match self.img_new(vk, host, e, LSFG_MOTION_FORMAT) {
                Some(idx) => idx,
                None => break,
            };
            self.gamma[i].t1 = t1;
            self.gamma[i].t2 = t2;
            self.gamma[i].out = out;

            for s in 0..LSFG_GENERATION_SLOTS {
                if self.bad {
                    break;
                }
                let ub = self.ubo_get(host, flow_scale, slot_timestamp(s), prev.is_none(), false);
                let mut gslot = GammaSlot::default();
                for slot in &mut gslot.first {
                    *slot = self.set_new(vk, host, self.gamma_pass[0].dsl);
                }
                for k in 0..GAMMA_STAGES - 1 {
                    gslot.sets[k] = self.set_new(vk, host, self.gamma_pass[k + 1].dsl);
                }
                self.gamma[i].g[s] = gslot;
                if self.bad {
                    break;
                }
                let prev_view = self.view_of(prev);
                for h in 0..HIST {
                    let mut w = DescWriter::new(gslot.first[h]);
                    w.ubo(self.ubuf, ub);
                    w.samp(self.samp_border, dummy);
                    w.samp(self.samp_edge, dummy);
                    for offset in [2, 0] {
                        let pair = alpha_out[(h + offset) % HIST];
                        w.tex(self.imgs[pair[0]].view, dummy);
                        w.tex(self.imgs[pair[1]].view, dummy);
                    }
                    w.tex(prev_view, dummy);
                    for &t in &t1 {
                        w.store(self.imgs[t].view, dummy);
                    }
                    w.flush(vk, host.device(), self.bad);
                }
                let mut w = DescWriter::new(gslot.sets[0]);
                w.samp(self.samp, dummy);
                for &t in &t1 {
                    w.tex(self.imgs[t].view, dummy);
                }
                for &t in &t2 {
                    w.store(self.imgs[t].view, dummy);
                }
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(gslot.sets[1]);
                w.samp(self.samp, dummy);
                for &t in &t2 {
                    w.tex(self.imgs[t].view, dummy);
                }
                w.store(self.imgs[t1[0]].view, dummy);
                w.store(self.imgs[t1[1]].view, dummy);
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(gslot.sets[2]);
                w.samp(self.samp, dummy);
                w.tex(self.imgs[t1[0]].view, dummy);
                w.tex(self.imgs[t1[1]].view, dummy);
                for &t in &t2 {
                    w.store(self.imgs[t].view, dummy);
                }
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(gslot.sets[3]);
                w.ubo(self.ubuf, ub);
                w.samp(self.samp, dummy);
                w.samp(self.samp_edge, dummy);
                for &t in &t2 {
                    w.tex(self.imgs[t].view, dummy);
                }
                w.tex(prev_view, dummy);
                w.tex(self.imgs[flow].view, dummy);
                w.store(self.imgs[out].view, dummy);
                w.flush(vk, host.device(), self.bad);
            }

            if i < FIRST_DELTA_LEVEL || self.bad {
                continue;
            }
            let di = i - FIRST_DELTA_LEVEL;
            let pg = if i == FIRST_DELTA_LEVEL {
                None
            } else {
                Some(self.gamma[i - 1].out)
            };
            let p1 = if i == FIRST_DELTA_LEVEL {
                None
            } else {
                Some(self.delta[di - 1].out1)
            };
            let p2 = if i == FIRST_DELTA_LEVEL {
                None
            } else {
                Some(self.delta[di - 1].out2)
            };
            let dflow = self.beta_out[level];

            let mut dt1 = [0usize; 3];
            let mut dt2 = [0usize; 2];
            for item in &mut dt1 {
                if let Some(idx) = self.img_new(vk, host, e, LSFG_FORMAT) {
                    *item = idx;
                }
            }
            for item in &mut dt2 {
                if let Some(idx) = self.img_new(vk, host, e, LSFG_FORMAT) {
                    *item = idx;
                }
            }
            let out1 = match self.img_new(vk, host, e, LSFG_MOTION_FORMAT) {
                Some(idx) => idx,
                None => break,
            };
            let out2 = match self.img_new(vk, host, e, LSFG_MOTION_FORMAT) {
                Some(idx) => idx,
                None => break,
            };
            self.delta[di].t1 = dt1;
            self.delta[di].t2 = dt2;
            self.delta[di].out1 = out1;
            self.delta[di].out2 = out2;

            let pg_view = self.view_of(pg);
            let p1_view = self.view_of(p1);
            let p2_view = self.view_of(p2);
            for s in 0..LSFG_GENERATION_SLOTS {
                if self.bad {
                    break;
                }
                let ub = self.ubo_get(host, flow_scale, slot_timestamp(s), false, pg.is_none());
                let mut dslot = DeltaSlot::default();
                for h in 0..HIST {
                    dslot.first[h] = self.set_new(vk, host, self.delta_pass[0].dsl);
                    dslot.sixth[h] = self.set_new(vk, host, self.delta_pass[5].dsl);
                }
                for k in 0..4 {
                    dslot.sets[k] = self.set_new(vk, host, self.delta_pass[k + 1].dsl);
                }
                for k in 4..DELTA_STAGES - 2 {
                    dslot.sets[k] = self.set_new(vk, host, self.delta_pass[k + 2].dsl);
                }
                self.delta[di].g[s] = dslot;
                if self.bad {
                    break;
                }
                for h in 0..HIST {
                    let mut w = DescWriter::new(dslot.first[h]);
                    w.ubo(self.ubuf, ub);
                    w.samp(self.samp_border, dummy);
                    w.samp(self.samp_edge, dummy);
                    for offset in [2, 0] {
                        let pair = alpha_out[(h + offset) % HIST];
                        w.tex(self.imgs[pair[0]].view, dummy);
                        w.tex(self.imgs[pair[1]].view, dummy);
                    }
                    w.tex(pg_view, dummy);
                    for &t in &dt1 {
                        w.store(self.imgs[t].view, dummy);
                    }
                    w.flush(vk, host.device(), self.bad);

                    let mut w = DescWriter::new(dslot.sixth[h]);
                    w.ubo(self.ubuf, ub);
                    w.samp(self.samp_border, dummy);
                    w.samp(self.samp_edge, dummy);
                    for offset in [2, 0] {
                        let pair = alpha_out[(h + offset) % HIST];
                        w.tex(self.imgs[pair[0]].view, dummy);
                        w.tex(self.imgs[pair[1]].view, dummy);
                    }
                    w.tex(pg_view, dummy);
                    w.tex(p1_view, dummy);
                    w.store(self.imgs[dt2[0]].view, dummy);
                    w.flush(vk, host.device(), self.bad);
                }
                let mut w = DescWriter::new(dslot.sets[0]);
                w.samp(self.samp, dummy);
                for &t in &dt1 {
                    w.tex(self.imgs[t].view, dummy);
                }
                for &t in &dt2 {
                    w.store(self.imgs[t].view, dummy);
                }
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(dslot.sets[1]);
                w.samp(self.samp, dummy);
                for &t in &dt2 {
                    w.tex(self.imgs[t].view, dummy);
                }
                w.store(self.imgs[dt1[0]].view, dummy);
                w.store(self.imgs[dt1[1]].view, dummy);
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(dslot.sets[2]);
                w.samp(self.samp, dummy);
                w.tex(self.imgs[dt1[0]].view, dummy);
                w.tex(self.imgs[dt1[1]].view, dummy);
                for &t in &dt2 {
                    w.store(self.imgs[t].view, dummy);
                }
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(dslot.sets[3]);
                w.ubo(self.ubuf, ub);
                w.samp(self.samp, dummy);
                w.samp(self.samp_edge, dummy);
                for &t in &dt2 {
                    w.tex(self.imgs[t].view, dummy);
                }
                w.tex(pg_view, dummy);
                w.tex(self.imgs[dflow].view, dummy);
                w.store(self.imgs[out1].view, dummy);
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(dslot.sets[4]);
                w.samp(self.samp, dummy);
                w.tex(self.imgs[dt2[0]].view, dummy);
                w.store(self.imgs[dt1[0]].view, dummy);
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(dslot.sets[5]);
                w.samp(self.samp, dummy);
                w.tex(self.imgs[dt1[0]].view, dummy);
                w.store(self.imgs[dt2[0]].view, dummy);
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(dslot.sets[6]);
                w.samp(self.samp, dummy);
                w.tex(self.imgs[dt2[0]].view, dummy);
                w.store(self.imgs[dt1[0]].view, dummy);
                w.flush(vk, host.device(), self.bad);

                let mut w = DescWriter::new(dslot.sets[7]);
                w.ubo(self.ubuf, ub);
                w.samp(self.samp, dummy);
                w.samp(self.samp_edge, dummy);
                w.tex(self.imgs[dt1[0]].view, dummy);
                w.tex(p2_view, dummy);
                w.store(self.imgs[out2].view, dummy);
                w.flush(vk, host.device(), self.bad);
            }
        }
    }

    fn init_generate(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        mods: &LsfgModules,
        flow_scale: f32,
        out_views: [u64; LSFG_MAX_GENERATIONS],
    ) {
        self.gen_pass = self.pass_new(
            vk,
            host,
            mods,
            LSFG_SH_GENERATE,
            &[
                Lbind { n: 1, t: S_UBO },
                Lbind { n: 2, t: S_SMP },
                Lbind { n: 5, t: S_TEX },
                Lbind { n: 1, t: S_STO },
            ],
        );
        let dummy = self.dummy_view();
        for s in 0..LSFG_GENERATION_SLOTS {
            if self.bad {
                break;
            }
            let ub = self.ubo_get(host, flow_scale, slot_timestamp(s), false, false);
            for t in 0..LSFG_MAX_GENERATIONS {
                for k in 0..2 {
                    if self.bad {
                        break;
                    }
                    let set = self.set_new(vk, host, self.gen_pass.dsl);
                    self.gen_sets[s][t][k] = set;
                    if self.bad {
                        break;
                    }
                    let mut w = DescWriter::new(set);
                    w.ubo(self.ubuf, ub);
                    w.samp(self.samp, dummy);
                    w.samp(self.samp_edge, dummy);
                    w.tex(self.imgs[self.frames[1 - k]].view, dummy);
                    w.tex(self.imgs[self.frames[k]].view, dummy);
                    w.tex(self.imgs[self.gamma[MIPS - 1].out].view, dummy);
                    w.tex(self.imgs[self.delta[DELTA_N - 1].out1].view, dummy);
                    w.tex(self.imgs[self.delta[DELTA_N - 1].out2].view, dummy);
                    w.store(out_views[t], dummy);
                    w.flush(vk, host.device(), self.bad);
                }
            }
        }
    }

    fn init_layouts(&mut self, vk: &ChainVk, host: &dyn ChainHost) {
        if self.bad {
            return;
        }
        let device = host.device();
        let cpi = CommandPoolInfo {
            queue_family: host.queue_family(),
            ..Default::default()
        };
        let mut r = match make(device, vk.create_command_pool, &cpi) {
            Ok(cpool) => {
                self.cpool = cpool;
                0
            }
            Err(err) => err,
        };
        let mut cb = null_mut();
        if r == 0 {
            let cai = CommandBufferInfo {
                pool: self.cpool,
                level: 0,
                count: 1,
                ..Default::default()
            };
            // SAFETY: `self.cpool` is valid and `cb` has room for 1 handle.
            r = unsafe { (vk.allocate_command_buffers)(device, &cai, &mut cb) };
        }
        if r == 0 {
            let cbi = BeginInfo {
                flags: ONE_TIME_SUBMIT,
                ..Default::default()
            };
            // SAFETY: `cb` is freshly allocated.
            r = unsafe { (vk.begin_command_buffer)(cb, &cbi) };
        }
        if r == 0 {
            if let Some(didx) = self.dummy {
                let img = self.imgs[didx].img;
                if img != 0 {
                    img_barrier_all(vk, cb, img, LAYOUT_UNDEFINED, LAYOUT_GENERAL);
                    let zero = [0.0f32; 4];
                    // SAFETY: dummy image is in GENERAL layout inside a recording command buffer.
                    unsafe {
                        (vk.cmd_clear_color_image)(cb, img, LAYOUT_GENERAL, &zero, 1, &WHOLE);
                    }
                    img_barrier_all(vk, cb, img, LAYOUT_GENERAL, LAYOUT_SHADER_READ_ONLY_OPTIMAL);
                    self.imgs[didx].layout = LAYOUT_SHADER_READ_ONLY_OPTIMAL;
                }
            }
            for i in 0..self.imgs.len() {
                if self.dummy == Some(i) {
                    continue;
                }
                let img = self.imgs[i].img;
                img_barrier_all(
                    vk,
                    cb,
                    img,
                    LAYOUT_UNDEFINED,
                    LAYOUT_SHADER_READ_ONLY_OPTIMAL,
                );
                self.imgs[i].layout = LAYOUT_SHADER_READ_ONLY_OPTIMAL;
            }
            for &out_img in &self.outs {
                if out_img != 0 {
                    img_barrier_all(vk, cb, out_img, LAYOUT_UNDEFINED, LAYOUT_GENERAL);
                }
            }
            // SAFETY: `cb` is recording.
            r = unsafe { (vk.end_command_buffer)(cb) };
        }
        if r == 0 {
            let si = SubmitInfo {
                command_count: 1,
                command_buffers: &cb,
                ..Default::default()
            };
            r = host.submit_and_wait(vk, host.queue(), &si);
        }
        if r != 0 {
            host.red(&format!("lsfg: layout setup: {r}"));
            self.bad = true;
        }
    }

    fn slab_bind(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        img: u64,
        mr: MemoryRequirements,
        mtype: u32,
        dedicated: &mut u64,
    ) -> i32 {
        let device = host.device();
        let align = if mr.alignment != 0 { mr.alignment } else { 256 };
        for s in &mut self.slabs {
            if s.type_idx != mtype {
                continue;
            }
            let off = s.used.div_ceil(align) * align;
            if off.saturating_add(mr.size) <= s.size {
                // SAFETY: `img` is unbound and fits inside slab `s` at aligned `off`.
                let r = unsafe { (vk.bind_image_memory)(device, img, s.mem, off) };
                if r == 0 {
                    s.used = off + mr.size;
                }
                return r;
            }
        }
        if self.slabs.len() < MAX_SLABS {
            let mut sz = mr.size.max(LSFG_SLAB_BYTES);
            let mut ai = AllocateInfo {
                size: sz,
                memory_type: mtype,
                ..Default::default()
            };
            let mut res = make(device, vk.allocate_memory, &ai);
            if res.is_err() && sz != mr.size {
                sz = mr.size;
                ai.size = sz;
                res = make(device, vk.allocate_memory, &ai);
            }
            if let Ok(mem) = res {
                self.slabs.push(Lslab {
                    mem,
                    size: sz,
                    used: mr.size,
                    type_idx: mtype,
                });
                // SAFETY: `img` is unbound and fits at offset 0 of the new slab.
                return unsafe { (vk.bind_image_memory)(device, img, mem, 0) };
            }
        }
        let ai = AllocateInfo {
            size: mr.size,
            memory_type: mtype,
            ..Default::default()
        };
        match make(device, vk.allocate_memory, &ai) {
            Ok(mem) => {
                *dedicated = mem;
                // SAFETY: `img` is unbound and `mem` holds `mr.size` bytes.
                unsafe { (vk.bind_image_memory)(device, img, mem, 0) }
            }
            Err(r) => r,
        }
    }

    fn img_new_usage(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        ext: Extent2D,
        fmt: i32,
        usage: u32,
    ) -> Option<usize> {
        if self.bad {
            return None;
        }
        if self.imgs.len() >= MAX_IMAGES {
            host.red(&format!("lsfg: more than {MAX_IMAGES} images"));
            self.bad = true;
            return None;
        }
        let device = host.device();
        let clamped = Extent2D {
            width: ext.width.max(1),
            height: ext.height.max(1),
        };
        let mut im = Limg {
            ext: clamped,
            fmt,
            layout: LAYOUT_UNDEFINED,
            ..Default::default()
        };
        let ci = ImageInfo {
            dimensions: 1,
            format: fmt,
            extent: [clamped.width, clamped.height, 1],
            levels: 1,
            layers: 1,
            samples: 1,
            tiling: 0,
            usage,
            ..Default::default()
        };
        let mut r = match make(device, vk.create_image, &ci) {
            Ok(img) => {
                im.img = img;
                0
            }
            Err(err) => err,
        };
        let mut mr = MemoryRequirements::default();
        if r == 0 {
            // SAFETY: `im.img` was created above.
            unsafe { (vk.image_requirements)(device, im.img, &mut mr) };
        }
        let mtype = host.mem_type(mr.types, MEMORY_DEVICE_LOCAL, 0);
        if r == 0 && mtype == u32::MAX {
            r = VK_ERROR_OUT_OF_DEVICE_MEMORY;
        }
        if r == 0 {
            r = self.slab_bind(vk, host, im.img, mr, mtype, &mut im.mem);
        }
        if r == 0 {
            let vi = ImageViewInfo {
                image: im.img,
                dimensions: 1,
                format: fmt,
                range: WHOLE,
                ..Default::default()
            };
            match make(device, vk.create_image_view, &vi) {
                Ok(view) => im.view = view,
                Err(err) => r = err,
            }
        }
        let idx = self.imgs.len();
        self.imgs.push(im);
        if r != 0 {
            host.red(&format!(
                "lsfg: image {}x{} format {fmt}: {r}",
                clamped.width, clamped.height
            ));
            self.bad = true;
            return None;
        }
        Some(idx)
    }

    fn img_new(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        ext: Extent2D,
        fmt: i32,
    ) -> Option<usize> {
        self.img_new_usage(vk, host, ext, fmt, IMG_USAGE_RW)
    }

    fn sampler_new(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        mode: i32,
        compare: i32,
        white: bool,
    ) -> u64 {
        let si = SamplerInfo {
            mag: 1,
            min: 1,
            mip: 1,
            wrap: [mode; 3],
            compare,
            max_lod: 1000.0,
            border: if white {
                BORDER_OPAQUE_WHITE
            } else {
                BORDER_TRANSPARENT_BLACK
            },
            ..Default::default()
        };
        match make(host.device(), vk.create_sampler, &si) {
            Ok(s) => s,
            Err(_) => {
                host.red("lsfg: sampler");
                self.bad = true;
                0
            }
        }
    }

    fn ubo_get(
        &mut self,
        host: &dyn ChainHost,
        flow_scale: f32,
        ts: f32,
        fi: bool,
        fis: bool,
    ) -> u64 {
        for entry in &self.ubo {
            if entry.key.ts == ts && entry.key.fi == fi && entry.key.fis == fis {
                return entry.off;
            }
        }
        if self.ubo.len() >= MAX_UBO {
            host.red(&format!("lsfg: more than {MAX_UBO} constant blocks"));
            self.bad = true;
            return 0;
        }
        let off = self.ubo.len() as u64 * self.ustride;
        self.ubo.push(Lubo {
            key: LuboKey { ts, fi, fis },
            off,
        });
        let k = Lconst {
            input_offset: [0, 0],
            first_iter: u32::from(fi),
            first_iter_s: u32::from(fis),
            advanced_color_kind: 0,
            hdr_support: 0,
            resolution_inv_scale: 1.0 / flow_scale,
            timestamp: ts,
            ui_threshold: 0.5,
            pad: [0; 3],
        };
        if !self.umap.is_null() {
            // SAFETY: `self.umap` maps `ustride * MAX_UBO` bytes and `self.ubo.len() <= MAX_UBO`.
            unsafe {
                self.umap
                    .add(off as usize)
                    .cast::<Lconst>()
                    .write_unaligned(k);
            }
        }
        off
    }

    fn pass_new(
        &mut self,
        vk: &ChainVk,
        host: &dyn ChainHost,
        mods: &LsfgModules,
        id: u32,
        binds: &[Lbind],
    ) -> Lpass {
        let mut p = Lpass::default();
        if self.bad {
            return p;
        }
        let device = host.device();
        let mut bs: [SetLayoutBinding; 32] = std::array::from_fn(|_| SetLayoutBinding {
            binding: 0,
            descriptor: 0,
            count: 0,
            stages: 0,
            samplers: null(),
        });
        let mut n = 0usize;
        for b in binds {
            for _ in 0..b.n {
                if n >= 32 {
                    break;
                }
                bs[n] = SetLayoutBinding {
                    binding: n as u32,
                    descriptor: b.t,
                    count: 1,
                    stages: STAGE_SHADER_COMPUTE,
                    samplers: null(),
                };
                n += 1;
            }
        }
        let dl = SetLayoutInfo {
            count: n as u32,
            bindings: bs.as_ptr(),
            ..Default::default()
        };
        let mut r = match make(device, vk.create_set_layout, &dl) {
            Ok(dsl) => {
                p.dsl = dsl;
                0
            }
            Err(err) => err,
        };
        if r == 0 {
            let li = PipelineLayoutInfo {
                sets: 1,
                set_layouts: &p.dsl,
                ..Default::default()
            };
            match make(device, vk.create_pipeline_layout, &li) {
                Ok(pl) => p.pl = pl,
                Err(err) => r = err,
            }
        }
        let mut sm = 0u64;
        if r == 0 {
            match module_get(mods, id) {
                Some(m) => {
                    let mi = ShaderInfo {
                        size: (m.nwords as usize) * 4,
                        code: m.words,
                        ..Default::default()
                    };
                    match make(device, vk.create_shader, &mi) {
                        Ok(shader) => sm = shader,
                        Err(err) => r = err,
                    }
                }
                None => r = VK_ERROR_INITIALIZATION_FAILED,
            }
        }
        if r == 0 {
            let pi = ComputePipelineInfo {
                stage: ShaderStage {
                    stage: STAGE_SHADER_COMPUTE,
                    module: sm,
                    name: c"main".as_ptr(),
                    ..Default::default()
                },
                layout: p.pl,
                ..Default::default()
            };
            let mut pipe = 0u64;
            // SAFETY: `pi` is initialized and `self.pcache` is valid or 0 (null cache).
            r = unsafe {
                (vk.create_compute_pipelines)(device, self.pcache, 1, &pi, null(), &mut pipe)
            };
            if r == 0 {
                p.pipe = pipe;
            }
        }
        if sm != 0 {
            // SAFETY: shader module is only needed during pipeline creation.
            unsafe { (vk.destroy_shader)(device, sm, null()) };
        }
        if r != 0 {
            host.red(&format!("lsfg: pipeline of shader {id}: {r}"));
            self.bad = true;
        }
        p
    }

    fn set_new(&mut self, vk: &ChainVk, host: &dyn ChainHost, dsl: u64) -> u64 {
        if self.bad {
            return 0;
        }
        let ai = SetInfo {
            pool: self.pool,
            count: 1,
            layouts: &dsl,
            ..Default::default()
        };
        let mut set = 0u64;
        // SAFETY: `self.pool` and `dsl` belong to `host.device()`.
        let r = unsafe { (vk.allocate_sets)(host.device(), &ai, &mut set) };
        if r != 0 {
            host.red(&format!("lsfg: descriptor set: {r}"));
            self.bad = true;
            return 0;
        }
        set
    }

    fn free(&mut self, vk: &ChainVk, device: Handle) {
        // SAFETY: GPU must be idle; handles were created on `device`.
        unsafe {
            for im in &self.imgs {
                if im.view != 0 {
                    (vk.destroy_image_view)(device, im.view, null());
                }
                if im.img != 0 {
                    (vk.destroy_image)(device, im.img, null());
                }
                if im.mem != 0 {
                    (vk.free_memory)(device, im.mem, null());
                }
            }
            for s in &self.slabs {
                if s.mem != 0 {
                    (vk.free_memory)(device, s.mem, null());
                }
            }
            pass_free(vk, device, &self.mip_pass);
            pass_free(vk, device, &self.gen_pass);
            for p in &self.alpha_pass {
                pass_free(vk, device, p);
            }
            for p in &self.beta_pass {
                pass_free(vk, device, p);
            }
            for p in &self.gamma_pass {
                pass_free(vk, device, p);
            }
            for p in &self.delta_pass {
                pass_free(vk, device, p);
            }
            if self.pool != 0 {
                (vk.destroy_descriptor_pool)(device, self.pool, null());
            }
            if self.cpool != 0 {
                (vk.destroy_command_pool)(device, self.cpool, null());
            }
            if self.samp != 0 {
                (vk.destroy_sampler)(device, self.samp, null());
            }
            if self.samp_border != 0 {
                (vk.destroy_sampler)(device, self.samp_border, null());
            }
            if self.samp_edge != 0 {
                (vk.destroy_sampler)(device, self.samp_edge, null());
            }
            if self.ubuf != 0 {
                (vk.destroy_buffer)(device, self.ubuf, null());
            }
            if self.umem != 0 {
                (vk.free_memory)(device, self.umem, null());
            }
        }
        self.imgs.clear();
        self.slabs.clear();
    }

    #[cfg(any(target_os = "android", feature = "c-host"))]
    fn input(&self, count: u64) -> u64 {
        self.imgs[self.frames[(count % 2) as usize]].img
    }

    fn prepare_input(&mut self, vk: &ChainVk, cb: Handle, count: u64) {
        let im = &mut self.imgs[self.frames[(count % 2) as usize]];
        let mut b = BarBatch::new(STAGE_COMPUTE | STAGE_TRANSFER, STAGE_TRANSFER);
        b.raw(
            vk,
            cb,
            im.img,
            im.layout,
            LAYOUT_TRANSFER_DST_OPTIMAL,
            ACCESS_SHADER_READ | ACCESS_TRANSFER_WRITE,
            ACCESS_TRANSFER_WRITE,
        );
        b.flush(vk, cb);
        im.layout = LAYOUT_TRANSFER_DST_OPTIMAL;
    }

    fn debug_images(&self, out: &mut [LsfgDbgImg]) -> usize {
        let list = [
            self.frames[0],
            self.frames[1],
            self.mip[0],
            self.gamma[0].out,
            self.gamma[MIPS - 1].out,
            self.delta[DELTA_N - 1].out1,
            self.delta[DELTA_N - 1].out2,
        ];
        let mut n = 0usize;
        for (idx, name) in list.into_iter().zip(DEBUG_NAMES) {
            if n >= out.len() {
                break;
            }
            if let Some(im) = self.imgs.get(idx) {
                out[n] = LsfgDbgImg {
                    img: im.img,
                    ext: im.ext,
                    fmt: im.fmt,
                    layout: im.layout,
                    name: name.as_ptr(),
                };
                n += 1;
            }
        }
        n
    }

    fn shared(&mut self, vk: &ChainVk, cb: Handle, count: u64) {
        let h = (count % HIST as u64) as usize;
        let fi = (count % 2) as usize;
        let fin_idx = self.frames[fi];

        if self.imgs[fin_idx].layout != LAYOUT_SHADER_READ_ONLY_OPTIMAL {
            let mut b = BarBatch::new(STAGE_TRANSFER, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[fin_idx], ACCESS_TRANSFER_WRITE);
            b.flush(vk, cb);
        }
        let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
        for &m in &self.mip {
            b.to_gen(vk, cb, &mut self.imgs[m]);
        }
        b.flush(vk, cb);
        run_pass(
            vk,
            cb,
            &self.mip_pass,
            self.mip_sets[fi],
            groups(self.flow_ext.width, 6),
            groups(self.flow_ext.height, 6),
        );

        for s in 0..ALPHA_STAGES {
            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for l in 0..MIPS {
                let a = self.alpha[l];
                match s {
                    0 => {
                        b.to_ro(vk, cb, &mut self.imgs[a.input], ACCESS_SHADER_WRITE);
                        b.to_gen(vk, cb, &mut self.imgs[a.t1]);
                    }
                    1 => {
                        b.to_ro(vk, cb, &mut self.imgs[a.t1], ACCESS_SHADER_WRITE);
                        b.to_gen(vk, cb, &mut self.imgs[a.t2]);
                    }
                    2 => {
                        b.to_ro(vk, cb, &mut self.imgs[a.t2], ACCESS_SHADER_WRITE);
                        b.to_gen(vk, cb, &mut self.imgs[a.t3[0]]);
                        b.to_gen(vk, cb, &mut self.imgs[a.t3[1]]);
                    }
                    _ => {
                        b.to_ro(vk, cb, &mut self.imgs[a.t3[0]], ACCESS_SHADER_WRITE);
                        b.to_ro(vk, cb, &mut self.imgs[a.t3[1]], ACCESS_SHADER_WRITE);
                        b.to_gen(vk, cb, &mut self.imgs[a.out[h][0]]);
                        b.to_gen(vk, cb, &mut self.imgs[a.out[h][1]]);
                    }
                }
            }
            b.flush(vk, cb);
            // SAFETY: `cb` is recording; alpha pipeline matches the descriptor sets bound below.
            unsafe {
                (vk.cmd_bind_pipeline)(cb, BIND_COMPUTE, self.alpha_pass[s].pipe);
                for l in 0..MIPS {
                    let e = if s < 2 {
                        self.imgs[self.alpha[l].t1].ext
                    } else {
                        self.imgs[self.alpha[l].t3[0]].ext
                    };
                    let set = if s < ALPHA_STAGES - 1 {
                        self.alpha[l].sets[s]
                    } else {
                        self.alpha[l].last[h]
                    };
                    (vk.cmd_bind_sets)(
                        cb,
                        BIND_COMPUTE,
                        self.alpha_pass[s].pl,
                        0,
                        1,
                        &set,
                        0,
                        null(),
                    );
                    (vk.cmd_dispatch)(cb, groups(e.width, 3), groups(e.height, 3), 1);
                }
            }
        }

        let e = self.imgs[self.beta_t1[0]].ext;
        let gx = groups(e.width, 3);
        let gy = groups(e.height, 3);
        let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
        for l in 0..MIPS {
            let pair = self.alpha[l].out[h];
            b.to_ro(vk, cb, &mut self.imgs[pair[0]], ACCESS_SHADER_WRITE);
            b.to_ro(vk, cb, &mut self.imgs[pair[1]], ACCESS_SHADER_WRITE);
        }
        b.to_gen(vk, cb, &mut self.imgs[self.beta_t1[0]]);
        b.to_gen(vk, cb, &mut self.imgs[self.beta_t1[1]]);
        b.flush(vk, cb);
        run_pass(vk, cb, &self.beta_pass[0], self.beta_first[h], gx, gy);

        for s in 1..BETA_STAGES - 1 {
            let (rd, wr) = if (s & 1) != 0 {
                (self.beta_t1, self.beta_t2)
            } else {
                (self.beta_t2, self.beta_t1)
            };
            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[rd[0]], ACCESS_SHADER_WRITE);
            b.to_ro(vk, cb, &mut self.imgs[rd[1]], ACCESS_SHADER_WRITE);
            b.to_gen(vk, cb, &mut self.imgs[wr[0]]);
            b.to_gen(vk, cb, &mut self.imgs[wr[1]]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.beta_pass[s], self.beta_sets[s - 1], gx, gy);
        }

        let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
        b.to_ro(vk, cb, &mut self.imgs[self.beta_t2[0]], ACCESS_SHADER_WRITE);
        b.to_ro(vk, cb, &mut self.imgs[self.beta_t2[1]], ACCESS_SHADER_WRITE);
        for &o in &self.beta_out {
            b.to_gen(vk, cb, &mut self.imgs[o]);
        }
        b.flush(vk, cb);
        run_pass(
            vk,
            cb,
            &self.beta_pass[4],
            self.beta_sets[3],
            groups(e.width, 5),
            groups(e.height, 5),
        );

        let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
        for &o in &self.beta_out {
            b.to_ro(vk, cb, &mut self.imgs[o], ACCESS_SHADER_WRITE);
        }
        b.flush(vk, cb);
    }

    fn generate(&mut self, vk: &ChainVk, cb: Handle, count: u64, ngen: usize, gen_idx: usize) {
        if ngen == 0 || gen_idx >= ngen || gen_idx >= LSFG_MAX_GENERATIONS {
            return;
        }
        let slot = gen_slot(ngen, gen_idx);
        if slot >= LSFG_GENERATION_SLOTS {
            return;
        }
        let h = (count % HIST as u64) as usize;

        for i in 0..MIPS {
            let g = self.gamma[i];
            let gs = g.g[slot];
            let e = self.imgs[g.t1[0]].ext;
            let gx = groups(e.width, 3);
            let gy = groups(e.height, 3);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &g.t1 {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.gamma_pass[0], gs.first[h], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &g.t1 {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            for &t in &g.t2 {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.gamma_pass[1], gs.sets[0], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &g.t2 {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            for &t in &g.t1[..2] {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.gamma_pass[2], gs.sets[1], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &g.t1[..2] {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            for &t in &g.t2 {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.gamma_pass[3], gs.sets[2], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &g.t2 {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            b.to_gen(vk, cb, &mut self.imgs[g.out]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.gamma_pass[4], gs.sets[3], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[g.out], ACCESS_SHADER_WRITE);
            b.flush(vk, cb);

            if i < FIRST_DELTA_LEVEL {
                continue;
            }
            let d = self.delta[i - FIRST_DELTA_LEVEL];
            let ds = d.g[slot];

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &d.t1 {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[0], ds.first[h], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &d.t1 {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            for &t in &d.t2 {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[1], ds.sets[0], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &d.t2 {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            for &t in &d.t1[..2] {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[2], ds.sets[1], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &d.t1[..2] {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            for &t in &d.t2 {
                b.to_gen(vk, cb, &mut self.imgs[t]);
            }
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[3], ds.sets[2], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            for &t in &d.t2 {
                b.to_ro(vk, cb, &mut self.imgs[t], ACCESS_SHADER_WRITE);
            }
            b.to_gen(vk, cb, &mut self.imgs[d.out1]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[4], ds.sets[3], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[d.out1], ACCESS_SHADER_WRITE);
            b.to_gen(vk, cb, &mut self.imgs[d.t2[0]]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[5], ds.sixth[h], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[d.t2[0]], ACCESS_SHADER_WRITE);
            b.to_gen(vk, cb, &mut self.imgs[d.t1[0]]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[6], ds.sets[4], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[d.t1[0]], ACCESS_SHADER_WRITE);
            b.to_gen(vk, cb, &mut self.imgs[d.t2[0]]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[7], ds.sets[5], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[d.t2[0]], ACCESS_SHADER_WRITE);
            b.to_gen(vk, cb, &mut self.imgs[d.t1[0]]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[8], ds.sets[6], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[d.t1[0]], ACCESS_SHADER_WRITE);
            b.to_gen(vk, cb, &mut self.imgs[d.out2]);
            b.flush(vk, cb);
            run_pass(vk, cb, &self.delta_pass[9], ds.sets[7], gx, gy);

            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.to_ro(vk, cb, &mut self.imgs[d.out2], ACCESS_SHADER_WRITE);
            b.flush(vk, cb);
        }

        if self.outs[gen_idx] != 0 {
            let mut b = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
            b.raw(
                vk,
                cb,
                self.outs[gen_idx],
                LAYOUT_GENERAL,
                LAYOUT_GENERAL,
                ACCESS_SHADER_READ,
                ACCESS_SHADER_WRITE,
            );
            b.flush(vk, cb);
        }
        run_pass(
            vk,
            cb,
            &self.gen_pass,
            self.gen_sets[slot][gen_idx][(count % 2) as usize],
            groups(self.out_ext.width, 4),
            groups(self.out_ext.height, 4),
        );
    }
}

#[cfg(any(target_os = "android", feature = "c-host"))]
mod ffi {
    use super::*;
    use crate::diag::host::readiness::answers::{Answer, PROPERTIES};
    use crate::diag::host::replay::{vka_mem_type, vka_replay_device, vka_rt_live};
    use crate::diag::host::vk::{vkGetDeviceProcAddr, vkGetPhysicalDeviceProperties2, vka_fn};

    unsafe extern "C" {
        fn vka_queue_idle() -> c_int;
    }

    static G_DUMMY: DummyState = DummyState::new();
    static G_PCACHE: Mutex<PcacheState> = Mutex::new(PcacheState::empty());
    static G_VK: Mutex<Result<Option<ChainVk>, ()>> = Mutex::new(Ok(None));

    struct ReplayHost;

    impl ChainHost for ReplayHost {
        fn device(&self) -> Handle {
            vka_replay_device().device
        }

        fn queue(&self) -> Handle {
            vka_replay_device().queue
        }

        fn queue_family(&self) -> u32 {
            vka_replay_device().family
        }

        fn ub_align(&self) -> u64 {
            if let Some(d) = lock_unpoison(&super::super::DEVICE).as_ref() {
                if d.own.uniform_align != 0 {
                    return d.own.uniform_align;
                }
            }
            let pd = vka_replay_device().physical;
            if !pd.is_null() {
                let mut props = Answer::new(PROPERTIES);
                // SAFETY: `pd` is the replay's physical device and `props` matches
                // `VkPhysicalDeviceProperties2` layout.
                unsafe { vkGetPhysicalDeviceProperties2(pd, props.structure()) };
                let align = props.wide("minUniformBufferOffsetAlignment");
                if align != 0 {
                    return align;
                }
            }
            256
        }

        fn null_desc(&self) -> bool {
            vka_replay_device().null_descriptors != 0
        }

        fn env_no_null(&self) -> bool {
            // SAFETY: `vka_rt_live()` returns null or the process-lifetime live controls struct.
            let live = unsafe { vka_rt_live().as_ref() };
            match live {
                Some(l) => l.force_no_null_desc.load(Ordering::Acquire),
                None => rt_config::pn_rt_config_force_no_null_desc_env(),
            }
        }

        fn mem_type(&self, bits: u32, want: u32, avoid: u32) -> u32 {
            // SAFETY: plain query into replay device memory properties.
            unsafe { vka_mem_type(bits, want, avoid) }
        }

        fn submit_and_wait(&self, vk: &ChainVk, queue: Handle, info: &SubmitInfo) -> i32 {
            let lock = vka_replay_device()
                .queue_lock
                .cast::<libc::pthread_mutex_t>();
            // SAFETY: replay queue mutex protects `vkQueueSubmit`.
            unsafe { libc::pthread_mutex_lock(lock) };
            let mut r = unsafe { (vk.queue_submit)(queue, 1, info, 0) };
            unsafe { libc::pthread_mutex_unlock(lock) };
            if r == 0 {
                // SAFETY: CPU wait so any gate holding the queue opens.
                if unsafe { vka_queue_idle() } == 0 {
                    r = VK_TIMEOUT;
                }
            }
            r
        }

        fn log(&self, line: &str) {
            rt_config::log::log(format_args!("[vk] {line}"));
        }

        fn red(&self, line: &str) {
            rt_config::log::log(format_args!("[RED] vk: {line}"));
        }
    }

    unsafe fn load_table_fn<T: Copy>(name: &CStr) -> Option<T> {
        let p = unsafe { vka_fn(name.as_ptr()) };
        if p.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
        }
    }

    unsafe fn load_dev_fn<T: Copy>(device: Handle, name: &CStr, host: &ReplayHost) -> Option<T> {
        let p = unsafe { vkGetDeviceProcAddr(device, name.as_ptr()) };
        if p.is_null() {
            host.red(&format!("lsfg: no {}", name.to_string_lossy()));
            None
        } else {
            Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
        }
    }

    fn load_vk(host: &ReplayHost) -> Option<ChainVk> {
        let mut slot = lock_unpoison(&G_VK);
        match *slot {
            Ok(Some(vk)) => return Some(vk),
            Err(()) => return None,
            Ok(None) => {}
        }
        let dev = host.device();
        // SAFETY: table and device proc lookup match `lsfg_chain.c`'s `lk_load()` contract.
        let loaded = unsafe {
            Some(ChainVk {
                create_pipeline_cache: load_table_fn(c"vkCreatePipelineCache")?,
                destroy_pipeline_cache: load_table_fn(c"vkDestroyPipelineCache")?,
                create_compute_pipelines: load_table_fn(c"vkCreateComputePipelines")?,
                destroy_pipeline: load_dev_fn(dev, c"vkDestroyPipeline", host)?,
                destroy_pipeline_layout: load_dev_fn(dev, c"vkDestroyPipelineLayout", host)?,
                destroy_set_layout: load_dev_fn(dev, c"vkDestroyDescriptorSetLayout", host)?,
                create_descriptor_pool: load_table_fn(c"vkCreateDescriptorPool")?,
                destroy_descriptor_pool: load_dev_fn(dev, c"vkDestroyDescriptorPool", host)?,
                allocate_sets: load_table_fn(c"vkAllocateDescriptorSets")?,
                update_sets: load_table_fn(c"vkUpdateDescriptorSets")?,
                create_sampler: load_table_fn(c"vkCreateSampler")?,
                destroy_sampler: load_table_fn(c"vkDestroySampler")?,
                create_buffer: load_table_fn(c"vkCreateBuffer")?,
                destroy_buffer: load_table_fn(c"vkDestroyBuffer")?,
                buffer_requirements: load_table_fn(c"vkGetBufferMemoryRequirements")?,
                bind_buffer_memory: load_table_fn(c"vkBindBufferMemory")?,
                map_memory: load_table_fn(c"vkMapMemory")?,
                create_image: load_table_fn(c"vkCreateImage")?,
                destroy_image: load_table_fn(c"vkDestroyImage")?,
                image_requirements: load_table_fn(c"vkGetImageMemoryRequirements")?,
                bind_image_memory: load_table_fn(c"vkBindImageMemory")?,
                create_image_view: load_table_fn(c"vkCreateImageView")?,
                destroy_image_view: load_table_fn(c"vkDestroyImageView")?,
                allocate_memory: load_table_fn(c"vkAllocateMemory")?,
                free_memory: load_table_fn(c"vkFreeMemory")?,
                create_set_layout: load_table_fn(c"vkCreateDescriptorSetLayout")?,
                create_pipeline_layout: load_table_fn(c"vkCreatePipelineLayout")?,
                create_shader: load_table_fn(c"vkCreateShaderModule")?,
                destroy_shader: load_table_fn(c"vkDestroyShaderModule")?,
                create_command_pool: load_table_fn(c"vkCreateCommandPool")?,
                destroy_command_pool: load_table_fn(c"vkDestroyCommandPool")?,
                allocate_command_buffers: load_table_fn(c"vkAllocateCommandBuffers")?,
                begin_command_buffer: load_table_fn(c"vkBeginCommandBuffer")?,
                end_command_buffer: load_table_fn(c"vkEndCommandBuffer")?,
                cmd_pipeline_barrier: load_table_fn(c"vkCmdPipelineBarrier")?,
                cmd_clear_color_image: load_table_fn(c"vkCmdClearColorImage")?,
                cmd_bind_pipeline: load_table_fn(c"vkCmdBindPipeline")?,
                cmd_bind_sets: load_table_fn(c"vkCmdBindDescriptorSets")?,
                cmd_dispatch: load_table_fn(c"vkCmdDispatch")?,
                queue_submit: load_table_fn(c"vkQueueSubmit")?,
            })
        };
        *slot = match loaded {
            Some(vk) => Ok(Some(vk)),
            None => Err(()),
        };
        loaded
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn lsfg_chain_set_force_dummy(force: c_int) {
        G_DUMMY.set_force(force);
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn lsfg_chain_destroy_cache() {
        let host = ReplayHost;
        let cached = *lock_unpoison(&G_VK);
        if let Ok(Some(vk)) = cached {
            lock_unpoison(&G_PCACHE).destroy(&vk);
            return;
        }
        if !host.device().is_null() {
            if let Some(vk) = load_vk(&host) {
                lock_unpoison(&G_PCACHE).destroy(&vk);
            }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_dummy_active(c: *const LsfgChain) -> c_int {
        if c.is_null() {
            0
        } else {
            // SAFETY: caller passes a valid chain pointer or null.
            unsafe { (*c).dummy_active }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_slab_count(c: *const LsfgChain) -> c_int {
        if c.is_null() {
            0
        } else {
            // SAFETY: caller passes a valid chain pointer or null.
            unsafe { (*c).slabs.len() as c_int }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_pcache_hits(c: *const LsfgChain) -> c_int {
        if c.is_null() {
            0
        } else {
            // SAFETY: caller passes a valid chain pointer or null.
            unsafe { (*c).pcache_hit }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_new(
        mods: *const LsfgModules,
        ext: Extent2D,
        flow_scale: f32,
        outs: *const u64,
        out_views: *const u64,
    ) -> *mut LsfgChain {
        if mods.is_null() {
            return null_mut();
        }
        let host = ReplayHost;
        let Some(vk) = load_vk(&host) else {
            return null_mut();
        };
        let outs_arr = if outs.is_null() {
            [0u64; LSFG_MAX_GENERATIONS]
        } else {
            // SAFETY: caller supplies `LSFG_MAX_GENERATIONS` image handles.
            unsafe { outs.cast::<[u64; LSFG_MAX_GENERATIONS]>().read() }
        };
        let views_arr = if out_views.is_null() {
            [0u64; LSFG_MAX_GENERATIONS]
        } else {
            // SAFETY: caller supplies `LSFG_MAX_GENERATIONS` view handles.
            unsafe { out_views.cast::<[u64; LSFG_MAX_GENERATIONS]>().read() }
        };
        // SAFETY: `mods` is valid for the duration of chain creation.
        let mods_ref = unsafe { &*mods };
        match LsfgChain::new_with(
            &vk, &host, &G_DUMMY, &G_PCACHE, mods_ref, ext, flow_scale, outs_arr, views_arr,
        ) {
            Some(chain) => Box::into_raw(chain),
            None => null_mut(),
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_free(c: *mut LsfgChain) {
        if c.is_null() {
            return;
        }
        let host = ReplayHost;
        if let Some(vk) = load_vk(&host) {
            // SAFETY: caller transfers ownership of a chain created by `lsfg_chain_new`.
            let mut chain = unsafe { Box::from_raw(c) };
            chain.free(&vk, host.device());
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_input(c: *mut LsfgChain, count: u64) -> u64 {
        if c.is_null() {
            0
        } else {
            // SAFETY: caller passes a live chain pointer.
            unsafe { (*c).input(count) }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_prepare_input(c: *mut LsfgChain, cb: Handle, count: u64) {
        if c.is_null() {
            return;
        }
        let host = ReplayHost;
        if let Some(vk) = load_vk(&host) {
            // SAFETY: caller passes a live chain pointer and recording command buffer.
            unsafe { (*c).prepare_input(&vk, cb, count) };
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_debug_images(
        c: *mut LsfgChain,
        out: *mut LsfgDbgImg,
        max: c_int,
    ) -> c_int {
        if c.is_null() || out.is_null() || max <= 0 {
            return 0;
        }
        // SAFETY: caller supplies room for `max` entries.
        let slice = unsafe { std::slice::from_raw_parts_mut(out, max as usize) };
        // SAFETY: caller passes a live chain pointer.
        unsafe { (*c).debug_images(slice) as c_int }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_shared(c: *mut LsfgChain, cb: Handle, count: u64) {
        if c.is_null() {
            return;
        }
        let host = ReplayHost;
        if let Some(vk) = load_vk(&host) {
            // SAFETY: caller passes a live chain pointer and recording command buffer.
            unsafe { (*c).shared(&vk, cb, count) };
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn lsfg_chain_generate(
        c: *mut LsfgChain,
        cb: Handle,
        count: u64,
        ngen: usize,
        gen_idx: usize,
    ) {
        if c.is_null() {
            return;
        }
        let host = ReplayHost;
        if let Some(vk) = load_vk(&host) {
            // SAFETY: caller passes a live chain pointer and recording command buffer.
            unsafe { (*c).generate(&vk, cb, count, ngen, gen_idx) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::mem::offset_of;

    #[derive(Clone, Debug)]
    struct AllocMeta {
        #[allow(dead_code)]
        size: u64,
        kind: &'static str,
    }

    #[derive(Default)]
    struct MockState {
        next_handle: u64,
        alive: HashMap<u64, AllocMeta>,
        image_usages: HashMap<u64, u32>,
        image_extents: HashMap<u64, Extent2D>,
        barriers: Vec<(u32, u32, u64, i32, i32, u32, u32)>,
        clears: Vec<(u64, i32)>,
        dispatches: Vec<[u32; 3]>,
        updates: Vec<(i32, u64, u64, i32)>,
        null_desc_updates: usize,
        logs: Vec<String>,
        reds: Vec<String>,
        fail_pipe_at: Option<usize>,
        pipe_attempts: usize,
        fail_pool: bool,
        fail_slab_over: Option<u64>,
        submit_calls: usize,
        queue_idle_ok: bool,
        ub_block: Vec<u8>,
        max_barrier_batch: usize,
    }

    impl MockState {
        fn new() -> Self {
            Self {
                next_handle: 1,
                queue_idle_ok: true,
                ub_block: vec![0u8; 48 * 256],
                ..Default::default()
            }
        }

        fn alloc(&mut self, kind: &'static str, size: u64) -> u64 {
            let id = self.next_handle;
            self.next_handle += 1;
            self.alive.insert(id, AllocMeta { size, kind });
            id
        }

        fn free(&mut self, id: u64, expected: &'static str) {
            let meta = self
                .alive
                .remove(&id)
                .unwrap_or_else(|| panic!("double-free or unknown {expected} handle {id}"));
            assert_eq!(meta.kind, expected);
        }
    }

    std::thread_local! {
        static MOCK: RefCell<MockState> = RefCell::new(MockState::new());
    }

    fn with_mock<R>(f: impl FnOnce(&mut MockState) -> R) -> R {
        MOCK.with(|m| f(&mut m.borrow_mut()))
    }

    fn reset_mock() {
        with_mock(|m| *m = MockState::new());
    }

    unsafe extern "C" fn mk_pcache(
        _: Handle,
        _: *const PipelineCacheInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        unsafe { *out = with_mock(|m| m.alloc("pcache", 0)) };
        0
    }
    unsafe extern "C" fn rm_pcache(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "pcache"));
    }
    unsafe extern "C" fn mk_compute(
        _: Handle,
        _: u64,
        n: u32,
        _: *const ComputePipelineInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        assert_eq!(n, 1);
        let fail = with_mock(|m| {
            m.pipe_attempts += 1;
            m.fail_pipe_at == Some(m.pipe_attempts)
        });
        if fail {
            return -13;
        }
        unsafe { *out = with_mock(|m| m.alloc("pipe", 0)) };
        0
    }
    unsafe extern "C" fn rm_pipe(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "pipe"));
    }
    unsafe extern "C" fn rm_pl(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "pl"));
    }
    unsafe extern "C" fn rm_dsl(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "dsl"));
    }
    unsafe extern "C" fn mk_pool(
        _: Handle,
        _: *const DescriptorPoolInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        if with_mock(|m| m.fail_pool) {
            return VK_ERROR_OUT_OF_DEVICE_MEMORY;
        }
        unsafe { *out = with_mock(|m| m.alloc("dpool", 0)) };
        0
    }
    unsafe extern "C" fn rm_pool(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "dpool"));
    }
    unsafe extern "C" fn alloc_sets(_: Handle, _: *const SetInfo, out: *mut u64) -> i32 {
        unsafe {
            *out = with_mock(|m| {
                let id = m.next_handle;
                m.next_handle += 1;
                id
            })
        };
        0
    }
    unsafe extern "C" fn update_sets(
        _: Handle,
        n: u32,
        writes: *const WriteSet,
        _: u32,
        _: *const c_void,
    ) {
        let slice = unsafe { std::slice::from_raw_parts(writes, n as usize) };
        with_mock(|m| {
            for w in slice {
                if w.descriptor == S_UBO {
                    let bi = unsafe { &*w.buffers };
                    assert_ne!(bi.buffer, 0);
                    assert_eq!(bi.range, size_of::<Lconst>() as u64);
                    m.updates.push((w.descriptor, bi.buffer, bi.offset, 0));
                } else {
                    let ii = unsafe { &*w.images };
                    if w.descriptor != S_SMP && ii.view == 0 {
                        m.null_desc_updates += 1;
                    }
                    m.updates
                        .push((w.descriptor, ii.sampler, ii.view, ii.layout));
                }
            }
        });
    }
    unsafe extern "C" fn mk_sampler(
        _: Handle,
        _: *const SamplerInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        unsafe { *out = with_mock(|m| m.alloc("sampler", 0)) };
        0
    }
    unsafe extern "C" fn rm_sampler(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "sampler"));
    }
    unsafe extern "C" fn mk_buffer(
        _: Handle,
        info: *const BufferInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        let sz = unsafe { (*info).size };
        unsafe { *out = with_mock(|m| m.alloc("buffer", sz)) };
        0
    }
    unsafe extern "C" fn rm_buffer(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "buffer"));
    }
    unsafe extern "C" fn buf_reqs(_: Handle, _: u64, out: *mut MemoryRequirements) {
        unsafe {
            out.write(MemoryRequirements {
                size: 48 * 256,
                alignment: 256,
                types: 1,
            });
        }
    }
    unsafe extern "C" fn bind_buf(_: Handle, _: u64, _: u64, _: u64) -> i32 {
        0
    }
    unsafe extern "C" fn map_mem(
        _: Handle,
        _: u64,
        _: u64,
        _: u64,
        _: u32,
        out: *mut *mut c_void,
    ) -> i32 {
        with_mock(|m| unsafe {
            *out = m.ub_block.as_mut_ptr().cast();
        });
        0
    }
    unsafe extern "C" fn mk_image(
        _: Handle,
        info: *const ImageInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        let info = unsafe { &*info };
        let id = with_mock(|m| {
            let id = m.alloc("image", 0);
            m.image_usages.insert(id, info.usage);
            m.image_extents.insert(
                id,
                Extent2D {
                    width: info.extent[0],
                    height: info.extent[1],
                },
            );
            id
        });
        unsafe { *out = id };
        0
    }
    unsafe extern "C" fn rm_image(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "image"));
    }
    unsafe extern "C" fn img_reqs(_: Handle, img: u64, out: *mut MemoryRequirements) {
        let ext = with_mock(|m| {
            m.image_extents.get(&img).copied().unwrap_or(Extent2D {
                width: 1,
                height: 1,
            })
        });
        let size = ((u64::from(ext.width) * u64::from(ext.height) * 8).max(4096) + 4095) & !4095;
        unsafe {
            out.write(MemoryRequirements {
                size,
                alignment: 4096,
                types: 1,
            });
        }
    }
    unsafe extern "C" fn bind_img(_: Handle, _: u64, _: u64, _: u64) -> i32 {
        0
    }
    unsafe extern "C" fn mk_view(
        _: Handle,
        _: *const ImageViewInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        unsafe { *out = with_mock(|m| m.alloc("view", 0)) };
        0
    }
    unsafe extern "C" fn rm_view(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "view"));
    }
    unsafe extern "C" fn mk_mem(
        _: Handle,
        info: *const AllocateInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        let sz = unsafe { (*info).size };
        let reject = with_mock(|m| m.fail_slab_over.is_some_and(|cap| sz > cap));
        if reject {
            return VK_ERROR_OUT_OF_DEVICE_MEMORY;
        }
        unsafe { *out = with_mock(|m| m.alloc("mem", sz)) };
        0
    }
    unsafe extern "C" fn rm_mem(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "mem"));
    }
    unsafe extern "C" fn mk_dsl(
        _: Handle,
        _: *const SetLayoutInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        unsafe { *out = with_mock(|m| m.alloc("dsl", 0)) };
        0
    }
    unsafe extern "C" fn mk_pl(
        _: Handle,
        _: *const PipelineLayoutInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        unsafe { *out = with_mock(|m| m.alloc("pl", 0)) };
        0
    }
    unsafe extern "C" fn mk_shader(
        _: Handle,
        _: *const ShaderInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        unsafe { *out = with_mock(|m| m.alloc("shader", 0)) };
        0
    }
    unsafe extern "C" fn rm_shader(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "shader"));
    }
    unsafe extern "C" fn mk_cpool(
        _: Handle,
        _: *const CommandPoolInfo,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        unsafe { *out = with_mock(|m| m.alloc("cpool", 0)) };
        0
    }
    unsafe extern "C" fn rm_cpool(_: Handle, id: u64, _: *const c_void) {
        with_mock(|m| m.free(id, "cpool"));
    }
    unsafe extern "C" fn alloc_cb(_: Handle, _: *const CommandBufferInfo, out: *mut Handle) -> i32 {
        unsafe { *out = 0x1000 as Handle };
        0
    }
    unsafe extern "C" fn begin_cb(_: Handle, _: *const BeginInfo) -> i32 {
        0
    }
    unsafe extern "C" fn end_cb(_: Handle) -> i32 {
        0
    }
    unsafe extern "C" fn cmd_barrier(
        _: Handle,
        src_stage: u32,
        dst_stage: u32,
        _: u32,
        _: u32,
        _: *const MemoryBarrier,
        _: u32,
        _: *const c_void,
        n_img: u32,
        imgs: *const ImageBarrier,
    ) {
        let slice = unsafe { std::slice::from_raw_parts(imgs, n_img as usize) };
        with_mock(|m| {
            m.max_barrier_batch = m.max_barrier_batch.max(slice.len());
            for b in slice {
                m.barriers.push((
                    src_stage,
                    dst_stage,
                    b.image,
                    b.from,
                    b.to,
                    b.src_access,
                    b.dst_access,
                ));
            }
        });
    }
    unsafe extern "C" fn cmd_clear(
        _: Handle,
        image: u64,
        layout: i32,
        _: *const [f32; 4],
        _: u32,
        _: *const Range,
    ) {
        with_mock(|m| m.clears.push((image, layout)));
    }
    unsafe extern "C" fn cmd_bind_pipe(_: Handle, _: i32, _: u64) {}
    unsafe extern "C" fn cmd_bind_sets(
        _: Handle,
        _: i32,
        _: u64,
        _: u32,
        _: u32,
        _: *const u64,
        _: u32,
        _: *const u32,
    ) {
    }
    unsafe extern "C" fn cmd_dispatch(_: Handle, x: u32, y: u32, z: u32) {
        with_mock(|m| m.dispatches.push([x, y, z]));
    }
    unsafe extern "C" fn q_submit(_: Handle, _: u32, _: *const SubmitInfo, _: u64) -> i32 {
        0
    }

    fn mock_vk() -> ChainVk {
        ChainVk {
            create_pipeline_cache: mk_pcache,
            destroy_pipeline_cache: rm_pcache,
            create_compute_pipelines: mk_compute,
            destroy_pipeline: rm_pipe,
            destroy_pipeline_layout: rm_pl,
            destroy_set_layout: rm_dsl,
            create_descriptor_pool: mk_pool,
            destroy_descriptor_pool: rm_pool,
            allocate_sets: alloc_sets,
            update_sets,
            create_sampler: mk_sampler,
            destroy_sampler: rm_sampler,
            create_buffer: mk_buffer,
            destroy_buffer: rm_buffer,
            buffer_requirements: buf_reqs,
            bind_buffer_memory: bind_buf,
            map_memory: map_mem,
            create_image: mk_image,
            destroy_image: rm_image,
            image_requirements: img_reqs,
            bind_image_memory: bind_img,
            create_image_view: mk_view,
            destroy_image_view: rm_view,
            allocate_memory: mk_mem,
            free_memory: rm_mem,
            create_set_layout: mk_dsl,
            create_pipeline_layout: mk_pl,
            create_shader: mk_shader,
            destroy_shader: rm_shader,
            create_command_pool: mk_cpool,
            destroy_command_pool: rm_cpool,
            allocate_command_buffers: alloc_cb,
            begin_command_buffer: begin_cb,
            end_command_buffer: end_cb,
            cmd_pipeline_barrier: cmd_barrier,
            cmd_clear_color_image: cmd_clear,
            cmd_bind_pipeline: cmd_bind_pipe,
            cmd_bind_sets,
            cmd_dispatch,
            queue_submit: q_submit,
        }
    }

    struct MockHost {
        device: Handle,
        null_desc: bool,
        env_no_null: bool,
    }

    impl ChainHost for MockHost {
        fn device(&self) -> Handle {
            self.device
        }
        fn queue(&self) -> Handle {
            0x2000 as Handle
        }
        fn queue_family(&self) -> u32 {
            0
        }
        fn ub_align(&self) -> u64 {
            256
        }
        fn null_desc(&self) -> bool {
            self.null_desc
        }
        fn env_no_null(&self) -> bool {
            self.env_no_null
        }
        fn mem_type(&self, bits: u32, _: u32, _: u32) -> u32 {
            if bits & 1 != 0 { 0 } else { u32::MAX }
        }
        fn submit_and_wait(&self, _: &ChainVk, _: Handle, _: &SubmitInfo) -> i32 {
            let ok = with_mock(|m| {
                m.submit_calls += 1;
                m.queue_idle_ok
            });
            if ok { 0 } else { VK_TIMEOUT }
        }
        fn log(&self, line: &str) {
            with_mock(|m| m.logs.push(line.to_string()));
        }
        fn red(&self, line: &str) {
            with_mock(|m| m.reds.push(line.to_string()));
        }
    }

    fn make_modules(code: &mut [u32; 4]) -> LsfgModules {
        let mut mods = LsfgModules {
            n: LSFG_NMODULES as c_int,
            m: [LsfgModule {
                id: 0,
                nwords: 0,
                words: null_mut(),
            }; LSFG_NMODULES],
        };
        for (i, slot) in mods.m.iter_mut().enumerate().take(LSFG_NMODULES) {
            let id = match i {
                0 | 1 => 255 + i as u32,
                _ => 278 + i as u32,
            };
            *slot = LsfgModule {
                id,
                nwords: code.len() as u32,
                words: code.as_mut_ptr(),
            };
        }
        mods
    }

    #[test]
    fn abi_layout_and_math_helpers_match_c() {
        assert_eq!(size_of::<Lconst>(), 48);
        assert_eq!(size_of::<LsfgDbgImg>(), 32);
        assert_eq!(offset_of!(LsfgDbgImg, ext), 8);
        assert_eq!(offset_of!(LsfgDbgImg, fmt), 16);
        assert_eq!(offset_of!(LsfgDbgImg, layout), 20);
        assert_eq!(offset_of!(LsfgDbgImg, name), 24);
        assert_eq!(gen_slot(1, 0), 0);
        assert_eq!(gen_slot(2, 0), 1);
        assert_eq!(gen_slot(2, 1), 2);
        assert_eq!(gen_slot(3, 0), 3);
        assert_eq!(gen_slot(3, 2), 5);
        assert!((slot_timestamp(0) - 0.5).abs() < 1e-6);
        assert!((slot_timestamp(1) - 1.0 / 3.0).abs() < 1e-6);
        assert!((slot_timestamp(2) - 2.0 / 3.0).abs() < 1e-6);
        assert!((slot_timestamp(3) - 0.25).abs() < 1e-6);
        assert!((slot_timestamp(4) - 0.5).abs() < 1e-6);
        assert!((slot_timestamp(5) - 0.75).abs() < 1e-6);
        assert_eq!(groups(1, 3), 1);
        assert_eq!(groups(8, 3), 1);
        assert_eq!(groups(9, 3), 2);
        assert_eq!(
            halve(Extent2D {
                width: 63,
                height: 64
            }),
            Extent2D {
                width: 32,
                height: 32
            }
        );
    }

    #[test]
    fn dummy_mode_and_pipeline_cache_precedence() {
        reset_mock();
        let d = DummyState::new();
        assert!(!d.active(true, || false));
        assert!(d.active(false, || false));
        d.set_force(1);
        assert!(d.active(true, || false));
        d.set_force(0);
        assert!(!d.active(false, || true));

        let d2 = DummyState::new();
        assert!(d2.active(true, || true));
        // Cached env value is reused without re-reading.
        assert!(d2.active(true, || false));

        let vk = mock_vk();
        let mut pc = PcacheState::empty();
        let (h1, hit1) = pc.obtain(&vk, 0x10 as Handle);
        assert!(h1 != 0 && hit1 == 0);
        let (h2, hit2) = pc.obtain(&vk, 0x10 as Handle);
        assert_eq!((h2, hit2), (h1, 1));
        let (h3, hit3) = pc.obtain(&vk, 0x20 as Handle);
        assert!(h3 != 0 && h3 != h1 && hit3 == 0);
        pc.destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));
    }

    #[test]
    fn native_and_dummy_chains_record_scoped_barriers_and_free_cleanly() {
        reset_mock();
        let vk = mock_vk();
        let mut code = [0u32; 4];
        let mods = make_modules(&mut code);
        let outs = [9001, 9002, 9003];
        let views = [9101, 9102, 9103];
        let dummy_state = DummyState::new();
        let pcache = Mutex::new(PcacheState::empty());

        // Native mode: null descriptors allowed, no dummy image allocated.
        dummy_state.set_force(0);
        let host = MockHost {
            device: 0xA0 as Handle,
            null_desc: true,
            env_no_null: false,
        };
        let mut chain = LsfgChain::new_with(
            &vk,
            &host,
            &dummy_state,
            &pcache,
            &mods,
            Extent2D {
                width: 64,
                height: 64,
            },
            0.5,
            outs,
            views,
        )
        .unwrap();
        assert_eq!(chain.dummy_active, 0);
        assert_eq!(chain.pcache_hit, 0);
        assert_eq!(chain.imgs.len(), 152);
        assert_eq!(chain.ubo.len(), 16);
        assert!(!chain.slabs.is_empty() && chain.slabs.len() <= 8);
        assert!(with_mock(|m| m.null_desc_updates > 0));
        // Input frames must omit STORAGE_BIT to preserve tile compression.
        for f in chain.frames {
            let usage = with_mock(|m| m.image_usages[&chain.imgs[f].img]);
            assert_eq!(usage & USAGE_STORAGE, 0);
        }
        with_mock(|m| {
            m.barriers.clear();
            m.dispatches.clear();
        });
        chain.prepare_input(&vk, 0x3000 as Handle, 0);
        chain.shared(&vk, 0x3000 as Handle, 0);
        chain.shared(&vk, 0x3000 as Handle, 1);
        chain.generate(&vk, 0x3000 as Handle, 1, 1, 0);
        with_mock(|m| {
            assert!(
                m.barriers
                    .iter()
                    .all(|b| b.0 != STAGE_ALL && b.1 != STAGE_ALL)
            );
            assert!(
                m.barriers
                    .iter()
                    .any(|b| b.4 == LAYOUT_TRANSFER_DST_OPTIMAL)
            );
            assert!(
                m.barriers
                    .iter()
                    .any(|b| b.4 == LAYOUT_SHADER_READ_ONLY_OPTIMAL)
            );
            // Shared: 1 mip + 7*4 alpha + 5 beta = 34.
            // Generate: 7*5 gamma + 3*10 delta + 1 gen = 66.
            assert_eq!(m.dispatches.len(), 34 * 2 + 66);
        });
        let mut dbg = [LsfgDbgImg {
            img: 0,
            ext: Extent2D::default(),
            fmt: 0,
            layout: 0,
            name: null(),
        }; 8];
        assert_eq!(chain.debug_images(&mut dbg), 7);
        assert_eq!(unsafe { CStr::from_ptr(dbg[0].name) }, c"in0");
        assert_eq!(dbg[0].layout, LAYOUT_SHADER_READ_ONLY_OPTIMAL);
        chain.free(&vk, host.device());
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));

        // Dummy fallback mode plus 22 alternating extent rebuilds.
        reset_mock();
        dummy_state.set_force(1);
        let mut cold = LsfgChain::new_with(
            &vk,
            &host,
            &dummy_state,
            &pcache,
            &mods,
            Extent2D {
                width: 64,
                height: 64,
            },
            0.5,
            outs,
            views,
        )
        .unwrap();
        assert_eq!(cold.dummy_active, 1);
        assert_eq!(cold.pcache_hit, 0);
        assert_eq!(cold.imgs.len(), 153);
        assert_eq!(with_mock(|m| m.null_desc_updates), 0);
        assert_eq!(with_mock(|m| m.clears.len()), 1);
        cold.shared(&vk, 0x3000 as Handle, 0);
        cold.generate(&vk, 0x3000 as Handle, 1, 3, 2);
        cold.free(&vk, host.device());

        for i in 0..22 {
            let ext = if i & 1 != 0 {
                Extent2D {
                    width: 96,
                    height: 54,
                }
            } else {
                Extent2D {
                    width: 64,
                    height: 64,
                }
            };
            let mut rc = LsfgChain::new_with(
                &vk,
                &host,
                &dummy_state,
                &pcache,
                &mods,
                ext,
                0.5,
                outs,
                views,
            )
            .unwrap();
            assert_eq!(rc.dummy_active, 1);
            assert_eq!(rc.pcache_hit, 1);
            assert!((1..=8).contains(&rc.slabs.len()));
            rc.free(&vk, host.device());
        }
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));
    }

    #[test]
    fn slab_fallback_errors_and_barrier_batching_clean_up() {
        reset_mock();
        let vk = mock_vk();
        let mut code = [0u32; 4];
        let mods = make_modules(&mut code);
        let host = MockHost {
            device: 0xB0 as Handle,
            null_desc: true,
            env_no_null: false,
        };
        let dummy_state = DummyState::new();
        let pcache = Mutex::new(PcacheState::empty());

        // Reject 16 MiB slabs to exercise exact-size slab allocation fallback.
        with_mock(|m| m.fail_slab_over = Some(1024 * 1024));
        let mut c = LsfgChain::new_with(
            &vk,
            &host,
            &dummy_state,
            &pcache,
            &mods,
            Extent2D {
                width: 64,
                height: 64,
            },
            0.5,
            [1, 2, 3],
            [4, 5, 6],
        )
        .unwrap();
        assert!(!c.slabs.is_empty());
        c.free(&vk, host.device());
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));

        // Missing shader module cleans up everything allocated so far.
        reset_mock();
        let mut short_mods = mods;
        short_mods.n = 1;
        assert!(
            LsfgChain::new_with(
                &vk,
                &host,
                &dummy_state,
                &pcache,
                &short_mods,
                Extent2D {
                    width: 64,
                    height: 64,
                },
                0.5,
                [1, 2, 3],
                [4, 5, 6],
            )
            .is_none()
        );
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));

        // Pipeline creation failure mid-chain frees all handles.
        reset_mock();
        with_mock(|m| m.fail_pipe_at = Some(7));
        assert!(
            LsfgChain::new_with(
                &vk,
                &host,
                &dummy_state,
                &pcache,
                &mods,
                Extent2D {
                    width: 64,
                    height: 64,
                },
                0.5,
                [1, 2, 3],
                [4, 5, 6],
            )
            .is_none()
        );
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));

        // Layout setup timeout frees all handles.
        reset_mock();
        with_mock(|m| m.queue_idle_ok = false);
        assert!(
            LsfgChain::new_with(
                &vk,
                &host,
                &dummy_state,
                &pcache,
                &mods,
                Extent2D {
                    width: 64,
                    height: 64,
                },
                0.5,
                [1, 2, 3],
                [4, 5, 6],
            )
            .is_none()
        );
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));

        // Barrier batch flushes cleanly at LBAR_MAX without dropping any barrier.
        reset_mock();
        let mut batch = BarBatch::new(STAGE_COMPUTE, STAGE_COMPUTE);
        for i in 1..=40u64 {
            batch.raw(
                &vk,
                0x3000 as Handle,
                i,
                LAYOUT_UNDEFINED,
                LAYOUT_GENERAL,
                ACCESS_SHADER_READ,
                ACCESS_SHADER_WRITE,
            );
        }
        batch.flush(&vk, 0x3000 as Handle);
        with_mock(|m| {
            assert_eq!(m.barriers.len(), 40);
            assert_eq!(m.max_barrier_batch, LBAR_MAX);
        });

        // Early pool creation failure returns None without panicking on empty imgs.
        reset_mock();
        with_mock(|m| m.fail_pool = true);
        assert!(
            LsfgChain::new_with(
                &vk,
                &host,
                &dummy_state,
                &pcache,
                &mods,
                Extent2D {
                    width: 64,
                    height: 64,
                },
                0.5,
                [1, 2, 3],
                [4, 5, 6],
            )
            .is_none()
        );
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));

        // Out-of-range generation arguments (including ngen == 0) are safe no-ops.
        reset_mock();
        let mut valid = LsfgChain::new_with(
            &vk,
            &host,
            &dummy_state,
            &pcache,
            &mods,
            Extent2D {
                width: 64,
                height: 64,
            },
            0.5,
            [1, 2, 3],
            [4, 5, 6],
        )
        .unwrap();
        with_mock(|m| m.dispatches.clear());
        valid.generate(&vk, 0x3000 as Handle, 1, 0, 0);
        valid.generate(&vk, 0x3000 as Handle, 1, 1, 1);
        valid.generate(&vk, 0x3000 as Handle, 1, 4, 3);
        assert!(with_mock(|m| m.dispatches.is_empty()));
        valid.free(&vk, host.device());
        lock_unpoison(&pcache).destroy(&vk);
        assert!(with_mock(|m| m.alive.is_empty()));
    }
}
