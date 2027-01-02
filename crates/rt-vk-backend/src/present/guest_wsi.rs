// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! The guest owns Vulkan handles. The present thread holds the window mutex
//! while invalidating a generation and draining calls already in the driver.

use core::ffi::{c_char, c_void};
use std::sync::Mutex;

const VK_SUCCESS: i32 = 0;
const VK_NOT_READY: i32 = 1;
const VK_INCOMPLETE: i32 = 5;
const VK_SUBOPTIMAL_KHR: i32 = 1_000_001_003;
const VK_ERROR_OUT_OF_HOST_MEMORY: i32 = -1;
const VK_ERROR_SURFACE_LOST_KHR: i32 = -1_000_000_000;
const VK_ERROR_OUT_OF_DATE_KHR: i32 = -1_000_001_004;
const VK_STRUCTURE_TYPE_VI_SURFACE_CREATE_INFO_NN: u32 = 1_000_062_000;
const VK_QUEUE_GRAPHICS_BIT: u32 = 0x1;
const VK_QUEUE_COMPUTE_BIT: u32 = 0x2;
const VK_QUEUE_TRANSFER_BIT: u32 = 0x4;
const VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER: u32 = 45;
const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 1;
const VK_REMAINING_ARRAY_LAYERS: u32 = u32::MAX;
const VK_QUEUE_FAMILY_IGNORED: u32 = u32::MAX;
const VK_IMAGE_LAYOUT_UNDEFINED: i32 = 0;
const VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL: i32 = 6;
const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: i32 = 7;
const VK_IMAGE_LAYOUT_PRESENT_SRC_KHR: i32 = 1_000_001_002;
const VK_ACCESS_TRANSFER_READ_BIT: u32 = 0x800;
const VK_ACCESS_TRANSFER_WRITE_BIT: u32 = 0x1000;
const VK_PIPELINE_STAGE_TRANSFER_BIT: u32 = 0x1000;
const VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT: u32 = 0x2000;
const VK_PIPELINE_STAGE_ALL_COMMANDS_BIT: u32 = 0x10000;
const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 1;
const GUEST_SWAP_MAX_IMAGES: u32 = 8;
const GUEST_MIN_IMAGE_CAP: u32 = 3;
const GUEST_FT_WIN: usize = 4096;
const GUEST_FT_BINS: usize = 1000;
const GUEST_FT_REPORT_NS: u64 = 30_000_000_000;
const GUEST_WAIT_SLICE_NS: u64 = 16_000_000;
const VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR: u32 = 1;
const VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR: u32 = 8;

/// Computes the next bounded wait slice (at most 16 ms) remaining before `start + timeout`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_wait_slice(start: u64, timeout: u64, now: u64) -> u64 {
    let spent = now.saturating_sub(start);
    if spent >= timeout {
        return 0;
    }
    (timeout - spent).min(GUEST_WAIT_SLICE_NS)
}

/// Adjusts swapchain transform, composite alpha, and minimum image count against Android surface caps.
///
/// # Safety
///
/// `pre_transform`, `comp_alpha`, `min_image_count`, and `least` must be valid for reads and writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_swapchain_caps_adjust(
    cur_transform: u32,
    sup_transforms: u32,
    sup_alpha: u32,
    min_count: u32,
    asked: u32,
    pre_transform: *mut u32,
    comp_alpha: *mut u32,
    min_image_count: *mut u32,
    least: *mut u32,
) {
    if pre_transform.is_null()
        || comp_alpha.is_null()
        || min_image_count.is_null()
        || least.is_null()
    {
        return;
    }
    // SAFETY: per contract.
    unsafe {
        if (sup_transforms & *pre_transform) == 0 {
            *pre_transform = cur_transform;
        }
        if (sup_alpha & *comp_alpha) == 0 {
            *comp_alpha = if (sup_alpha & VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR) != 0 {
                VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR
            } else {
                VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR
            };
        }
        if min_count > asked {
            *least = min_count;
            if *min_image_count < min_count {
                *min_image_count = min_count;
            }
        }
    }
}

/// Computes a reduced `minImageCount` when Android returned more swapchain images than the guest asked for.
/// Returns `0` when retrying should stop (`got_n <= asked` or `cur_min <= least`).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_swapchain_retry_min(
    cur_min: u32,
    got_n: u32,
    asked: u32,
    least: u32,
) -> u32 {
    if got_n <= asked || cur_min <= least {
        return 0;
    }
    let extra = got_n - asked;
    if cur_min > extra { cur_min - extra } else { 1 }
}

/// Formats the `guest vkCreateInstance` API version diagnostic line into `out` (NUL-terminated).
///
/// # Safety
///
/// `out` must be null or writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_instance_log(
    result: i32,
    guest_api: u32,
    inst_api: u32,
    out: *mut c_char,
    cap: usize,
) {
    if out.is_null() || cap == 0 {
        return;
    }
    let line = format!(
        "guest vkCreateInstance: {result} (guest api {}.{}, instance api {}.{})",
        (guest_api >> 22) & 0x7f,
        (guest_api >> 12) & 0x3ff,
        (inst_api >> 22) & 0x7f,
        (inst_api >> 12) & 0x3ff,
    );
    let bytes = line.as_bytes();
    let keep = bytes.len().min(cap - 1);
    // SAFETY: per contract.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), out, keep);
        out.add(keep).write(0);
    }
}

