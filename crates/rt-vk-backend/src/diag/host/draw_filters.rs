// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold render-target shadow, mesh-prepass, and texel-buffer diagnostic helpers
//! moved out of `vka_draw.c`.
//!
//! Nothing here runs on per-draw fast paths: BC/depth-as-colour shadow helpers
//! run once per shadow-backed render pass, mesh-prepass helpers run only for
//! listed/unlisted mesh foliage prepasses, and texel-buffer logs are gated by
//! cold error counters or state transitions.

use super::replay::vka_barrier_at;
use super::vk::*;
use super::{red, say};
use rt_rendergraph::prepass::PnRgPrepassLog;
use rt_rendergraph::ubtrk::PnRgUbEntry;
use rt_texture::format::vk::{D16_UNORM, D32_SFLOAT};
use rt_texture::texel_buffers::PnTbufState;
use std::ffi::{CStr, c_char, c_int};
use std::sync::atomic::{AtomicI32, Ordering};

const FILE: &CStr = c"draw_filters.rs";
const ASPECT_DEPTH: u32 = 2;
const BCRT_MAX_ATTACH: u32 = 8;
const SW_BCN_MAX_RB_BYTES: u64 = 64 << 20;
const SW_BCN_MAX_UP_BYTES: u64 = 128 << 20;
const UB_BATCH_MAX_BYTES: u64 = 262_144;

static BCRT_LOG_NORMAL: AtomicI32 = AtomicI32::new(0);
static BCRT_LOG_SW: AtomicI32 = AtomicI32::new(0);
static PREPASS_DRAW_LOG: AtomicI32 = AtomicI32::new(0);
static PREPASS_SIDE_LOG: AtomicI32 = AtomicI32::new(0);
static TBS_LOG: AtomicI32 = AtomicI32::new(0);
static TBUF_MISS_LOG: AtomicI32 = AtomicI32::new(0);
static TBUF_UNVIEW_LOG: AtomicI32 = AtomicI32::new(0);
static UB_BACKOFF_LOGGED: AtomicI32 = AtomicI32::new(0);
static DRAWS_OFF_LOGGED: AtomicI32 = AtomicI32::new(0);

fn bcrt_image_copy(
    lv: u32,
    l0: u32,
    nl: u32,
    bw: u32,
    bh: u32,
    is3d: bool,
    back: bool,
) -> ImageCopy {
    let bc = Layers {
        aspect: ASPECT_COLOR,
        level: lv,
        layer: if is3d { 0 } else { l0 },
        layers: if is3d { 1 } else { nl },
    };
    let sh = Layers {
        aspect: ASPECT_COLOR,
        level: 0,
        layer: 0,
        layers: nl,
    };
    let bo = [0, 0, if is3d { l0 as i32 } else { 0 }];
    let so = [0, 0, 0];
    let ex = if back {
        [bw, bh, if is3d { nl } else { 1 }]
    } else {
        [
            bw.saturating_mul(4),
            bh.saturating_mul(4),
            if is3d { nl } else { 1 },
        ]
    };
    if back {
        ImageCopy {
            from: sh,
            from_at: so,
            to: bc,
            to_at: bo,
            extent: ex,
        }
    } else {
        ImageCopy {
            from: bc,
            from_at: bo,
            to: sh,
            to_at: so,
            extent: ex,
        }
    }
}

fn zrt_buf_copies(
    off: u64,
    lv: u32,
    l0: u32,
    nl: u32,
    mw: u32,
    mh: u32,
    back: bool,
) -> (BufferImageCopy, BufferImageCopy) {
    let zc = BufferImageCopy {
        buffer_offset: off,
        row_length: 0,
        image_height: 0,
        aspect: ASPECT_DEPTH,
        level: lv,
        layer: l0,
        layers: nl,
        offset: [0, 0, 0],
        extent: [mw, mh, 1],
    };
    let cc = BufferImageCopy {
        buffer_offset: off,
        row_length: 0,
        image_height: 0,
        aspect: ASPECT_COLOR,
        level: 0,
        layer: 0,
        layers: nl,
        offset: [0, 0, 0],
        extent: [mw, mh, 1],
    };
    if back { (cc, zc) } else { (zc, cc) }
}

