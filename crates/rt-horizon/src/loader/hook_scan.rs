// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Hook-pack detection helpers moved from `engine/host/loader.c`.

/// Return true if `bytes` contains `exl::` or `exlaunch` (ASCII case-insensitive).
pub fn has_exlaunch_marker(bytes: &[u8]) -> bool {
    let n = bytes.len();
    for (i, &b) in bytes.iter().enumerate() {
        if (b | 0x20) != b'e' {
            continue;
        }
        if i + 5 <= n && bytes[i..i + 5].eq_ignore_ascii_case(b"exl::") {
            return true;
        }
        if i + 8 <= n && bytes[i..i + 8].eq_ignore_ascii_case(b"exlaunch") {
            return true;
        }
    }
    false
}

/// Check whether `game_tsv` has a `modules` row that lists `name`.
/// Returns `1` if listed, `0` if the `modules` row exists without `name`, or `-1` if no `modules` row exists.
pub fn profile_has_module(game_tsv: &str, name: &str) -> i32 {
    for raw in game_tsv.split('\n') {
        if let Some(rest) = raw.strip_prefix("modules\t") {
            let found = rest
                .split([' ', '\t', '\r', '\n'])
                .any(|tok| !tok.is_empty() && tok == name);
            return i32::from(found);
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_exlaunch_markers_case_insensitively() {
        assert!(has_exlaunch_marker(b"hello EXLaunch world"));
        assert!(has_exlaunch_marker(b"...exl::hook..."));
        assert!(has_exlaunch_marker(b"EXL::"));
        assert!(!has_exlaunch_marker(b"example exl:"));
        assert!(!has_exlaunch_marker(b""));
    }

    #[test]
    fn checks_profile_modules_row() {
        let tsv = "name\tx\nmodules\tmain subsdk0 sdk\n";
        assert_eq!(profile_has_module(tsv, "subsdk0"), 1);
        assert_eq!(profile_has_module(tsv, "subsdk9"), 0);
        assert_eq!(profile_has_module("name\tx\n", "subsdk9"), -1);
    }
}