/// C-ABI layout matching `VkMemoryType`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PnVkbMemType {
    pub property_flags: u32,
    pub heap_index: u32,
}

const _: () = assert!(size_of::<PnVkbMemType>() == 8);

/// Selects a memory type matching `type_bits`, preferring `VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT`.
/// Returns `u32::MAX` when no bit in `type_bits` is set.
///
/// # Safety
///
/// `types` must be null (when `count == 0`) or readable for `count` items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_pick_mem_type(
    type_bits: u32,
    types: *const PnVkbMemType,
    count: u32,
) -> u32 {
    if !types.is_null() {
        let n = count.min(32);
        // SAFETY: per contract.
        unsafe {
            for t in 0..n {
                if ((type_bits >> t) & 1) != 0
                    && ((*types.add(t as usize)).property_flags
                        & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)
                        != 0
                {
                    return t;
                }
            }
        }
    }
    for t in 0..32u32 {
        if ((type_bits >> t) & 1) != 0 {
            return t;
        }
    }
    u32::MAX
}

/// Implements the `vkGetSwapchainImagesKHR` count query and image handle copy.
/// Each image handle is 8 bytes (`sizeof(VkImage)` on 64-bit Vulkan).
///
/// # Safety
///
/// `count` must be writable; `src` must be readable for `have` 8-byte handles;
/// `dst` must be null or writable for `*count` 8-byte handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_copy_images(
    dst: *mut c_void,
    src: *const c_void,
    have: u32,
    count: *mut u32,
) -> i32 {
    if count.is_null() {
        return VK_ERROR_SURFACE_LOST_KHR;
    }
    // SAFETY: per contract.
    unsafe {
        if dst.is_null() {
            *count = have;
            return VK_SUCCESS;
        }
        let k = (*count).min(have);
        if k > 0 && !src.is_null() {
            core::ptr::copy_nonoverlapping(src.cast::<u64>(), dst.cast::<u64>(), k as usize);
        }
        *count = k;
        if k < have { VK_INCOMPLETE } else { VK_SUCCESS }
    }
}

struct GuestFrameTimes {
    last: u64,
    win_t0: u64,
    win: Vec<f32>,
    hist: [u32; GUEST_FT_BINS + 1],
    total: u64,
    run_max: f32,
}

impl GuestFrameTimes {
    const fn new() -> Self {
        Self {
            last: 0,
            win_t0: 0,
            win: Vec::new(),
            hist: [0; GUEST_FT_BINS + 1],
            total: 0,
            run_max: 0.0,
        }
    }

    fn record(&mut self, t: u64) -> Option<String> {
        if self.last != 0 && t > self.last {
            let ms = ((t - self.last) as f64 / 1e6) as f32;
            if self.win.len() < GUEST_FT_WIN {
                self.win.push(ms);
            }
            let b = (ms * 4.0) as usize;
            self.hist[b.min(GUEST_FT_BINS)] += 1;
            self.total += 1;
            if ms > self.run_max {
                self.run_max = ms;
            }
        }
        self.last = t;
        if self.win_t0 == 0 {
            self.win_t0 = t;
        }
        if t.saturating_sub(self.win_t0) < GUEST_FT_REPORT_NS || self.win.is_empty() {
            return None;
        }
        self.win.sort_by(f32::total_cmp);
        let nwin = self.win.len();
        let at50 = self.total / 2;
        let at95 = self.total * 95 / 100;
        let (mut c, mut r50, mut r95, mut got50) = (0u64, 0.0f32, 0.0f32, false);
        for (b, &cnt) in self.hist.iter().enumerate() {
            c += u64::from(cnt);
            if !got50 && c > at50 {
                r50 = (b as f32 + 0.5) / 4.0;
                got50 = true;
            }
            if c > at95 {
                r95 = (b as f32 + 0.5) / 4.0;
                break;
            }
        }
        let line = format!(
            "guest frame times: last {:.0} s p50 {:.2} / p95 {:.2} / max {:.2} ms ({} frames); run p50 {:.2} / p95 {:.2} / max {:.2} ms ({} frames)",
            (t - self.win_t0) as f64 / 1e9,
            self.win[nwin / 2],
            self.win[nwin * 95 / 100],
            self.win[nwin - 1],
            nwin,
            r50,
            r95,
            self.run_max,
            self.total
        );
        self.win_t0 = t;
        self.win.clear();
        Some(line)
    }
}

static GUEST_FT: Mutex<GuestFrameTimes> = Mutex::new(GuestFrameTimes::new());

