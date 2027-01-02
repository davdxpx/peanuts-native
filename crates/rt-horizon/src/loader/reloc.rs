// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Symbol hashing, `DT_RELR` decoding, libopus table binding, and cross-module `.xmod.tsv` rules.

/// FNV-1a 32-bit hash matching `loader.c`'s symbol lookup hash table.
pub fn sym_hash(bytes: &[u8]) -> u32 {
    let mut h = 2166136261u32;
    for &b in bytes {
        h = (h ^ u32::from(b)).wrapping_mul(16777619u32);
    }
    h
}

/// FNV-1a 64-bit hash used by `DM_LOADHASH` for host symbol tokens.
pub fn sym_hash64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    h
}

/// Walk a `DT_RELR` stream at `base + relr` (`relrsz` bytes) adding `delta` to every slot.
/// Returns `None` if a bitmap entry appears before any start offset.
///
/// # Safety
/// `base` must point to a mapped image covering the `DT_RELR` table and every slot it references.
pub unsafe fn relr_apply(base: *mut u8, relr: u64, relrsz: u64, delta: u64) -> Option<u32> {
    let count = (relrsz / 8) as usize;
    // SAFETY: caller guarantees `[base + relr, base + relr + relrsz)` is readable and aligned.
    let entries =
        unsafe { std::slice::from_raw_parts(base.add(relr as usize).cast::<u64>(), count) };
    let mut where_ptr: *mut u64 = std::ptr::null_mut();
    let mut applied = 0u32;
    for &entry in entries {
        if (entry & 1) == 0 {
            // SAFETY: caller guarantees entry offset points to a valid 8-byte slot in the image.
            unsafe {
                where_ptr = base.add(entry as usize).cast::<u64>();
                *where_ptr = (*where_ptr).wrapping_add(delta);
                where_ptr = where_ptr.add(1);
            }
            applied = applied.wrapping_add(1);
            continue;
        }
        if where_ptr.is_null() {
            return None;
        }
        let mut bits = entry >> 1;
        let mut bit = 0usize;
        while bits != 0 {
            if (bits & 1) != 0 {
                // SAFETY: caller guarantees bitmap slots lie inside the image.
                unsafe {
                    let slot = where_ptr.add(bit);
                    *slot = (*slot).wrapping_add(delta);
                }
                applied = applied.wrapping_add(1);
            }
            bits >>= 1;
            bit += 1;
        }
        // SAFETY: caller guarantees the next slot pointer stays within valid address arithmetic.
        where_ptr = unsafe { where_ptr.add(63) };
    }
    Some(applied)
}

/// Whether an `sdk` symbol is a private libopus read-only data table (must bind to `sdk`'s own copy).
pub fn sdk_libopus_table_match(
    name_first: u8,
    st_info: u8,
    self_addr: u64,
    ro_start: u64,
    data_start: u64,
) -> bool {
    let is_object = (st_info & 0xf) == 1; // STT_OBJECT
    let read_only = self_addr >= ro_start && self_addr < data_start;
    is_object && read_only && name_first != b'_'
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XmodRowKind {
    Branch = 1,
    BranchLink = 2,
    Ptr = 3,
}

#[derive(Debug, PartialEq, Eq)]
pub enum XmodLine<'a> {
    Skip,
    Row {
        off: u64,
        kind: XmodRowKind,
        to: &'a str,
        toff: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XmodLineErr {
    BuildMismatch,
    BadRow,
}

fn parse_hex_u64(s: &str) -> Option<u64> {
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if s.is_empty() {
        return None;
    }
    u64::from_str_radix(s, 16).ok()
}

/// Parse one line from `<module>.xmod.tsv`.
pub fn parse_xmod_line<'a>(
    line: &'a str,
    expected_build_id: &str,
) -> Result<XmodLine<'a>, XmodLineErr> {
    if let Some(rest) = line.strip_prefix('#') {
        let mut parts = rest.split_ascii_whitespace();
        if let Some(key) = parts.next() {
            if key == "BUILD_ID" {
                if let Some(id) = parts.next() {
                    let id = id.get(..39).unwrap_or(id);
                    if !expected_build_id.is_empty() && id != expected_build_id {
                        return Err(XmodLineErr::BuildMismatch);
                    }
                }
            }
        }
        return Ok(XmodLine::Skip);
    }
    let mut parts = line.split_ascii_whitespace();
    let off_s = parts.next().ok_or(XmodLineErr::BadRow)?;
    let kind_s = parts.next().ok_or(XmodLineErr::BadRow)?;
    let to = parts.next().ok_or(XmodLineErr::BadRow)?;
    let toff_s = parts.next().ok_or(XmodLineErr::BadRow)?;
    let off = parse_hex_u64(off_s).ok_or(XmodLineErr::BadRow)?;
    let toff = parse_hex_u64(toff_s).ok_or(XmodLineErr::BadRow)?;
    if to.len() > 31 {
        return Err(XmodLineErr::BadRow);
    }
    let kind = match kind_s {
        "b" => XmodRowKind::Branch,
        "bl" => XmodRowKind::BranchLink,
        "ptr" => XmodRowKind::Ptr,
        _ => return Err(XmodLineErr::BadRow),
    };
    Ok(XmodLine::Row {
        off,
        kind,
        to,
        toff,
    })
}

