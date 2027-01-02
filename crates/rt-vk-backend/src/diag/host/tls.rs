// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Host-signalled timeline probe, signal thread, fence pool, and `vka_host_signal` migrated from
//! `engine/gfx/vk_android/vka_dev.c`. The ring and pure policies live in [`crate::tlsig`].

use super::replay::{vka_hung, vka_replay_device};
use super::vk::vka_fn;
use super::{lock, red};
use crate::tlsig::{
    PnVkbTlsigEnt, PnVkbTlsigRing, host_signal_allowed, pn_vkb_tlsig_full, pn_vkb_tlsig_pop,
    pn_vkb_tlsig_push, pn_vkb_tlsig_take, tl_probe_is_slow, tls_free_push,
};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

const VK_SUCCESS: c_int = 0;
const VK_TIMEOUT: c_int = 2;
const VK_ERROR_DEVICE_LOST: c_int = -4;
const VK_COMMAND_POOL_CREATE_TRANSIENT_BIT: u32 = 1;
const VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 1;
const VK_ACCESS_HOST_WRITE_BIT: u32 = 0x4000;
const VK_ACCESS_MEMORY_READ_BIT: u32 = 0x8000;
const VK_PIPELINE_STAGE_HOST_BIT: u32 = 0x4000;
const VK_PIPELINE_STAGE_ALL_COMMANDS_BIT: u32 = 0x1_0000;

const S_TYPE_SUBMIT_INFO: c_int = 4;
const S_TYPE_FENCE_CREATE_INFO: c_int = 8;
const S_TYPE_EVENT_CREATE_INFO: c_int = 10;
const S_TYPE_COMMAND_POOL_CREATE_INFO: c_int = 39;
const S_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: c_int = 40;
const S_TYPE_COMMAND_BUFFER_BEGIN_INFO: c_int = 42;
const S_TYPE_MEMORY_BARRIER: c_int = 46;
const S_TYPE_SEMAPHORE_SIGNAL_INFO: c_int = 1_000_207_005;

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
struct BeginInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
    inheritance: *const c_void,
}

#[repr(C)]
struct FenceInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
}

#[repr(C)]
struct EventInfo {
    s_type: c_int,
    p_next: *const c_void,
    flags: u32,
}

#[repr(C)]
struct MemoryBarrier {
    s_type: c_int,
    p_next: *const c_void,
    src_access: u32,
    dst_access: u32,
}

#[repr(C)]
struct SubmitInfo {
    s_type: c_int,
    p_next: *const c_void,
    wait_count: u32,
    waits: *const u64,
    stages: *const u32,
    cmd_count: u32,
    cmds: *const *mut c_void,
    sig_count: u32,
    sigs: *const u64,
}

#[repr(C)]
struct SemaphoreSignalInfo {
    s_type: c_int,
    p_next: *const c_void,
    semaphore: u64,
    value: u64,
}

const _: () = {
    assert!(size_of::<CommandPoolInfo>() == 24);
    assert!(size_of::<CommandBufferInfo>() == 32);
    assert!(size_of::<BeginInfo>() == 32);
    assert!(size_of::<FenceInfo>() == 24);
    assert!(size_of::<EventInfo>() == 24);
    assert!(size_of::<MemoryBarrier>() == 24);
    assert!(size_of::<SubmitInfo>() == 72);
    assert!(size_of::<SemaphoreSignalInfo>() == 32);
};

unsafe extern "C" {
    fn vka_fp_host(who: *const c_char) -> u64;
    safe fn vka_perf_thread(nice: c_int);
    safe fn vka_dev_tl_host() -> c_int;
}

unsafe fn lookup<F: Copy>(name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: `vka_fn` returns the current Vulkan dispatch slot matching `name`, or null.
    unsafe {
        let p = vka_fn(name.as_ptr());
        (!p.is_null()).then(|| core::mem::transmute_copy(&p))
    }
}

struct TlsState {
    ring: PnVkbTlsigRing,
    free: Vec<u64>,
}

// SAFETY: `PnVkbTlsigRing` holds opaque Vulkan handles passed across the queue/signal threads.
unsafe impl Send for TlsState {}