/// Records a guest present timestamp (ns). When a 30-second window completes, formats the
/// summary line into `out` (NUL-terminated) and returns `true`.
///
/// # Safety
///
/// `out` must be null or writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_frame_time(t: u64, out: *mut c_char, cap: usize) -> bool {
    let Some(line) = GUEST_FT.lock().unwrap_or_else(|e| e.into_inner()).record(t) else {
        return false;
    };
    if !out.is_null() && cap > 0 {
        let bytes = line.as_bytes();
        let keep = bytes.len().min(cap - 1);
        // SAFETY: per contract.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), out, keep);
            out.add(keep).write(0);
        }
    }
    true
}

#[repr(C)]
#[derive(Default)]
pub struct PnVkbGuestWindow {
    pub epoch: u64,
    pub users: u32,
    pub available: bool,
}

/// Reject new calls before waiting for the old window's users.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_window_invalidate(window: &mut PnVkbGuestWindow) {
    window.available = false;
    window.epoch = window.epoch.wrapping_add(1);
}

/// Validates `VkViSurfaceCreateInfoNN` fields before allocating a host `GSurf`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_vi_surface_valid(
    s_type: u32,
    window: u64,
    flags: u32,
    p_next: *const c_void,
) -> bool {
    s_type == VK_STRUCTURE_TYPE_VI_SURFACE_CREATE_INFO_NN
        && window != 0
        && flags == 0
        && p_next.is_null()
}

/// Validates guest swapchain creation preconditions (`has_surface` and image count in `1..=8`).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_swapchain_valid(has_surface: bool, min_image_count: u32) -> i32 {
    if !has_surface {
        return VK_ERROR_SURFACE_LOST_KHR;
    }
    if min_image_count == 0 || min_image_count > GUEST_SWAP_MAX_IMAGES {
        return VK_ERROR_OUT_OF_HOST_MEMORY;
    }
    VK_SUCCESS
}

/// Caps the advertised `minImageCount` to 3 so guests sizing per-frame arrays for Android 13 do
/// not index past them on Android 15+ surfaces reporting a minimum of 4 (Qualcomm and Turnip).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_cap_min_images(min_image_count: u32) -> u32 {
    min_image_count.min(GUEST_MIN_IMAGE_CAP)
}

/// Translates `vkAcquireNextImageKHR` results for the proxy swapchain.
///
/// Sets `*out_drop = true` and returns `VK_NOT_READY` on `OUT_OF_DATE` / `SURFACE_LOST`, and maps
/// `SUBOPTIMAL` to `VK_SUCCESS`.
///
/// # Safety
///
/// `out_drop` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_acquire_result(result: i32, out_drop: *mut bool) -> i32 {
    let drop_real = result == VK_ERROR_OUT_OF_DATE_KHR || result == VK_ERROR_SURFACE_LOST_KHR;
    if !out_drop.is_null() {
        // SAFETY: per contract.
        unsafe { *out_drop = drop_real };
    }
    if drop_real {
        VK_NOT_READY
    } else if result == VK_SUBOPTIMAL_KHR {
        VK_SUCCESS
    } else {
        result
    }
}

/// Translates `vkQueuePresentKHR` results for the proxy swapchain.
///
/// Reports `SUBOPTIMAL` as `VK_SUCCESS` (Switch VI has no suboptimal state; returning it made
/// Hades tear down live command pools and crash Turnip). Flags `out_drop` on `OUT_OF_DATE` or
/// `SURFACE_LOST` and still returns `VK_SUCCESS` so the next acquire recreates the swapchain.
///
/// # Safety
///
/// `out_drop` and `out_subopt` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_present_result(
    result: i32,
    out_drop: *mut bool,
    out_subopt: *mut bool,
) -> i32 {
    let drop_real = result == VK_ERROR_OUT_OF_DATE_KHR || result == VK_ERROR_SURFACE_LOST_KHR;
    let subopt = result == VK_SUBOPTIMAL_KHR;
    if !out_drop.is_null() {
        // SAFETY: per contract.
        unsafe { *out_drop = drop_real };
    }
    if !out_subopt.is_null() {
        // SAFETY: per contract.
        unsafe { *out_subopt = subopt };
    }
    if subopt || drop_real {
        VK_SUCCESS
    } else {
        result
    }
}

