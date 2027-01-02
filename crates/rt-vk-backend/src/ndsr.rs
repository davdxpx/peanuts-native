// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold NDSR/NDVE upscaler helpers moved out of `vka_draw.c`.
//!
//! Covers the NDVE shader key table, NDSR replacement shape/mode/encoding
//! selection, FSR 1 (EASU/RCAS) and SGSR 1 push-constant builders, and
//! change-deduplicated diagnostic logging.

use rt_texture::format::vk::{B10G11R11_UFLOAT_PACK32, E5B9G9R9_UFLOAT_PACK32};
use std::sync::Mutex;

const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 1;
const NDSR_SHAPE_FLAGS: u32 = 0x84;

const NDVE_KEYS: [u64; 22] = [
    0xc2fc_2ddd_604c_25e7,
    0x4f41_ccf2_4f16_3e0d,
    0xba07_9f68_ae28_8dba,
    0xa8b4_fb48_fee0_ccf8,
    0xe2ee_bd7b_a18f_e35f,
    0xe6be_82d8_35fb_e4d3,
    0x9442_573e_e4ac_e011,
    0x0a56_002c_dc7e_1fce,
    0xd153_70a3_8263_0d4e,
    0x7f7f_f0f3_6b54_d90f,
    0x5a7d_69b0_67a7_f011,
    0x329e_4b0f_0b3f_2bc6,
    0x7653_fe5f_6ef0_b2f2,
    0xb6e3_4b46_dea4_4278,
    0x3f18_f896_30c0_5813,
    0x539a_d3b3_5375_8de0,
    0xd720_77c4_b6cc_264f,
    0xab9a_92b5_5950_ec02,
    0xc41f_451b_88a0_50f6,
    0x55ee_6dc8_9a2b_64e2,
    0x49df_f010_b983_2251,
    0x8e98_d86c_0e4a_7b53,
];

/// Input description for [`pn_vkb_ndsr_pick`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PnVkbNdsrPickIn {
    pub key: u64,
    pub mode: i32,
    pub input_override: u32,
    pub known: bool,
    pub has_in: bool,
    pub has_out: bool,
    pub in_vkfmt: i32,
    pub out_vkfmt: i32,
    pub in_aspect: u32,
    pub out_aspect: u32,
    pub in_samples: u32,
    pub out_samples: u32,
}

/// Output decision from [`pn_vkb_ndsr_pick`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnVkbNdsrDecision {
    /// Input encoding: `-1` unknown, `0` linear, `1` sqrt(colour).
    pub sq: i32,
    /// True when the input and output match replacement rules.
    pub fits: bool,
    /// True when replacement should proceed (`mode > 0 && fits`).
    pub replace: bool,
}

#[derive(Default)]
struct NdsrLogState {
    last_mode: Option<i32>,
    blit_noted: bool,
    blit_lw: u32,
    blit_lh: u32,
    blit_lo: u32,
    blit_seen: Vec<u64>,
    unfit_seen: Vec<u64>,
    fsr_last: (u32, u32, u32, u32),
    sgsr_last: (u32, u32, u32, u32),
}

static NDSR_LOG: Mutex<NdsrLogState> = Mutex::new(NdsrLogState {
    last_mode: None,
    blit_noted: false,
    blit_lw: 0,
    blit_lh: 0,
    blit_lo: 0,
    blit_seen: Vec::new(),
    unfit_seen: Vec::new(),
    fsr_last: (0, 0, 0, 0),
    sgsr_last: (0, 0, 0, 0),
});

fn lock_log() -> std::sync::MutexGuard<'static, NdsrLogState> {
    NDSR_LOG.lock().unwrap_or_else(|e| e.into_inner())
}

/// Returns true when `key` is a known NDVE compute shader key.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_is_ndve_key(key: u64) -> bool {
    NDVE_KEYS.contains(&key)
}

/// Returns true when a compute shader matches Donkey Kong Bananza's NDSR shape.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_ndsr_known_shape(
    local_x: u32,
    local_y: u32,
    local_z: u32,
    shared: u32,
    flags: u32,
) -> bool {
    local_x == 128
        && local_y == 1
        && local_z == 1
        && (8000..=12000).contains(&shared)
        && (flags & NDSR_SHAPE_FLAGS) == NDSR_SHAPE_FLAGS
}

/// Resolves the input encoding (`-1` unknown, `0` linear, `1` sqrt(colour)).
fn input_sq(input_vk: i32, known: bool, override_mode: u32) -> i32 {
    let mut sq = if input_vk == B10G11R11_UFLOAT_PACK32 || known {
        0
    } else if input_vk == E5B9G9R9_UFLOAT_PACK32 {
        1
    } else {
        -1
    };
    if override_mode == 1 {
        sq = 0;
    } else if override_mode == 2 {
        sq = 1;
    }
    sq
}

