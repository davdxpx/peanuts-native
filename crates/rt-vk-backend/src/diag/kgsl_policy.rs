// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Pure, cross-platform rules for the GPU clock floor transport (`vka_dev.c`): KGSL power
//! constraint encoding, `/dev/kgsl-3d*` context diffing, `DM_VK_GPU_FLOOR_VIA` gating,
//! `DM_VK_GPU_FLOOR_AUTO` mode resolution, ADPF fallback gating, and periodic GMU refresh.

/// `KGSL_CONSTRAINT_NONE`.
pub const KGSL_CONSTRAINT_NONE: u32 = 0;
/// `KGSL_CONSTRAINT_PWRLEVEL`.
pub const KGSL_CONSTRAINT_PWRLEVEL: u32 = 1;
/// `KGSL_PROP_PWR_CONSTRAINT`.
#[cfg_attr(not(any(target_os = "android", feature = "c-host")), allow(dead_code))]
pub const KGSL_PROP_PWR_CONSTRAINT: u32 = 0x12;
/// Maximum `/dev/kgsl-3d*` file descriptors tracked per process.
#[cfg_attr(not(any(target_os = "android", feature = "c-host")), allow(dead_code))]
pub const KG_FDS: usize = 4;
/// Maximum KGSL context IDs scanned per descriptor (`1..KG_IDS`).
pub const KG_IDS: usize = 1024;
/// Byte length of the per-descriptor ownership bitmap.
pub const KG_OWN_BYTES: usize = KG_IDS / 8;
/// Maximum queue contexts retained after `vkCreateDevice`.
pub const KG_CTX: usize = 8;
/// Re-send the KGSL constraint every N frames (GMU drops rules across context re-registration).
pub const KGSL_REFRESH_FRAMES: u64 = 30;

/// One descriptor's KGSL context ownership bitmap (`fd`, bitmask for IDs `1..KG_IDS`).
pub type OwnBitmap = (i32, [u8; KG_OWN_BYTES]);

/// True when a `/proc/self/fd/*` symlink target names a KGSL 3D device node (`/dev/kgsl-3d*`).
#[inline]
pub fn is_kgsl_dev_path(path: &[u8]) -> bool {
    path.starts_with(b"/dev/kgsl-3d")
}

/// Parses an entry name from `/proc/self/fd` into a descriptor number above stdio (`> 2`).
pub fn parse_proc_fd(name: &[u8]) -> Option<i32> {
    if name.is_empty() {
        return None;
    }
    let mut val: i32 = 0;
    for &b in name {
        if !b.is_ascii_digit() {
            break;
        }
        val = val.checked_mul(10)?.checked_add(i32::from(b - b'0'))?;
    }
    (val > 2).then_some(val)
}

/// Marks `id` as owned in a `KG_OWN_BYTES` bitmap.
#[inline]
pub fn bitmap_set(map: &mut [u8; KG_OWN_BYTES], id: u32) {
    let idx = id as usize;
    if idx < KG_IDS {
        map[idx / 8] |= 1u8 << (idx % 8);
    }
}

/// True when `id` is set in a `KG_OWN_BYTES` bitmap.
#[inline]
pub fn bitmap_has(map: &[u8; KG_OWN_BYTES], id: u32) -> bool {
    let idx = id as usize;
    idx < KG_IDS && ((map[idx / 8] >> (idx % 8)) & 1) != 0
}

/// Returns the KGSL `(fd, context_id)` pairs owned in `after` and not in `before`, capped at
/// [`KG_CTX`]. When `has_present_queue` is true and more than one context was created, drops the
/// last one (the idle present queue gets the highest newly allocated ID).
pub fn diff_new_contexts(
    before: &[OwnBitmap],
    after: &[OwnBitmap],
    has_present_queue: bool,
) -> Vec<(i32, u32)> {
    let mut out = Vec::new();
    for &(fd, ref own) in after {
        let prev = before.iter().find(|&&(wfd, _)| wfd == fd).map(|b| &b.1);
        for id in 1..(KG_IDS as u32) {
            if out.len() >= KG_CTX {
                break;
            }
            let was_owned = prev.is_some_and(|m| bitmap_has(m, id));
            if bitmap_has(own, id) && !was_owned {
                out.push((fd, id));
            }
        }
    }
    if has_present_queue && out.len() > 1 {
        out.pop();
    }
    out
}

