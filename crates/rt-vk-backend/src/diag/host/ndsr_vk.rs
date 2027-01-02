// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Vulkan recording for FSR 1 (EASU/RCAS) and Snapdragon SGSR 1 replacements of
//! agl's NDSR upscaler, moved out of `vka_draw.c`.
//!
//! Pure math, shape checks, and change-deduplicated logging live in `crate::ndsr`.

use super::fsr3::{Texture, check, format_features, vka_img_barrier, vka_retire_fence};
use super::replay::{vka_after, vka_barrier_at, vka_replay_device};
use super::vk::*;
use super::{red, say};
use crate::exec::PnVkbSpirv;
use crate::ndsr::{
    pn_vkb_ndsr_blit_log, pn_vkb_ndsr_easu_pc, pn_vkb_ndsr_fsr_log, pn_vkb_ndsr_rcas_pc,
    pn_vkb_ndsr_sgsr_log, pn_vkb_ndsr_sgsr_pc,
};
use rt_texture::format::FEAT_STORAGE_IMAGE;
use rt_texture::format::vk::{B10G11R11_UFLOAT_PACK32, R16G16B16A16_SFLOAT};
use std::ffi::{CStr, c_int, c_void};
use std::ptr::null;
use std::sync::Mutex;

const FILE: &CStr = c"ndsr_vk.rs";
const NF_EASU: usize = 0;
const NF_EASU_MID: usize = 1;
const NF_EASU_PACKED: usize = 2;
const NF_RCAS: usize = 3;
const NF_RCAS_PACKED: usize = 4;
const NF_N: usize = 5;
const SG_N: usize = 2;
const USAGE_TRANSFER_SRC: u32 = 1;
const USAGE_TRANSFER_DST: u32 = 2;
const USAGE_SAMPLED: u32 = 4;
const FEAT_BLIT_SRC: u32 = 0x0000_0400;
const FEAT_BLIT_DST: u32 = 0x0000_0800;
const FEAT_SAMPLED_IMAGE_FILTER_LINEAR: u32 = 0x0000_1000;
const FILTER_NEAREST: i32 = 0;
const FILTER_LINEAR: i32 = 1;
const PUSH_BYTES: u32 = 72;

unsafe extern "C" {
    fn vka_aux_desc_alloc(dsl: u64) -> u64;
    fn vka_tex_id_view_rec(
        id: c_int,
        cb: Handle,
        dim: u8,
        storage: c_int,
        actual: *mut c_int,
    ) -> u64;
    fn vka_tex_id_view_bits(id: c_int, cb: Handle, layout: *mut c_int) -> u64;
}

#[repr(C)]
struct SpecEntry {
    constant_id: u32,
    offset: u32,
    size: usize,
}

#[repr(C)]
struct SpecInfo {
    map_entry_count: u32,
    map_entries: *const SpecEntry,
    data_size: usize,
    data: *const c_void,
}

struct NdsrVkState {
    ready: i32,
    dsl: u64,
    lay: u64,
    samp: u64,
    fsr_pipes: [[[u64; 3]; 2]; NF_N],
    fsr_bad: [[[bool; 3]; 2]; NF_N],
    sgsr_pipes: [[u64; 2]; SG_N],
    sgsr_bad: [[bool; 2]; SG_N],
    mid: Option<([u32; 2], Texture)>,
    b10_storage_ok: Option<bool>,
    blit_ok: Option<(i32, i32, bool)>,
}

static NDSR_VK: Mutex<NdsrVkState> = Mutex::new(NdsrVkState {
    ready: 0,
    dsl: 0,
    lay: 0,
    samp: 0,
    fsr_pipes: [[[0; 3]; 2]; NF_N],
    fsr_bad: [[[false; 3]; 2]; NF_N],
    sgsr_pipes: [[0; 2]; SG_N],
    sgsr_bad: [[false; 2]; SG_N],
    mid: None,
    b10_storage_ok: None,
    blit_ok: None,
});

unsafe extern "C" fn retire_mid(ptr: Handle) {
    // SAFETY: paired with `Box::into_raw` handed to `vka_after`.
    drop(unsafe { Box::from_raw(ptr.cast::<Texture>()) });
}