/// Checks whether a colour target attachment may use a BC render-target shadow.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn vka_draw_bcrt_eligible(
    bc_rt_on: bool,
    has_cview_fmt: bool,
    is_bc_or_sw: bool,
    f_kind: i32,
    f_is_bc: bool,
    f_bpb: i32,
    nbpb: i32,
    lv: u32,
    levels: u32,
    nl: u32,
    nbc: u32,
) -> bool {
    bc_rt_on
        && has_cview_fmt
        && is_bc_or_sw
        && f_kind < 3
        && !f_is_bc
        && f_bpb == nbpb
        && lv < levels
        && nl > 0
        && nbc < BCRT_MAX_ATTACH
}

/// Checks whether a colour attachment over a D16/D32 depth image may use a
/// colour shadow copied in and back through a staging buffer.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn vka_draw_zrt_eligible(
    has_cview_fmt: bool,
    im_vkfmt: i32,
    f_kind: i32,
    f_is_bc: bool,
    f_bpb: i32,
    im_bpb: i32,
    im_samples: u32,
    is_3d: bool,
    lv: u32,
    levels: u32,
    nl: u32,
    nbc: u32,
) -> bool {
    has_cview_fmt
        && (im_vkfmt == D16_UNORM || im_vkfmt == D32_SFLOAT)
        && f_kind < 3
        && !f_is_bc
        && f_bpb == im_bpb
        && im_samples == 1
        && !is_3d
        && lv < levels
        && nl > 0
        && nbc < BCRT_MAX_ATTACH
}

/// Computes overflow-checked readback and upload staging sizes for software BCn
/// render-target shadows.
///
/// # Safety
///
/// `out_rb` and `out_up` must be writable when non-null.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_draw_bcrt_sw_sizes(
    bw: u32,
    bh: u32,
    nl: u32,
    nbpb: u32,
    mw: u32,
    mh: u32,
    im_bpb: u32,
    out_rb: *mut u64,
    out_up: *mut u64,
) -> bool {
    let rb = u64::from(bw)
        .checked_mul(u64::from(bh))
        .and_then(|v| v.checked_mul(u64::from(nl)))
        .and_then(|v| v.checked_mul(u64::from(nbpb)));
    let up = u64::from(mw)
        .checked_mul(u64::from(mh))
        .and_then(|v| v.checked_mul(u64::from(nl)))
        .and_then(|v| v.checked_mul(u64::from(im_bpb)));
    let (Some(rb_bytes), Some(up_bytes)) = (rb, up) else {
        return false;
    };
    if !out_rb.is_null() {
        // SAFETY: caller guarantees writable output pointer.
        unsafe { *out_rb = rb_bytes };
    }
    if !out_up.is_null() {
        // SAFETY: caller guarantees writable output pointer.
        unsafe { *out_up = up_bytes };
    }
    rb_bytes > 0
        && rb_bytes <= SW_BCN_MAX_RB_BYTES
        && up_bytes > 0
        && up_bytes <= SW_BCN_MAX_UP_BYTES
}

/// Records a `vkCmdCopyImage` between a BC texture level and its uncompressed
/// shadow (`back == false`: copy in with surrounding barriers; `true`: copy back).
///
/// # Safety
///
/// `cb` must be an active command buffer outside a render pass and both images
/// must be valid handles in `VK_IMAGE_LAYOUT_GENERAL`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_draw_bcrt_copy(
    cb: Handle,
    src_img: u64,
    dst_img: u64,
    lv: u32,
    l0: u32,
    nl: u32,
    bw: u32,
    bh: u32,
    is3d: bool,
    back: bool,
    barrier_around: bool,
) {
    if cb.is_null() || src_img == 0 || dst_img == 0 {
        return;
    }
    let region = bcrt_image_copy(lv, l0, nl, bw, bh, is3d, back);
    // SAFETY: caller guarantees an open command buffer outside a render pass.
    unsafe {
        if barrier_around {
            vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
        }
        vkCmdCopyImage(
            cb,
            src_img,
            LAYOUT_GENERAL,
            dst_img,
            LAYOUT_GENERAL,
            1,
            &region,
        );
        if barrier_around {
            vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
        }
    }
}

