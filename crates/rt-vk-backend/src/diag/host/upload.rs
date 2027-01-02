// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Upload batches and upload timeline state migrated from `engine/gfx/vk_android/vka_dev.c`.
//! Pure slot, threshold, and formatting helpers live in [`super::super::dev_cold_policy`].

use super::super::dev_cold_policy::{
    NUP, is_batch_cb, should_flush_batch, should_log_capped, slot_index, wait_ms_from_ns,
};
use super::hang::{vka_gpu_stuck, vka_hang_ns, vka_hung};
use super::perf::slow_wait::pn_vkb_slow_wait_note;
use super::replay::{now_ns, vka_replay_device, vka_rt_live};
use super::tls::{vka_host_signal, vka_tls_fence, vka_tls_queued};
use super::vk::vka_fn;
use super::{lock, red};
use crate::no_memory::pn_vkb_submit_again;
use rt_gpu_hal::live::pn_hal_live_staging_burst_pct;
use rt_memory::pn_mem_up_cap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64};

const VK_SUCCESS: c_int = 0;
const VK_TIMEOUT: c_int = 2;
const VK_ERROR_DEVICE_LOST: c_int = -4;
const S_TYPE_SUBMIT_INFO: c_int = 4;
const S_TYPE_SEMAPHORE_CREATE_INFO: c_int = 9;
const S_TYPE_COMMAND_POOL_CREATE_INFO: c_int = 39;
const S_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: c_int = 40;
const S_TYPE_COMMAND_BUFFER_BEGIN_INFO: c_int = 42;
const S_TYPE_SEMAPHORE_TYPE_CREATE_INFO: c_int = 1_000_207_002;
const S_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO: c_int = 1_000_207_003;
const S_TYPE_SEMAPHORE_WAIT_INFO: c_int = 1_000_207_004;
const CMD_POOL_TRANSIENT_BIT: u32 = 1;
const CMD_POOL_RESET_BIT: u32 = 2;
const CMD_LEVEL_PRIMARY: c_int = 0;
const CMD_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 1;
const SEMAPHORE_TYPE_TIMELINE: c_int = 1;

#[repr(C)]
struct CommandPoolInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
    queue_family_index: u32,
}

#[repr(C)]
struct CommandBufferInfo {
    s_type: c_int,
    p_next: *const c_void,
    command_pool: u64,
    level: c_int,
    command_buffer_count: u32,
}

#[repr(C)]
struct CommandBufferBeginInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
    inheritance: *const c_void,
}

#[repr(C)]
struct SemaphoreTypeInfo {
    s_type: c_int,
    p_next: *const c_void,
    sem_type: c_int,
    initial_value: u64,
}

#[repr(C)]
struct SemaphoreCreateInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
}

#[repr(C)]
struct SemaphoreWaitInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
    semaphore_count: u32,
    semaphores: *const u64,
    values: *const u64,
}

#[repr(C)]
struct TimelineSubmitInfo {
    s_type: c_int,
    p_next: *const c_void,
    wait_value_count: u32,
    wait_values: *const u64,
    signal_value_count: u32,
    signal_values: *const u64,
}

#[repr(C)]
struct SubmitInfo {
    s_type: c_int,
    p_next: *const c_void,
    wait_count: u32,
    wait_semaphores: *const u64,
    wait_dst_stage_mask: *const u32,
    command_buffer_count: u32,
    command_buffers: *const *mut c_void,
    signal_count: u32,
    signal_semaphores: *const u64,
}

struct UploadState {
    cbs: [usize; NUP],
    vals: [u64; NUP],
    pool: u64,
    uval: u64,
    ui: i32,
    unext: u32,
    failed: bool,
}

impl UploadState {
    const fn new() -> Self {
        Self {
            cbs: [0; NUP],
            vals: [0; NUP],
            pool: 0,
            uval: 0,
            ui: -1,
            unext: 0,
            failed: false,
        }
    }
}