/// Check alignment and section bounds for an `.xmod.tsv` row (`kind`: 1=`b`, 2=`bl`, 3=`ptr`).
pub fn check_xmod_bounds(
    kind: i32,
    off: u64,
    toff: u64,
    src_text_end: u64,
    src_data_end: u64,
    dst_text_end: u64,
    dst_key_page_off: u64,
) -> bool {
    if kind == XmodRowKind::Ptr as i32 {
        (off & 7) == 0
            && off >= src_text_end
            && off.checked_add(8).is_some_and(|e| e <= src_data_end)
            && toff < dst_key_page_off
    } else {
        (off & 3) == 0
            && off.checked_add(4).is_some_and(|e| e <= src_text_end)
            && (toff & 3) == 0
            && toff < dst_text_end
    }
}

/// Re-encode an AArch64 `b` or `bl` instruction targeting `to_addr` from `from_addr`.
/// Returns `Err(-1)` if `insn` does not match `is_bl`, `Err(-2)` if out of +/-128 MiB reach.
pub fn encode_xmod_branch(
    insn: u32,
    is_bl: bool,
    from_addr: u64,
    to_addr: u64,
) -> Result<u32, i32> {
    if (insn & 0x7C00_0000) != 0x1400_0000 || ((insn >> 31) != 0) != is_bl {
        return Err(-1);
    }
    let delta = i128::from(to_addr) - i128::from(from_addr);
    let limit = 1i128 << 27;
    if !(-limit..limit).contains(&delta) {
        return Err(-2);
    }
    let imm26 = ((delta >> 2) as u32) & 0x03FF_FFFF;
    Ok((insn & 0xFC00_0000) | imm26)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_hashes_match_known_vectors() {
        assert_eq!(sym_hash(b""), 2166136261u32);
        assert_eq!(sym_hash(b"foo"), 0xa9f3_7ed7u32);
        assert_eq!(sym_hash64(b""), 0xcbf2_9ce4_8422_2325u64);
        assert_eq!(sym_hash64(b"foo"), 0xdcb2_7518_fed9_d577u64);
    }

    #[test]
    fn relr_applies_start_and_bitmap_and_rejects_orphan_bitmap() {
        let mut img = vec![0u64; 80];
        img[0] = 10;
        img[1] = 20;
        img[2] = 30;
        img[4] = 40;
        img[63] = 50;
        // Entry 0: start offset = byte offset 0 (slot 0)
        // Entry 1: bitmap -> bits 1, 3, 63 set (correspond to slots 1, 3, 63 relative to slot 1)
        let mut table = [0u64; 2];
        table[0] = 0;
        table[1] = 1u64 | (1u64 << 1) | (1u64 << 3) | (1u64 << 63);
        let base_len = img.len() * 8;
        let mut buf = vec![0u8; base_len + 16];
        for (i, v) in img.iter().enumerate() {
            buf[i * 8..(i + 1) * 8].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in table.iter().enumerate() {
            let off = base_len + i * 8;
            buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
        }
        // SAFETY: table sits at buf[base_len..] and targets slots inside buf[..base_len].
        let n = unsafe { relr_apply(buf.as_mut_ptr(), base_len as u64, 16, 0x1000) };
        assert_eq!(n, Some(4));
        let slot = |i: usize| u64::from_le_bytes(buf[i * 8..(i + 1) * 8].try_into().unwrap());
        assert_eq!(slot(0), 0x100a);
        assert_eq!(slot(1), 0x1014); // bit 1 -> where[0] = slot 1
        assert_eq!(slot(2), 30); // bit 2 unset -> untouched
        assert_eq!(slot(3), 0x1000); // bit 3 -> where[2] = slot 3
        assert_eq!(slot(63), 0x1032); // bit 63 -> where[62] = slot 63
        // Orphan bitmap must return None.
        let orphan = 3u64.to_le_bytes();
        let mut bad = orphan.to_vec();
        // SAFETY: single entry table with no start offset.
        assert_eq!(unsafe { relr_apply(bad.as_mut_ptr(), 0, 8, 0x100) }, None);
    }

    #[test]
    fn relr_subtraction_delta_is_reversible() {
        let mut buf = vec![0u8; 64];
        buf[8..16].copy_from_slice(&0x5000u64.to_le_bytes());
        buf[16..24].copy_from_slice(&0x2000u64.to_le_bytes());
        buf[32..40].copy_from_slice(&8u64.to_le_bytes()); // start at slot 1 (offset 8)
        buf[40..48].copy_from_slice(&3u64.to_le_bytes()); // bit 1 -> slot 2 (offset 16)
        // SAFETY: table sits at offset 32..48 and writes only slots 1 and 2.
        let n = unsafe { relr_apply(buf.as_mut_ptr(), 32, 16, (-(0x2000i64)) as u64) };
        assert_eq!(n, Some(2));
        assert_eq!(u64::from_le_bytes(buf[8..16].try_into().unwrap()), 0x3000);
        assert_eq!(u64::from_le_bytes(buf[16..24].try_into().unwrap()), 0);
    }

    #[test]
    fn sdk_libopus_rule_checks_object_ro_and_underscore() {
        assert!(sdk_libopus_table_match(b'e', 1, 0x2000, 0x1000, 0x3000));
        assert!(sdk_libopus_table_match(b's', 0x11, 0x1000, 0x1000, 0x3000));
        assert!(!sdk_libopus_table_match(b'_', 1, 0x2000, 0x1000, 0x3000));
        assert!(!sdk_libopus_table_match(b'e', 2, 0x2000, 0x1000, 0x3000));
        assert!(!sdk_libopus_table_match(b'e', 1, 0x3000, 0x1000, 0x3000));
        assert!(!sdk_libopus_table_match(b'e', 1, 0x0fff, 0x1000, 0x3000));
    }

    #[test]
    fn xmod_parsing_bounds_and_branch_encoding() {
        assert_eq!(
            parse_xmod_line("# BUILD_ID abcdef\n", "abcdef"),
            Ok(XmodLine::Skip)
        );
        assert_eq!(
            parse_xmod_line("# BUILD_ID 111111\n", "abcdef"),
            Err(XmodLineErr::BuildMismatch)
        );
        assert_eq!(parse_xmod_line("# comment\n", "abcdef"), Ok(XmodLine::Skip));
        assert_eq!(
            parse_xmod_line("100 bl subsdk1 240\n", "abcdef"),
            Ok(XmodLine::Row {
                off: 0x100,
                kind: XmodRowKind::BranchLink,
                to: "subsdk1",
                toff: 0x240,
            })
        );
        assert_eq!(
            parse_xmod_line("100 jmp main 20\n", "abcdef"),
            Err(XmodLineErr::BadRow)
        );
        assert!(check_xmod_bounds(
            1, 0x100, 0x200, 0x1000, 0x4000, 0x800, 0x2000
        ));
        assert!(!check_xmod_bounds(
            1, 0x102, 0x200, 0x1000, 0x4000, 0x800, 0x2000
        ));
        assert!(check_xmod_bounds(
            3, 0x1000, 0x1ff8, 0x1000, 0x4000, 0x800, 0x2000
        ));
        assert!(!check_xmod_bounds(
            3, 0x0ff8, 0x100, 0x1000, 0x4000, 0x800, 0x2000
        ));
        assert!(!check_xmod_bounds(
            3, 0x1000, 0x2000, 0x1000, 0x4000, 0x800, 0x2000
        ));

        // Forward and backward branches.
        assert_eq!(
            encode_xmod_branch(0x1400_0000, false, 0x1000, 0x1010),
            Ok(0x1400_0004)
        );
        assert_eq!(
            encode_xmod_branch(0x9400_0000, true, 0x1010, 0x1000),
            Ok(0x97FF_FFFC)
        );
        assert_eq!(
            encode_xmod_branch(0x1400_0000, true, 0x1000, 0x1010),
            Err(-1)
        );
        assert_eq!(
            encode_xmod_branch(0x1400_0000, false, 0x1000, 0x1000 + (1u64 << 27)),
            Err(-2)
        );
    }
}
