// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Pure address-range and Horizon core-mask validation helpers moved from `engine/host/hle_thread.c`.

pub const R_BAD_CORE: u32 = 0xE201;
pub const R_BAD_COMBO: u32 = 0xE801;
pub const PROC_CORES: u64 = 0x7;
pub const PROC_CORES_OZ: u64 = 0x3F;

pub fn in_range(v: u64, lo: u64, hi: u64) -> bool {
    v >= lo && v < hi
}

/// Align `sp` down to 8 bytes and pick the conservative stack scan upper bound
/// (`top` when within 8 MiB above `sp`, otherwise `sp + 1 MiB`).
pub fn stack_scan_bounds(sp: u64, top: u64) -> (u64, u64) {
    let aligned = sp & !7u64;
    let end = if top > aligned && top - aligned <= (8u64 << 20) {
        top
    } else {
        aligned.saturating_add(1u64 << 20)
    };
    (aligned, end)
}

/// Check whether any 8-byte little-endian word in `bytes` falls in `[lo, hi)`.
pub fn has_u64_in_range(bytes: &[u8], lo: u64, hi: u64) -> bool {
    let mut i = 0usize;
    while i + 8 <= bytes.len() {
        let mut word_bytes = [0u8; 8];
        word_bytes.copy_from_slice(&bytes[i..i + 8]);
        if in_range(u64::from_le_bytes(word_bytes), lo, hi) {
            return true;
        }
        i += 8;
    }
    false
}

/// Validate `CreateThread` ideal core (`-2` selects process default core `0`).
pub fn create_thread_core(raw_core: i32, ounce: bool) -> Option<i32> {
    let core = if raw_core == -2 { 0 } else { raw_core };
    let max_core = if ounce { 5 } else { 3 };
    let proc_mask = if ounce { PROC_CORES_OZ } else { PROC_CORES };
    if core < 0 || core > max_core || ((proc_mask >> core) & 1) == 0 {
        return None;
    }
    Some(core)
}

/// Validate and normalize `SetThreadCoreMask` (`-2` = process default, `-1` = don't care, `-3` = keep ideal core).
pub fn core_mask_validate(
    raw_core: i32,
    raw_mask: u64,
    ounce: bool,
    cur_core: i32,
) -> Result<(i32, u64), u32> {
    let (c, m) = if raw_core == -2 {
        (0, 1u64)
    } else {
        (raw_core, raw_mask)
    };
    let proc_mask = if ounce { PROC_CORES_OZ } else { PROC_CORES };
    let max_core = if ounce { 5 } else { 3 };
    if (m & !proc_mask) != 0 {
        return Err(R_BAD_CORE);
    }
    if m == 0 {
        return Err(R_BAD_COMBO);
    }
    if c > max_core || c < -3 {
        return Err(R_BAD_CORE);
    }
    if c >= 0 && ((m >> c) & 1) == 0 {
        return Err(R_BAD_COMBO);
    }
    let mut new_core = if c >= 0 { c } else { cur_core };
    if new_core < 0 || ((m >> new_core) & 1) == 0 {
        new_core = m.trailing_zeros() as i32;
    }
    Ok((new_core, m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_scan_bounds_and_word_search() {
        assert_eq!(stack_scan_bounds(0x1005, 0x10_0000), (0x1000, 0x10_0000));
        assert_eq!(
            stack_scan_bounds(0x1000, 0x1000 + (9u64 << 20)),
            (0x1000, 0x1000 + (1u64 << 20))
        );
        assert_eq!(
            stack_scan_bounds(0x2000, 0x1000),
            (0x2000, 0x2000 + (1u64 << 20))
        );

        let mut buf = [0u8; 24];
        buf[8..16].copy_from_slice(&0x5555u64.to_le_bytes());
        assert!(has_u64_in_range(&buf, 0x5000, 0x6000));
        assert!(!has_u64_in_range(&buf, 0x6000, 0x7000));
        assert!(!has_u64_in_range(&buf[..7], 0, u64::MAX));
    }

    #[test]
    fn create_core_and_mask_validation() {
        assert_eq!(create_thread_core(-2, false), Some(0));
        assert_eq!(create_thread_core(2, false), Some(2));
        assert_eq!(create_thread_core(3, false), None); // PROC_CORES = 0b111
        assert_eq!(create_thread_core(5, true), Some(5));
        assert_eq!(create_thread_core(6, true), None);
        assert_eq!(create_thread_core(-1, false), None);

        assert_eq!(core_mask_validate(-2, 0, false, 2), Ok((0, 1)));
        assert_eq!(core_mask_validate(-3, 0b100, false, 0), Ok((2, 0b100)));
        assert_eq!(core_mask_validate(-1, 0b110, false, 1), Ok((1, 0b110)));
        assert_eq!(core_mask_validate(0, 0b1000, false, 0), Err(R_BAD_CORE));
        assert_eq!(core_mask_validate(0, 0, false, 0), Err(R_BAD_COMBO));
        assert_eq!(core_mask_validate(0, 0b110, false, 0), Err(R_BAD_COMBO));
        assert_eq!(core_mask_validate(-4, 1, false, 0), Err(R_BAD_CORE));
        assert_eq!(core_mask_validate(4, 1 << 4, true, 0), Ok((4, 1 << 4)));
    }
}
