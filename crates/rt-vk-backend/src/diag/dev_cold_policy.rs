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
    if !(s > 0.5) {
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
}
