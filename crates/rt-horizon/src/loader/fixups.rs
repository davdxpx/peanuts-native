// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! `.fixups.tsv` header parser and layout validator moved from `engine/host/loader.c`.

use crate::ue_cvar::PnUeCvar;

pub const U64_COUNT: usize = 21;
pub const META_COUNT: usize = 7;

pub const IDX_PATCH_OFF: usize = 0; // stored as i64 as u64 (may be negative)
pub const IDX_IMAGE_SIZE: usize = 1;
pub const IDX_FILE_IMAGE_LEN: usize = 2;
pub const IDX_BACK_OFF: usize = 3;
pub const IDX_BACK_LEN: usize = 4;
pub const IDX_KEY_PAGE_OFF: usize = 5;
pub const IDX_KEY_PAGE_SIZE: usize = 6;
pub const IDX_TEXT_END: usize = 7;
pub const IDX_RO_OFF: usize = 8;
pub const IDX_DATA_OFF: usize = 9;
pub const IDX_FPS_STATE_OFF: usize = 10;
pub const IDX_FPS_LIMIT_STATE_OFF: usize = 11;
pub const IDX_UE_MALLOC_VT: usize = 12;
pub const IDX_UE_MALLOC_SELF: usize = 13;
pub const IDX_UE_MALLOC_SELF_PTR: usize = 14;
pub const IDX_UE_TLS_ALLOC: usize = 15;
pub const IDX_UE_TLS_FREE: usize = 16;
pub const IDX_UE3_GMALLOC_OBJ: usize = 17;
pub const IDX_UE3_GMALLOC_VT: usize = 18;
pub const IDX_UE3_GMALLOC_CUT: usize = 19;
pub const IDX_FPS_TARGET_PTR: usize = 20;

pub const META_UE_MALLOC_SLOT: usize = 4;
pub const META_FPS_TARGET_FIELD: usize = 5;
pub const META_N_UE_CVAR: usize = 6;

const KEY_NAMES: [&str; 4] = ["K18", "KTLS", "KTLR", "KGATE"];

pub struct Fixups {
    pub u64s: [u64; U64_COUNT],
    pub meta: [u32; META_COUNT],
    pub build_id: [u8; 33],
    pub cvars: [PnUeCvar; 8],
}

impl Default for Fixups {
    fn default() -> Self {
        Self {
            u64s: [0; U64_COUNT],
            meta: [0; META_COUNT],
            build_id: [0; 33],
            cvars: [PnUeCvar {
                name: [0; 32],
                off: 0,
            }; 8],
        }
    }
}

impl Fixups {
    pub fn cvar_count(&self) -> usize {
        self.meta[META_N_UE_CVAR] as usize
    }

    fn patch_off(&self) -> i64 {
        self.u64s[IDX_PATCH_OFF] as i64
    }
}

fn parse_c_hex_u64(token: &str) -> Option<u64> {
    let s = token.strip_prefix('+').unwrap_or(token);
    if let Some(neg) = s.strip_prefix('-') {
        let hex = neg
            .strip_prefix("0x")
            .or_else(|| neg.strip_prefix("0X"))
            .unwrap_or(neg);
        let prefix = hex
            .bytes()
            .take_while(|b| b.is_ascii_hexdigit())
            .count();
        if prefix == 0 {
            return None;
        }
        let mag = u64::from_str_radix(&hex[..prefix], 16).ok()?;
        return Some(mag.wrapping_neg());
    }
    let hex = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    let prefix = hex
        .bytes()
        .take_while(|b| b.is_ascii_hexdigit())
        .count();
    if prefix == 0 {
        return None;
    }
    u64::from_str_radix(&hex[..prefix], 16).ok()
}

fn parse_c_dec_u32(s: &str) -> Option<u32> {
    let trimmed = s.trim_start();
    let digits = trimmed
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits == 0 {
        return None;
    }
    trimmed[..digits].parse::<u32>().ok()
}