static UPLOAD: Mutex<UploadState> = Mutex::new(UploadState::new());
static G_UTL: AtomicU64 = AtomicU64::new(0);
static G_N_UBATCH: AtomicU64 = AtomicU64::new(0);
static G_N_UWAIT: AtomicU64 = AtomicU64::new(0);
static G_UWAIT_NS: AtomicU64 = AtomicU64::new(0);
static SETUP_ERR_LOGGED: AtomicI32 = AtomicI32::new(0);
static WAIT_ERR_COUNT: AtomicU32 = AtomicU32::new(0);
static FLUSH_ERR_COUNT: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" {
    // vka_dev.c
    fn vka_done() -> u64;
    fn vka_fence_queued() -> u64;
    safe fn vka_fence_last() -> u64;
    safe fn vka_dev_tl_host() -> c_int;
    safe fn vka_scr_set_up(on: c_int);
    safe fn vka_scr_ubytes() -> u64;
    safe fn vka_scr_retire_up(value: u64);
    safe fn vka_scr_up_all() -> u64;
    fn vka_scr_up_inflight(udone: u64, oldest: *mut u64) -> u64;
    // vka_dev.c / gates.rs
    safe fn vka_gate_pending() -> c_int;
    // vka_exec.c / vka_tex.c / vka_sparse.c / texture/upload/encoded.rs
    fn vka_barrier_at(cb: *mut c_void, file: *const c_char, line: c_int);
    fn vka_xp_ts(cb: *mut c_void, site: c_int);
    safe fn vka_rp_cb() -> *mut c_void;
    fn vks_queue_locked(nw: *mut u32, ws: *mut u64, wv: *mut u64, wst: *mut u32);
    fn pn_vkb_tex_batch_end(cb: *mut c_void) -> c_int;
}

unsafe fn lookup<F: Copy>(name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: `vka_fn` returns the current dispatch entry matching `name`, or null.
    unsafe {
        let p = vka_fn(name.as_ptr());
        (!p.is_null()).then(|| core::mem::transmute_copy(&p))
    }
}

fn ptr_from_cb(cb: usize) -> *mut c_void {
    core::ptr::with_exposed_provenance_mut(cb)
}

fn up_fallback() -> *mut c_void {
    vka_scr_set_up(0);
    vka_rp_cb()
}

fn live_upload_inflight_mb() -> f64 {
    // SAFETY: `vka_rt_live` returns either null or the process-wide `PnLiveControls`.
    let live = unsafe { vka_rt_live() };
    let bits = if live.is_null() {
        256.0f32.to_bits()
    } else {
        // SAFETY: checked non-null above.
        unsafe { (*live).upload_inflight_mb_bits.load(Acquire) }
    };
    f32::from_bits(bits) as f64
}

/// Returns the upload timeline's completed value (`u64::MAX` after a GPU hang).
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_done() -> u64 {
    type GetCounter = unsafe extern "C" fn(*mut c_void, u64, *mut u64) -> c_int;
    if vka_hung() != 0 {
        return u64::MAX;
    }
    let utl = G_UTL.load(Acquire);
    if utl == 0 {
        return 0;
    }
    // SAFETY: dispatch lookup after device creation.
    let Some(get_counter) = (unsafe { lookup::<GetCounter>(c"vkGetSemaphoreCounterValue") }) else {
        return 0;
    };
    let dev = vka_replay_device();
    let mut v = 0u64;
    // SAFETY: valid device handle, timeline semaphore, and output pointer.
    let _ = unsafe { get_counter(dev.device, utl, &mut v) };
    v
}

fn up_wait(v: u64) -> bool {
    type WaitSem = unsafe extern "C" fn(*mut c_void, *const SemaphoreWaitInfo, u64) -> c_int;
    if vka_up_done() >= v {
        return true;
    }
    let utl = G_UTL.load(Acquire);
    if utl == 0 {
        return vka_hung() != 0;
    }
    // SAFETY: dispatch lookup after device creation.
    let Some(wait_sem) = (unsafe { lookup::<WaitSem>(c"vkWaitSemaphores") }) else {
        return vka_hung() != 0;
    };
    let dev = vka_replay_device();
    let wi = SemaphoreWaitInfo {
        s_type: S_TYPE_SEMAPHORE_WAIT_INFO,
        p_next: null(),
        flags: 0,
        semaphore_count: 1,
        semaphores: &utl,
        values: &v,
    };
    let t0 = now_ns();
    // SAFETY: valid device handle and stack `SemaphoreWaitInfo`.
    let r = unsafe { wait_sem(dev.device, &wi, vka_hang_ns()) };
    let wdt = now_ns().wrapping_sub(t0);
    G_N_UWAIT.fetch_add(1, Relaxed);
    G_UWAIT_NS.fetch_add(wdt, Relaxed);
    // SAFETY: static ASCII site string.
    unsafe {
        pn_vkb_slow_wait_note(
            c"up".as_ptr(),
            wdt,
            v,
            vka_fence_queued(),
            vka_done(),
            vka_fence_last(),
            vka_gate_pending(),
        );
    }
    if r != VK_SUCCESS
        && vka_hung() == 0
        && should_log_capped(WAIT_ERR_COUNT.fetch_add(1, Relaxed), 4)
    {
        if r == VK_TIMEOUT {
            red!(
                "upload batch {v} not done in {:.1} s",
                vka_hang_ns() as f64 / 1e9
            );
        } else {
            let lost = if r == VK_ERROR_DEVICE_LOST {
                ": the device is lost"
            } else {
                ""
            };
            red!(
                "upload batch {v}: the wait failed after {:.2} s ({r}{lost})",
                now_ns().wrapping_sub(t0) as f64 / 1e9
            );
        }
    }
    r == VK_SUCCESS || vka_hung() != 0
}