/// Computes the byte size needed for `(wait_count + 1)` semaphore handles and stage masks, or `0`
/// on overflow.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_present_waits_bytes(wait_count: u32) -> usize {
    let Some(total) = wait_count.checked_add(1).map(|v| v as usize) else {
        return 0;
    };
    let elem = core::mem::size_of::<u64>() + core::mem::size_of::<u32>();
    total.checked_mul(elem).unwrap_or(0)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ImageSubresourceRange {
    aspect_mask: u32,
    base_mip_level: u32,
    level_count: u32,
    base_array_layer: u32,
    layer_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ImageMemoryBarrier {
    s_type: u32,
    p_next: *const c_void,
    src_access_mask: u32,
    dst_access_mask: u32,
    old_layout: i32,
    new_layout: i32,
    src_queue_family_index: u32,
    dst_queue_family_index: u32,
    image: u64,
    subresource_range: ImageSubresourceRange,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ImageSubresourceLayers {
    aspect_mask: u32,
    mip_level: u32,
    base_array_layer: u32,
    layer_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GuestImageCopy {
    src_subresource: ImageSubresourceLayers,
    src_offset: [i32; 3],
    dst_subresource: ImageSubresourceLayers,
    dst_offset: [i32; 3],
    extent: [u32; 3],
}

const _: () = {
    assert!(core::mem::size_of::<ImageMemoryBarrier>() == 72);
    assert!(core::mem::size_of::<GuestImageCopy>() == 68);
};

type CmdPipelineBarrierFn = unsafe extern "C" fn(
    *mut c_void,
    u32,
    u32,
    u32,
    u32,
    *const c_void,
    u32,
    *const c_void,
    u32,
    *const c_void,
);

#[allow(clippy::too_many_arguments)]
fn emit_img_barrier(
    cb: *mut c_void,
    img: u64,
    from: i32,
    to: i32,
    src_access: u32,
    dst_access: u32,
    src_stage: u32,
    dst_stage: u32,
    cmd_barrier: CmdPipelineBarrierFn,
) {
    let b = ImageMemoryBarrier {
        s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
        p_next: core::ptr::null(),
        src_access_mask: src_access,
        dst_access_mask: dst_access,
        old_layout: from,
        new_layout: to,
        src_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
        dst_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
        image: img,
        subresource_range: ImageSubresourceRange {
            aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: VK_REMAINING_ARRAY_LAYERS,
        },
    };
    // SAFETY: `b` matches `VkImageMemoryBarrier` layout and lives for the call.
    unsafe {
        cmd_barrier(
            cb,
            src_stage,
            dst_stage,
            0,
            0,
            core::ptr::null(),
            0,
            core::ptr::null(),
            1,
            (&raw const b).cast(),
        );
    }
}

/// Records the four layout transitions and full-extent color copy from the guest proxy image to
/// the real Android swapchain image.
///
/// # Safety
///
/// `cb`, `cmd_barrier`, and `cmd_copy` must be valid Vulkan command buffer and driver callbacks.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_vkb_guest_record_proxy_copy(
    cb: *mut c_void,
    proxy_img: u64,
    real_img: u64,
    width: u32,
    height: u32,
    cmd_barrier: Option<
        unsafe extern "C" fn(
            *mut c_void,
            u32,
            u32,
            u32,
            u32,
            *const c_void,
            u32,
            *const c_void,
            u32,
            *const c_void,
        ),
    >,
    cmd_copy: Option<unsafe extern "C" fn(*mut c_void, u64, i32, u64, i32, u32, *const c_void)>,
) {
    let (Some(cmd_barrier), Some(cmd_copy)) = (cmd_barrier, cmd_copy) else {
        return;
    };
    emit_img_barrier(
        cb,
        proxy_img,
        VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
        0,
        VK_ACCESS_TRANSFER_READ_BIT,
        VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
        VK_PIPELINE_STAGE_TRANSFER_BIT,
        cmd_barrier,
    );
    emit_img_barrier(
        cb,
        real_img,
        VK_IMAGE_LAYOUT_UNDEFINED,
        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        0,
        VK_ACCESS_TRANSFER_WRITE_BIT,
        VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
        VK_PIPELINE_STAGE_TRANSFER_BIT,
        cmd_barrier,
    );
    let layer = ImageSubresourceLayers {
        aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
        mip_level: 0,
        base_array_layer: 0,
        layer_count: 1,
    };
    let copy = GuestImageCopy {
        src_subresource: layer,
        src_offset: [0; 3],
        dst_subresource: layer,
        dst_offset: [0; 3],
        extent: [width, height, 1],
    };
    // SAFETY: `copy` matches `VkImageCopy` layout and lives for the call.
    unsafe {
        cmd_copy(
            cb,
            proxy_img,
            VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            real_img,
            VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
            1,
            (&raw const copy).cast(),
        );
    }
    emit_img_barrier(
        cb,
        real_img,
        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        VK_ACCESS_TRANSFER_WRITE_BIT,
        0,
        VK_PIPELINE_STAGE_TRANSFER_BIT,
        VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
        cmd_barrier,
    );
    emit_img_barrier(
        cb,
        proxy_img,
        VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
        VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        0,
        0,
        VK_PIPELINE_STAGE_TRANSFER_BIT,
        VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
        cmd_barrier,
    );
}

/// Copies the guest's wait semaphores with `ALL_COMMANDS` dst stage and appends the host's own
/// acquire semaphore (if non-zero) with `TRANSFER` dst stage. Returns the total wait count.
///
/// # Safety
///
/// `out_waits` and `out_stages` must hold `n + usize::from(own_acq != 0)` elements; `src_waits`
/// must hold `n` elements when `n > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_fill_waits(
    src_waits: *const u64,
    n: u32,
    own_acq: u64,
    out_waits: *mut u64,
    out_stages: *mut u32,
) -> u32 {
    if out_waits.is_null() || out_stages.is_null() {
        return 0;
    }
    let count = n as usize;
    // SAFETY: per contract.
    unsafe {
        if count > 0 && !src_waits.is_null() {
            core::ptr::copy_nonoverlapping(src_waits, out_waits, count);
        }
        for i in 0..count {
            *out_stages.add(i) = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
        }
        if own_acq != 0 {
            *out_waits.add(count) = own_acq;
            *out_stages.add(count) = VK_PIPELINE_STAGE_TRANSFER_BIT;
            return n + 1;
        }
    }
    n
}

/// Registers `(q, family)` into parallel queue/family arrays if absent and within `cap`.
/// Returns the new entry count.
///
/// # Safety
///
/// `queues` and `families` must be writable for `cap` elements when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_queue_register(
    queues: *mut u64,
    families: *mut u32,
    count: u32,
    cap: u32,
    q: u64,
    family: u32,
) -> u32 {
    if queues.is_null() || families.is_null() || cap == 0 {
        return count;
    }
    let n = count.min(cap) as usize;
    // SAFETY: per contract.
    unsafe {
        for i in 0..n {
            if *queues.add(i) == q {
                return count.min(cap);
            }
        }
        if n < cap as usize {
            *queues.add(n) = q;
            *families.add(n) = family;
            return (n + 1) as u32;
        }
    }
    count.min(cap)
}

