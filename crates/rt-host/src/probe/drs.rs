// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Dynamic resolution (`drs_ctl`) state machine and hysteresis migrated from `engine/host/probe.c`.

/// Expected AArch64 instructions at the four `drs_ctl` offsets.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const INSN_PARAMS: u32 = 0xf942_e948; // ldr x8, [x10, #0x5d0]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const INSN_PICK: u32 = 0xf940_7a69; // ldr x9, [x19, #0xf0]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const INSN_BUDGET: u32 = 0xbd40_ea62; // ldr s2, [x19, #0xe8]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const INSN_PRESET: u32 = 0x3940_a688; // ldrb w8, [x20, #0x29]

/// Selects the target frame rate cap (`1..=60`, default `60`).
pub(crate) fn drs_cap_from(
    limit_get: i32,
    fps_limit_env: Option<&str>,
    fps_target_env: Option<&str>,
) -> i32 {
    let mut c = limit_get;
    if c <= 0 {
        let mut e = fps_limit_env;
        if e.and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(0) <= 0 {
            e = fps_target_env;
        }
        c = e.and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(0);
    }
    if c > 0 && c <= 60 { c } else { 60 }
}

/// Scales the game's GPU frame budget (`s1`) for `cap` fps relative to the game's 60 fps frame.
#[inline]
pub(crate) fn scale_budget(s1: f32, cap: i32) -> f32 {
    s1 * (60.0 / cap as f32)
}

/// Step-down slack and asymmetric step-up wait state for `drs_clamp`.
#[derive(Clone, Debug)]
pub(crate) struct DrsClampState {
    base: f32,
    pub wait_s: f32,
    last_down: f64,
    last_up: f64,
    calm_since: f64,
    pub last_out: f32,
    pub nlog: u32,
}

impl DrsClampState {
    pub(crate) const fn new() -> Self {
        Self {
            base: 1.0,
            wait_s: 1.0,
            last_down: 0.0,
            last_up: 0.0,
            calm_since: 0.0,
            last_out: 0.0,
            nlog: 0,
        }
    }
}

impl Default for DrsClampState {
    fn default() -> Self {
        Self::new()
    }
}

/// Inputs for one `drs_clamp` controller decision.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DrsClampInput {
    pub pick: f32,
    pub cur: f32,
    pub lo: f32,
    pub hi: f32,
    pub now: f64,
    pub measured_fps: Option<f32>,
    pub cap: i32,
}

impl DrsClampState {
    /// Computes the clamped render rate (`(out, should_log)`) for one controller decision.
    pub(crate) fn step(&mut self, input: DrsClampInput) -> (f32, bool) {
        let DrsClampInput {
            pick,
            cur,
            lo,
            hi,
            now,
            measured_fps,
            cap,
        } = input;
        let mut out = pick.clamp(lo, hi);
        // Step down only once measured FPS drops 15% below the target cap.
        const SLACK: f32 = 15.0;
        if out > cur + 0.001
            && measured_fps.is_some_and(|fps| fps >= cap as f32 * (100.0 - SLACK) / 100.0)
        {
            out = cur;
        }
        if cur >= lo && cur <= hi + 0.001 {
            if out > cur + 0.001 {
                if now - self.last_up < 2.0 {
                    self.wait_s = (self.wait_s * 2.0).min(30.0);
                    self.calm_since = now;
                }
                self.last_down = now;
            } else if out < cur - 0.001 {
                if now - self.last_down < f64::from(self.wait_s) {
                    out = cur;
                } else {
                    self.last_up = now;
                }
            }
            if now - self.calm_since > 10.0 && self.wait_s > self.base {
                self.wait_s = (self.wait_s / 2.0).max(self.base);
                self.calm_since = now;
            }
        }
        let should_log = out != self.last_out && self.nlog < 300;
        if should_log {
            self.nlog += 1;
        }
        self.last_out = out;
        (out, should_log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_and_budget_scaling() {
        assert_eq!(drs_cap_from(30, None, None), 30);
        assert_eq!(drs_cap_from(0, Some("45"), Some("60")), 45);
        assert_eq!(drs_cap_from(0, Some("0"), Some("30")), 30);
        assert_eq!(drs_cap_from(0, Some("120"), None), 60);
        assert!((scale_budget(80.0, 30) - 160.0).abs() < 1e-4);
    }

    #[test]
    fn clamp_applies_slack_backoff_and_decay() {
        let mut st = DrsClampState::default();
        let run = |st: &mut DrsClampState, pick, cur, now, fps| {
            st.step(DrsClampInput {
                pick,
                cur,
                lo: 1.0,
                hi: 2.0,
                now,
                measured_fps: Some(fps),
                cap: 60,
            })
        };
        // High FPS (55 >= 51 at cap 60) suppresses step-down.
        let (out, _) = run(&mut st, 2.0, 1.0, 1.0, 55.0);
        assert_eq!(out, 1.0);
        // Low FPS (40 < 51) steps down immediately.
        let (out, log) = run(&mut st, 2.0, 1.0, 2.0, 40.0);
        assert_eq!(out, 2.0);
        assert!(log);
        // Step up blocked until wait_s (1.0 s) has elapsed.
        let (out, _) = run(&mut st, 1.0, 2.0, 2.5, 58.0);
        assert_eq!(out, 2.0);
        // Step up allowed after wait_s.
        let (out, _) = run(&mut st, 1.0, 2.0, 3.2, 58.0);
        assert_eq!(out, 1.0);
        // Quick reversal (< 2 s after step-up) doubles wait_s.
        let (out, _) = run(&mut st, 2.0, 1.0, 4.0, 40.0);
        assert_eq!(out, 2.0);
        assert_eq!(st.wait_s, 2.0);
        // After 10 s calm, wait_s halves back to base (1.0 s).
        let _ = run(&mut st, 2.0, 2.0, 15.0, 40.0);
        assert_eq!(st.wait_s, 1.0);
    }
}