impl TlsState {
    const fn new() -> Self {
        Self {
            ring: PnVkbTlsigRing {
                e: [PnVkbTlsigEnt {
                    sem: null_mut(),
                    v: 0,
                    fence: null_mut(),
                }; crate::tlsig::PN_VKB_TLSIG_N],
                head: 0,
                tail: 0,
                seen: [crate::tlsig::PnVkbTlsigSeen {
                    sem: null_mut(),
                    last: 0,
                }; crate::tlsig::PN_VKB_TLSIG_SEMS],
                nseen: 0,
            },
            free: Vec::new(),
        }
    }
}

static TLS: Mutex<TlsState> = Mutex::new(TlsState::new());
static TLS_CV: Condvar = Condvar::new();
static TLS_FREE_CV: Condvar = Condvar::new();

fn log_once(counter: &AtomicI32, msg: impl FnOnce() -> String) {
    if counter.fetch_add(1, Relaxed) == 0 {
        red!("{}", msg());
    }
}

/// Probes whether a zero-timeout `vkGetFenceStatus` blocks on the GPU (`1` = yes, `0` = no).
///
/// # Safety
///
/// `out_ms` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_tl_zero_query_waits(out_ms: *mut f64) -> c_int {
    if !out_ms.is_null() {
        // SAFETY: caller guarantees null or writable.
        unsafe { *out_ms = 0.0 };
    }
    type CreateEvent = unsafe extern "C" fn(*mut c_void, *const EventInfo, *const c_void, *mut u64) -> c_int;
    type DestroyHandle = unsafe extern "C" fn(*mut c_void, u64, *const c_void);
    type SetEvent = unsafe extern "C" fn(*mut c_void, u64) -> c_int;
    type CmdWaitEvents = unsafe extern "C" fn(
        *mut c_void,
        u32,
        *const u64,
        u32,
        u32,
        u32,
        *const MemoryBarrier,
        u32,
        *const c_void,
        u32,
        *const c_void,
    );
    type GetFenceStatus = unsafe extern "C" fn(*mut c_void, u64) -> c_int;
    type CreatePool = unsafe extern "C" fn(*mut c_void, *const CommandPoolInfo, *const c_void, *mut u64) -> c_int;
    type AllocCbs = unsafe extern "C" fn(*mut c_void, *const CommandBufferInfo, *mut *mut c_void) -> c_int;
    type CreateFence = unsafe extern "C" fn(*mut c_void, *const FenceInfo, *const c_void, *mut u64) -> c_int;
    type BeginCb = unsafe extern "C" fn(*mut c_void, *const BeginInfo) -> c_int;
    type EndCb = unsafe extern "C" fn(*mut c_void) -> c_int;
    type QueueSubmit = unsafe extern "C" fn(*mut c_void, u32, *const SubmitInfo, u64) -> c_int;
    type WaitFences = unsafe extern "C" fn(*mut c_void, u32, *const u64, u32, u64) -> c_int;
    type QueueWaitIdle = unsafe extern "C" fn(*mut c_void) -> c_int;

    // SAFETY: Vulkan dispatch lookup by exact entry-point names.
    let (
        Some(create_ev),
        Some(destroy_ev),
        Some(set_ev),
        Some(cmd_wait_ev),
        Some(get_fence_status),
        Some(destroy_pool),
    ) = (unsafe {
        (
            lookup::<CreateEvent>(c"vkCreateEvent"),
            lookup::<DestroyHandle>(c"vkDestroyEvent"),
            lookup::<SetEvent>(c"vkSetEvent"),
            lookup::<CmdWaitEvents>(c"vkCmdWaitEvents"),
            lookup::<GetFenceStatus>(c"vkGetFenceStatus"),
            lookup::<DestroyHandle>(c"vkDestroyCommandPool"),
        )
    })
    else {
        return 0;
    };
    let (
        Some(create_pool),
        Some(alloc_cbs),
        Some(create_fence),
        Some(destroy_fence),
        Some(begin_cb),
        Some(end_cb),
        Some(queue_submit),
        Some(wait_fences),
        Some(queue_idle),
    ) = (unsafe {
        (
            lookup::<CreatePool>(c"vkCreateCommandPool"),
            lookup::<AllocCbs>(c"vkAllocateCommandBuffers"),
            lookup::<CreateFence>(c"vkCreateFence"),
            lookup::<DestroyHandle>(c"vkDestroyFence"),
            lookup::<BeginCb>(c"vkBeginCommandBuffer"),
            lookup::<EndCb>(c"vkEndCommandBuffer"),
            lookup::<QueueSubmit>(c"vkQueueSubmit"),
            lookup::<WaitFences>(c"vkWaitForFences"),
            lookup::<QueueWaitIdle>(c"vkQueueWaitIdle"),
        )
    })
    else {
        return 0;
    };

    let dev = vka_replay_device();
    let mut pool = 0u64;
    let mut ev = 0u64;
    let mut fence = 0u64;
    let mut cb: *mut c_void = null_mut();
    let mut res = 0;

    let pi = CommandPoolInfo {
        s_type: S_TYPE_COMMAND_POOL_CREATE_INFO,
        p_next: null(),
        flags: VK_COMMAND_POOL_CREATE_TRANSIENT_BIT,
        queue_family_index: dev.family,
    };
    let ei = EventInfo {
        s_type: S_TYPE_EVENT_CREATE_INFO,
        p_next: null(),
        flags: 0,
    };
    let fi = FenceInfo {
        s_type: S_TYPE_FENCE_CREATE_INFO,
        p_next: null(),
        flags: 0,
    };
    let bi = BeginInfo {
        s_type: S_TYPE_COMMAND_BUFFER_BEGIN_INFO,
        p_next: null(),
        flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
        inheritance: null(),
    };
    let mb = MemoryBarrier {
        s_type: S_TYPE_MEMORY_BARRIER,
        p_next: null(),
        src_access: VK_ACCESS_HOST_WRITE_BIT,
        dst_access: VK_ACCESS_MEMORY_READ_BIT,
    };

    // SAFETY: local handles destroyed on exit; `dev.queue_lock` guards `vkQueueSubmit`.
    unsafe {
        if create_pool(dev.device, &pi, null(), &mut pool) != VK_SUCCESS {
            pool = 0;
        } else {
            let ai = CommandBufferInfo {
                s_type: S_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
                p_next: null(),
                command_pool: pool,
                level: 0,
                command_buffer_count: 1,
            };
            if alloc_cbs(dev.device, &ai, &mut cb) == VK_SUCCESS
                && create_ev(dev.device, &ei, null(), &mut ev) == VK_SUCCESS
                && create_fence(dev.device, &fi, null(), &mut fence) == VK_SUCCESS
                && begin_cb(cb, &bi) == VK_SUCCESS
            {
                cmd_wait_ev(
                    cb,
                    1,
                    &ev,
                    VK_PIPELINE_STAGE_HOST_BIT,
                    VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                    1,
                    &mb,
                    0,
                    null(),
                    0,
                    null(),
                );
                if end_cb(cb) == VK_SUCCESS {
                    let si = SubmitInfo {
                        s_type: S_TYPE_SUBMIT_INFO,
                        p_next: null(),
                        wait_count: 0,
                        waits: null(),
                        stages: null(),
                        cmd_count: 1,
                        cmds: &cb,
                        sig_count: 0,
                        sigs: null(),
                    };
                    let qmu = dev.queue_lock.cast::<libc::pthread_mutex_t>();
                    libc::pthread_mutex_lock(qmu);
                    let r = queue_submit(dev.queue, 1, &si, fence);
                    libc::pthread_mutex_unlock(qmu);
                    if r == VK_SUCCESS {
                        let dev_addr = dev.device.addr();
                        let join = std::thread::Builder::new().spawn(move || {
                            std::thread::sleep(Duration::from_millis(20));
                            // SAFETY: `dev_addr` and `ev` remain valid until `handle.join()` below.
                            unsafe { set_ev(core::ptr::with_exposed_provenance_mut(dev_addr), ev) };
                        });
                        match join {
                            Ok(handle) => {
                                let t0 = Instant::now();
                                let sr = get_fence_status(dev.device, fence);
                                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                                if !out_ms.is_null() {
                                    *out_ms = ms;
                                }
                                let _ = handle.join();
                                if wait_fences(dev.device, 1, &fence, 1, 2_000_000_000)
                                    != VK_SUCCESS
                                {
                                    red!("timeline probe: its submission did not finish in 2 s");
                                    queue_idle(dev.queue);
                                }
                                res = i32::from(tl_probe_is_slow(sr, ms));
                            }
                            Err(_) => {
                                set_ev(dev.device, ev);
                                let _ = wait_fences(dev.device, 1, &fence, 1, 2_000_000_000);
                            }
                        }
                    }
                }
            }
        }
        if fence != 0 {
            destroy_fence(dev.device, fence, null());
        }
        if ev != 0 {
            destroy_ev(dev.device, ev, null());
        }
        if pool != 0 {
            destroy_pool(dev.device, pool, null());
        }
    }
    res
}