/// Selects the queue and family used to copy proxy swapchain images to the real Android swapchain.
///
/// Prefers `present_q` when its family supports graphics, compute, or transfer; otherwise falls
/// back to the first registered queue whose family supports `VK_QUEUE_GRAPHICS_BIT` (needed when
/// a game presents on a present-only family such as Turnip queue family 1).
///
/// # Safety
///
/// Pointer arguments must match their supplied counts and outputs must be writable.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pn_vkb_guest_pick_copy_queue(
    present_q: u64,
    queues: *const u64,
    families: *const u32,
    nq: u32,
    fam_flags: *const u32,
    nf: u32,
    out_q: *mut u64,
    out_fam: *mut u32,
) -> bool {
    if queues.is_null()
        || families.is_null()
        || fam_flags.is_null()
        || out_q.is_null()
        || out_fam.is_null()
    {
        return false;
    }
    let runs = VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT | VK_QUEUE_TRANSFER_BIT;
    // SAFETY: per contract.
    unsafe {
        let qs = core::slice::from_raw_parts(queues, nq as usize);
        let fams = core::slice::from_raw_parts(families, nq as usize);
        let flags = core::slice::from_raw_parts(fam_flags, nf as usize);
        for i in 0..qs.len() {
            let fam = fams[i] as usize;
            if qs[i] == present_q && fam < flags.len() && (flags[fam] & runs) != 0 {
                *out_q = qs[i];
                *out_fam = fams[i];
                return true;
            }
        }
        for i in 0..qs.len() {
            let fam = fams[i] as usize;
            if fam < flags.len() && (flags[fam] & VK_QUEUE_GRAPHICS_BIT) != 0 {
                *out_q = qs[i];
                *out_fam = fams[i];
                return true;
            }
        }
    }
    false
}

/// Formats the `guest vkResetCommandPool` diagnostic line into `out` (NUL-terminated).
///
/// # Safety
///
/// `out` must be null or writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_guest_reset_log_line(
    handle: u64,
    is_buffer: bool,
    out: *mut c_char,
    cap: usize,
) {
    if out.is_null() || cap == 0 {
        return;
    }
    let line = if is_buffer {
        format!("guest vkResetCommandPool: handle {handle:#x} is a command buffer: reset as one")
    } else {
        format!("guest vkResetCommandPool: unknown handle {handle:#x} ignored")
    };
    let bytes = line.as_bytes();
    let keep = bytes.len().min(cap - 1);
    // SAFETY: per contract.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), out, keep);
        out.add(keep).write(0);
    }
}

/// A successful entry is paired with a leave under the same window mutex.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_guest_window_enter(window: &mut PnVkbGuestWindow, epoch: u64) -> bool {
    if !window.available || epoch == 0 || epoch != window.epoch {
        return false;
    }
    window.users = window.users.wrapping_add(1);
    true
}

#[test]
fn replaced_window_rejects_old_surfaces_and_swapchains() {
    let mut w = PnVkbGuestWindow::default();
    pn_vkb_guest_window_invalidate(&mut w);
    w.available = true;
    let old = w.epoch;
    assert!(!pn_vkb_guest_window_enter(&mut w, 0));
    assert!(pn_vkb_guest_window_enter(&mut w, old));
    pn_vkb_guest_window_invalidate(&mut w);
    assert!(!pn_vkb_guest_window_enter(&mut w, old));
    assert_eq!(w.users, 1);
    w.users -= 1;
    let draining = w.epoch;
    assert!(!pn_vkb_guest_window_enter(&mut w, draining));
    pn_vkb_guest_window_invalidate(&mut w);
    w.available = true;
    assert!(!pn_vkb_guest_window_enter(&mut w, old));
    let current = w.epoch;
    assert!(pn_vkb_guest_window_enter(&mut w, current));
    assert_eq!(w.users, 1);
}