fn ensure_ready(st: &mut NdsrVkState) -> bool {
    if st.ready != 0 {
        return st.ready > 0;
    }
    st.ready = -1;
    let dev = vka_replay_device();
    let push_flag = if dev.push_descriptors != 0 {
        1u32
    } else {
        0u32
    };
    let bindings = [
        SetLayoutBinding {
            binding: 0,
            kind: 1, // COMBINED_IMAGE_SAMPLER
            count: 1,
            stages: STAGE_COMPUTE_SHADER,
            samplers: null(),
        },
        SetLayoutBinding {
            binding: 1,
            kind: 3, // STORAGE_IMAGE
            count: 1,
            stages: STAGE_COMPUTE_SHADER,
            samplers: null(),
        },
    ];
    let dl = SetLayoutInfo {
        flags: push_flag,
        count: 2,
        bindings: bindings.as_ptr(),
        ..Default::default()
    };
    let pc = PushRange {
        stages: STAGE_COMPUTE_SHADER,
        offset: 0,
        size: PUSH_BYTES,
    };
    let si = SamplerInfo {
        mag: 1, // LINEAR
        min: 1, // LINEAR
        wrap: [2; 3],
        max_lod: 0.25,
        ..Default::default()
    };
    // SAFETY: descriptors live for the duration of each call.
    let res = unsafe {
        let mut r = vkCreateDescriptorSetLayout(dev.device, &dl, null(), &mut st.dsl);
        if r == 0 {
            let li = PipelineLayoutInfo {
                sets: 1,
                set_layouts: &st.dsl,
                ranges: 1,
                push: &pc,
                ..Default::default()
            };
            r = vkCreatePipelineLayout(dev.device, &li, null(), &mut st.lay);
        }
        if r == 0 {
            r = vkCreateSampler(dev.device, &si, null(), &mut st.samp);
        }
        r
    };
    if res != 0 {
        red!("NDSR FSR: layouts {res}: the stretch instead");
        return false;
    }
    st.ready = 1;
    true
}

fn storage_ok(st: &mut NdsrVkState, log_mode: bool) -> bool {
    if let Some(ok) = st.b10_storage_ok {
        return ok;
    }
    let ok = format_features(B10G11R11_UFLOAT_PACK32) & FEAT_STORAGE_IMAGE != 0;
    st.b10_storage_ok = Some(ok);
    if log_mode {
        say!(
            "NDSR FSR: B10G11R11 {}",
            if ok {
                "has storage use here: stored as floats"
            } else {
                "has no storage use here: stored as packed words through an R32_UINT view"
            }
        );
    }
    ok
}

fn make_compute_pipe(
    lay: u64,
    spv: &PnVkbSpirv,
    entries: &[SpecEntry],
    values: &[u32],
) -> Result<u64, i32> {
    let d = vka_replay_device().device;
    let si = ShaderInfo {
        size: spv.bytes,
        code: spv.words,
        ..Default::default()
    };
    let spi = SpecInfo {
        map_entry_count: entries.len() as u32,
        map_entries: entries.as_ptr(),
        data_size: std::mem::size_of_val(values),
        data: values.as_ptr().cast(),
    };
    let mut module = 0u64;
    let mut pipe = 0u64;
    // SAFETY: shader words, specialization entries, and data stay alive through creation.
    unsafe {
        check(vkCreateShaderModule(d, &si, null(), &mut module))?;
        let ci = ComputePipelineInfo {
            stage: ShaderStage {
                flags: 0,
                stage: STAGE_COMPUTE_SHADER,
                module,
                name: c"main".as_ptr(),
                constants: (&spi as *const SpecInfo).cast(),
                ..Default::default()
            },
            layout: lay,
            ..Default::default()
        };
        let made = vkCreateComputePipelines(d, 0, 1, &ci, null(), &mut pipe);
        vkDestroyShaderModule(d, module, null());
        check(made)?;
    }
    Ok(pipe)
}

