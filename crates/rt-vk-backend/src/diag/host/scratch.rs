// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Scratch memory block allocator, memory-growth logger, tail copy helper, and tail-never flags
//! migrated from `engine/gfx/vk_android/vka_dev.c`. Pure alignment, sizing, eviction, and mask
//! helpers live in [`super::super::dev_cold_policy`].

use super::super::dev_cold_policy::{
    SCRATCH_BASE_CAP, sblk_is_idle, scratch_align_or_default, scratch_align_up, scratch_alloc_size,
    should_evict_idle_block, tail_never_mask,
};
use super::replay::{now_ns, vka_mem_type, vka_replay_device, vka_rt_cfg};
use super::upload::vka_up_done;
use super::vk::vka_fn;
use super::{lock, red, say};
use crate::tail::PnVkbCopy;
use rt_gpu_hal::live::pn_hal_live_cache_trim;
use rt_memory::{pn_mem_scratch_common, pn_mem_scratch_idle_cap_level, pn_mem_scratch_keep_open};
use std::ffi::{CStr, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::Ordering::{Relaxed, Release};
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::time::Duration;

const VK_SUCCESS: c_int = 0;
const VK_WHOLE_SIZE: u64 = u64::MAX;
const S_TYPE_MEMORY_ALLOCATE_INFO: c_int = 5;
const S_TYPE_BUFFER_CREATE_INFO: c_int = 12;
const VK_BUFFER_USAGE_SCRATCH: u32 =
    0x0001 | 0x0002 | 0x0004 | 0x0008 | 0x0010 | 0x0020 | 0x0040 | 0x0100;
const VK_MEM_HOST_VISIBLE: u32 = 0x0002;
const VK_MEM_HOST_COHERENT: u32 = 0x0004;
const VK_MEM_HOST_CACHED: u32 = 0x0008;

/// C ABI layout matching `vka_span` in `engine/gfx/vk_android/vka.h`.
#[repr(C)]
pub struct VkaSpan {
    buf: u64,
    ptr: *mut u8,
    off: u64,
}

#[repr(C)]
struct BufferCreateInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
    size: u64,
    usage: u32,
    sharing_mode: c_int,
    queue_family_index_count: u32,
    queue_family_indices: *const u32,
}

#[repr(C)]
struct MemoryRequirements {
    size: u64,
    alignment: u64,
    memory_type_bits: u32,
}

#[repr(C)]
struct MemoryAllocateInfo {
    s_type: c_int,
    p_next: *const c_void,
    allocation_size: u64,
    memory_type_index: u32,
}

struct Sblk {
    buf: u64,
    mem: u64,
    ptr: *mut u8,
    size: u64,
    used: u64,
    fence: u64,
    up: bool,
}

// SAFETY: scratch block memory is host-visible and accessed solely under `SCRATCH` or via
// disjoint bump offsets returned to callers synchronized by submission/upload timelines.
unsafe impl Send for Sblk {}

struct ScratchState {
    open: [Vec<Sblk>; 2],
    busy: Vec<Sblk>,
    ubytes: u64,
    rest: u64,
}

impl ScratchState {
    const fn new() -> Self {
        Self {
            open: [Vec::new(), Vec::new()],
            busy: Vec::new(),
            ubytes: 0,
            rest: 0,
        }
    }
}

static SCRATCH: Mutex<ScratchState> = Mutex::new(ScratchState::new());
static G_SCRATCH_BYTES: AtomicU64 = AtomicU64::new(0);
static G_SCRATCH_N: AtomicU32 = AtomicU32::new(0);
static G_MEM_ACC: AtomicU64 = AtomicU64::new(0);
static G_MEM_STEP: AtomicU64 = AtomicU64::new(1);

unsafe extern "C" {
    // vka_dev.c
    fn vka_done() -> u64;
    safe fn vka_scr_is_up() -> c_int;
    safe fn vka_dev_tail_raw() -> u32;
    // vka_tex.c / vka_mem.c / vka_sparse.c
    fn vka_tex_mem_nolock(n: *mut c_int) -> u64;
    safe fn vka_mem_placed_nolock() -> u64;
    safe fn vks_bytes_nolock() -> u64;
    fn vka_tex_gw_read(addr: u64, n: u64, out: *mut c_void) -> c_int;
    // rt-nvn / gates.rs
    safe fn nvn_sparse_has() -> c_int;
    safe fn pn_nvn_rec_meshes() -> bool;
    safe fn vka_gate_pending() -> c_int;
}