fn mode_name(mode: i32) -> &'static str {
    match mode {
        0 => "the game's network",
        1 => "a bilinear stretch",
        2 => "FSR 1",
        3 => "the nearest texel",
        4 => "SGSR 1",
        _ => "the game's network (unknown value)",
    }
}

fn eval_pick(
    input: &PnVkbNdsrPickIn,
    state: &mut NdsrLogState,
    log_fn: impl FnOnce(String),
) -> PnVkbNdsrDecision {
    let mut pending_log: Option<String> = None;
    if state.last_mode != Some(input.mode) {
        let suffix = if state.last_mode.is_some() {
            " (a live change)"
        } else {
            ""
        };
        pending_log = Some(format!(
            "[vk] NDSR upscaler: DM_VK_NDSR={} ({}) from network {:016x}'s next dispatch on{suffix}",
            input.mode,
            mode_name(input.mode),
            input.key
        ));
        state.last_mode = Some(input.mode);
        state.blit_noted = false;
    }
    let sq = if input.has_in {
        input_sq(input.in_vkfmt, input.known, input.input_override)
    } else {
        -1
    };
    let fits = input.has_in
        && input.has_out
        && sq >= 0
        && input.in_aspect == VK_IMAGE_ASPECT_COLOR_BIT
        && input.out_aspect == VK_IMAGE_ASPECT_COLOR_BIT
        && input.in_samples <= 1
        && input.out_samples <= 1
        && (input.known || input.out_vkfmt == B10G11R11_UFLOAT_PACK32);
    let replace = input.mode > 0 && fits;
    if input.mode > 0
        && input.has_in
        && input.has_out
        && !fits
        && state.unfit_seen.len() < 16
        && !state.unfit_seen.contains(&input.key)
    {
        state.unfit_seen.push(input.key);
        if pending_log.is_none() {
            pending_log = Some(format!(
                "[vk] NDSR network {:016x} not replaced (DM_VK_NDSR): input format {}, output format {}: the network runs",
                input.key, input.in_vkfmt, input.out_vkfmt
            ));
        }
    }
    if let Some(msg) = pending_log {
        log_fn(msg);
    }
    PnVkbNdsrDecision { sq, fits, replace }
}

/// Evaluates whether an NDSR dispatch can be replaced and logs mode changes or
/// unsupported format pairs once.
///
/// # Safety
///
/// `input` must be valid when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_ndsr_pick(input: *const PnVkbNdsrPickIn) -> PnVkbNdsrDecision {
    if input.is_null() {
        return PnVkbNdsrDecision::default();
    }
    // SAFETY: caller guarantees `input` is valid for the call.
    let inp = unsafe { &*input };
    let mut state = lock_log();
    eval_pick(inp, &mut state, |msg| {
        rt_config::log::log(format_args!("{msg}"))
    })
}

/// Writes the 18 push-constant words for FSR 1 EASU (`a -> b`).
///
/// # Safety
///
/// `pc` must point to at least 18 writable `u32` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_ndsr_easu_pc(aw: u32, ah: u32, bw: u32, bh: u32, pc: *mut u32) {
    if pc.is_null() || aw == 0 || ah == 0 || bw == 0 || bh == 0 {
        return;
    }
    let sx = aw as f32 / bw as f32;
    let sy = ah as f32 / bh as f32;
    let rw = 1.0f32 / aw as f32;
    let rh = 1.0f32 / ah as f32;
    let easu: [f32; 16] = [
        sx,
        sy,
        0.5 * sx - 0.5,
        0.5 * sy - 0.5,
        rw,
        rh,
        rw,
        -rh,
        -rw,
        2.0 * rh,
        rw,
        2.0 * rh,
        0.0,
        4.0 * rh,
        0.0,
        0.0,
    ];
    // SAFETY: caller guarantees 18 writable words at `pc`.
    let out = unsafe { std::slice::from_raw_parts_mut(pc, 18) };
    for (dst, &val) in out[..16].iter_mut().zip(easu.iter()) {
        *dst = val.to_bits();
    }
    out[16] = bw;
    out[17] = bh;
}

/// Writes the 16-word RCAS constant block for sharpness `sharp` (in stops).
///
/// # Safety
///
/// `pc` must point to at least 16 writable `u32` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_ndsr_rcas_pc(sharp: f32, pc: *mut u32) {
    if pc.is_null() {
        return;
    }
    // SAFETY: caller guarantees 16 writable words at `pc`.
    let out = unsafe { std::slice::from_raw_parts_mut(pc, 16) };
    out.fill(0);
    out[0] = (-sharp).exp2().to_bits();
}