fn fsr_pipe(
    st: &mut NdsrVkState,
    spv: &[PnVkbSpirv; NF_N],
    which: usize,
    sq: usize,
    kernel: usize,
) -> u64 {
    let cur = st.fsr_pipes[which][sq][kernel];
    if cur != 0 || st.fsr_bad[which][sq][kernel] {
        return cur;
    }
    let entries = [
        SpecEntry {
            constant_id: 0,
            offset: 0,
            size: 4,
        },
        SpecEntry {
            constant_id: 1,
            offset: 4,
            size: 4,
        },
    ];
    let vals = [sq as u32, kernel as u32];
    match make_compute_pipe(st.lay, &spv[which], &entries, &vals) {
        Ok(pipe) => {
            st.fsr_pipes[which][sq][kernel] = pipe;
            pipe
        }
        Err(rc) => {
            st.fsr_bad[which][sq][kernel] = true;
            red!(
                "NDSR FSR: pipeline {which} (input {}, kernel {kernel}): {rc}",
                if sq != 0 { "sqrt" } else { "linear" }
            );
            0
        }
    }
}

fn sgsr_pipe(st: &mut NdsrVkState, spv: &[PnVkbSpirv; SG_N], packed: usize, sq: usize) -> u64 {
    let cur = st.sgsr_pipes[packed][sq];
    if cur != 0 || st.sgsr_bad[packed][sq] {
        return cur;
    }
    let entries = [SpecEntry {
        constant_id: 0,
        offset: 0,
        size: 4,
    }];
    let vals = [sq as u32];
    match make_compute_pipe(st.lay, &spv[packed], &entries, &vals) {
        Ok(pipe) => {
            st.sgsr_pipes[packed][sq] = pipe;
            pipe
        }
        Err(rc) => {
            st.sgsr_bad[packed][sq] = true;
            red!(
                "NDSR SGSR: pipeline ({}, input {}): {rc}: FSR 1 instead",
                if packed != 0 { "packed" } else { "floats" },
                if sq != 0 { "sqrt" } else { "linear" }
            );
            0
        }
    }
}

fn ensure_mid(st: &mut NdsrVkState, cb: Handle, w: u32, h: u32) -> Option<u64> {
    let size = [w, h];
    let reused = st.mid.as_ref().is_some_and(|(had, _)| *had == size);
    if !reused {
        if let Some((_, old)) = st.mid.take() {
            // SAFETY: retired only after GPU passes the current fence.
            unsafe {
                vka_after(
                    vka_retire_fence(),
                    retire_mid,
                    Box::into_raw(Box::new(old)).cast(),
                );
            }
        }
        match Texture::new(R16G16B16A16_SFLOAT, size, 1, 0) {
            Ok(tex) => {
                // SAFETY: `cb` is open outside a render pass and `tex.image` is freshly created.
                unsafe { vka_img_barrier(cb, tex.image, ASPECT_COLOR, 0, LAYOUT_GENERAL) };
                st.mid = Some((size, tex));
            }
            Err(rc) => {
                red!("NDSR FSR: intermediate image {w}x{h}: {rc}; sharpening off");
                return None;
            }
        }
    }
    st.mid.as_ref().map(|(_, tex)| tex.view)
}

#[allow(clippy::too_many_arguments)]
fn record_pass(
    cb: Handle,
    dsl: u64,
    lay: u64,
    samp: u64,
    pipe: u64,
    src: u64,
    ls: i32,
    dst: u64,
    ld: i32,
    pc: &[u32; 18],
    w: u32,
    h: u32,
) -> bool {
    let push_desc = vka_replay_device().push_descriptors != 0;
    let set = if push_desc {
        0
    } else {
        // SAFETY: allocates from the current submission slot's auxiliary descriptor pool.
        let s = unsafe { vka_aux_desc_alloc(dsl) };
        if s == 0 {
            return false;
        }
        s
    };
    let ii = [
        ImageUse {
            sampler: samp,
            view: src,
            layout: ls,
        },
        ImageUse {
            sampler: 0,
            view: dst,
            layout: ld,
        },
    ];
    let wr = [
        WriteSet {
            set,
            binding: 0,
            count: 1,
            kind: 1,
            images: &ii[0],
            ..Default::default()
        },
        WriteSet {
            set,
            binding: 1,
            count: 1,
            kind: 3,
            images: &ii[1],
            ..Default::default()
        },
    ];
    // SAFETY: live command buffer, views, descriptor layout, and 72-byte push-constant block.
    unsafe {
        vkCmdBindPipeline(cb, BIND_COMPUTE, pipe);
        if push_desc {
            vkCmdPushDescriptorSetKHR(cb, BIND_COMPUTE, lay, 0, 2, wr.as_ptr());
        } else {
            vkUpdateDescriptorSets(vka_replay_device().device, 2, wr.as_ptr(), 0, null());
            vkCmdBindDescriptorSets(cb, BIND_COMPUTE, lay, 0, 1, &set, 0, null());
        }
        crate::bind_reuse::pn_vkb_bind_reuse_invalidate_push(1);
        vkCmdPushConstants(
            cb,
            lay,
            STAGE_COMPUTE_SHADER,
            0,
            PUSH_BYTES,
            pc.as_ptr().cast(),
        );
        vkCmdDispatch(cb, w.div_ceil(8), h.div_ceil(8), 1);
    }
    true
}