#[test]
fn pick_mem_type_prefers_device_local_then_any_bit() {
    let types = [
        PnVkbMemType {
            property_flags: 0,
            heap_index: 0,
        },
        PnVkbMemType {
            property_flags: VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT,
            heap_index: 0,
        },
        PnVkbMemType {
            property_flags: 0,
            heap_index: 1,
        },
    ];
    unsafe {
        assert_eq!(pn_vkb_guest_pick_mem_type(0b111, types.as_ptr(), 3), 1);
        assert_eq!(pn_vkb_guest_pick_mem_type(0b101, types.as_ptr(), 3), 0);
        assert_eq!(pn_vkb_guest_pick_mem_type(0b1000, types.as_ptr(), 3), 3);
        assert_eq!(pn_vkb_guest_pick_mem_type(0, types.as_ptr(), 3), u32::MAX);
    }
}

#[test]
fn copy_images_queries_copies_and_truncates() {
    let src = [10u64, 20, 30];
    let mut dst = [0u64; 3];
    let mut count = 0u32;
    unsafe {
        assert_eq!(
            pn_vkb_guest_copy_images(core::ptr::null_mut(), src.as_ptr().cast(), 3, &mut count),
            VK_SUCCESS
        );
        assert_eq!(count, 3);

        count = 2;
        assert_eq!(
            pn_vkb_guest_copy_images(dst.as_mut_ptr().cast(), src.as_ptr().cast(), 3, &mut count),
            VK_INCOMPLETE
        );
        assert_eq!(count, 2);
        assert_eq!(dst, [10, 20, 0]);

        count = 3;
        assert_eq!(
            pn_vkb_guest_copy_images(dst.as_mut_ptr().cast(), src.as_ptr().cast(), 3, &mut count),
            VK_SUCCESS
        );
        assert_eq!(dst, [10, 20, 30]);
    }
}

#[test]
fn frame_time_window_histogram_and_summary() {
    let mut st = GuestFrameTimes::new();
    let base = 1_000_000_000u64;
    assert!(st.record(base).is_none());
    // 19 frames of 16 ms + 1 frame of 300 ms (clamped into last bin 1000, >30s window).
    for i in 1..=19 {
        assert!(st.record(base + i * 16_000_000).is_none());
    }
    let last = base + 19 * 16_000_000 + 30_000_000_000;
    let line = st.record(last).expect("30s window emits summary");
    assert!(
        line.contains("last 30 s p50 16.00 / p95 30000.00 / max 30000.00 ms (20 frames);"),
        "unexpected line: {line}"
    );
    assert!(
        line.contains("run p50 16.12 / p95 250.12 / max 30000.00 ms (20 frames)"),
        "unexpected line: {line}"
    );
    assert!(st.win.is_empty());
}

#[test]
fn wait_slice_bounds_and_saturates() {
    assert_eq!(pn_vkb_guest_wait_slice(100, 0, 100), 0);
    assert_eq!(pn_vkb_guest_wait_slice(100, 50, 150), 0);
    assert_eq!(pn_vkb_guest_wait_slice(100, 50, 120), 30);
    assert_eq!(pn_vkb_guest_wait_slice(100, u64::MAX, 100), 16_000_000);
    // Clock moving backwards saturates spent to 0 safely.
    assert_eq!(pn_vkb_guest_wait_slice(200, 50, 100), 50);
}

#[test]
fn swapchain_caps_adjust_and_retry_min() {
    let (mut pre, mut alpha, mut min_img, mut least) = (0x4, 0x2, 2, 1);
    unsafe {
        pn_vkb_guest_swapchain_caps_adjust(
            0x1,
            0x3,
            VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR,
            4,
            3,
            &mut pre,
            &mut alpha,
            &mut min_img,
            &mut least,
        );
    }
    assert_eq!(
        (pre, alpha, min_img, least),
        (0x1, VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR, 4, 4)
    );

    let (mut pre2, mut alpha2, mut min_img2, mut least2) = (0x2, 0x4, 3, 1);
    unsafe {
        pn_vkb_guest_swapchain_caps_adjust(
            0x1,
            0x3,
            VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
            2,
            3,
            &mut pre2,
            &mut alpha2,
            &mut min_img2,
            &mut least2,
        );
    }
    assert_eq!(
        (pre2, alpha2, min_img2, least2),
        (0x2, VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR, 3, 1)
    );

    assert_eq!(pn_vkb_guest_swapchain_retry_min(3, 3, 3, 1), 0);
    assert_eq!(pn_vkb_guest_swapchain_retry_min(1, 4, 3, 1), 0);
    assert_eq!(pn_vkb_guest_swapchain_retry_min(3, 4, 3, 1), 2);
    assert_eq!(pn_vkb_guest_swapchain_retry_min(2, 6, 3, 1), 1);
}

#[test]
fn instance_log_formats_api_versions() {
    let mut buf = [0i8; 128];
    let api_10 = 1u32 << 22;
    let api_11 = (1u32 << 22) | (1u32 << 12);
    unsafe {
        pn_vkb_guest_instance_log(0, api_10, api_11, buf.as_mut_ptr(), buf.len());
        assert_eq!(
            core::ffi::CStr::from_ptr(buf.as_ptr()),
            c"guest vkCreateInstance: 0 (guest api 1.0, instance api 1.1)"
        );
    }
}