unsafe fn lookup<F: Copy>(name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: `vka_fn` returns the current dispatch entry matching `name`, or null.
    unsafe {
        let p = vka_fn(name.as_ptr());
        (!p.is_null()).then(|| core::mem::transmute_copy(&p))
    }
}

fn destroy_blocks(evicted: Vec<Sblk>) {
    if evicted.is_empty() {
        return;
    }
    type UnmapMem = unsafe extern "C" fn(*mut c_void, u64);
    type DestroyBuf = unsafe extern "C" fn(*mut c_void, u64, *const c_void);
    type FreeMem = unsafe extern "C" fn(*mut c_void, u64, *const c_void);

    let dev = vka_replay_device();
    // SAFETY: dispatch lookups after device creation.
    let (unmap, destroy_buf, free_mem) = unsafe {
        (
            lookup::<UnmapMem>(c"vkUnmapMemory"),
            lookup::<DestroyBuf>(c"vkDestroyBuffer"),
            lookup::<FreeMem>(c"vkFreeMemory"),
        )
    };
    for b in evicted {
        // SAFETY: `b` was removed from `SCRATCH` and its timeline fence has completed.
        unsafe {
            if let Some(f) = unmap {
                f(dev.device, b.mem);
            }
            if let Some(f) = destroy_buf {
                f(dev.device, b.buf, null());
            }
            if let Some(f) = free_mem {
                f(dev.device, b.mem, null());
            }
        }
    }
}

fn sblk_new(n: u64) -> Option<Sblk> {
    type CreateBuf = unsafe extern "C" fn(
        *mut c_void,
        *const BufferCreateInfo,
        *const c_void,
        *mut u64,
    ) -> c_int;
    type GetReqs = unsafe extern "C" fn(*mut c_void, u64, *mut MemoryRequirements);
    type AllocMem = unsafe extern "C" fn(
        *mut c_void,
        *const MemoryAllocateInfo,
        *const c_void,
        *mut u64,
    ) -> c_int;
    type BindBuf = unsafe extern "C" fn(*mut c_void, u64, u64, u64) -> c_int;
    type MapMem = unsafe extern "C" fn(*mut c_void, u64, u64, u64, u32, *mut *mut c_void) -> c_int;
    type DestroyBuf = unsafe extern "C" fn(*mut c_void, u64, *const c_void);
    type FreeMem = unsafe extern "C" fn(*mut c_void, u64, *const c_void);

    let dev = vka_replay_device();
    // SAFETY: dispatch lookups after device creation.
    let (
        Some(create_buf),
        Some(get_reqs),
        Some(alloc_mem),
        Some(bind_buf),
        Some(map_mem),
        Some(destroy_buf),
        Some(free_mem),
    ) = (unsafe {
        (
            lookup::<CreateBuf>(c"vkCreateBuffer"),
            lookup::<GetReqs>(c"vkGetBufferMemoryRequirements"),
            lookup::<AllocMem>(c"vkAllocateMemory"),
            lookup::<BindBuf>(c"vkBindBufferMemory"),
            lookup::<MapMem>(c"vkMapMemory"),
            lookup::<DestroyBuf>(c"vkDestroyBuffer"),
            lookup::<FreeMem>(c"vkFreeMemory"),
        )
    })
    else {
        return None;
    };
    let bi = BufferCreateInfo {
        s_type: S_TYPE_BUFFER_CREATE_INFO,
        p_next: null(),
        flags: 0,
        size: n,
        usage: VK_BUFFER_USAGE_SCRATCH,
        sharing_mode: 0,
        queue_family_index_count: 0,
        queue_family_indices: null(),
    };
    let mut buf = 0u64;
    // SAFETY: valid device handle and stack `BufferCreateInfo`.
    if unsafe { create_buf(dev.device, &bi, null(), &mut buf) } != VK_SUCCESS {
        return None;
    }
    let mut mr = MemoryRequirements {
        size: 0,
        alignment: 0,
        memory_type_bits: 0,
    };
    // SAFETY: valid buffer handle.
    unsafe { get_reqs(dev.device, buf, &mut mr) };
    let want_cached = VK_MEM_HOST_VISIBLE | VK_MEM_HOST_COHERENT | VK_MEM_HOST_CACHED;
    let want_basic = VK_MEM_HOST_VISIBLE | VK_MEM_HOST_COHERENT;
    // SAFETY: `vka_mem_type` queries immutable physical device memory properties.
    let mut t = unsafe { vka_mem_type(mr.memory_type_bits, want_cached, 0) };
    if t == u32::MAX {
        // SAFETY: fallback to non-cached coherent host-visible memory.
        t = unsafe { vka_mem_type(mr.memory_type_bits, want_basic, 0) };
    }
    let ai = MemoryAllocateInfo {
        s_type: S_TYPE_MEMORY_ALLOCATE_INFO,
        p_next: null(),
        allocation_size: mr.size,
        memory_type_index: t,
    };
    let mut mem = 0u64;
    let mut ptr = null_mut::<c_void>();
    // SAFETY: valid device/buffer handles; cleans up both handles on any failure.
    let ok = t != u32::MAX
        && unsafe { alloc_mem(dev.device, &ai, null(), &mut mem) } == VK_SUCCESS
        && unsafe { bind_buf(dev.device, buf, mem, 0) } == VK_SUCCESS
        && unsafe { map_mem(dev.device, mem, 0, VK_WHOLE_SIZE, 0, &mut ptr) } == VK_SUCCESS;
    if !ok {
        // SAFETY: only frees handles that were allocated above.
        unsafe {
            if mem != 0 {
                free_mem(dev.device, mem, null());
            }
            destroy_buf(dev.device, buf, null());
        }
        return None;
    }
    G_SCRATCH_BYTES.fetch_add(n, Relaxed);
    G_SCRATCH_N.fetch_add(1, Relaxed);
    vka_mem_grew(n);
    Some(Sblk {
        buf,
        mem,
        ptr: ptr.cast(),
        size: n,
        used: 0,
        fence: 0,
        up: false,
    })
}

