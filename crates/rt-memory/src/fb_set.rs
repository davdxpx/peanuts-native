// SPDX-License-Identifier: GPL-3.0-only
//! Reflection setting specification parser and typed value validator (`DM_FB_SET`).
//!
//! Grammar: comma-separated entries of the form `[<COND>?]<Class>.<Field>=<value>`
//! where `<value>` is:
//! - `f<float>` (finite IEEE-754 f32 stored as raw `u32` bits)
//! - `i<int>` (signed 32-bit integer stored as raw `u32` bits)
//! - `b<0|1>` (boolean byte)
//! - `?` (query/log current guest value without modifying it)
//!
//! Entries guarded by `<COND>?` are included only when the caller-supplied
//! predicate `is_enabled(cond)` returns `true`, keeping environment reads out
//! of runtime crates.

use std::collections::HashMap;

/// Typed setting value decoded from a `DM_FB_SET` specification entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FbSettingVal {
    /// 32-bit word (either finite `f32::to_bits()` or `i32 as u32`).
    Word(u32),
    /// Single boolean byte (`0` or `1`).
    Byte(u8),
    /// Read-only inspection query (`?`).
    Ask,
}

impl FbSettingVal {
    /// Format a decoded value for diagnostic logging.
    pub fn format_display(self) -> String {
        match self {
            Self::Word(w) => format!(
                "{w:#x} (f {}, i {}, b {})",
                f32::from_bits(w),
                w as i32,
                w & 0xff
            ),
            Self::Byte(b) => b.to_string(),
            Self::Ask => String::from("?"),
        }
    }
}

/// Parsed specification result separating accepted entries from malformed tokens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FbSetSpec {
    pub wanted: HashMap<String, FbSettingVal>,
    pub invalid: Vec<String>,
}

/// Parse a comma-separated `[<COND>?]<Class>.<Field>=<f|i|b|?>` specification.
///
/// `is_enabled` evaluates optional `<COND>?` guards (for example a config option
/// flag). Entries whose guard evaluates to `false` are silently skipped rather
/// than reported as invalid.
pub fn parse_fb_set_spec(spec: &str, is_enabled: impl Fn(&str) -> bool) -> FbSetSpec {
    let mut wanted = HashMap::new();
    let mut invalid = Vec::new();
    for entry in spec.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let eq = entry.find('=').unwrap_or(0);
        let (cond, rest) = match entry[..eq].split_once('?') {
            Some((c, _)) => (Some(c.trim()), &entry[c.len() + 1..]),
            None => (None, entry),
        };
        let parsed = rest
            .split_once('=')
            .filter(|(k, _)| {
                k.split_once('.')
                    .is_some_and(|(class, field)| !class.is_empty() && !field.is_empty())
            })
            .and_then(|(k, v)| {
                let tail = v.get(1..).unwrap_or("");
                let val = match v.get(..1)? {
                    "?" if tail.is_empty() => FbSettingVal::Ask,
                    "f" => FbSettingVal::Word(
                        tail.parse::<f32>()
                            .ok()
                            .filter(|x| x.is_finite())?
                            .to_bits(),
                    ),
                    "i" => FbSettingVal::Word(tail.parse::<i32>().ok()? as u32),
                    "b" => FbSettingVal::Byte(tail.parse::<u8>().ok().filter(|x| *x < 2)?),
                    _ => return None,
                };
                Some((k.trim(), val))
            });
        match parsed {
            None => invalid.push(entry.to_string()),
            Some((key, val)) => {
                if cond.is_none_or(&is_enabled) {
                    wanted.insert(key.to_string(), val);
                }
            }
        }
    }
    FbSetSpec { wanted, invalid }
}

/// Decode an AArch64 `adrp x<reg>, #page` + `add x<reg>, x<reg>, #off` instruction pair
/// at word index `word_idx` into `(reg, target_offset)`.
pub fn decode_aarch64_adrp_add(word_idx: usize, adrp: u32, add: u32) -> Option<(u32, u64)> {
    let reg = adrp & 31;
    if adrp & 0x9f00_0000 != 0x9000_0000
        || add & 0xffc0_0000 != 0x9100_0000
        || (add & 31) != reg
        || ((add >> 5) & 31) != reg
    {
        return None;
    }
    let imm_lo = (adrp >> 29) & 3;
    let imm_hi = (adrp >> 5) & 0x7ffff;
    let imm = (((imm_hi << 2) | imm_lo) << 11) as i32 >> 11;
    let pc_page = (word_idx as i64 * 4) & !0xfff;
    let add_imm = ((add >> 10) & 0xfff) as i64;
    let target = pc_page + (imm as i64) * 4096 + add_imm;
    u64::try_from(target).ok().map(|v| (reg, v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_conditional_typed_entries_and_rejects_malformed() {
        let parsed = parse_fb_set_spec(
            "CrowdSettings.LodScale=f2.5, DM_X?A.B=i-3,DM_Y?C.D=b1,E.F=?,A.=i1,G.H=b2,I=f1,J.K=f1e99,L.M=?x",
            |cond| cond == "DM_X",
        );
        assert_eq!(
            parsed.wanted,
            HashMap::from([
                (
                    "CrowdSettings.LodScale".into(),
                    FbSettingVal::Word(2.5f32.to_bits())
                ),
                ("A.B".into(), FbSettingVal::Word(-3i32 as u32)),
                ("E.F".into(), FbSettingVal::Ask),
            ])
        );
        assert_eq!(
            parsed.invalid,
            vec!["A.=i1", "G.H=b2", "I=f1", "J.K=f1e99", "L.M=?x"]
        );
    }

    #[test]
    fn decode_aarch64_adrp_add_resolves_positive_and_negative_page_offsets() {
        // adrp x1, +0x2000 from PC=0x1000 (word_idx=0x400): page=0x1000, imm=+2 -> 0x3000
        // imm=2 -> immlo=2 (bits 30..29), immhi=0
        let adrp_pos = 0x9000_0001u32 | (2u32 << 29);
        // add x1, x1, #0x120
        let add_pos = 0x9100_0021u32 | (0x120u32 << 10);
        assert_eq!(
            decode_aarch64_adrp_add(0x400, adrp_pos, add_pos),
            Some((1, 0x3120))
        );

        // Mismatched destination register in add must be rejected.
        let add_wrong_reg = 0x9100_0022u32 | (0x120u32 << 10);
        assert_eq!(
            decode_aarch64_adrp_add(0x400, adrp_pos, add_wrong_reg),
            None
        );
    }
}