#[test]
fn vi_surface_and_swapchain_validation() {
    assert!(pn_vkb_guest_vi_surface_valid(
        VK_STRUCTURE_TYPE_VI_SURFACE_CREATE_INFO_NN,
        0x1234,
        0,
        core::ptr::null()
    ));
    assert!(!pn_vkb_guest_vi_surface_valid(
        0,
        0x1234,
        0,
        core::ptr::null()
    ));
    assert!(!pn_vkb_guest_vi_surface_valid(
        VK_STRUCTURE_TYPE_VI_SURFACE_CREATE_INFO_NN,
        0,
        0,
        core::ptr::null()
    ));
    assert!(!pn_vkb_guest_vi_surface_valid(
        VK_STRUCTURE_TYPE_VI_SURFACE_CREATE_INFO_NN,
        0x1234,
        1,
        core::ptr::null()
    ));
    assert!(!pn_vkb_guest_vi_surface_valid(
        VK_STRUCTURE_TYPE_VI_SURFACE_CREATE_INFO_NN,
        0x1234,
        0,
        std::ptr::dangling::<c_void>()
    ));

    assert_eq!(
        pn_vkb_guest_swapchain_valid(false, 3),
        VK_ERROR_SURFACE_LOST_KHR
    );
    assert_eq!(
        pn_vkb_guest_swapchain_valid(true, 0),
        VK_ERROR_OUT_OF_HOST_MEMORY
    );
    assert_eq!(
        pn_vkb_guest_swapchain_valid(true, 9),
        VK_ERROR_OUT_OF_HOST_MEMORY
    );
    assert_eq!(pn_vkb_guest_swapchain_valid(true, 3), VK_SUCCESS);
}

#[test]
fn cap_min_images_clamps_android15_to_three() {
    assert_eq!(pn_vkb_guest_cap_min_images(2), 2);
    assert_eq!(pn_vkb_guest_cap_min_images(3), 3);
    assert_eq!(pn_vkb_guest_cap_min_images(4), 3);
    assert_eq!(pn_vkb_guest_cap_min_images(6), 3);
}

#[test]
fn acquire_and_present_result_mapping() {
    let mut drop_real = false;
    let mut subopt = false;
    unsafe {
        assert_eq!(
            pn_vkb_guest_acquire_result(VK_SUBOPTIMAL_KHR, &mut drop_real),
            VK_SUCCESS
        );
        assert!(!drop_real);
        assert_eq!(
            pn_vkb_guest_acquire_result(VK_ERROR_OUT_OF_DATE_KHR, &mut drop_real),
            VK_NOT_READY
        );
        assert!(drop_real);
        assert_eq!(
            pn_vkb_guest_acquire_result(VK_ERROR_SURFACE_LOST_KHR, &mut drop_real),
            VK_NOT_READY
        );
        assert!(drop_real);
        assert_eq!(pn_vkb_guest_acquire_result(-4, &mut drop_real), -4);
        assert!(!drop_real);

        assert_eq!(
            pn_vkb_guest_present_result(VK_SUBOPTIMAL_KHR, &mut drop_real, &mut subopt),
            VK_SUCCESS
        );
        assert!(!drop_real && subopt);
        assert_eq!(
            pn_vkb_guest_present_result(VK_ERROR_OUT_OF_DATE_KHR, &mut drop_real, &mut subopt),
            VK_SUCCESS
        );
        assert!(drop_real && !subopt);
        assert_eq!(
            pn_vkb_guest_present_result(VK_ERROR_SURFACE_LOST_KHR, &mut drop_real, &mut subopt),
            VK_SUCCESS
        );
        assert!(drop_real && !subopt);
        assert_eq!(
            pn_vkb_guest_present_result(-4, &mut drop_real, &mut subopt),
            -4
        );
        assert!(!drop_real && !subopt);
    }
    assert_eq!(pn_vkb_guest_present_waits_bytes(u32::MAX), 0);
    assert_eq!(pn_vkb_guest_present_waits_bytes(17), 18 * 12);
}