/// Runs FSR 1 (EASU, optionally followed by RCAS) in place of an NDSR dispatch.
///
/// # Safety
///
/// `cb` must be an active command buffer outside a render pass; `spv` must hold
/// 5 valid SPIR-V entries (`EASU`, `EASU_MID`, `EASU_PACKED`, `RCAS`, `RCAS_PACKED`).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_ndsr_fsr_run(
    cb: Handle,
    tin: c_int,
    tout: c_int,
    aw: u32,
    ah: u32,
    bw: u32,
    bh: u32,
    a_usage: u32,
    fb: c_int,
    sq: c_int,
    kernel: c_int,
    sharp: f32,
    spv: *const PnVkbSpirv,
) -> c_int {
    if cb.is_null()
        || spv.is_null()
        || fb != B10G11R11_UFLOAT_PACK32
        || (a_usage & USAGE_SAMPLED) == 0
    {
        return 0;
    }
    let mut st = super::lock(&NDSR_VK);
    if !ensure_ready(&mut st) {
        return 0;
    }
    let packed = !storage_ok(&mut st, true);
    let sq_idx = usize::from(sq != 0);
    let k_idx = kernel.clamp(0, 2) as usize;
    // SAFETY: caller guarantees 5 SPIR-V entries.
    let modules = unsafe { &*spv.cast::<[PnVkbSpirv; NF_N]>() };
    // SAFETY: replay-thread view helpers.
    let (va, vb, lb) = unsafe {
        let va = vka_tex_id_view_rec(tin, cb, 1, 0, std::ptr::null_mut());
        let mut lb = LAYOUT_GENERAL;
        let vb = if packed {
            vka_tex_id_view_bits(tout, cb, &mut lb)
        } else {
            vka_tex_id_view_rec(tout, cb, 1, 1, std::ptr::null_mut())
        };
        (va, vb, lb)
    };
    if va == 0 || vb == 0 {
        let which = if va != 0 { "output" } else { "input" };
        red!("NDSR FSR: no {which} view (texture IDs {tin} -> {tout})");
        return 0;
    }
    let mid_view = if kernel == 0 && sharp >= 0.0 {
        ensure_mid(&mut st, cb, bw, bh)
    } else {
        None
    };
    let rcas = mid_view.is_some();
    let w1 = if rcas {
        NF_EASU_MID
    } else if packed {
        NF_EASU_PACKED
    } else {
        NF_EASU
    };
    let p1 = fsr_pipe(&mut st, modules, w1, if rcas { 0 } else { sq_idx }, k_idx);
    let p2 = if rcas {
        let w2 = if packed { NF_RCAS_PACKED } else { NF_RCAS };
        fsr_pipe(&mut st, modules, w2, sq_idx, 0)
    } else {
        0
    };
    if p1 == 0 || (rcas && p2 == 0) {
        return 0;
    }
    let (dsl, lay, samp) = (st.dsl, st.lay, st.samp);
    drop(st);

    let mut pc = [0u32; 18];
    // SAFETY: `pc` holds 18 words.
    unsafe {
        pn_vkb_ndsr_easu_pc(aw, ah, bw, bh, pc.as_mut_ptr());
        vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
    }
    let dst1 = mid_view.unwrap_or(vb);
    let ld1 = if rcas { LAYOUT_GENERAL } else { lb };
    if !record_pass(
        cb,
        dsl,
        lay,
        samp,
        p1,
        va,
        LAYOUT_GENERAL,
        dst1,
        ld1,
        &pc,
        bw,
        bh,
    ) {
        return 0;
    }
    if let Some(mv) = mid_view {
        // SAFETY: `pc` holds 18 words (first 16 written by RCAS).
        unsafe {
            vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
            pn_vkb_ndsr_rcas_pc(sharp, pc.as_mut_ptr());
        }
        if !record_pass(
            cb,
            dsl,
            lay,
            samp,
            p2,
            mv,
            LAYOUT_GENERAL,
            vb,
            lb,
            &pc,
            bw,
            bh,
        ) {
            return 0;
        }
    }
    // SAFETY: open command buffer.
    unsafe { vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int) };
    pn_vkb_ndsr_fsr_log(aw, ah, bw, bh, kernel, sq, rcas, packed);
    1
}