/// Records the two-stage copy between a depth texture and its colour shadow
/// through a staging buffer (`back == false`: depth -> buf -> colour; `true`:
/// colour -> buf -> depth).
///
/// # Safety
///
/// `cb` must be an active command buffer outside a render pass and all handles
/// must be valid with the images in `VK_IMAGE_LAYOUT_GENERAL`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_draw_zrt_copy(
    cb: Handle,
    im_img: u64,
    sh_img: u64,
    buf: u64,
    off: u64,
    lv: u32,
    l0: u32,
    nl: u32,
    mw: u32,
    mh: u32,
    back: bool,
) {
    if cb.is_null() || im_img == 0 || sh_img == 0 || buf == 0 {
        return;
    }
    let (first, second) = zrt_buf_copies(off, lv, l0, nl, mw, mh, back);
    let (from_img, to_img) = if back {
        (sh_img, im_img)
    } else {
        (im_img, sh_img)
    };
    // SAFETY: caller guarantees valid handles outside a render pass.
    unsafe {
        if !back {
            vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
        }
        vkCmdCopyImageToBuffer(cb, from_img, LAYOUT_GENERAL, buf, 1, &first);
        vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
        vkCmdCopyBufferToImage(cb, buf, to_img, LAYOUT_GENERAL, 1, &second);
        vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
    }
}

/// Logs the first 4 BC render-target shadow attachments per path (`normal` / `sw-bcn`).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn vka_draw_bcrt_log(
    sw_bcn: bool,
    serial: u64,
    fmt: u32,
    mw: u32,
    mh: u32,
    lv: u32,
    l0: u32,
    nl: u32,
    bw: u32,
    bh: u32,
    view_fmt: u32,
) {
    let counter = if sw_bcn {
        &BCRT_LOG_SW
    } else {
        &BCRT_LOG_NORMAL
    };
    if counter.fetch_add(1, Ordering::Relaxed) >= 4 {
        return;
    }
    let tag = if sw_bcn { " (sw-bcn)" } else { "" };
    say!(
        "block-compressed render target{tag}: texture serial {serial} (NVN format {fmt:#x}, {mw}x{mh} level {lv}, layers or planes {l0}+{nl}) drawn through a {bw}x{bh} shadow in NVN format {view_fmt:#x}"
    );
}

/// Logs creation of a depth-as-colour shadow and its staging buffer.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_zrt_new_log(
    mw: u32,
    mh: u32,
    nl: u32,
    fmt: u32,
    slot: i32,
    serial: u64,
    bytes: u64,
) {
    say!(
        "depth texture drawn through a colour view: a {mw}x{mh} x{nl} colour shadow in NVN format {fmt:#x} for colour slot {slot} (serial {serial}) with {bytes} staging bytes"
    );
}

/// Logs a milestone pass drawn through a depth-as-colour shadow.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn vka_draw_zrt_pass_log(
    pass_n: u64,
    frame: u64,
    im_serial: u64,
    im_vkfmt: i32,
    im_w: u32,
    im_h: u32,
    lv: u32,
    l0: u32,
    nl: u32,
    slot: i32,
    mw: u32,
    mh: u32,
    sh_serial: u64,
    sh_vkfmt: i32,
    bytes: u64,
) {
    say!(
        "depth texture drawn through a colour view (pass {pass_n} of them): frame {frame} texture serial {im_serial} (VkFormat {im_vkfmt} {im_w}x{im_h} level {lv} layers {l0}+{nl}) as colour slot {slot} through a {mw}x{mh} shadow (serial {sh_serial} VkFormat {sh_vkfmt}) copied in and back through {bytes} bytes"
    );
}