fn tls_main() {
    type WaitFences = unsafe extern "C" fn(*mut c_void, u32, *const u64, u32, u64) -> c_int;
    type ResetFences = unsafe extern "C" fn(*mut c_void, u32, *const u64) -> c_int;
    type SignalSem = unsafe extern "C" fn(*mut c_void, *const SemaphoreSignalInfo) -> c_int;
    type DestroyFence = unsafe extern "C" fn(*mut c_void, u64, *const c_void);

    // SAFETY: thread name is static NUL-terminated.
    unsafe { vka_fp_host(c"vk-tlsig".as_ptr()) };
    vka_perf_thread(-8);

    static WAIT_ERR: AtomicI32 = AtomicI32::new(0);
    static SIG_ERR: AtomicI32 = AtomicI32::new(0);

    loop {
        let e = {
            let mut st = lock(&TLS);
            let mut out = PnVkbTlsigEnt::default();
            loop {
                // SAFETY: `st.ring` is uniquely held under `TLS`.
                if unsafe { pn_vkb_tlsig_pop(&mut st.ring, &mut out) } != 0 {
                    break out;
                }
                st = TLS_CV.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let dev = vka_replay_device();
        let fence = e.fence.addr() as u64;
        // SAFETY: dispatch lookup after device creation.
        let Some(wait_fences) = (unsafe { lookup::<WaitFences>(c"vkWaitForFences") }) else {
            continue;
        };
        let mut r;
        loop {
            // SAFETY: `fence` belongs to `dev.device`.
            r = unsafe { wait_fences(dev.device, 1, &fence, 1, 500_000_000) };
            if r != VK_TIMEOUT || vka_hung() != 0 {
                break;
            }
        }
        if r != VK_SUCCESS {
            if r != VK_TIMEOUT {
                log_once(&WAIT_ERR, || {
                    format!(
                        "timeline signal thread: vkWaitForFences {r}: the value is not signalled"
                    )
                });
            }
            continue;
        }
        let go = {
            let mut st = lock(&TLS);
            // SAFETY: `st.ring` is uniquely held under `TLS`.
            unsafe { pn_vkb_tlsig_take(&mut st.ring, e.sem, e.v) != 0 }
        };
        if go && host_signal_allowed(vka_hung() != 0) {
            // SAFETY: dispatch lookup after device creation.
            if let Some(signal_sem) = unsafe { lookup::<SignalSem>(c"vkSignalSemaphore") } {
                let si = SemaphoreSignalInfo {
                    s_type: S_TYPE_SEMAPHORE_SIGNAL_INFO,
                    p_next: null(),
                    semaphore: e.sem.addr() as u64,
                    value: e.v,
                };
                // SAFETY: valid device and timeline semaphore handle.
                let sr = unsafe { signal_sem(dev.device, &si) };
                if sr != VK_SUCCESS {
                    log_once(&SIG_ERR, || {
                        format!(
                            "timeline signal thread: vkSignalSemaphore of {}: {sr}",
                            e.v
                        )
                    });
                }
            }
        }
        // SAFETY: dispatch lookup after device creation.
        if let Some(reset_fences) = unsafe { lookup::<ResetFences>(c"vkResetFences") } {
            // SAFETY: `fence` is signalled and not in flight.
            unsafe { reset_fences(dev.device, 1, &fence) };
        }
        let destroy = {
            let mut st = lock(&TLS);
            let recycled = tls_free_push(&mut st.free, fence);
            TLS_FREE_CV.notify_all();
            !recycled
        };
        if destroy {
            // SAFETY: dispatch lookup after device creation.
            if let Some(destroy_fence) = unsafe { lookup::<DestroyFence>(c"vkDestroyFence") } {
                // SAFETY: `fence` is idle and dropped from the pool.
                unsafe { destroy_fence(dev.device, fence, null()) };
            }
        }
    }
}

/// Starts the background `vk-tlsig` thread (`1` = started, `0` = failed).
#[unsafe(no_mangle)]
pub extern "C" fn vka_tls_start() -> c_int {
    match std::thread::Builder::new()
        .name("vk-tlsig".to_owned())
        .spawn(tls_main)
    {
        Ok(_) => 1,
        Err(_) => 0,
    }
}

/// Returns a reset fence for a host-signalled timeline submission (waits if the ring is full).
#[unsafe(no_mangle)]
pub extern "C" fn vka_tls_fence() -> *mut c_void {
    type CreateFence = unsafe extern "C" fn(*mut c_void, *const FenceInfo, *const c_void, *mut u64) -> c_int;
    static FENCE_ERR: AtomicI32 = AtomicI32::new(0);

    let reused = {
        let mut st = lock(&TLS);
        loop {
            // SAFETY: `st.ring` is uniquely held under `TLS`.
            if unsafe { pn_vkb_tlsig_full(&st.ring) } == 0 {
                break st.free.pop().unwrap_or(0);
            }
            st = TLS_FREE_CV.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    };
    if reused != 0 {
        return core::ptr::with_exposed_provenance_mut(reused as usize);
    }
    let dev = vka_replay_device();
    // SAFETY: dispatch lookup after device creation.
    let Some(create_fence) = (unsafe { lookup::<CreateFence>(c"vkCreateFence") }) else {
        return null_mut();
    };
    let fi = FenceInfo {
        s_type: S_TYPE_FENCE_CREATE_INFO,
        p_next: null(),
        flags: 0,
    };
    let mut fence = 0u64;
    // SAFETY: valid device handle.
    if unsafe { create_fence(dev.device, &fi, null(), &mut fence) } != VK_SUCCESS {
        log_once(&FENCE_ERR, || {
            "timeline signal fence not made: the GPU signals that value".to_owned()
        });
        return null_mut();
    }
    core::ptr::with_exposed_provenance_mut(fence as usize)
}

/// Enqueues `(sem, v, fence)` after `vkQueueSubmit` (called under `V.qmu`).
#[unsafe(no_mangle)]
pub extern "C" fn vka_tls_queued(sem: *mut c_void, v: u64, fence: *mut c_void, res: c_int) {
    let mut st = lock(&TLS);
    // SAFETY: `st.ring` is uniquely held under `TLS`.
    if res == VK_SUCCESS && unsafe { pn_vkb_tlsig_push(&mut st.ring, sem, v, fence) } != 0 {
        TLS_CV.notify_one();
    } else {
        tls_free_push(&mut st.free, fence.addr() as u64);
    }
}

/// Signals `v` on timeline semaphore `sem` from the host, skipping on a lost device or when a
/// higher value was already recorded.
#[unsafe(no_mangle)]
pub extern "C" fn vka_host_signal(sem: *mut c_void, v: u64) -> c_int {
    if !host_signal_allowed(vka_hung() != 0) {
        return VK_ERROR_DEVICE_LOST;
    }
    if vka_dev_tl_host() != 0 {
        let mut st = lock(&TLS);
        // SAFETY: `st.ring` is uniquely held under `TLS`.
        if unsafe { pn_vkb_tlsig_take(&mut st.ring, sem, v) } == 0 {
            return VK_SUCCESS;
        }
    }
    type SignalSem = unsafe extern "C" fn(*mut c_void, *const SemaphoreSignalInfo) -> c_int;
    // SAFETY: dispatch lookup after device creation.
    let Some(signal_sem) = (unsafe { lookup::<SignalSem>(c"vkSignalSemaphore") }) else {
        return VK_ERROR_DEVICE_LOST;
    };
    let dev = vka_replay_device();
    let si = SemaphoreSignalInfo {
        s_type: S_TYPE_SEMAPHORE_SIGNAL_INFO,
        p_next: null(),
        semaphore: sem.addr() as u64,
        value: v,
    };
    // SAFETY: valid device and timeline semaphore handle.
    unsafe { signal_sem(dev.device, &si) }
}