#[test]
fn pick_copy_queue_falls_back_from_present_only_family() {
    let mut qs = [0u64; 4];
    let mut fams = [0u32; 4];
    let mut count = 0u32;
    unsafe {
        count = pn_vkb_guest_queue_register(qs.as_mut_ptr(), fams.as_mut_ptr(), count, 4, 0xA, 1);
        count = pn_vkb_guest_queue_register(qs.as_mut_ptr(), fams.as_mut_ptr(), count, 4, 0xA, 1);
        count = pn_vkb_guest_queue_register(qs.as_mut_ptr(), fams.as_mut_ptr(), count, 4, 0xB, 0);
        assert_eq!(count, 2);

        // Family 0 supports graphics; family 1 has no graphics/compute/transfer bits (Turnip family 1).
        let fam_flags = [VK_QUEUE_GRAPHICS_BIT, 0];
        let mut out_q = 0u64;
        let mut out_fam = 99u32;
        assert!(pn_vkb_guest_pick_copy_queue(
            0xA,
            qs.as_ptr(),
            fams.as_ptr(),
            count,
            fam_flags.as_ptr(),
            2,
            &mut out_q,
            &mut out_fam
        ));
        assert_eq!((out_q, out_fam), (0xB, 0));

        assert!(pn_vkb_guest_pick_copy_queue(
            0xB,
            qs.as_ptr(),
            fams.as_ptr(),
            count,
            fam_flags.as_ptr(),
            2,
            &mut out_q,
            &mut out_fam
        ));
        assert_eq!((out_q, out_fam), (0xB, 0));

        let none_flags = [0u32, 0u32];
        assert!(!pn_vkb_guest_pick_copy_queue(
            0xA,
            qs.as_ptr(),
            fams.as_ptr(),
            count,
            none_flags.as_ptr(),
            2,
            &mut out_q,
            &mut out_fam
        ));
    }

    let mut buf = [0 as c_char; 128];
    unsafe {
        pn_vkb_guest_reset_log_line(0x1234, true, buf.as_mut_ptr(), buf.len());
        assert_eq!(
            core::ffi::CStr::from_ptr(buf.as_ptr()),
            c"guest vkResetCommandPool: handle 0x1234 is a command buffer: reset as one"
        );
        pn_vkb_guest_reset_log_line(0x5678, false, buf.as_mut_ptr(), buf.len());
        assert_eq!(
            core::ffi::CStr::from_ptr(buf.as_ptr()),
            c"guest vkResetCommandPool: unknown handle 0x5678 ignored"
        );
    }
}

#[test]
fn record_proxy_copy_and_fill_waits_emit_exact_sequence() {
    use std::sync::Mutex;
    type BarrierRec = (u64, i32, i32, u32, u32, u32, u32);
    type CopyRec = (u64, i32, u64, i32, [u32; 3]);
    static BARRIERS: Mutex<Vec<BarrierRec>> = Mutex::new(Vec::new());
    static COPIES: Mutex<Vec<CopyRec>> = Mutex::new(Vec::new());

    unsafe extern "C" fn mock_barrier(
        _cb: *mut c_void,
        src_stage: u32,
        dst_stage: u32,
        _flags: u32,
        _nm: u32,
        _m: *const c_void,
        _nb: u32,
        _b: *const c_void,
        ni: u32,
        img_bar: *const c_void,
    ) {
        assert_eq!(ni, 1);
        let b = unsafe { &*img_bar.cast::<ImageMemoryBarrier>() };
        assert_eq!(b.s_type, VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER);
        BARRIERS.lock().unwrap().push((
            b.image,
            b.old_layout,
            b.new_layout,
            b.src_access_mask,
            b.dst_access_mask,
            src_stage,
            dst_stage,
        ));
    }

    unsafe extern "C" fn mock_copy(
        _cb: *mut c_void,
        src: u64,
        src_layout: i32,
        dst: u64,
        dst_layout: i32,
        n: u32,
        region: *const c_void,
    ) {
        assert_eq!(n, 1);
        let r = unsafe { &*region.cast::<GuestImageCopy>() };
        COPIES
            .lock()
            .unwrap()
            .push((src, src_layout, dst, dst_layout, r.extent));
    }

    BARRIERS.lock().unwrap().clear();
    COPIES.lock().unwrap().clear();
    unsafe {
        pn_vkb_guest_record_proxy_copy(
            std::ptr::dangling_mut::<c_void>(),
            10,
            20,
            1280,
            720,
            Some(mock_barrier),
            Some(mock_copy),
        );
    }
    assert_eq!(
        *BARRIERS.lock().unwrap(),
        vec![
            (
                10,
                VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
                VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                0,
                VK_ACCESS_TRANSFER_READ_BIT,
                VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                VK_PIPELINE_STAGE_TRANSFER_BIT
            ),
            (
                20,
                VK_IMAGE_LAYOUT_UNDEFINED,
                VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                0,
                VK_ACCESS_TRANSFER_WRITE_BIT,
                VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                VK_PIPELINE_STAGE_TRANSFER_BIT
            ),
            (
                20,
                VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
                VK_ACCESS_TRANSFER_WRITE_BIT,
                0,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT
            ),
            (
                10,
                VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
                0,
                0,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT
            ),
        ]
    );
    assert_eq!(
        *COPIES.lock().unwrap(),
        vec![(
            10,
            VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            20,
            VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
            [1280, 720, 1]
        )]
    );

    let src = [101u64, 102];
    let mut out_w = [0u64; 3];
    let mut out_s = [0u32; 3];
    unsafe {
        let total =
            pn_vkb_guest_fill_waits(src.as_ptr(), 2, 200, out_w.as_mut_ptr(), out_s.as_mut_ptr());
        assert_eq!(total, 3);
        assert_eq!(out_w, [101, 102, 200]);
        assert_eq!(
            out_s,
            [
                VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                VK_PIPELINE_STAGE_TRANSFER_BIT
            ]
        );
    }
}
