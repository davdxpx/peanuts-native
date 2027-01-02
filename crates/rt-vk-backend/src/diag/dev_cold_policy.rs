// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Pure cross-platform policy helpers for GPU hang reporting and upload batches
//! (`engine/gfx/vk_android/vka_dev.c`).

/// Number of upload batch command buffer slots.
pub const NUP: usize = 16;

/// Staging byte threshold at which an open upload batch is flushed mid-loop (64 MiB).
pub const UP_BATCH_FLUSH_BYTES: f64 = 64.0 * 1_048_576.0;

/// Default hang timeout in seconds when `DM_VK_HANG_S` is unset or `<= 0.5`.
pub const DEFAULT_HANG_S: f64 = 6.0;

/// `VK_ERROR_DEVICE_LOST`.
pub const VK_ERROR_DEVICE_LOST: i32 = -4;

/// Computes the hang timeout in nanoseconds from `hang_s_bits` (`f32::to_bits`).
pub fn hang_ns_from_bits(bits: u32) -> u64 {
    let mut s = f32::from_bits(bits) as f64;
    if s.partial_cmp(&0.5) != Some(std::cmp::Ordering::Greater) {
        s = DEFAULT_HANG_S;
    }
    (s * 1e9) as u64
}

/// Copies up to `out.len() - 1` bytes of `src` into `out` and NUL-terminates it.
pub fn copy_cstr_trunc<const N: usize>(src: &str, out: &mut [u8; N]) -> usize {
    if N == 0 {
        return 0;
    }
    let bytes = src.as_bytes();
    let len = bytes.len().min(N - 1);
    out[..len].copy_from_slice(&bytes[..len]);
    out[len] = 0;
    len
}

/// Formats the `vka_gpu_stuck` reason string into a NUL-terminated 96-byte buffer.
pub fn format_stuck_reason(res: i32, what: &str) -> [u8; 96] {
    let msg = if res == VK_ERROR_DEVICE_LOST {
        format!("{what} returned -4 (the device is lost)")
    } else {
        format!("{what} did not end in the hang time")
    };
    let mut buf = [0u8; 96];
    let _ = copy_cstr_trunc(&msg, &mut buf);
    buf
}

/// Returns whether an error log at zero-based occurrence `count` is below `limit`.
pub const fn should_log_capped(count: u32, limit: u32) -> bool {
    count < limit
}

/// Returns the upload batch ring index for `unext`.
pub const fn slot_index(unext: u32) -> usize {
    (unext as usize) % NUP
}

/// Returns whether `cb` matches any allocated upload batch command buffer.
pub fn is_batch_cb(cbs: &[usize; NUP], cb: usize) -> bool {
    cb != 0 && cbs.contains(&cb)
}

/// Returns whether an open upload batch should be flushed at `ubytes` of staging.
pub fn should_flush_batch(ubytes: u64) -> bool {
    (ubytes as f64) >= UP_BATCH_FLUSH_BYTES
}

/// Converts cumulative upload wait nanoseconds into milliseconds.
pub fn wait_ms_from_ns(wait_ns: u64) -> f64 {
    wait_ns as f64 / 1e6
}

/// Base scratch block allocation size (16 MiB).
pub const SCRATCH_BASE_CAP: u64 = 16u64 << 20;

/// Retry scratch block allocation size (1 MiB).
pub const SCRATCH_RETRY_CAP: u64 = 1u64 << 20;

/// Returns `align` or the default 16-byte scratch alignment when zero.
pub const fn scratch_align_or_default(align: u64) -> u64 {
    if align == 0 { 16 } else { align }
}

/// Rounds `used` up to the next multiple of `align` (non-zero).
pub const fn scratch_align_up(used: u64, align: u64) -> u64 {
    let rem = used % align;
    if rem == 0 {
        used
    } else {
        used.saturating_add(align - rem)
    }
}

/// Computes the 64 KiB-aligned backing size for a scratch block allocation.
pub const fn scratch_alloc_size(n: u64, retry: bool) -> u64 {
    let cap = if retry {
        SCRATCH_RETRY_CAP
    } else {
        SCRATCH_BASE_CAP
    };
    if n > cap {
        n.saturating_add(0xFFFF) & !0xFFFF
    } else {
        cap
    }
}

/// Returns whether a scratch block with `fence` is idle under submission/upload timelines.
pub const fn sblk_is_idle(fence: u64, up: bool, done: u64, udone: u64) -> bool {
    let mark = if up { udone } else { done };
    fence <= mark
}

/// Returns whether an idle scratch block should be evicted under `idle_cap`.
pub const fn should_evict_idle_block(size: u64, idle_so_far: u64, idle_cap: u64) -> bool {
    size > SCRATCH_BASE_CAP || idle_so_far.saturating_add(size) > idle_cap
}