fn trim_cap_locked(st: &mut ScratchState, done: u64, udone: u64, idle_cap: u64) -> Vec<Sblk> {
    let mut idle = 0u64;
    let mut evicted = Vec::new();
    let mut keep = Vec::with_capacity(st.busy.len());
    for b in st.busy.drain(..) {
        let is_idle = sblk_is_idle(b.fence, b.up, done, udone);
        if is_idle && should_evict_idle_block(b.size, idle, idle_cap) {
            G_SCRATCH_BYTES.fetch_sub(b.size, Relaxed);
            G_SCRATCH_N.fetch_sub(1, Relaxed);
            evicted.push(b);
        } else {
            if is_idle {
                idle = idle.saturating_add(b.size);
            }
            keep.push(b);
        }
    }
    st.busy = keep;
    evicted
}

fn trim_locked(st: &mut ScratchState, done: u64, udone: u64, taken: u64) -> Vec<Sblk> {
    let mut live = pn_mem_scratch_common(taken);
    for list in &st.open {
        for b in list {
            live = live.saturating_add(pn_mem_scratch_common(b.size));
        }
    }
    for b in &st.busy {
        if !sblk_is_idle(b.fence, b.up, done, udone) {
            live = live.saturating_add(pn_mem_scratch_common(b.size));
        }
    }
    let cap = pn_mem_scratch_idle_cap_level(now_ns(), live, pn_hal_live_cache_trim());
    trim_cap_locked(st, done, udone, cap)
}