/// Writes the 18 push-constant words for SGSR 1 (`a -> b`).
///
/// # Safety
///
/// `pc` must point to at least 18 writable `u32` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_ndsr_sgsr_pc(aw: u32, ah: u32, bw: u32, bh: u32, pc: *mut u32) {
    if pc.is_null() || aw == 0 || ah == 0 {
        return;
    }
    // SAFETY: caller guarantees 18 writable words at `pc`.
    let out = unsafe { std::slice::from_raw_parts_mut(pc, 18) };
    out.fill(0);
    out[0] = (1.0f32 / aw as f32).to_bits();
    out[1] = (1.0f32 / ah as f32).to_bits();
    out[2] = (aw as f32).to_bits();
    out[3] = (ah as f32).to_bits();
    out[4] = bw;
    out[5] = bh;
}

/// Logs FSR 1 replacement parameters whenever the size or mode changes.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_ndsr_fsr_log(
    aw: u32,
    ah: u32,
    bw: u32,
    bh: u32,
    kernel: i32,
    sq: i32,
    rcas: bool,
    packed: bool,
) {
    let key = ((kernel as u32) << 2) | ((u32::from(sq != 0)) << 1) | u32::from(rcas);
    let mut st = lock_log();
    if st.fsr_last == (aw, ah, bw, key) {
        return;
    }
    st.fsr_last = (aw, ah, bw, key);
    drop(st);
    let which = if kernel == 1 {
        "a bilinear sample"
    } else if kernel == 2 {
        "the nearest texel"
    } else if rcas {
        "FSR 1 (EASU + RCAS)"
    } else {
        "FSR 1 (EASU)"
    };
    let enc = if sq != 0 {
        "sqrt(colour), squared at the end"
    } else {
        "linear"
    };
    let out = if packed {
        "packed words (R32_UINT view)"
    } else {
        "floats"
    };
    rt_config::log::log(format_args!(
        "[vk] NDSR upscaler replaced by {which}: {aw}x{ah} -> {bw}x{bh}, input {enc}, output {out} (DM_VK_NDSR: 0 the game's network, 1 the stretch, 2 FSR 1, 3 nearest)"
    ));
}

/// Logs SGSR 1 replacement parameters whenever the size or encoding changes.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_ndsr_sgsr_log(aw: u32, ah: u32, bw: u32, bh: u32, sq: i32, packed: bool) {
    let key = ((u32::from(sq != 0)) << 1) | u32::from(packed);
    let mut st = lock_log();
    if st.sgsr_last == (aw, ah, bw, key) {
        return;
    }
    st.sgsr_last = (aw, ah, bw, key);
    drop(st);
    let enc = if sq != 0 {
        "sqrt(colour), squared at the end"
    } else {
        "linear"
    };
    let out = if packed {
        "packed words (R32_UINT view)"
    } else {
        "floats"
    };
    rt_config::log::log(format_args!(
        "[vk] NDSR upscaler replaced by SGSR 1: {aw}x{ah} -> {bw}x{bh}, input {enc}, output {out} (DM_VK_NDSR: 0 the game's network, 1 the stretch, 2 FSR 1, 3 nearest, 4 SGSR 1)"
    ));
}