/// Evaluates whether `mesh_prepass_cut` is enabled for this draw.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_mesh_cut_enabled(
    skip_cfg: i32,
    memu: bool,
    hal_default: bool,
    fs_sub: bool,
    pp_side: bool,
) -> bool {
    if fs_sub || pp_side {
        return false;
    }
    if skip_cfg < 0 {
        !memu && hal_default
    } else {
        skip_cfg != 0
    }
}

/// Emits `[RED]` lines for each matching unlisted prepass/colour mesh pair.
///
/// # Safety
///
/// `log` must point to a valid `PnRgPrepassLog` when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_draw_prepass_unlisted_emit(
    mut matches: u32,
    log: *const PnRgPrepassLog,
    key: u64,
    fs_key: u64,
) {
    if log.is_null() {
        return;
    }
    // SAFETY: caller guarantees `log` stays alive for this call.
    let recent = unsafe { &(*log).recent };
    while matches != 0 {
        let k = matches.trailing_zeros() as usize;
        matches &= matches - 1;
        if k >= recent.len() {
            break;
        }
        red!(
            "mesh_prepass_cut: a depth-only draw of mesh {:016x} (pixel shader {:016x}), then an EQUAL draw of mesh {:016x} (pixel shader {:016x}) from the same indirect record and depth image, and no profile row lists the pair: its prepass is drawn as the game asks (packer/mesh_prepass_pairs.py; rendering.md \"Depth-only mesh prepass drawn as spikes on Qualcomm's driver\")",
            recent[k].key,
            recent[k].fs,
            key,
            fs_key
        );
    }
}

/// Logs the first 4 remapped `mesh_prepass_cut` depth redraws.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_prepass_draw_log(cut0: u64, cut1: u64, fs_key: u64) {
    if PREPASS_DRAW_LOG.fetch_add(1, Ordering::Relaxed) >= 4 {
        return;
    }
    say!(
        "mesh_prepass_cut: the depth of prepass {cut0:016x} drawn with colour mesh {cut1:016x} and pixel shader {fs_key:016x} (inputs moved), then the colour pass as asked"
    );
}

/// Logs the first 4 side-effect prepass draws run with rasterizer discard.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_prepass_side_log(mesh_key: u64) {
    if PREPASS_SIDE_LOG.fetch_add(1, Ordering::Relaxed) >= 4 {
        return;
    }
    say!(
        "mesh_prepass_cut: prepass {mesh_key:016x} writes guest memory: run with rasterizer discard, so its writes happen and nothing is rasterized"
    );
}

fn tbs_message(was_state: i32, new_state: i32, gpu: bool) -> &'static str {
    let static_val = PnTbufState::Static as i32;
    if new_state == static_val {
        "has not been written by the CPU or the GPU for 8 submissions: viewed in place"
    } else if was_state == static_val {
        if gpu {
            "was written by the GPU after it was found static: copied again for good"
        } else {
            "was written by the CPU after it was found static: copied again for good"
        }
    } else {
        "is refilled: copied for good, no longer watched"
    }
}

/// Logs the first 24 `DM_VK_TBUF_STATIC` state transitions.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_tbs_log(
    frame: u64,
    addr: u64,
    n: u64,
    was_state: i32,
    new_state: i32,
    gpu: bool,
) {
    if TBS_LOG.fetch_add(1, Ordering::Relaxed) >= 24 {
        return;
    }
    let what = tbs_message(was_state, new_state, gpu);
    say!(
        "tbuf static: frame {frame}: the texel buffer at {addr:#x} ({n} bytes) {what} (DM_VK_TBUF_STATIC)"
    );
}