/// Runs SGSR 1 in place of an NDSR dispatch.
///
/// # Safety
///
/// `cb` must be an active command buffer outside a render pass; `spv` must hold
/// 2 valid SPIR-V entries (`SGSR`, `SGSR_PACKED`).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_ndsr_sgsr_run(
    cb: Handle,
    tin: c_int,
    tout: c_int,
    aw: u32,
    ah: u32,
    bw: u32,
    bh: u32,
    a_usage: u32,
    fb: c_int,
    sq: c_int,
    spv: *const PnVkbSpirv,
) -> c_int {
    if cb.is_null()
        || spv.is_null()
        || fb != B10G11R11_UFLOAT_PACK32
        || (a_usage & USAGE_SAMPLED) == 0
    {
        return 0;
    }
    let mut st = super::lock(&NDSR_VK);
    if !ensure_ready(&mut st) {
        return 0;
    }
    let packed = !storage_ok(&mut st, false);
    // SAFETY: caller guarantees 2 SPIR-V entries.
    let modules = unsafe { &*spv.cast::<[PnVkbSpirv; SG_N]>() };
    let pipe = sgsr_pipe(&mut st, modules, usize::from(packed), usize::from(sq != 0));
    if pipe == 0 {
        return 0;
    }
    let (dsl, lay, samp) = (st.dsl, st.lay, st.samp);
    drop(st);
    // SAFETY: replay-thread view helpers.
    let (va, vb, lb) = unsafe {
        let va = vka_tex_id_view_rec(tin, cb, 1, 0, std::ptr::null_mut());
        let mut lb = LAYOUT_GENERAL;
        let vb = if packed {
            vka_tex_id_view_bits(tout, cb, &mut lb)
        } else {
            vka_tex_id_view_rec(tout, cb, 1, 1, std::ptr::null_mut())
        };
        (va, vb, lb)
    };
    if va == 0 || vb == 0 {
        let which = if va != 0 { "output" } else { "input" };
        red!("NDSR SGSR: no {which} view (texture IDs {tin} -> {tout})");
        return 0;
    }
    let mut pc = [0u32; 18];
    // SAFETY: `pc` holds 18 words.
    unsafe {
        pn_vkb_ndsr_sgsr_pc(aw, ah, bw, bh, pc.as_mut_ptr());
        vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
    }
    if !record_pass(
        cb,
        dsl,
        lay,
        samp,
        pipe,
        va,
        LAYOUT_GENERAL,
        vb,
        lb,
        &pc,
        bw,
        bh,
    ) {
        return 0;
    }
    // SAFETY: open command buffer.
    unsafe { vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int) };
    pn_vkb_ndsr_sgsr_log(aw, ah, bw, bh, sq, packed);
    1
}

fn ndsr_blit_feats_ok(src_feats: u32, dst_feats: u32) -> bool {
    (src_feats & FEAT_BLIT_SRC) != 0
        && (src_feats & FEAT_SAMPLED_IMAGE_FILTER_LINEAR) != 0
        && (dst_feats & FEAT_BLIT_DST) != 0
}

fn ndsr_blit_eligible(
    fmt_ok: bool,
    a_vkfmt: i32,
    b_vkfmt: i32,
    fa: i32,
    fb: i32,
    a_usage: u32,
    b_usage: u32,
) -> bool {
    fmt_ok
        && a_vkfmt == fa
        && b_vkfmt == fb
        && (a_usage & USAGE_TRANSFER_SRC) != 0
        && (b_usage & USAGE_TRANSFER_DST) != 0
}