/// Logs a linear blit NDSR replacement once per shader key and once per size change.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_ndsr_blit_log(
    key: u64,
    tin: i32,
    tout: i32,
    aw: u32,
    ah: u32,
    bw: u32,
    bh: u32,
    la: i32,
    lb: i32,
) {
    let mut st = lock_log();
    if st.blit_lw != aw || st.blit_lh != ah || st.blit_lo != bw {
        st.blit_lw = aw;
        st.blit_lh = ah;
        st.blit_lo = bw;
        st.blit_noted = false;
    }
    let log_key = st.blit_seen.len() < 16 && !st.blit_seen.contains(&key);
    if log_key {
        st.blit_seen.push(key);
    }
    let log_detail = !st.blit_noted;
    st.blit_noted = true;
    drop(st);
    if log_key {
        rt_config::log::log(format_args!(
            "[vk] NDSR network {key:016x} replaced by a linear blit ({aw}x{ah} -> {bw}x{bh})"
        ));
    }
    if log_detail {
        rt_config::log::log(format_args!(
            "[vk] NDSR upscaler replaced by a linear blit: texture {tin} ({aw}x{ah}) -> image {tout} ({bw}x{bh}), layouts {la} -> {lb} (DM_VK_NDSR=0: the network)"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ndve_key_table_matches_known_and_rejects_others() {
        for &k in &NDVE_KEYS {
            assert!(pn_vkb_is_ndve_key(k));
        }
        assert!(!pn_vkb_is_ndve_key(0));
        assert!(!pn_vkb_is_ndve_key(0xdead_beef_cafe_babe));
    }

    #[test]
    fn ndsr_shape_matches_exact_dimensions_and_flags() {
        assert!(pn_vkb_ndsr_known_shape(128, 1, 1, 9600, 0x84));
        assert!(pn_vkb_ndsr_known_shape(128, 1, 1, 8000, 0x184));
        assert!(pn_vkb_ndsr_known_shape(128, 1, 1, 12000, 0x84));
        assert!(!pn_vkb_ndsr_known_shape(64, 1, 1, 9600, 0x84));
        assert!(!pn_vkb_ndsr_known_shape(128, 2, 1, 9600, 0x84));
        assert!(!pn_vkb_ndsr_known_shape(128, 1, 1, 7999, 0x84));
        assert!(!pn_vkb_ndsr_known_shape(128, 1, 1, 12001, 0x84));
        assert!(!pn_vkb_ndsr_known_shape(128, 1, 1, 9600, 0x80));
    }

    #[test]
    fn ndsr_pick_modes_formats_and_sqrt_override() {
        let mut st = NdsrLogState::default();
        let mut logs = Vec::new();
        let base = PnVkbNdsrPickIn {
            key: 0xfa30_33d0_5c0a_41d6,
            mode: 4,
            input_override: 0,
            known: false,
            has_in: true,
            has_out: true,
            in_vkfmt: E5B9G9R9_UFLOAT_PACK32,
            out_vkfmt: B10G11R11_UFLOAT_PACK32,
            in_aspect: VK_IMAGE_ASPECT_COLOR_BIT,
            out_aspect: VK_IMAGE_ASPECT_COLOR_BIT,
            in_samples: 1,
            out_samples: 1,
        };
        let d = eval_pick(&base, &mut st, |m| logs.push(m));
        assert_eq!(
            d,
            PnVkbNdsrDecision {
                sq: 1,
                fits: true,
                replace: true
            }
        );
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains("SGSR 1"));

        let mut linear_ovr = base;
        linear_ovr.input_override = 1;
        let d = eval_pick(&linear_ovr, &mut st, |m| logs.push(m));
        assert_eq!(d.sq, 0);
        assert!(d.replace);

        let mut off = base;
        off.mode = 0;
        let d = eval_pick(&off, &mut st, |m| logs.push(m));
        assert!(d.fits);
        assert!(!d.replace);
        assert!(logs.last().is_some_and(|s| s.contains("live change")));

        let mut bad_out = base;
        bad_out.out_vkfmt = 37; // R8G8B8A8_UNORM
        let d = eval_pick(&bad_out, &mut st, |m| logs.push(m));
        assert!(!d.fits);
        assert!(!d.replace);

        let mut msaa = base;
        msaa.in_samples = 4;
        assert!(!eval_pick(&msaa, &mut st, |_| {}).fits);

        let mut known_any_out = bad_out;
        known_any_out.known = true;
        known_any_out.in_vkfmt = 37;
        let d = eval_pick(&known_any_out, &mut st, |_| {});
        assert_eq!(
            d,
            PnVkbNdsrDecision {
                sq: 0,
                fits: true,
                replace: true
            }
        );
    }

    #[test]
    fn easu_rcas_and_sgsr_push_constants_match_reference_math() {
        let mut pc = [0u32; 18];
        // SAFETY: `pc` has 18 words.
        unsafe { pn_vkb_ndsr_easu_pc(640, 360, 1280, 720, pc.as_mut_ptr()) };
        assert_eq!(f32::from_bits(pc[0]), 0.5);
        assert_eq!(f32::from_bits(pc[1]), 0.5);
        assert_eq!(f32::from_bits(pc[2]), -0.25);
        assert_eq!(f32::from_bits(pc[3]), -0.25);
        assert_eq!(f32::from_bits(pc[4]), 1.0 / 640.0);
        assert_eq!(f32::from_bits(pc[5]), 1.0 / 360.0);
        assert_eq!(pc[16], 1280);
        assert_eq!(pc[17], 720);

        let mut rpc = [9u32; 16];
        // SAFETY: `rpc` has 16 words.
        unsafe { pn_vkb_ndsr_rcas_pc(1.0, rpc.as_mut_ptr()) };
        assert_eq!(f32::from_bits(rpc[0]), 0.5);
        assert!(rpc[1..].iter().all(|&w| w == 0));

        let mut spc = [9u32; 18];
        // SAFETY: `spc` has 18 words.
        unsafe { pn_vkb_ndsr_sgsr_pc(800, 400, 1600, 800, spc.as_mut_ptr()) };
        assert_eq!(f32::from_bits(spc[0]), 1.0 / 800.0);
        assert_eq!(f32::from_bits(spc[1]), 1.0 / 400.0);
        assert_eq!(f32::from_bits(spc[2]), 800.0);
        assert_eq!(f32::from_bits(spc[3]), 400.0);
        assert_eq!(spc[4], 1600);
        assert_eq!(spc[5], 800);
        assert!(spc[6..].iter().all(|&w| w == 0));
    }
}