/// Logs the first 8 non-dynamic texel buffer bindings that cannot be resolved.
///
/// # Safety
///
/// `why` must be a valid NUL-terminated string when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_draw_tbuf_view_miss_log(
    shader_key: u64,
    binding: u32,
    tid: c_int,
    storage: bool,
    why: *const c_char,
) {
    if TBUF_MISS_LOG.fetch_add(1, Ordering::Relaxed) >= 8 {
        return;
    }
    let desc = if why.is_null() {
        String::new()
    } else {
        // SAFETY: caller guarantees NUL-terminated string.
        unsafe { CStr::from_ptr(why) }
            .to_string_lossy()
            .into_owned()
    };
    let kind = if storage { "storage" } else { "uniform" };
    red!(
        "shader {shader_key:016x} binding {binding}: texture ID {tid} is not a buffer texture this device can bind as a {kind} texel buffer: it reads as an empty one ({desc})"
    );
}

/// Logs the first 8 buffer textures that lie outside placed memory or violate
/// `minTexelBufferOffsetAlignment`.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_tbuf_unview_log(
    shader_key: u64,
    binding: u32,
    addr: u64,
    bytes: u64,
    not_placed: bool,
) {
    if TBUF_UNVIEW_LOG.fetch_add(1, Ordering::Relaxed) >= 8 {
        return;
    }
    let reason = if not_placed {
        "not in placed guest memory"
    } else {
        "not aligned to the device's texel buffer offset"
    };
    red!(
        "shader {shader_key:016x} binding {binding}: the buffer texture at {addr:#x} ({bytes} bytes) is {reason}: it reads as an empty texel buffer"
    );
}

/// Logs the one-shot `ub_flush` auto-backoff message.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_ub_backoff_log() {
    if UB_BACKOFF_LOGGED.swap(1, Ordering::Relaxed) == 0 {
        say!(
            "ub_flush: auto-backoff enabled (under a tenth of 256 copies could skip their barrier; re-probing every 4096 copies)"
        );
    }
}

fn ub_batch_size(entries: &[PnRgUbEntry]) -> u64 {
    if entries.len() <= 1 {
        return 0;
    }
    let mut total = 0u64;
    for entry in entries {
        if entry.n == 0 {
            continue;
        }
        let Some(aligned) = entry.n.checked_add(15).map(|v| v & !15u64) else {
            return 0;
        };
        let Some(next) = total.checked_add(aligned) else {
            return 0;
        };
        if next > UB_BATCH_MAX_BYTES {
            return 0;
        }
        total = next;
    }
    total
}

/// Returns the 16-byte-aligned total staging size when `count > 1` inline
/// uniform updates fit in one 256 KiB batch, or `0` to stage individually.
///
/// # Safety
///
/// `entries` must point to at least `count` readable `PnRgUbEntry` items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_draw_ub_batch_size(entries: *const PnRgUbEntry, count: usize) -> u64 {
    if entries.is_null() || count <= 1 {
        return 0;
    }
    // SAFETY: caller guarantees `count` readable entries for this call.
    let slice = unsafe { std::slice::from_raw_parts(entries, count) };
    ub_batch_size(slice)
}

fn ub_overlaps_prior(entries: &[PnRgUbEntry], index: usize) -> bool {
    let Some(cur) = entries.get(index) else {
        return false;
    };
    if cur.n == 0 {
        return false;
    }
    let cur_start = u128::from(cur.dst);
    let cur_end = cur_start + u128::from(cur.n);
    for prev in &entries[..index] {
        if prev.n == 0 {
            continue;
        }
        let prev_start = u128::from(prev.dst);
        let prev_end = prev_start + u128::from(prev.n);
        if prev_start < cur_end && cur_start < prev_end {
            return true;
        }
    }
    false
}

/// Returns `true` when `entries[index]` overlaps any earlier non-empty inline
/// uniform update in the same flush batch (requiring a transfer-to-transfer barrier).
///
/// # Safety
///
/// `entries` must point to at least `index + 1` readable `PnRgUbEntry` items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vka_draw_ub_overlaps_prior(
    entries: *const PnRgUbEntry,
    index: usize,
) -> bool {
    if entries.is_null() || index == 0 {
        return false;
    }
    // SAFETY: caller guarantees `index + 1` readable entries for this call.
    let slice = unsafe { std::slice::from_raw_parts(entries, index + 1) };
    ub_overlaps_prior(slice, index)
}