/// Parse and validate a complete `.fixups.tsv` file.
pub fn parse_and_validate(path: &str, text: &str, plat_android: bool) -> Result<Fixups, String> {
    let mut fx = Fixups::default();
    let mut seen = 0u32;
    let mut android = false;

    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() && raw_line.is_empty() {
            continue;
        }
        let after_hash = match line.strip_prefix('#') {
            Some(s) => s.trim_start(),
            None => {
                return Err(format!(
                    "{path}: the output comes from an old rewriter; rewrite the modules again with packer/patch_nso.py"
                ));
            }
        };
        let mut parts = after_hash.split_ascii_whitespace();
        let key = match parts.next() {
            Some(k) if k.len() <= 47 => k,
            _ => {
                return Err(format!(
                    "{path}: the output comes from an old rewriter; rewrite the modules again with packer/patch_nso.py"
                ));
            }
        };
        let val_tok = match parts.next() {
            Some(v) => v,
            None => {
                return Err(format!(
                    "{path}: the output comes from an old rewriter; rewrite the modules again with packer/patch_nso.py"
                ));
            }
        };
        if key == "BUILD_ID" {
            if !val_tok.as_bytes()[0].is_ascii_hexdigit() {
                return Err(format!(
                    "{path}: the output comes from an old rewriter; rewrite the modules again with packer/patch_nso.py"
                ));
            }
            let n = val_tok.len().min(32);
            fx.build_id[..n].copy_from_slice(&val_tok.as_bytes()[..n]);
            fx.build_id[n] = 0;
            continue;
        }
        let v = match parse_c_hex_u64(val_tok) {
            Some(v) => v,
            None => {
                return Err(format!(
                    "{path}: the output comes from an old rewriter; rewrite the modules again with packer/patch_nso.py"
                ));
            }
        };

        match key {
            "PATCH_OFF" => fx.u64s[IDX_PATCH_OFF] = v,
            "IMAGE_SIZE" => fx.u64s[IDX_IMAGE_SIZE] = v,
            "FILE_IMAGE_LEN" => fx.u64s[IDX_FILE_IMAGE_LEN] = v,
            "BACK_OFF" => fx.u64s[IDX_BACK_OFF] = v,
            "BACK_LEN" => fx.u64s[IDX_BACK_LEN] = v,
            "KEY_PAGE_OFF" => fx.u64s[IDX_KEY_PAGE_OFF] = v,
            "KEY_PAGE_SIZE" => fx.u64s[IDX_KEY_PAGE_SIZE] = v,
            "TEXT_END" => fx.u64s[IDX_TEXT_END] = v,
            "RO_OFF" => fx.u64s[IDX_RO_OFF] = v,
            "DATA_OFF" => fx.u64s[IDX_DATA_OFF] = v,
            "FPS_STATE_OFF" => fx.u64s[IDX_FPS_STATE_OFF] = v,
            "FPS_LIMIT_STATE_OFF" => fx.u64s[IDX_FPS_LIMIT_STATE_OFF] = v,
            "UE_MALLOC_VT" => fx.u64s[IDX_UE_MALLOC_VT] = v,
            "UE_MALLOC_SLOT" => fx.meta[META_UE_MALLOC_SLOT] = v as u32,
            "UE_MALLOC_SELF" => fx.u64s[IDX_UE_MALLOC_SELF] = v,
            "UE_MALLOC_SELF_PTR" => fx.u64s[IDX_UE_MALLOC_SELF_PTR] = v,
            "UE_TLS_ALLOC" => fx.u64s[IDX_UE_TLS_ALLOC] = v,
            "UE_TLS_FREE" => fx.u64s[IDX_UE_TLS_FREE] = v,
            "UE3_GMALLOC_OBJ" => fx.u64s[IDX_UE3_GMALLOC_OBJ] = v,
            "UE3_GMALLOC_VT" => fx.u64s[IDX_UE3_GMALLOC_VT] = v,
            "UE3_GMALLOC_CUT" => fx.u64s[IDX_UE3_GMALLOC_CUT] = v,
            "FPS_TARGET_PTR" => fx.u64s[IDX_FPS_TARGET_PTR] = v,
            "FPS_TARGET_FIELD" => fx.meta[META_FPS_TARGET_FIELD] = v as u32,
            "TARGET_ANDROID" => android = v != 0,
            _ if key.starts_with("UE_CVAR:") => {
                let name = &key[8..];
                let idx = fx.meta[META_N_UE_CVAR] as usize;
                if idx >= 8 || name.len() >= 32 {
                    return Err(format!(
                        "{path}: too many Unreal console variables, or too long a name: {key}"
                    ));
                }
                for (dst, &b) in fx.cvars[idx].name.iter_mut().zip(name.as_bytes()) {
                    *dst = b as std::ffi::c_char;
                }
                fx.cvars[idx].off = v;
                fx.meta[META_N_UE_CVAR] = (idx + 1) as u32;
            }
            _ => {
                for (k, kn) in KEY_NAMES.iter().enumerate() {
                    let after = key.strip_prefix("KEY_").and_then(|r| r.strip_prefix(kn));
                    if after == Some("_IDX") {
                        let tail = match line.rsplit('\t').next() {
                            Some(t) => t,
                            None => {
                                return Err(format!(
                                    "{path}: the output comes from an old rewriter; rewrite the modules again with packer/patch_nso.py"
                                ));
                            }
                        };
                        if let Some(idx_val) = parse_c_dec_u32(tail) {
                            fx.meta[k] = idx_val;
                            seen |= 1u32 << k;
                        }
                        break;
                    }
                }
            }
        }
    }

    if android != plat_android {
        return Err(format!(
            "{path}: rewritten for {}, this host runs on {}: rewrite the modules with packer/patch_nso.py{}",
            if android { "Android" } else { "Apple" },
            if plat_android { "Android" } else { "Apple" },
            if plat_android { " --target android" } else { "" }
        ));
    }

    let patch_off = fx.patch_off();
    let image_size = fx.u64s[IDX_IMAGE_SIZE];
    let file_image_len = fx.u64s[IDX_FILE_IMAGE_LEN];
    let back_off = fx.u64s[IDX_BACK_OFF];
    let back_len = fx.u64s[IDX_BACK_LEN];
    let key_page_off = fx.u64s[IDX_KEY_PAGE_OFF];
    let key_page_size = fx.u64s[IDX_KEY_PAGE_SIZE];

    if patch_off == 0
        || (key_page_off % 0x4000) != 0
        || key_page_size != 0x4000
        || seen != (1u32 << KEY_NAMES.len()) - 1
    {
        return Err(format!(
            "{path}: the output comes from an old rewriter; rewrite the modules again with packer/patch_nso.py"
        ));
    }

    if patch_off < 0
        && (image_size == 0
            || file_image_len == 0
            || (file_image_len % 0x4000) != 0
            || (patch_off % 0x4000) != 0
            || key_page_off.saturating_add(key_page_size) > image_size)
    {
        return Err(format!(
            "{path}: patch area before the base, but IMAGE_SIZE / FILE_IMAGE_LEN missing or wrong"
        ));
    }

    if (back_off != 0 || back_len != 0)
        && (patch_off >= 0
            || back_len == 0
            || (back_off % 0x4000) != 0
            || (back_len % 0x4000) != 0
            || back_off < key_page_off.saturating_add(key_page_size)
            || back_off.saturating_add(back_len) != image_size)
    {
        return Err(format!(
            "{path}: back patch area, but BACK_OFF / BACK_LEN missing or wrong"
        ));
    }

    Ok(fx)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASIC: &str = "\
# PATCH_OFF 8000\n\
# KEY_PAGE_OFF 4000\n\
# KEY_PAGE_SIZE 4000\n\
# TEXT_END 4000\n\
# RO_OFF 4000\n\
# DATA_OFF 4000\n\
# BUILD_ID deadbeefcafebabe0123456789abcdef\n\
# TARGET_ANDROID 1\n\
# KEY_K18_IDX 0\t0\n\
# KEY_KTLS_IDX 0\t1\n\
# KEY_KTLR_IDX 0\t2\n\
# KEY_KGATE_IDX 0\t3\n";

    #[test]
    fn parses_valid_android_fixups_and_cvars() {
        let text = format!("{BASIC}# UE_CVAR:r.Streaming.PoolSize 12340\n");
        let fx = parse_and_validate("main.fixups.tsv", &text, true).unwrap();
        assert_eq!(fx.u64s[IDX_PATCH_OFF], 0x8000);
        assert_eq!(&fx.meta[0..4], &[0, 1, 2, 3]);
        assert_eq!(
            &fx.build_id[..32],
            b"deadbeefcafebabe0123456789abcdef"
        );
        assert_eq!(fx.cvar_count(), 1);
        assert_eq!(fx.cvars[0].off, 0x12340);
    }

    #[test]
    fn validates_negative_patch_off_and_back_area() {
        let text = "\
# PATCH_OFF -4000\n\
# IMAGE_SIZE 10000\n\
# FILE_IMAGE_LEN 8000\n\
# BACK_OFF c000\n\
# BACK_LEN 4000\n\
# KEY_PAGE_OFF 8000\n\
# KEY_PAGE_SIZE 4000\n\
# TARGET_ANDROID 1\n\
# KEY_K18_IDX 0\t10\n\
# KEY_KTLS_IDX 0\t11\n\
# KEY_KTLR_IDX 0\t12\n\
# KEY_KGATE_IDX 0\t13\n";
        let fx = parse_and_validate("main.fixups.tsv", text, true).unwrap();
        assert_eq!(fx.patch_off(), -0x4000);
        assert_eq!(&fx.meta[0..4], &[10, 11, 12, 13]);
    }

    #[test]
    fn rejects_wrong_platform_or_old_format() {
        let err = parse_and_validate("main.fixups.tsv", BASIC, false).unwrap_err();
        assert!(err.contains("rewritten for Android"));
        let err = parse_and_validate("main.fixups.tsv", "0x100\tfoo\n", true).unwrap_err();
        assert!(err.contains("old rewriter"));
    }
}