/// Encodes a percentage floor `s` into `(constraint_type, level)` for `KGSL_PROP_PWR_CONSTRAINT`.
///
/// `s <= 0` removes the constraint (`KGSL_CONSTRAINT_NONE`, `0`). On host-DCVS kernels (or at
/// `s >= 100`) KGSL accepts only level `1` (highest clock). On GMU-DCVS kernels, levels `2..=99`
/// request that percentage of the highest clock.
#[inline]
pub const fn encode_pwr_constraint(pct: i32, host_dcvs: bool) -> (u32, u32) {
    if pct <= 0 {
        return (KGSL_CONSTRAINT_NONE, 0);
    }
    let level = if pct >= 100 || host_dcvs {
        1
    } else if pct < 2 {
        2
    } else {
        pct as u32
    };
    (KGSL_CONSTRAINT_PWRLEVEL, level)
}

/// Encodes a percentage floor `s` into `(type, scale)` for `VK_QCOM_queue_perf_hint`.
#[inline]
pub const fn encode_qcom_perf_hint(pct: i32) -> (u32, u32) {
    if pct >= 100 {
        (2, 0)
    } else if pct > 0 {
        (3, pct as u32)
    } else {
        (0, 0)
    }
}

/// Evaluates `DM_VK_GPU_FLOOR_VIA` (`0` = auto, `1` = KGSL only, `2` = ADPF only, `3` = off).
#[inline]
pub const fn floor_via_allowed(via_mode: u32, is_kgsl: bool) -> bool {
    via_mode == 0 || via_mode == if is_kgsl { 1 } else { 2 }
}

/// Resolves the active `DM_VK_GPU_FLOOR_AUTO` mode (`-1` when no direct floor backend exists).
///
/// Defaults to `1` (auto) on host-DCVS kernels (where a fixed floor pins the highest clock in
/// every scene) and `0` (fixed) elsewhere when `live_auto < 0`.
#[inline]
pub const fn floor_mode_resolve(
    has_perf_hint: bool,
    has_kgsl: bool,
    live_auto: i32,
    host_dcvs: bool,
) -> i32 {
    if !has_perf_hint && !has_kgsl {
        return -1;
    }
    if live_auto >= 0 {
        return live_auto;
    }
    if !has_perf_hint && host_dcvs { 1 } else { 0 }
}

/// Returns the ADPF fallback floor level (`0` when disabled or superseded by queue hint / KGSL).
#[inline]
pub const fn floor_adpf_level(
    has_perf_hint: bool,
    has_kgsl: bool,
    adpf_on: bool,
    via_mode: u32,
    floor_top: i32,
) -> i32 {
    if !has_perf_hint && !has_kgsl && adpf_on && floor_via_allowed(via_mode, false) {
        floor_top
    } else {
        0
    }
}

/// True when the KGSL power constraint should be re-sent for `frame` after `sent_frame`.
#[inline]
pub const fn floor_needs_refresh(has_perf_hint: bool, frame: u64, sent_frame: u64) -> bool {
    if has_perf_hint {
        return false;
    }
    if frame < sent_frame {
        return true;
    }
    match sent_frame.checked_add(KGSL_REFRESH_FRAMES) {
        Some(due) => frame >= due,
        None => false,
    }
}

/// True when a non-tail, non-forced floor update can return before locking the queue mutex.
#[inline]
pub const fn floor_set_should_skip(tail: bool, again: bool, cur: i32, target: i32) -> bool {
    !tail && !again && cur == target
}

/// Selects the effective floor level for a locked `floor_set_` update (`tail` mode uses `target`
/// only while at least one counted submission with draws is in flight).
#[inline]
pub const fn floor_effective_level(tail: bool, tail_count: i32, target: i32) -> i32 {
    if tail && tail_count <= 0 { 0 } else { target }
}

/// Formats KGSL context IDs as a comma-separated list for the startup log line.
pub fn format_context_ids(ids: &[u32]) -> String {
    let mut out = String::new();
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&id.to_string());
    }
    out
}