fn ensure_upload_pool() -> bool {
    type CreatePool =
        unsafe extern "C" fn(*mut c_void, *const CommandPoolInfo, *const c_void, *mut u64) -> c_int;
    type AllocCbs =
        unsafe extern "C" fn(*mut c_void, *const CommandBufferInfo, *mut *mut c_void) -> c_int;
    type CreateSem = unsafe extern "C" fn(
        *mut c_void,
        *const SemaphoreCreateInfo,
        *const c_void,
        *mut u64,
    ) -> c_int;

    let (need, failed) = {
        let st = lock(&UPLOAD);
        (st.pool == 0, st.failed)
    };
    if failed {
        return false;
    }
    if !need {
        return true;
    }
    let dev = vka_replay_device();
    // SAFETY: dispatch lookups after device creation.
    let (Some(create_pool), Some(alloc_cbs), Some(create_sem)) = (unsafe {
        (
            lookup::<CreatePool>(c"vkCreateCommandPool"),
            lookup::<AllocCbs>(c"vkAllocateCommandBuffers"),
            lookup::<CreateSem>(c"vkCreateSemaphore"),
        )
    }) else {
        let mut st = lock(&UPLOAD);
        st.failed = true;
        return false;
    };
    let pi = CommandPoolInfo {
        s_type: S_TYPE_COMMAND_POOL_CREATE_INFO,
        p_next: null(),
        flags: CMD_POOL_RESET_BIT | CMD_POOL_TRANSIENT_BIT,
        queue_family_index: dev.family,
    };
    let mut pool = 0u64;
    let mut cbs = [null_mut::<c_void>(); NUP];
    let st_info = SemaphoreTypeInfo {
        s_type: S_TYPE_SEMAPHORE_TYPE_CREATE_INFO,
        p_next: null(),
        sem_type: SEMAPHORE_TYPE_TIMELINE,
        initial_value: 0,
    };
    let sci = SemaphoreCreateInfo {
        s_type: S_TYPE_SEMAPHORE_CREATE_INFO,
        p_next: (&raw const st_info).cast(),
        flags: 0,
    };
    let mut utl = 0u64;
    // SAFETY: valid device handle and stack create infos.
    let ok = unsafe {
        if create_pool(dev.device, &pi, null(), &mut pool) != VK_SUCCESS {
            false
        } else {
            let ai = CommandBufferInfo {
                s_type: S_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
                p_next: null(),
                command_pool: pool,
                level: CMD_LEVEL_PRIMARY,
                command_buffer_count: NUP as u32,
            };
            alloc_cbs(dev.device, &ai, cbs.as_mut_ptr()) == VK_SUCCESS
                && create_sem(dev.device, &sci, null(), &mut utl) == VK_SUCCESS
        }
    };
    let mut st = lock(&UPLOAD);
    if !ok {
        if SETUP_ERR_LOGGED.swap(1, Relaxed) == 0 {
            red!("upload batches not set up: first contents are recorded into the submission");
        }
        G_UTL.store(0, Release);
        st.failed = true;
        return false;
    }
    for (dst, src) in st.cbs.iter_mut().zip(cbs.iter()) {
        *dst = src.addr();
    }
    st.pool = pool;
    G_UTL.store(utl, Release);
    true
}

