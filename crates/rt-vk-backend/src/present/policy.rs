// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Present-thread policy, formatting, and state helpers moved out of `vka_present.c`.

use super::options::PnVkbPresentOptions;
use super::timing::PnVkbPresEntry;
use core::ffi::{c_char, c_int};
use core::sync::atomic::Ordering::Acquire;
use rt_config::{PnEngineConfig, PnLiveControls};
use rt_scheduler::panel::pn_sched_panel_fit;

const VK_SUCCESS: i32 = 0;
const VK_ERROR_DEVICE_LOST: i32 = -4;
const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 1;
const VK_IMAGE_USAGE_SAMPLED_BIT: u32 = 4;
const VK_FORMAT_FEATURE_BLIT_SRC_BIT: u32 = 0x400;
const VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT: u32 = 0x1000;

/// Picture scaler selection computed once per presented frame.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PnVkbScalerPlan {
    pub blit: i32,
    pub fsr: bool,
    pub crt: bool,
    pub sgsr: bool,
    pub linear: bool,
    pub fsr_needs_renew: bool,
    pub warn_fsr: bool,
    pub warn_crt: bool,
    pub warn_sgsr: bool,
    pub warn_fsr_no_view: bool,
}

/// Inputs for `pn_vkb_present_panel_line`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PnVkbPanelLineInput {
    pub frame: u64,
    pub panel_ns: u64,
    pub seed_ns: u64,
    pub nominal_ns: u64,
    pub tick_ns: u64,
    pub pace_panel: bool,
    pub local_play: bool,
    pub grid_on: bool,
    pub grid_timed: u32,
    pub grid_presents: u32,
    pub grid_late: u32,
    pub hist: [u32; 6],
    pub comp_state: i32,
    pub comp_polls: u32,
}

fn write_cstr(out: *mut c_char, cap: usize, text: &str) -> usize {
    if out.is_null() || cap == 0 {
        return 0;
    }
    let bytes = text.as_bytes();
    let keep = bytes.len().min(cap - 1);
    // SAFETY: caller supplies `cap` writable bytes in `out`.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), out, keep);
        out.add(keep).write(0);
    }
    keep
}

fn cstr_or_empty<'a>(ptr: *const c_char) -> &'a str {
    if ptr.is_null() {
        return "";
    }
    // SAFETY: caller supplies null or a valid NUL-terminated string.
    unsafe { core::ffi::CStr::from_ptr(ptr) }
        .to_str()
        .unwrap_or("")
}

/// Clamps normalized picture placement coordinates `(x, y)` to `[0, 1]` and scales to `0..=10000`.
///
/// # Safety
///
/// `out_x` and `out_y` must be non-null and writable when called.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_picture_place_quantize(
    x: f32,
    y: f32,
    out_x: *mut c_int,
    out_y: *mut c_int,
) {
    let q = |v: f32| -> c_int {
        let c = v.clamp(0.0, 1.0);
        (c * 10_000.0 + 0.5) as c_int
    };
    if !out_x.is_null() {
        // SAFETY: per contract.
        unsafe { *out_x = q(x) };
    }
    if !out_y.is_null() {
        // SAFETY: per contract.
        unsafe { *out_y = q(y) };
    }
}

/// Resolves `DM_VK_SWAP_RB` from live controls, falling back to the game profile default.
///
/// # Safety
///
/// `live` must be null or point to initialized live controls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_swap_rb(
    live: *const PnLiveControls,
    game_default: c_int,
) -> c_int {
    // SAFETY: per contract.
    if let Some(l) = unsafe { live.as_ref() } {
        let swap = l.swap_rb.load(Acquire);
        if swap >= 0 {
            return swap;
        }
    }
    game_default
}

/// Reads the live frame-rate hold window in milliseconds (default 5000 ms).
///
/// # Safety
///
/// `live` must be null or point to initialized live controls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_rate_hold_ms(live: *const PnLiveControls) -> u32 {
    // SAFETY: per contract.
    match unsafe { live.as_ref() } {
        Some(l) => l.present_frame_rate_hold_ms.load(Acquire),
        None => 5000,
    }
}

