// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! `nro.tsv` manifest row parser moved from `engine/host/loader.c`.

const EOS_MARKER: &str = "(Epic Online Services SDK)";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NroRow<'a> {
    Skip,
    Module {
        name: &'a str,
        sha256: [u8; 32],
        size: u32,
    },
    Refused {
        sha256: [u8; 32],
        is_eos: bool,
    },
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_sha256(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

/// Parse a single row of `nro.tsv`.
#[allow(clippy::result_unit_err)]
pub fn parse_nro_row(line: &str) -> Result<NroRow<'_>, ()> {
    if line.is_empty() || line.starts_with('#') || line.starts_with('\n') || line == "\r\n" {
        return Ok(NroRow::Skip);
    }
    let mut parts = line.split_ascii_whitespace();
    let name = parts.next().ok_or(())?;
    let hex = parts.next().ok_or(())?;
    let size_s = parts.next().ok_or(())?;
    if name.len() > 15 {
        return Err(());
    }
    let sha256 = decode_sha256(hex).ok_or(())?;
    let size = size_s.parse::<u32>().map_err(|_| ())?;
    if name == "refused" {
        Ok(NroRow::Refused {
            sha256,
            is_eos: line.contains(EOS_MARKER),
        })
    } else {
        Ok(NroRow::Module { name, sha256, size })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_module_and_refused_rows() {
        let hex = "0000000000000000000000000000000000000000000000000000000000000009";
        assert_eq!(parse_nro_row("# comment\n"), Ok(NroRow::Skip));
        assert_eq!(parse_nro_row("\n"), Ok(NroRow::Skip));
        let mut expected = [0u8; 32];
        expected[31] = 9;
        assert_eq!(
            parse_nro_row(&format!("nro0\t{hex}\t128\n")),
            Ok(NroRow::Module {
                name: "nro0",
                sha256: expected,
                size: 128,
            })
        );
        assert_eq!(
            parse_nro_row(&format!(
                "refused\t{hex}\t128\tgame.nrr\tloose nro/EOSSDK.nro (Epic Online Services SDK)\n"
            )),
            Ok(NroRow::Refused {
                sha256: expected,
                is_eos: true,
            })
        );
        assert_eq!(
            parse_nro_row(&format!(
                "refused\t{hex}\t128\tgame.nrr\tloose nro/Other.nro (Other SDK)\n"
            )),
            Ok(NroRow::Refused {
                sha256: expected,
                is_eos: false,
            })
        );
    }

    #[test]
    fn rejects_bad_rows() {
        assert_eq!(parse_nro_row("nro0\tdeadbeef\t128\n"), Err(()));
        let bad_hex = "z".repeat(64);
        assert_eq!(parse_nro_row(&format!("nro0\t{bad_hex}\t128\n")), Err(()));
        let good_hex = "0".repeat(64);
        assert_eq!(
            parse_nro_row(&format!("nro0\t{good_hex}\tnotnum\n")),
            Err(())
        );
        assert_eq!(
            parse_nro_row(&format!("name_is_too_long_x\t{good_hex}\t128\n")),
            Err(())
        );
    }
}