/// Returns the open upload batch command buffer, opening one if needed.
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_begin() -> *mut c_void {
    type ResetCb = unsafe extern "C" fn(*mut c_void, u32) -> c_int;
    type BeginCb = unsafe extern "C" fn(*mut c_void, *const CommandBufferBeginInfo) -> c_int;

    let open = {
        let st = lock(&UPLOAD);
        if st.ui >= 0 {
            Some(st.cbs[st.ui as usize])
        } else {
            None
        }
    };
    if let Some(cb) = open {
        vka_scr_set_up(1);
        return ptr_from_cb(cb);
    }
    if !ensure_upload_pool() || vka_hung() != 0 {
        return null_mut();
    }
    let (k, prev_val, cb_addr) = {
        let st = lock(&UPLOAD);
        let k = slot_index(st.unext);
        (k, st.vals[k], st.cbs[k])
    };
    if prev_val != 0 && !up_wait(prev_val) {
        return null_mut();
    }
    {
        let mut st = lock(&UPLOAD);
        st.unext = st.unext.wrapping_add(1);
    }
    // SAFETY: dispatch lookups after device creation.
    let (Some(reset_cb), Some(begin_cb)) = (unsafe {
        (
            lookup::<ResetCb>(c"vkResetCommandBuffer"),
            lookup::<BeginCb>(c"vkBeginCommandBuffer"),
        )
    }) else {
        return null_mut();
    };
    let cb = ptr_from_cb(cb_addr);
    let bi = CommandBufferBeginInfo {
        s_type: S_TYPE_COMMAND_BUFFER_BEGIN_INFO,
        p_next: null(),
        flags: CMD_USAGE_ONE_TIME_SUBMIT_BIT,
        inheritance: null(),
    };
    // SAFETY: valid primary command buffer handle and stack begin info.
    if unsafe {
        reset_cb(cb, 0);
        begin_cb(cb, &bi)
    } != VK_SUCCESS
    {
        return null_mut();
    }
    {
        let mut st = lock(&UPLOAD);
        st.ui = k as i32;
    }
    vka_scr_set_up(1);
    cb
}

/// Leaves upload-batch scratch allocation mode on the calling thread.
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_end() {
    vka_scr_set_up(0);
}

/// Returns the open batch if `cb` belongs to the upload batch ring, otherwise returns `cb`.
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_cur(cb: *mut c_void) -> *mut c_void {
    let cb_addr = cb.addr();
    let (is_batch, open_cb) = {
        let st = lock(&UPLOAD);
        let is_b = is_batch_cb(&st.cbs, cb_addr);
        let open = (st.ui >= 0).then(|| st.cbs[st.ui as usize]);
        (is_b, open)
    };
    if !is_batch {
        return cb;
    }
    if let Some(cur) = open_cb {
        return ptr_from_cb(cur);
    }
    let next = vka_up_begin();
    if next.is_null() { up_fallback() } else { next }
}

/// Returns non-zero if `cb` is the currently open upload batch command buffer.
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_is_open(cb: *mut c_void) -> c_int {
    let st = lock(&UPLOAD);
    i32::from(st.ui >= 0 && cb.addr() == st.cbs[st.ui as usize])
}

/// Flushes and reopens the upload batch when staging reaches 64 MiB.
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_point(cb: *mut c_void) -> *mut c_void {
    let is_open = {
        let st = lock(&UPLOAD);
        st.ui >= 0 && cb.addr() == st.cbs[st.ui as usize]
    };
    if !is_open || !should_flush_batch(vka_scr_ubytes()) {
        return cb;
    }
    vka_up_flush();
    let next = vka_up_begin();
    if next.is_null() { up_fallback() } else { next }
}