fn draws_on_decide(force_draws: bool, env_mode: i32, has_pool: bool) -> bool {
    let env = if env_mode > 0 { 1 } else { env_mode };
    force_draws || (if env >= 0 { env != 0 } else { has_pool })
}

/// Evaluates whether draws and dispatches run and logs the reason once when off.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_draws_on(force_draws: bool, env_mode: i32, has_pool: bool) -> bool {
    let on = draws_on_decide(force_draws, env_mode, has_pool);
    if !on && DRAWS_OFF_LOGGED.swap(1, Ordering::Relaxed) == 0 {
        let why = if env_mode == 0 {
            "DM_VK_DRAW=0"
        } else {
            "no placed guest memory, so the GPU would see no pool; DM_VK_DRAW=1 turns them on"
        };
        red!(
            "draws and dispatches are off ({why}): their records are skipped; events, counters and fences still signal"
        );
    }
    on
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcrt_image_copy_handles_2d_3d_and_direction() {
        let c_in = bcrt_image_copy(2, 3, 4, 8, 6, false, false);
        assert_eq!(
            (c_in.from.level, c_in.from.layer, c_in.from.layers),
            (2, 3, 4)
        );
        assert_eq!((c_in.to.level, c_in.to.layer, c_in.to.layers), (0, 0, 4));
        assert_eq!(c_in.extent, [32, 24, 1]);
        assert_eq!(c_in.from_at, [0, 0, 0]);

        let c_back_3d = bcrt_image_copy(1, 5, 2, 4, 4, true, true);
        assert_eq!(
            (
                c_back_3d.from.level,
                c_back_3d.from.layer,
                c_back_3d.from.layers
            ),
            (0, 0, 2)
        );
        assert_eq!(
            (c_back_3d.to.level, c_back_3d.to.layer, c_back_3d.to.layers),
            (1, 0, 1)
        );
        assert_eq!(c_back_3d.to_at, [0, 0, 5]);
        assert_eq!(c_back_3d.extent, [4, 4, 2]);
    }

    #[test]
    fn zrt_buf_copies_swap_aspect_and_direction() {
        let (f_in, s_in) = zrt_buf_copies(256, 1, 2, 3, 64, 32, false);
        assert_eq!(
            (f_in.aspect, f_in.level, f_in.layer, f_in.layers),
            (ASPECT_DEPTH, 1, 2, 3)
        );
        assert_eq!(
            (s_in.aspect, s_in.level, s_in.layer, s_in.layers),
            (ASPECT_COLOR, 0, 0, 3)
        );
        assert_eq!((f_in.buffer_offset, s_in.extent), (256, [64, 32, 1]));

        let (f_back, s_back) = zrt_buf_copies(128, 0, 0, 1, 16, 16, true);
        assert_eq!(f_back.aspect, ASPECT_COLOR);
        assert_eq!(s_back.aspect, ASPECT_DEPTH);
    }

    #[test]
    fn bcrt_and_zrt_eligibility_and_sw_sizes_guard_limits() {
        assert!(vka_draw_bcrt_eligible(
            true, true, true, 1, false, 8, 8, 0, 4, 1, 0
        ));
        assert!(!vka_draw_bcrt_eligible(
            false, true, true, 1, false, 8, 8, 0, 4, 1, 0
        ));
        assert!(!vka_draw_bcrt_eligible(
            true, true, true, 3, false, 8, 8, 0, 4, 1, 0
        ));
        assert!(!vka_draw_bcrt_eligible(
            true, true, true, 1, false, 8, 8, 0, 4, 1, 8
        ));

        assert!(vka_draw_zrt_eligible(
            true, D16_UNORM, 1, false, 2, 2, 1, false, 0, 1, 1, 0
        ));
        assert!(vka_draw_zrt_eligible(
            true, D32_SFLOAT, 0, false, 4, 4, 1, false, 0, 1, 1, 0
        ));
        assert!(!vka_draw_zrt_eligible(
            true, D32_SFLOAT, 0, false, 4, 4, 4, false, 0, 1, 1, 0
        ));
        assert!(!vka_draw_zrt_eligible(
            true, D32_SFLOAT, 0, false, 4, 4, 1, true, 0, 1, 1, 0
        ));
        assert!(!vka_draw_zrt_eligible(
            true, 37, 0, false, 4, 4, 1, false, 0, 1, 1, 0
        ));

        let (mut rb, mut up) = (0u64, 0u64);
        // SAFETY: local output variables.
        unsafe {
            assert!(vka_draw_bcrt_sw_sizes(
                4, 4, 1, 8, 16, 16, 4, &mut rb, &mut up
            ));
            assert_eq!((rb, up), (128, 1024));
            assert!(!vka_draw_bcrt_sw_sizes(
                u32::MAX,
                4,
                1,
                8,
                16,
                16,
                4,
                &mut rb,
                &mut up
            ));
            assert!(!vka_draw_bcrt_sw_sizes(
                4096, 4096, 1, 8, 16, 16, 4, &mut rb, &mut up
            ));
        }
    }

    #[test]
    fn mesh_cut_enabled_and_tbs_messages_match_rules() {
        assert!(vka_draw_mesh_cut_enabled(-1, false, true, false, false));
        assert!(!vka_draw_mesh_cut_enabled(-1, true, true, false, false));
        assert!(vka_draw_mesh_cut_enabled(1, true, false, false, false));
        assert!(!vka_draw_mesh_cut_enabled(0, false, true, false, false));
        assert!(!vka_draw_mesh_cut_enabled(1, false, true, true, false));
        assert!(!vka_draw_mesh_cut_enabled(1, false, true, false, true));

        let watch = PnTbufState::Watch as i32;
        let stat = PnTbufState::Static as i32;
        let dyn_s = PnTbufState::Dynamic as i32;
        assert!(tbs_message(watch, stat, false).contains("8 submissions"));
        assert!(tbs_message(stat, dyn_s, true).contains("GPU"));
        assert!(tbs_message(stat, dyn_s, false).contains("CPU"));
        assert!(tbs_message(watch, dyn_s, false).contains("refilled"));
    }

    #[test]
    fn ub_flush_batch_size_and_overlap_barrier_rules() {
        let mk = |dst: u64, n: u64| PnRgUbEntry {
            dst,
            n,
            cap: n,
            data: std::ptr::null_mut(),
        };
        assert_eq!(ub_batch_size(&[mk(0x100, 16)]), 0);
        assert_eq!(ub_batch_size(&[mk(0x100, 0), mk(0x200, 0)]), 0);
        assert_eq!(ub_batch_size(&[mk(0x100, 1), mk(0x200, 17)]), 48);
        assert_eq!(
            ub_batch_size(&[mk(0x100, UB_BATCH_MAX_BYTES), mk(0x200, 1)]),
            0
        );
        assert_eq!(ub_batch_size(&[mk(0x100, u64::MAX), mk(0x200, 1)]), 0);

        let entries = [
            mk(0x1000, 64),
            mk(0x1040, 32), // adjacent: no overlap
            mk(0x1020, 16), // overlaps entry 0
            mk(0x1010, 0),  // empty: ignored
        ];
        assert!(!ub_overlaps_prior(&entries, 0));
        assert!(!ub_overlaps_prior(&entries, 1));
        assert!(ub_overlaps_prior(&entries, 2));
        assert!(!ub_overlaps_prior(&entries, 3));

        let edge = [mk(u64::MAX - 1, 4), mk(u64::MAX, 2)];
        assert!(ub_overlaps_prior(&edge, 1));
    }

    #[test]
    fn draws_on_policy_respects_force_override_and_pool() {
        assert!(draws_on_decide(true, 0, false));
        assert!(draws_on_decide(false, 1, false));
        assert!(draws_on_decide(false, 2, false));
        assert!(!draws_on_decide(false, 0, true));
        assert!(draws_on_decide(false, -1, true));
        assert!(!draws_on_decide(false, -1, false));
    }
}