/// Resolves the live `DM_VK_PRESENT_GATE_WAIT` duration in milliseconds from HAL default and live override.
///
/// # Safety
///
/// `live` must be null or point to initialized live controls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_gate_wait_ms(
    hal_default_ms: f64,
    live: *const PnLiveControls,
) -> f64 {
    // SAFETY: per contract.
    if let Some(l) = unsafe { live.as_ref() } {
        let bits = l.present_gate_wait_ms_bits.load(Acquire);
        let raw = f32::from_bits(bits);
        if raw >= 0.0 {
            return f64::from(raw);
        }
    }
    hal_default_ms
}

/// Returns whether companion texture readback should poll after a present fence wait.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_present_rb_should_poll(rb_on: c_int, wait_result: i32) -> bool {
    rb_on != 0 && (wait_result == VK_SUCCESS || wait_result == VK_ERROR_DEVICE_LOST)
}

/// Returns whether `present_by_storage` pinning is enabled (default true).
///
/// # Safety
///
/// `live` must be null or point to initialized live controls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_by_storage(live: *const PnLiveControls) -> bool {
    // SAFETY: per contract.
    match unsafe { live.as_ref() } {
        Some(l) => l.present_by_storage.load(Acquire),
        None => true,
    }
}

/// Returns the timeline fence to attach to a generated frame under `DM_LSFG_GEN_PREWAIT`.
///
/// # Safety
///
/// `live` must be null or point to initialized live controls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_gen_prewait_fence(
    ng: c_int,
    game_fence: u64,
    live: *const PnLiveControls,
) -> u64 {
    if ng <= 0 {
        return 0;
    }
    // SAFETY: per contract.
    let on = match unsafe { live.as_ref() } {
        Some(l) => l.lsfg_gen_prewait.load(Acquire),
        None => true,
    };
    if on { game_fence } else { 0 }
}

/// Returns the display refresh rate in whole Hz (`0` without a surface, `60` if unknown).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_present_display_hz(has_surface: bool, refresh_ns: u64) -> c_int {
    if !has_surface {
        return 0;
    }
    if refresh_ns == 0 {
        return 60;
    }
    (1e9 / refresh_ns as f64 + 0.5) as c_int
}

/// Resolves the configured FPS target (`30` or `60`, defaulting to `60`).
///
/// # Safety
///
/// `cfg` must be null or point to initialized engine config.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_fps_target(cfg: *const PnEngineConfig) -> c_int {
    // SAFETY: per contract.
    let Some(c) = (unsafe { cfg.as_ref() }) else {
        return 60;
    };
    let f = c.present.dm_fps;
    if f == 30 || f == 60 { f } else { 60 }
}

/// Looks up the recorded presentation time for ticket `n` in `ring` (`0.0` if absent).
///
/// # Safety
///
/// When `len > 0`, `ring` must be readable for `len` entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_pres_lookup(
    ring: *const PnVkbPresEntry,
    len: usize,
    n: u64,
) -> f64 {
    if ring.is_null() || len == 0 {
        return 0.0;
    }
    // SAFETY: per contract.
    let entry = unsafe { *ring.add((n as usize) % len) };
    if entry.n == n { entry.t } else { 0.0 }
}