/// Submits the open upload batch and retires its staging against the upload timeline.
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_flush() {
    let (k, cb_addr) = {
        let mut st = lock(&UPLOAD);
        if st.ui < 0 {
            return;
        }
        let k = st.ui as usize;
        st.ui = -1;
        (k, st.cbs[k])
    };
    let cb = ptr_from_cb(cb_addr);
    // SAFETY: `cb` is the open primary command buffer being finalized.
    unsafe {
        vka_barrier_at(cb, c"upload.rs".as_ptr(), line!() as c_int);
        vka_xp_ts(cb, 2);
    }
    // SAFETY: `cb` is the active upload batch command buffer.
    let mut r = unsafe { pn_vkb_tex_batch_end(cb) };
    let v = {
        let mut st = lock(&UPLOAD);
        st.uval += 1;
        st.uval
    };
    let utl = G_UTL.load(Acquire);
    let mut ws = [0u64; 1];
    let mut wv = [0u64; 1];
    let mut wst = [0u32; 1];
    let mut nw = 0u32;
    let hf = if vka_dev_tl_host() != 0 && r == VK_SUCCESS {
        vka_tls_fence()
    } else {
        null_mut()
    };
    let sig_count = if hf.is_null() { 1 } else { 0 };
    let mut ti = TimelineSubmitInfo {
        s_type: S_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO,
        p_next: null(),
        wait_value_count: 0,
        wait_values: null(),
        signal_value_count: sig_count,
        signal_values: &v,
    };
    let mut si = SubmitInfo {
        s_type: S_TYPE_SUBMIT_INFO,
        p_next: (&raw const ti).cast(),
        wait_count: 0,
        wait_semaphores: null(),
        wait_dst_stage_mask: null(),
        command_buffer_count: 1,
        command_buffers: &cb,
        signal_count: sig_count,
        signal_semaphores: &utl,
    };
    let dev = vka_replay_device();
    let qmu = dev.queue_lock.cast::<libc::pthread_mutex_t>();
    // SAFETY: locks the replay queue mutex around sparse wait query, submit, and `tls_queued`.
    unsafe {
        libc::pthread_mutex_lock(qmu);
        if r == VK_SUCCESS {
            vks_queue_locked(&mut nw, ws.as_mut_ptr(), wv.as_mut_ptr(), wst.as_mut_ptr());
            ti.wait_value_count = nw;
            ti.wait_values = wv.as_ptr();
            si.p_next = (&raw const ti).cast();
            si.wait_count = nw;
            si.wait_semaphores = ws.as_ptr();
            si.wait_dst_stage_mask = wst.as_ptr();
            r = if vka_hung() != 0 {
                VK_ERROR_DEVICE_LOST
            } else {
                let submit = vka_fn(c"vkQueueSubmit".as_ptr());
                pn_vkb_submit_again(submit, dev.queue, (&raw const si).cast(), hf.addr() as u64)
            };
        }
        if !hf.is_null() {
            vka_tls_queued(ptr_from_cb(utl as usize), v, hf, r);
        }
        libc::pthread_mutex_unlock(qmu);
    }
    if r == VK_ERROR_DEVICE_LOST {
        // SAFETY: static ASCII reason string.
        unsafe {
            vka_gpu_stuck(
                VK_ERROR_DEVICE_LOST,
                c"an upload batch's submission".as_ptr(),
            )
        };
    }
    if r != VK_SUCCESS && vka_hung() == 0 && (v == 1 || up_wait(v - 1)) {
        vka_host_signal(ptr_from_cb(utl as usize), v);
    }
    if r != VK_SUCCESS && should_log_capped(FLUSH_ERR_COUNT.fetch_add(1, Relaxed), 8) {
        red!("upload batch {v}: {r} (its images keep what they held)");
    }
    {
        let mut st = lock(&UPLOAD);
        st.vals[k] = v;
    }
    G_N_UBATCH.fetch_add(1, Relaxed);
    vka_scr_retire_up(v);
}

/// Waits while in-flight upload batches hold more than `DM_VK_UPLOAD_INFLIGHT_MB` of staging.
#[unsafe(no_mangle)]
pub extern "C" fn vka_up_throttle() {
    if G_UTL.load(Acquire) == 0 {
        return;
    }
    let cap = pn_mem_up_cap(live_upload_inflight_mb(), pn_hal_live_staging_burst_pct());
    if (vka_scr_up_all() as f64) <= cap {
        return;
    }
    loop {
        let udone = vka_up_done();
        let mut oldest = u64::MAX;
        // SAFETY: `oldest` points to a live `u64`.
        let fl = unsafe { vka_scr_up_inflight(udone, &mut oldest) };
        if (fl as f64) <= cap || oldest == u64::MAX || !up_wait(oldest) {
            break;
        }
    }
}

/// Writes cumulative upload batch count, wait count, and wait time in milliseconds.
///
/// # Safety
///
/// Each non-null output pointer must be valid for writing a single value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_up_stats(batches: *mut u64, waits: *mut u64, wait_ms: *mut f64) {
    // SAFETY: caller contract guarantees each non-null pointer is valid for writes.
    unsafe {
        if !batches.is_null() {
            *batches = G_N_UBATCH.load(Relaxed);
        }
        if !waits.is_null() {
            *waits = G_N_UWAIT.load(Relaxed);
        }
        if !wait_ms.is_null() {
            *wait_ms = wait_ms_from_ns(G_UWAIT_NS.load(Relaxed));
        }
    }
}