/// Blits an NDSR upscaler's input image onto its output image when the device
/// supports linear filtering and both images match the requested formats.
///
/// # Safety
///
/// `cb` must be an open command buffer outside a render pass; `a_img` and
/// `b_img` must be valid `VkImage` handles kept in `VK_IMAGE_LAYOUT_GENERAL`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_ndsr_blit_run(
    cb: Handle,
    key: u64,
    mode: i32,
    tin: c_int,
    tout: c_int,
    a_img: u64,
    b_img: u64,
    a_vkfmt: i32,
    b_vkfmt: i32,
    fa: i32,
    fb: i32,
    a_usage: u32,
    b_usage: u32,
    aw: u32,
    ah: u32,
    bw: u32,
    bh: u32,
) -> c_int {
    if cb.is_null() || a_img == 0 || b_img == 0 {
        return 0;
    }
    let mut st = super::lock(&NDSR_VK);
    let fmt_ok = match st.blit_ok {
        Some((pa, pb, ok)) if pa == a_vkfmt && pb == b_vkfmt => ok,
        _ => {
            let ok = ndsr_blit_feats_ok(format_features(a_vkfmt), format_features(b_vkfmt));
            if !ok {
                red!(
                    "NDSR blit: format {a_vkfmt} -> {b_vkfmt} cannot be blitted with a linear filter on this device: FSR or the network (DM_VK_NDSR)"
                );
            }
            st.blit_ok = Some((a_vkfmt, b_vkfmt, ok));
            ok
        }
    };
    drop(st);
    if !ndsr_blit_eligible(fmt_ok, a_vkfmt, b_vkfmt, fa, fb, a_usage, b_usage) {
        return 0;
    }
    let region = ImageBlit {
        from: Layers::FIRST,
        from_box: [[0, 0, 0], [aw as i32, ah as i32, 1]],
        to: Layers::FIRST,
        to_box: [[0, 0, 0], [bw as i32, bh as i32, 1]],
    };
    let filter = if mode == 3 {
        FILTER_NEAREST
    } else {
        FILTER_LINEAR
    };
    // SAFETY: replay-thread view registration and open command buffer.
    unsafe {
        vka_tex_id_view_rec(tin, cb, 1, 0, std::ptr::null_mut());
        vka_tex_id_view_rec(tout, cb, 1, 1, std::ptr::null_mut());
        vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
        vkCmdBlitImage(
            cb,
            a_img,
            LAYOUT_GENERAL,
            b_img,
            LAYOUT_GENERAL,
            1,
            &region,
            filter,
        );
        vka_barrier_at(cb, FILE.as_ptr(), line!() as c_int);
    }
    pn_vkb_ndsr_blit_log(
        key,
        tin,
        tout,
        aw,
        ah,
        bw,
        bh,
        LAYOUT_GENERAL,
        LAYOUT_GENERAL,
    );
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ndsr_blit_feature_and_usage_checks_hold() {
        let src_ok = FEAT_BLIT_SRC | FEAT_SAMPLED_IMAGE_FILTER_LINEAR;
        assert!(ndsr_blit_feats_ok(src_ok, FEAT_BLIT_DST));
        assert!(!ndsr_blit_feats_ok(FEAT_BLIT_SRC, FEAT_BLIT_DST));
        assert!(!ndsr_blit_feats_ok(src_ok, 0));
        assert!(ndsr_blit_eligible(
            true,
            122,
            122,
            122,
            122,
            USAGE_TRANSFER_SRC,
            USAGE_TRANSFER_DST
        ));
        assert!(!ndsr_blit_eligible(
            false,
            122,
            122,
            122,
            122,
            USAGE_TRANSFER_SRC,
            USAGE_TRANSFER_DST
        ));
        assert!(!ndsr_blit_eligible(
            true,
            122,
            37,
            122,
            122,
            USAGE_TRANSFER_SRC,
            USAGE_TRANSFER_DST
        ));
        assert!(!ndsr_blit_eligible(
            true,
            122,
            122,
            122,
            122,
            0,
            USAGE_TRANSFER_DST
        ));
    }
}