/// Decides blit, FSR, CRT, and SGSR eligibility and one-time warning flags for the current frame.
///
/// # Safety
///
/// `opts` and `out` must be non-null and valid for reads/writes respectively.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_scaler_decide(
    opts: *const PnVkbPresentOptions,
    has_image: bool,
    inited: bool,
    aspect: u32,
    kind: c_int,
    samples: u32,
    usage: u32,
    optimal_features: u32,
    has_view: bool,
    sc_fsr: bool,
    sgsr_failed: bool,
    cw: c_int,
    ch: c_int,
    dw: c_int,
    dh: c_int,
    out: *mut PnVkbScalerPlan,
) {
    if opts.is_null() || out.is_null() {
        return;
    }
    // SAFETY: per contract.
    let o = unsafe { &*opts };
    let basic =
        has_image && inited && aspect == VK_IMAGE_ASPECT_COLOR_BIT && kind == 0 && samples == 1;
    let linear = (optimal_features & VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT) != 0;
    let sampled = (usage & VK_IMAGE_USAGE_SAMPLED_BIT) != 0;
    let upscale = dw > cw || dh > ch;
    let blit = i32::from(basic && (optimal_features & VK_FORMAT_FEATURE_BLIT_SRC_BIT) != 0);

    let mut fsr = blit > 0 && o.fsr && upscale && sampled && linear;
    let warn_fsr = !fsr && o.fsr && has_image;
    let mut fsr_needs_renew = false;
    let mut warn_fsr_no_view = false;
    if fsr && !has_view {
        if !sc_fsr {
            fsr_needs_renew = true;
        } else {
            warn_fsr_no_view = true;
        }
        fsr = false;
    }

    let crt = o.crt && basic && sampled && linear && has_view;
    let warn_crt = o.crt && has_image && !crt;

    let sgsr = !crt && o.sgsr && basic && sampled && upscale && linear && has_view;
    let warn_sgsr = !crt && o.sgsr && has_image && !sgsr && upscale && !sgsr_failed;

    let plan = PnVkbScalerPlan {
        blit,
        fsr,
        crt,
        sgsr,
        linear,
        fsr_needs_renew,
        warn_fsr,
        warn_crt,
        warn_sgsr,
        warn_fsr_no_view,
    };
    // SAFETY: per contract.
    unsafe { *out = plan };
}

/// Formats the rate-limited warning emitted when a present waits on `vka_fence_queued()` behind an
/// in-flight recording (`reserved > queued && !worker_on`). Returns `true` when `out` should be logged.
///
/// # Safety
///
/// `counter` must be valid for reads and writes; `out` must be writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_fill_fence_note(
    ticket: u64,
    queued: u64,
    reserved: u64,
    worker_on: bool,
    counter: *mut u64,
    out: *mut c_char,
    cap: usize,
) -> bool {
    if reserved <= queued || worker_on || counter.is_null() {
        return false;
    }
    // SAFETY: per contract.
    let k = unsafe {
        let next = (*counter).wrapping_add(1);
        *counter = next;
        next
    };
    if k > 3 && !k.is_power_of_two() {
        return false;
    }
    let line = format!(
        "present ticket {ticket} came while fence {reserved} was still being recorded ({queued} queued): the present waits for {queued} ({k} such presents)"
    );
    write_cstr(out, cap, &line);
    true
}

/// Computes the `DM_VK_TEST_HANG` injected wait fence when triggered on `ticket`.
/// Returns `true` when `out_fence` was overridden and `out_msg` contains the diagnostic line.
///
/// # Safety
///
/// Output pointers must be valid when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_test_hang_fence(
    mode: c_int,
    at: c_int,
    ticket: u64,
    fence: u64,
    last: u64,
    queued: u64,
    out_fence: *mut u64,
    out_msg: *mut c_char,
    cap: usize,
) -> bool {
    if mode == 0 || at <= 0 || ticket != at as u64 || fence == 0 {
        return false;
    }
    let injected = if mode == 1 {
        last.saturating_add(1)
    } else {
        queued.saturating_add(1_000_000_000)
    };
    if !out_fence.is_null() {
        // SAFETY: per contract.
        unsafe { *out_fence = injected };
    }
    let msg = format!(
        "DM_VK_TEST_HANG={mode}: present ticket {ticket} waits for fence {injected} ({queued} handed to the queue)"
    );
    write_cstr(out_msg, cap, &msg);
    true
}