/// Logs a memory summary whenever cumulative allocations cross `DM_VK_MEMLOG_MB` (default 512).
#[unsafe(no_mangle)]
pub extern "C" fn vka_mem_grew(bytes: u64) {
    let mut step = G_MEM_STEP.load(Relaxed);
    if step == 1 {
        // SAFETY: `vka_rt_cfg` returns either null or the process-wide config.
        let cfg = unsafe { vka_rt_cfg() };
        let mb = if cfg.is_null() {
            512u64
        } else {
            // SAFETY: checked non-null above.
            unsafe { (*cfg).dev.memlog_mb as u64 }
        };
        step = mb << 20;
        G_MEM_STEP.store(step, Relaxed);
    }
    if step == 0 || G_MEM_ACC.fetch_add(bytes, Relaxed).saturating_add(bytes) < step {
        return;
    }
    G_MEM_ACC.store(0, Release);
    let mut ni: c_int = 0;
    // SAFETY: `ni` points to a live `c_int`.
    let img = unsafe { vka_tex_mem_nolock(&mut ni) };
    let ns = G_SCRATCH_N.load(Relaxed);
    let scr = G_SCRATCH_BYTES.load(Relaxed);
    let pl = vka_mem_placed_nolock();
    let sp = vks_bytes_nolock();
    say!(
        "memory: placed pools {:.0} MiB, images {:.0} MiB ({ni}), sparse tile blocks {:.0} MiB, scratch {:.0} MiB ({ns} blocks): {:.0} MiB",
        pl as f64 / 1_048_576.0,
        img as f64 / 1_048_576.0,
        sp as f64 / 1_048_576.0,
        scr as f64 / 1_048_576.0,
        (pl + img + sp + scr) as f64 / 1_048_576.0
    );
}

/// Immediately trims idle scratch blocks down to `idle_cap_bytes`.
#[unsafe(no_mangle)]
pub extern "C" fn vka_scratch_trim_urgent(idle_cap_bytes: u64) {
    let evicted = {
        let mut st = lock(&SCRATCH);
        trim_cap_locked(
            &mut st,
            unsafe { vka_done() },
            vka_up_done(),
            idle_cap_bytes,
        )
    };
    destroy_blocks(evicted);
}

/// Allocates `n` bytes aligned to `align` from the current submission or upload scratch class.
///
/// # Safety
///
/// `out` must be valid for writing a `VkaSpan`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_scratch(n: u64, align: u64, out: *mut VkaSpan) -> c_int {
    let align = scratch_align_or_default(align);
    let c = usize::from(vka_scr_is_up() != 0);
    let mut st = lock(&SCRATCH);
    if let Some(b) = st.open[c].last_mut() {
        let o = scratch_align_up(b.used, align);
        if let Some(end) = o.checked_add(n) {
            if end <= b.size {
                b.used = end;
                // SAFETY: `ptr` is valid for `b.size` bytes and `out` is valid per caller contract.
                unsafe {
                    *out = VkaSpan {
                        buf: b.buf,
                        ptr: b.ptr.add(o as usize),
                        off: o,
                    };
                }
                if c != 0 {
                    st.ubytes = st.ubytes.saturating_add(n);
                }
                return 1;
            }
        }
    }
    let done = unsafe { vka_done() };
    let udone = vka_up_done();
    let mut best_idx: Option<usize> = None;
    for (i, blk) in st.busy.iter().enumerate().rev() {
        if blk.size >= n && sblk_is_idle(blk.fence, blk.up, done, udone) {
            let better = match best_idx {
                None => true,
                Some(bi) => blk.size < st.busy[bi].size,
            };
            if better {
                best_idx = Some(i);
            }
        }
    }
    let mut chosen = best_idx.map(|i| st.busy.swap_remove(i));
    let evicted = trim_locked(&mut st, done, udone, n);
    let rest = st.rest;
    drop(st);
    destroy_blocks(evicted);
    if chosen.is_none() {
        chosen = sblk_new(scratch_alloc_size(n, false));
    }
    let mut tries = if now_ns() < rest { 2 } else { 0 };
    while chosen.is_none() && tries < 3 {
        if tries != 0 && now_ns() >= rest {
            std::thread::sleep(Duration::from_millis(50));
        }
        let urgent = {
            let mut st = lock(&SCRATCH);
            trim_cap_locked(&mut st, unsafe { vka_done() }, vka_up_done(), 0)
        };
        destroy_blocks(urgent);
        chosen = sblk_new(scratch_alloc_size(n, true));
        tries += 1;
    }
    let mut st = lock(&SCRATCH);
    let Some(mut blk) = chosen else {
        let now = now_ns();
        if now >= st.rest {
            red!("scratch: no memory for {n} bytes: what needs them is left out");
        }
        st.rest = now.saturating_add(1_000_000_000);
        return 0;
    };
    blk.used = n;
    blk.up = c != 0;
    let span = VkaSpan {
        buf: blk.buf,
        ptr: blk.ptr,
        off: 0,
    };
    st.open[c].push(blk);
    if c != 0 {
        st.ubytes = st.ubytes.saturating_add(n);
    }
    // SAFETY: `out` is valid per caller contract.
    unsafe { *out = span };
    1
}