/// Computes the `PN_VKB_TAIL_*` bitmask blocking tail release for a submission.
pub fn tail_never_mask(
    timeline_off: bool,
    sparse: bool,
    meshes: bool,
    hook: bool,
    gate: bool,
    gl: bool,
) -> u32 {
    use crate::tail::{
        PN_VKB_TAIL_GATE, PN_VKB_TAIL_GL, PN_VKB_TAIL_HOOK, PN_VKB_TAIL_MESH, PN_VKB_TAIL_TIMELINE,
        PN_VKB_TAIL_VIRTUAL,
    };
    let mut never = if timeline_off {
        PN_VKB_TAIL_TIMELINE
    } else {
        0
    };
    if sparse {
        never |= PN_VKB_TAIL_VIRTUAL;
    }
    if meshes {
        never |= PN_VKB_TAIL_MESH;
    }
    if hook {
        never |= PN_VKB_TAIL_HOOK;
    }
    if gate {
        never |= PN_VKB_TAIL_GATE;
    }
    if gl {
        never |= PN_VKB_TAIL_GL;
    }
    never
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hang_ns_defaults_and_preserves_valid_values() {
        assert_eq!(hang_ns_from_bits(6.0f32.to_bits()), 6_000_000_000);
        assert_eq!(hang_ns_from_bits(0.5f32.to_bits()), 6_000_000_000);
        assert_eq!(hang_ns_from_bits(0.0f32.to_bits()), 6_000_000_000);
        assert_eq!(hang_ns_from_bits((-3.0f32).to_bits()), 6_000_000_000);
        assert_eq!(hang_ns_from_bits(f32::NAN.to_bits()), 6_000_000_000);
        assert_eq!(hang_ns_from_bits(2.5f32.to_bits()), 2_500_000_000);
    }

    #[test]
    fn stuck_reason_formats_and_truncates_safely() {
        let lost = format_stuck_reason(VK_ERROR_DEVICE_LOST, "a submission");
        let lost_s = core::ffi::CStr::from_bytes_until_nul(&lost)
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(lost_s, "a submission returned -4 (the device is lost)");

        let timeout = format_stuck_reason(2, "queue idle");
        let timeout_s = core::ffi::CStr::from_bytes_until_nul(&timeout)
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(timeout_s, "queue idle did not end in the hang time");

        let long_what = "x".repeat(200);
        let trunc = format_stuck_reason(VK_ERROR_DEVICE_LOST, &long_what);
        assert_eq!(trunc[95], 0);
        assert!(trunc[..95].iter().all(|&b| b == b'x'));
    }

    #[test]
    fn batch_slot_and_membership_checks() {
        assert_eq!(slot_index(0), 0);
        assert_eq!(slot_index(15), 15);
        assert_eq!(slot_index(16), 0);
        assert_eq!(slot_index(33), 1);

        let mut cbs = [0usize; NUP];
        cbs[3] = 0x1000;
        assert!(!is_batch_cb(&cbs, 0));
        assert!(!is_batch_cb(&cbs, 0x2000));
        assert!(is_batch_cb(&cbs, 0x1000));
    }

    #[test]
    fn batch_flush_threshold_and_wait_stats() {
        let threshold = 64u64 * 1_048_576;
        assert!(!should_flush_batch(threshold - 1));
        assert!(should_flush_batch(threshold));
        assert!(should_flush_batch(threshold + 4096));

        assert!(should_log_capped(0, 4));
        assert!(should_log_capped(3, 4));
        assert!(!should_log_capped(4, 4));
        assert_eq!(wait_ms_from_ns(2_500_000), 2.5);
    }

    #[test]
    fn copy_cstr_trunc_handles_empty_and_exact_fit() {
        let mut small = [0xAAu8; 4];
        assert_eq!(copy_cstr_trunc("", &mut small), 0);
        assert_eq!(small[0], 0);
        assert_eq!(copy_cstr_trunc("abcdef", &mut small), 3);
        assert_eq!(&small, b"abc\0");
    }

    #[test]
    fn scratch_align_and_sizing_rules() {
        assert_eq!(scratch_align_or_default(0), 16);
        assert_eq!(scratch_align_or_default(256), 256);
        assert_eq!(scratch_align_up(0, 16), 0);
        assert_eq!(scratch_align_up(16, 16), 16);
        assert_eq!(scratch_align_up(17, 16), 32);
        assert_eq!(scratch_align_up(100, 64), 128);
        assert_eq!(scratch_alloc_size(1024, false), SCRATCH_BASE_CAP);
        assert_eq!(scratch_alloc_size(1024, true), SCRATCH_RETRY_CAP);
        assert_eq!(
            scratch_alloc_size(SCRATCH_BASE_CAP + 1, false),
            SCRATCH_BASE_CAP + 0x10000
        );
        assert_eq!(
            scratch_alloc_size(SCRATCH_RETRY_CAP + 1, true),
            SCRATCH_RETRY_CAP + 0x10000
        );
    }

    #[test]
    fn scratch_idle_eviction_and_tail_never_mask() {
        use crate::tail::{
            PN_VKB_TAIL_GATE, PN_VKB_TAIL_GL, PN_VKB_TAIL_HOOK, PN_VKB_TAIL_MESH,
            PN_VKB_TAIL_TIMELINE, PN_VKB_TAIL_VIRTUAL,
        };
        assert!(sblk_is_idle(5, false, 5, 0));
        assert!(!sblk_is_idle(6, false, 5, 99));
        assert!(sblk_is_idle(3, true, 0, 3));
        assert!(!sblk_is_idle(4, true, 99, 3));

        assert!(should_evict_idle_block(SCRATCH_BASE_CAP + 1, 0, u64::MAX));
        assert!(!should_evict_idle_block(
            SCRATCH_BASE_CAP,
            0,
            SCRATCH_BASE_CAP
        ));
        assert!(should_evict_idle_block(
            1,
            SCRATCH_BASE_CAP,
            SCRATCH_BASE_CAP
        ));

        assert_eq!(tail_never_mask(false, false, false, false, false, false), 0);
        let all = tail_never_mask(true, true, true, true, true, true);
        assert_eq!(
            all,
            PN_VKB_TAIL_TIMELINE
                | PN_VKB_TAIL_VIRTUAL
                | PN_VKB_TAIL_MESH
                | PN_VKB_TAIL_HOOK
                | PN_VKB_TAIL_GATE
                | PN_VKB_TAIL_GL
        );
    }
}
