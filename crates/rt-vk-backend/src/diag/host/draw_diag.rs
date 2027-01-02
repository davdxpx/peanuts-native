// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold diagnostic logging and one-shot state helpers moved out of `vka_draw.c`.
//!
//! Covers `dloop_keep_note` deduplication, `DM_VK_BIND_LOG` draw/dispatch dumps,
//! and the `DM_VK_XP_TS` bit-4 depth-pass trigger filter.

use super::say;
use std::ffi::{CStr, c_char};
use std::sync::Mutex;

const DLOOP_SEEN_MAX: usize = 16;

struct DloopState {
    seen: Vec<u64>,
}

struct XpTsState {
    last_img: u64,
    last_w: u32,
}

static DLOOP_SEEN: Mutex<DloopState> = Mutex::new(DloopState { seen: Vec::new() });
static XP_TS: Mutex<XpTsState> = Mutex::new(XpTsState {
    last_img: 0,
    last_w: 0,
});

fn dloop_record_key(state: &mut DloopState, key: u64) -> Option<usize> {
    if state.seen.contains(&key) || state.seen.len() >= DLOOP_SEEN_MAX {
        return None;
    }
    state.seen.push(key);
    Some(state.seen.len())
}

/// Logs once per fragment shader (up to 16) when a simultaneous depth read+write
/// draw keeps the pass open instead of setting `R.dread`.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_dloop_keep_log(key: u64, width: u32, height: u32, has_fb_loop: bool) {
    let count = {
        let mut st = super::lock(&DLOOP_SEEN);
        dloop_record_key(&mut st, key)
    };
    let Some(ns) = count else {
        return;
    };
    let detail = if has_fb_loop {
        "pass kept open without R.dread"
    } else {
        "pass kept open without R.dread (DM_VK_DLOOP_KEEP=1, no fb_loop ext)"
    };
    say!(
        "depth feedback loop keep-pass: fragment {key:016x} samples and writes depth ({width} x {height}): {detail} ({ns} shaders so far)"
    );
}

/// Logs the `DM_VK_BIND_LOG` header line for a matched graphics draw pair.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn vka_draw_bindlog_draw(
    vs_key: u64,
    ps_key: u64,
    pair_n: u32,
    t0_w: u32,
    t0_h: u32,
    t0_fmt: u32,
    n_rt: i32,
    pass_open: bool,
) {
    let state = if pass_open { "open" } else { "not open" };
    say!(
        "bind log: draw vs {vs_key:016x} ps {ps_key:016x} (draw {pair_n} of this pair), colour target 0 {t0_w}x{t0_h} NVN format {t0_fmt:#x}, {n_rt} colour targets, pass {state}"
    );
}

fn format_bindlog_words(words: &[f32; 8]) -> String {
    format!(
        "first words {} {} {} {} | {} {} {} {}",
        words[0], words[1], words[2], words[3], words[4], words[5], words[6], words[7]
    )
}

/// Logs one `DM_VK_BIND_LOG` binding entry for a draw (`stage >= 0`) or compute
/// dispatch (`stage < 0`).
///
/// # Safety
///
/// `desc_str` must be a valid NUL-terminated string when non-null; `words` must
/// point to 8 readable `f32` values when non-null.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn vka_draw_bindlog_res(
    shader_key: u64,
    stage: i32,
    binding: u32,
    elem: u32,
    what: u32,
    desc: u32,
    dim: u32,
    flags: u32,
    tid: i32,
    sid: i32,
    addr: u64,
    size: u64,
    desc_str: *const c_char,
    words: *const f32,
) {
    let tail = if !desc_str.is_null() {
        // SAFETY: caller guarantees NUL-terminated string.
        unsafe { CStr::from_ptr(desc_str) }
            .to_string_lossy()
            .into_owned()
    } else if !words.is_null() {
        // SAFETY: caller guarantees 8 readable f32 words.
        let w = unsafe { &*(words.cast::<[f32; 8]>()) };
        format_bindlog_words(w)
    } else {
        String::new()
    };
    if stage >= 0 {
        say!(
            "bindings of draw {shader_key:016x} stage {stage}: binding {binding} elem {elem} what {what} desc {desc} dim {dim:#x} flags {flags:#x} tid {tid} sid {sid} addr {addr:#x} size {size:#x} {tail}"
        );
    } else {
        say!(
            "bindings of {shader_key:016x}: binding {binding} elem {elem} what {what} desc {desc} dim {dim:#x} flags {flags:#x} tid {tid} sid {sid} addr {addr:#x} size {size:#x} {tail}"
        );
    }
}

fn xp_ts_step(
    state: &mut XpTsState,
    sel: u32,
    cur_img: u64,
    load_is_clear: bool,
    pass_w: u32,
) -> bool {
    let fire = ((sel & 1) == 0 || cur_img != state.last_img)
        && ((sel & 2) == 0 || load_is_clear)
        && ((sel & 4) == 0 || state.last_w >= 8192);
    state.last_img = cur_img;
    state.last_w = pass_w;
    fire
}

/// Evaluates the `DM_VK_XP_TS` bit-4 trigger filter for a depth pass and updates
/// the tracked last depth image and width.
#[unsafe(no_mangle)]
pub extern "C" fn vka_draw_xp_ts_due(
    sel: u32,
    cur_img: u64,
    load_is_clear: bool,
    pass_w: u32,
) -> bool {
    let mut st = super::lock(&XP_TS);
    xp_ts_step(&mut st, sel, cur_img, load_is_clear, pass_w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dloop_record_dedups_and_caps_at_sixteen() {
        let mut st = DloopState { seen: Vec::new() };
        assert_eq!(dloop_record_key(&mut st, 0xaa), Some(1));
        assert_eq!(dloop_record_key(&mut st, 0xaa), None);
        for i in 1..16u64 {
            assert_eq!(dloop_record_key(&mut st, i), Some((i + 1) as usize));
        }
        assert_eq!(dloop_record_key(&mut st, 0xff), None);
    }

    #[test]
    fn bindlog_words_and_xp_ts_filter_match_rules() {
        let text = format_bindlog_words(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert_eq!(text, "first words 1 2 3 4 | 5 6 7 8");

        let mut st = XpTsState {
            last_img: 0,
            last_w: 0,
        };
        assert!(xp_ts_step(&mut st, 0b001, 0x10, false, 1280));
        assert!(!xp_ts_step(&mut st, 0b001, 0x10, false, 8192));
        assert!(xp_ts_step(&mut st, 0b111, 0x20, true, 1280));
        assert!(!xp_ts_step(&mut st, 0b111, 0x30, true, 1280));
    }
}