fn retire_class(c: usize, value: u64) {
    let evicted = {
        let mut st = lock(&SCRATCH);
        let mut keep = None;
        if c == 0 {
            if let Some(head) = st.open[0].last() {
                if pn_mem_scratch_keep_open(head.size, head.used, pn_hal_live_cache_trim()) {
                    let mut h = st.open[0].pop().expect("head checked");
                    h.fence = value;
                    keep = Some(h);
                }
            }
        }
        while let Some(mut b) = st.open[c].pop() {
            b.fence = value;
            st.busy.push(b);
        }
        if let Some(h) = keep {
            st.open[0].push(h);
        }
        if c != 0 {
            st.ubytes = 0;
            trim_locked(&mut st, unsafe { vka_done() }, vka_up_done(), 0)
        } else {
            Vec::new()
        }
    };
    destroy_blocks(evicted);
}

/// Retires all open submission scratch blocks against `fence`.
#[unsafe(no_mangle)]
pub extern "C" fn vka_scratch_retire(fence: u64) {
    retire_class(0, fence);
}

/// Allocates a tail copy span and fills it with `[addr, addr + len)` as seen by the GPU.
///
/// # Safety
///
/// `out` must be valid for writing a `PnVkbCopy`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_tail_copy(
    addr: u64,
    len: u64,
    align: u64,
    room: u64,
    out: *mut PnVkbCopy,
) -> c_int {
    let mut s = VkaSpan {
        buf: 0,
        ptr: null_mut(),
        off: 0,
    };
    // SAFETY: `s` is initialized and valid for writes.
    if unsafe { vka_scratch(len.saturating_add(room), align, &mut s) } == 0 {
        return 0;
    }
    // SAFETY: `out` is valid per caller contract.
    unsafe {
        *out = PnVkbCopy {
            buffer: s.buf,
            offset: s.off,
            size: 0,
            bytes: s.ptr.addr() as u64,
        };
    }
    // SAFETY: `s.ptr` holds at least `len` bytes from `vka_scratch`.
    unsafe { vka_tex_gw_read(addr, len, s.ptr.cast()) }
}

/// Returns the `PN_VKB_TAIL_*` flags that prevent tail release for the next submission.
#[unsafe(no_mangle)]
pub extern "C" fn vka_tail_never() -> u32 {
    let raw = vka_dev_tail_raw();
    tail_never_mask(
        raw & 1 != 0,
        nvn_sparse_has() != 0,
        pn_nvn_rec_meshes(),
        raw & 2 != 0,
        vka_gate_pending() != 0,
        raw & 4 != 0,
    )
}

/// Returns staging bytes allocated by the currently open upload batch.
#[unsafe(no_mangle)]
pub extern "C" fn vka_scr_ubytes() -> u64 {
    lock(&SCRATCH).ubytes
}

/// Retires all open upload-batch scratch blocks against upload timeline value `value`.
#[unsafe(no_mangle)]
pub extern "C" fn vka_scr_retire_up(value: u64) {
    retire_class(1, value);
}

/// Returns the total size of all upload-batch blocks currently on the busy list.
#[unsafe(no_mangle)]
pub extern "C" fn vka_scr_up_all() -> u64 {
    let st = lock(&SCRATCH);
    st.busy.iter().filter(|b| b.up).map(|b| b.size).sum()
}

/// Returns total in-flight upload staging bytes above `udone` and writes the oldest fence value.
///
/// # Safety
///
/// `oldest` must be valid for writing a `u64`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_scr_up_inflight(udone: u64, oldest: *mut u64) -> u64 {
    let st = lock(&SCRATCH);
    let mut o = u64::MAX;
    let mut fl = 0u64;
    for b in &st.busy {
        if b.up && b.fence > udone {
            fl = fl.saturating_add(b.size);
            if b.fence < o {
                o = b.fence;
            }
        }
    }
    // SAFETY: `oldest` is valid per caller contract.
    unsafe { *oldest = o };
    fl
}

// Sanity check that the shared eviction threshold matches `scratch.rs` expectations.
const _: () = assert!(SCRATCH_BASE_CAP == 16 * 1024 * 1024);