/// Human-readable label for the active floor transport (`vka_floor_state`).
#[inline]
pub const fn floor_state_label(
    has_perf_hint: bool,
    has_kgsl: bool,
    adpf_level: i32,
) -> &'static [u8] {
    if has_perf_hint {
        b"queue hint\0"
    } else if has_kgsl {
        b"KGSL\0"
    } else if adpf_level != 0 {
        b"ADPF\0"
    } else {
        b"off\0"
    }
}

/// Human-readable suffix for the `GPU clock floor<suffix>:` log line.
#[inline]
pub const fn floor_level_kind(pct: i32) -> &'static str {
    if pct >= 100 {
        "highest"
    } else if pct > 0 {
        "scaled"
    } else {
        "default governor"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kgsl_constraint_encoding_matches_gmu_and_host_dcvs() {
        assert_eq!(encode_pwr_constraint(0, false), (KGSL_CONSTRAINT_NONE, 0));
        assert_eq!(encode_pwr_constraint(-5, true), (KGSL_CONSTRAINT_NONE, 0));
        assert_eq!(
            encode_pwr_constraint(1, false),
            (KGSL_CONSTRAINT_PWRLEVEL, 2)
        );
        assert_eq!(
            encode_pwr_constraint(50, false),
            (KGSL_CONSTRAINT_PWRLEVEL, 50)
        );
        assert_eq!(
            encode_pwr_constraint(99, false),
            (KGSL_CONSTRAINT_PWRLEVEL, 99)
        );
        assert_eq!(
            encode_pwr_constraint(100, false),
            (KGSL_CONSTRAINT_PWRLEVEL, 1)
        );
        assert_eq!(
            encode_pwr_constraint(150, false),
            (KGSL_CONSTRAINT_PWRLEVEL, 1)
        );
        assert_eq!(
            encode_pwr_constraint(50, true),
            (KGSL_CONSTRAINT_PWRLEVEL, 1)
        );
        assert_eq!(
            encode_pwr_constraint(25, true),
            (KGSL_CONSTRAINT_PWRLEVEL, 1)
        );
    }

    #[test]
    fn qcom_perf_hint_encoding_matches_driver_contract() {
        assert_eq!(encode_qcom_perf_hint(0), (0, 0));
        assert_eq!(encode_qcom_perf_hint(-1), (0, 0));
        assert_eq!(encode_qcom_perf_hint(50), (3, 50));
        assert_eq!(encode_qcom_perf_hint(99), (3, 99));
        assert_eq!(encode_qcom_perf_hint(100), (2, 0));
        assert_eq!(encode_qcom_perf_hint(120), (2, 0));
    }

    #[test]
    fn proc_fd_and_kgsl_path_matching() {
        assert!(is_kgsl_dev_path(b"/dev/kgsl-3d0"));
        assert!(is_kgsl_dev_path(b"/dev/kgsl-3d1"));
        assert!(!is_kgsl_dev_path(b"/dev/dri/renderD128"));
        assert!(!is_kgsl_dev_path(b"/dev/kgsl-2d0"));

        assert_eq!(parse_proc_fd(b"."), None);
        assert_eq!(parse_proc_fd(b".."), None);
        assert_eq!(parse_proc_fd(b"0"), None);
        assert_eq!(parse_proc_fd(b"2"), None);
        assert_eq!(parse_proc_fd(b"3"), Some(3));
        assert_eq!(parse_proc_fd(b"42"), Some(42));
        assert_eq!(parse_proc_fd(b"999999999999"), None);
    }

    #[test]
    fn context_diff_keeps_only_new_ids_and_drops_present_queue() {
        let mut before_fd5 = [0u8; KG_OWN_BYTES];
        bitmap_set(&mut before_fd5, 1);
        bitmap_set(&mut before_fd5, 4);

        let mut after_fd5 = before_fd5;
        bitmap_set(&mut after_fd5, 7);
        bitmap_set(&mut after_fd5, 9);

        let mut after_fd8 = [0u8; KG_OWN_BYTES];
        bitmap_set(&mut after_fd8, 2);

        let before = [(5, before_fd5)];
        let after = [(5, after_fd5), (8, after_fd8)];

        assert_eq!(
            diff_new_contexts(&before, &after, false),
            vec![(5, 7), (5, 9), (8, 2)]
        );
        assert_eq!(
            diff_new_contexts(&before, &after, true),
            vec![(5, 7), (5, 9)]
        );
        assert_eq!(
            diff_new_contexts(&[], &[(8, after_fd8)], true),
            vec![(8, 2)]
        );
        assert_eq!(format_context_ids(&[7, 9]), "7,9");
        assert_eq!(format_context_ids(&[]), "");

        let mut many = [0u8; KG_OWN_BYTES];
        for id in 1..20 {
            bitmap_set(&mut many, id);
        }
        assert_eq!(diff_new_contexts(&[], &[(3, many)], false).len(), KG_CTX);
    }

    #[test]
    fn floor_via_and_adpf_fallback_policy() {
        assert!(floor_via_allowed(0, true));
        assert!(floor_via_allowed(0, false));
        assert!(floor_via_allowed(1, true));
        assert!(!floor_via_allowed(1, false));
        assert!(!floor_via_allowed(2, true));
        assert!(floor_via_allowed(2, false));
        assert!(!floor_via_allowed(3, true));
        assert!(!floor_via_allowed(3, false));

        assert_eq!(floor_adpf_level(false, false, true, 0, 100), 100);
        assert_eq!(floor_adpf_level(false, false, true, 2, 75), 75);
        assert_eq!(floor_adpf_level(false, false, true, 1, 100), 0);
        assert_eq!(floor_adpf_level(false, false, true, 3, 100), 0);
        assert_eq!(floor_adpf_level(false, false, false, 0, 100), 0);
        assert_eq!(floor_adpf_level(true, false, true, 0, 100), 0);
        assert_eq!(floor_adpf_level(false, true, true, 0, 100), 0);
    }

    #[test]
    fn floor_mode_defaults_to_auto_on_host_dcvs_and_respects_overrides() {
        assert_eq!(floor_mode_resolve(false, false, -1, false), -1);
        assert_eq!(floor_mode_resolve(false, false, 2, true), -1);
        assert_eq!(floor_mode_resolve(false, true, -1, true), 1);
        assert_eq!(floor_mode_resolve(false, true, -1, false), 0);
        assert_eq!(floor_mode_resolve(true, false, -1, true), 0);
        assert_eq!(floor_mode_resolve(true, false, -1, false), 0);
        assert_eq!(floor_mode_resolve(false, true, 0, true), 0);
        assert_eq!(floor_mode_resolve(false, true, 2, true), 2);
        assert_eq!(floor_mode_resolve(true, false, 2, false), 2);
    }

    #[test]
    fn refresh_tail_and_state_labels() {
        assert!(!floor_needs_refresh(true, 100, 0));
        assert!(!floor_needs_refresh(false, 29, 0));
        assert!(floor_needs_refresh(false, 30, 0));
        assert!(floor_needs_refresh(false, 5, 10));
        assert!(!floor_needs_refresh(false, u64::MAX, u64::MAX));

        assert!(floor_set_should_skip(false, false, 50, 50));
        assert!(!floor_set_should_skip(false, false, 50, 75));
        assert!(!floor_set_should_skip(true, false, 50, 50));
        assert!(!floor_set_should_skip(false, true, 50, 50));

        assert_eq!(floor_effective_level(true, 0, 100), 0);
        assert_eq!(floor_effective_level(true, -1, 100), 0);
        assert_eq!(floor_effective_level(true, 2, 100), 100);
        assert_eq!(floor_effective_level(false, 0, 75), 75);

        assert_eq!(floor_state_label(true, true, 100), b"queue hint\0");
        assert_eq!(floor_state_label(false, true, 100), b"KGSL\0");
        assert_eq!(floor_state_label(false, false, 100), b"ADPF\0");
        assert_eq!(floor_state_label(false, false, 0), b"off\0");

        assert_eq!(floor_level_kind(100), "highest");
        assert_eq!(floor_level_kind(50), "scaled");
        assert_eq!(floor_level_kind(0), "default governor");
    }
}