/// Formats the periodic `panel up to frame ...` statistics line.
///
/// # Safety
///
/// `input` must be non-null; `acq_text` must be null or NUL-terminated; `out` must have `cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_present_panel_line(
    input: *const PnVkbPanelLineInput,
    acq_text: *const c_char,
    out: *mut c_char,
    cap: usize,
) -> usize {
    if input.is_null() {
        return 0;
    }
    // SAFETY: per contract.
    let p = unsafe { &*input };
    let ref_ms = if p.panel_ns != 0 {
        p.panel_ns as f64 / 1e6
    } else if p.seed_ns != 0 {
        p.seed_ns as f64 / 1e6
    } else {
        1000.0 / 60.0
    };
    let ref_src = if p.panel_ns != 0 {
        "measured"
    } else if p.seed_ns != 0 {
        "the driver's figure, not measured yet"
    } else {
        "not known, 60 Hz assumed"
    };
    let pace_src = if p.nominal_ns == 0 {
        "no pacing"
    } else if !p.pace_panel {
        "fallback: DM_VK_PACE_PANEL=0"
    } else if p.panel_ns == 0 {
        "fallback: no measured refresh"
    } else if p.local_play {
        "fallback: local play"
    } else if pn_sched_panel_fit(p.nominal_ns, p.panel_ns) == p.nominal_ns
        && p.tick_ns == p.nominal_ns
        && p.nominal_ns % p.panel_ns != 0
    {
        "fallback: no whole number of refreshes"
    } else {
        "panel"
    };
    let comp = match p.comp_state {
        1 => format!("loaded, its page asked for {} times", p.comp_polls),
        s if s < 0 => "not in this build".to_string(),
        0 => "pending".to_string(),
        2 => "none".to_string(),
        _ => "refused".to_string(),
    };
    let grid_note = if p.grid_on {
        ""
    } else {
        " (DM_VK_PRESENT_GRID=0)"
    };
    let acq = cstr_or_empty(acq_text);
    let line = format!(
        "panel up to frame {}: refresh {ref_ms:.3} ms ({:.2} Hz, {ref_src}); \
         acquire pacer {:.3} ms a frame ({pace_src}); \
         on-screen for 1 / 2 / 3 / 4+ refreshes: {} / {} / {} / {} frames, no timing {}, discarded {}; \
         desired present times on the grid: {} of {} presents, {} started over late{grid_note}{acq}; \
         companion {comp}",
        p.frame,
        1000.0 / ref_ms,
        p.tick_ns as f64 / 1e6,
        p.hist[1],
        p.hist[2],
        p.hist[3],
        p.hist[4],
        p.hist[0],
        p.hist[5],
        p.grid_timed,
        p.grid_presents,
        p.grid_late,
    );
    write_cstr(out, cap, &line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::CStr;
    use core::sync::atomic::Ordering::Relaxed;

    fn read_cstr(buf: &[c_char]) -> String {
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn placement_swap_rb_gate_wait_and_gen_prewait_policies() {
        let (mut ox, mut oy) = (0, 0);
        unsafe {
            pn_vkb_picture_place_quantize(-0.5, 1.5, &mut ox, &mut oy);
            assert_eq!((ox, oy), (0, 10_000));
            pn_vkb_picture_place_quantize(0.5, 0.25, &mut ox, &mut oy);
            assert_eq!((ox, oy), (5_000, 2_500));

            let live = PnLiveControls::default();
            assert_eq!(pn_vkb_present_swap_rb(core::ptr::null(), 1), 1);
            assert_eq!(pn_vkb_present_swap_rb(&live, 1), 1);
            live.swap_rb.store(0, Relaxed);
            assert_eq!(pn_vkb_present_swap_rb(&live, 1), 0);

            assert_eq!(pn_vkb_present_rate_hold_ms(core::ptr::null()), 5000);
            live.present_frame_rate_hold_ms.store(1200, Relaxed);
            assert_eq!(pn_vkb_present_rate_hold_ms(&live), 1200);

            // DM_VK_PRESENT_GATE_WAIT: negative override falls back to HAL default.
            assert!((pn_vkb_present_gate_wait_ms(30.0, core::ptr::null()) - 30.0).abs() < 1e-9);
            assert!((pn_vkb_present_gate_wait_ms(30.0, &live) - 30.0).abs() < 1e-9);
            live.present_gate_wait_ms_bits
                .store(0.0f32.to_bits(), Relaxed);
            assert!((pn_vkb_present_gate_wait_ms(30.0, &live) - 0.0).abs() < 1e-9);
            live.present_gate_wait_ms_bits
                .store(12.5f32.to_bits(), Relaxed);
            assert!((pn_vkb_present_gate_wait_ms(30.0, &live) - 12.5).abs() < 1e-9);

            // DM_LSFG_GEN_PREWAIT: fence 0 when ng == 0 or switch off; game fence otherwise.
            assert_eq!(pn_vkb_present_gen_prewait_fence(0, 77, &live), 0);
            assert_eq!(pn_vkb_present_gen_prewait_fence(2, 77, &live), 77);
            live.lsfg_gen_prewait.store(false, Relaxed);
            assert_eq!(pn_vkb_present_gen_prewait_fence(2, 77, &live), 0);

            assert!(pn_vkb_present_by_storage(core::ptr::null()));
            live.present_by_storage.store(false, Relaxed);
            assert!(!pn_vkb_present_by_storage(&live));
        }
    }

    #[test]
    fn rb_poll_display_hz_fps_target_and_pres_lookup() {
        assert!(!pn_vkb_present_rb_should_poll(0, VK_SUCCESS));
        assert!(pn_vkb_present_rb_should_poll(1, VK_SUCCESS));
        assert!(pn_vkb_present_rb_should_poll(1, VK_ERROR_DEVICE_LOST));
        assert!(!pn_vkb_present_rb_should_poll(1, 2)); // VK_TIMEOUT

        assert_eq!(pn_vkb_present_display_hz(false, 16_666_667), 0);
        assert_eq!(pn_vkb_present_display_hz(true, 0), 60);
        assert_eq!(pn_vkb_present_display_hz(true, 8_333_333), 120);

        let mut cfg = PnEngineConfig::default();
        unsafe {
            assert_eq!(pn_vkb_present_fps_target(core::ptr::null()), 60);
            cfg.present.dm_fps = 30;
            assert_eq!(pn_vkb_present_fps_target(&cfg), 30);
            cfg.present.dm_fps = 90;
            assert_eq!(pn_vkb_present_fps_target(&cfg), 60);
        }

        let ring = [
            PnVkbPresEntry { n: 4, t: 1.25 },
            PnVkbPresEntry { n: 1, t: 0.5 },
            PnVkbPresEntry { n: 2, t: 0.75 },
            PnVkbPresEntry { n: 3, t: 1.0 },
        ];
        unsafe {
            assert_eq!(pn_vkb_present_pres_lookup(ring.as_ptr(), 4, 4), 1.25);
            assert_eq!(pn_vkb_present_pres_lookup(ring.as_ptr(), 4, 8), 0.0);
            assert_eq!(pn_vkb_present_pres_lookup(core::ptr::null(), 4, 1), 0.0);
        }
    }

    #[test]
    fn scaler_decide_handles_fsr_crt_sgsr_and_missing_view() {
        let opts = PnVkbPresentOptions {
            size_pct: 100,
            quarter_turn: false,
            rotated: false,
            stretch: false,
            nearest: false,
            crt: false,
            sgsr: false,
            fsr: true,
        };
        let mut plan = PnVkbScalerPlan::default();
        let feat =
            VK_FORMAT_FEATURE_BLIT_SRC_BIT | VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT;
        unsafe {
            pn_vkb_present_scaler_decide(
                &opts,
                true,
                true,
                VK_IMAGE_ASPECT_COLOR_BIT,
                0,
                1,
                VK_IMAGE_USAGE_SAMPLED_BIT,
                feat,
                false,
                false,
                false,
                1280,
                720,
                1920,
                1080,
                &mut plan,
            );
            assert_eq!(plan.blit, 1);
            assert!(!plan.fsr);
            assert!(plan.fsr_needs_renew);
            assert!(!plan.warn_fsr_no_view);

            pn_vkb_present_scaler_decide(
                &opts,
                true,
                true,
                VK_IMAGE_ASPECT_COLOR_BIT,
                0,
                1,
                VK_IMAGE_USAGE_SAMPLED_BIT,
                feat,
                false,
                true,
                false,
                1280,
                720,
                1920,
                1080,
                &mut plan,
            );
            assert!(!plan.fsr_needs_renew);
            assert!(plan.warn_fsr_no_view);

            let crt_opts = PnVkbPresentOptions {
                crt: true,
                sgsr: true,
                fsr: true,
                ..opts
            };
            pn_vkb_present_scaler_decide(
                &crt_opts,
                true,
                true,
                VK_IMAGE_ASPECT_COLOR_BIT,
                0,
                1,
                VK_IMAGE_USAGE_SAMPLED_BIT,
                feat,
                true,
                true,
                false,
                1280,
                720,
                1920,
                1080,
                &mut plan,
            );
            assert!(plan.crt);
            assert!(!plan.sgsr);
            assert!(plan.fsr);
        }
    }

    #[test]
    fn fill_fence_note_test_hang_and_panel_line_format() {
        let mut count = 0u64;
        let mut buf = [0 as c_char; 512];
        unsafe {
            assert!(!pn_vkb_present_fill_fence_note(
                10,
                5,
                5,
                false,
                &mut count,
                buf.as_mut_ptr(),
                buf.len()
            ));
            assert!(!pn_vkb_present_fill_fence_note(
                10,
                5,
                7,
                true,
                &mut count,
                buf.as_mut_ptr(),
                buf.len()
            ));
            let mut logged = 0;
            for _ in 0..8 {
                if pn_vkb_present_fill_fence_note(
                    10,
                    5,
                    7,
                    false,
                    &mut count,
                    buf.as_mut_ptr(),
                    buf.len(),
                ) {
                    logged += 1;
                }
            }
            // Logged on counts 1, 2, 3, 4, 8.
            assert_eq!(logged, 5);
            assert!(read_cstr(&buf).contains("waits for 5 (8 such presents)"));

            let mut out_fence = 0u64;
            assert!(!pn_vkb_present_test_hang_fence(
                0,
                600,
                600,
                5,
                10,
                9,
                &mut out_fence,
                buf.as_mut_ptr(),
                buf.len()
            ));
            assert!(pn_vkb_present_test_hang_fence(
                1,
                600,
                600,
                5,
                10,
                9,
                &mut out_fence,
                buf.as_mut_ptr(),
                buf.len()
            ));
            assert_eq!(out_fence, 11);
            assert!(pn_vkb_present_test_hang_fence(
                2,
                600,
                600,
                5,
                10,
                9,
                &mut out_fence,
                buf.as_mut_ptr(),
                buf.len()
            ));
            assert_eq!(out_fence, 1_000_000_009);

            let input = PnVkbPanelLineInput {
                frame: 120,
                panel_ns: 8_333_333,
                seed_ns: 0,
                nominal_ns: 16_666_666,
                tick_ns: 16_666_666,
                pace_panel: true,
                local_play: false,
                grid_on: false,
                grid_timed: 10,
                grid_presents: 12,
                grid_late: 1,
                hist: [2, 3, 4, 5, 6, 1],
                comp_state: 1,
                comp_polls: 7,
            };
            let n = pn_vkb_present_panel_line(
                &input,
                c", acq ok".as_ptr(),
                buf.as_mut_ptr(),
                buf.len(),
            );
            assert!(n > 0);
            let line = read_cstr(&buf);
            assert!(line.contains("panel up to frame 120:"));
            assert!(line.contains("Hz, measured)"));
            assert!(line.contains("(DM_VK_PRESENT_GRID=0)"));
            assert!(line.contains("companion loaded, its page asked for 7 times"));
        }
    }
}
