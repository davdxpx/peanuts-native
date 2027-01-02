// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//
// id Tech 6 \x05SER .index/.pindex and .resources/.patch archive scanner (DOOM):
// GLSLC .sb shader bundles, raw-deflated when csz != 0 && csz != sz.
// Matches packer/formats/ssr_idtech6.py.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Seek, SeekFrom};

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};

use crate::dedup::ShaderCollector;
use crate::error::SplitError;

use super::{bad, extract_glslc};

pub const IDTECH6_SER_MAGIC: [u8; 4] = *b"\x05SER";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdTech6Entry {
    pub path: String,
    pub offset: u64,
    pub size: u32,
    pub comp_size: u32,
    pub patch_num: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IdTech6Group {
    pub newest_index: usize,
    pub all_indices: Vec<usize>,
    pub data_files: BTreeMap<u8, usize>,
}

impl IdTech6Group {
    pub(super) fn insert_all_members(&self, set: &mut HashSet<usize>) {
        for &idx in &self.all_indices {
            set.insert(idx);
        }
        for &idx in self.data_files.values() {
            set.insert(idx);
        }
    }
}

/// Splits `<base>_<ascii-digits>` and parses the numeric suffix into `T`.
fn split_numeric_suffix<T: std::str::FromStr>(stem: &str) -> Option<(&str, T)> {
    let (base, num) = stem.rsplit_once('_')?;
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((base, num.parse::<T>().ok()?))
}

/// Parses `<prefix>.index`, `<prefix>.pindex`, or `<prefix>_<digits>.pindex` -> `(prefix, ver)`.
pub(super) fn parse_index_name(rel: &str) -> Option<(&str, u32)> {
    if let Some(prefix) = rel.strip_suffix(".index") {
        return Some((prefix, 0));
    }
    let stem = rel.strip_suffix(".pindex")?;
    if let Some(pair) = split_numeric_suffix(stem) {
        return Some(pair);
    }
    Some((stem, 1))
}

/// Parses `<prefix>.resources`, `<prefix>.patch`, or `<prefix>_<digits>.patch` -> `(prefix, pnum)`.
pub(super) fn parse_data_name(rel: &str) -> Option<(&str, u8)> {
    if let Some(prefix) = rel.strip_suffix(".resources") {
        return Some((prefix, 0));
    }
    let stem = rel.strip_suffix(".patch")?;
    if let Some(pair) = split_numeric_suffix(stem) {
        return Some(pair);
    }
    Some((stem, 1))
}

/// Collects candidate id Tech 6 archive groups (at least one index and one data file sharing a prefix).
pub(super) fn collect_groups<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<IdTech6Group> {
    let mut idxs: BTreeMap<String, Vec<(u32, usize)>> = BTreeMap::new();
    let mut datas: BTreeMap<String, BTreeMap<u8, usize>> = BTreeMap::new();

    for (idx, rel) in paths.enumerate() {
        if let Some((prefix, ver)) = parse_index_name(rel) {
            idxs.entry(prefix.to_string()).or_default().push((ver, idx));
        } else if let Some((prefix, pnum)) = parse_data_name(rel) {
            datas
                .entry(prefix.to_string())
                .or_default()
                .insert(pnum, idx);
        }
    }

    let mut groups = Vec::new();
    for (prefix, group_idxs) in idxs {
        let Some(data_files) = datas.remove(&prefix) else {
            continue;
        };
        if data_files.is_empty() || group_idxs.is_empty() {
            continue;
        }
        let newest_index = group_idxs
            .iter()
            .copied()
            .max_by_key(|&(ver, idx)| (ver, idx))
            .map(|(_, idx)| idx)
            .unwrap();
        let all_indices = group_idxs.into_iter().map(|(_, idx)| idx).collect();
        groups.push(IdTech6Group {
            newest_index,
            all_indices,
            data_files,
        });
    }
    groups
}

/// Parse an id Tech 6 `\x05SER` index buffer into its resource entries.
pub fn parse_index(d: &[u8], label: &str) -> Result<Vec<IdTech6Entry>, SplitError> {
    if d.len() < 36 || d[..4] != IDTECH6_SER_MAGIC {
        return Err(bad(label, "not a valid \\x05SER index"));
    }
    let body_len = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as usize;
    if body_len != d.len() - 32 {
        return Err(bad(label, "not a valid \\x05SER index"));
    }
    let count = u32::from_be_bytes([d[32], d[33], d[34], d[35]]) as usize;
    let mut pos = 36usize;
    let mut entries = Vec::new();
    for _ in 0..count {
        let header_end = pos
            .checked_add(8)
            .ok_or_else(|| bad(label, format!("truncated \\x05SER entry at {pos}")))?;
        if header_end > d.len() {
            return Err(bad(label, format!("truncated \\x05SER entry at {pos}")));
        }
        pos += 4;
        let l1 = u32::from_le_bytes([d[pos], d[pos + 1], d[pos + 2], d[pos + 3]]) as usize;
        pos = pos
            .checked_add(4)
            .and_then(|p| p.checked_add(l1))
            .ok_or_else(|| bad(label, format!("truncated \\x05SER string 1 at {pos}")))?;
        let s2_end = pos
            .checked_add(4)
            .ok_or_else(|| bad(label, format!("truncated \\x05SER string 2 at {pos}")))?;
        if s2_end > d.len() {
            return Err(bad(label, format!("truncated \\x05SER string 2 at {pos}")));
        }
        let l2 = u32::from_le_bytes([d[pos], d[pos + 1], d[pos + 2], d[pos + 3]]) as usize;
        pos = pos
            .checked_add(4)
            .and_then(|p| p.checked_add(l2))
            .ok_or_else(|| bad(label, format!("truncated \\x05SER string 2 at {pos}")))?;
        let s3_end = pos
            .checked_add(4)
            .ok_or_else(|| bad(label, format!("truncated \\x05SER string 3 at {pos}")))?;
        if s3_end > d.len() {
            return Err(bad(label, format!("truncated \\x05SER string 3 at {pos}")));
        }
        let l3 = u32::from_le_bytes([d[pos], d[pos + 1], d[pos + 2], d[pos + 3]]) as usize;
        pos += 4;
        let meta_end = pos
            .checked_add(l3)
            .and_then(|p| p.checked_add(21))
            .ok_or_else(|| bad(label, format!("truncated \\x05SER path/meta at {pos}")))?;
        if meta_end > d.len() {
            return Err(bad(label, format!("truncated \\x05SER path/meta at {pos}")));
        }
        let path: String = d[pos..pos + l3].iter().map(|&b| b as char).collect();
        pos += l3;
        let offset = u64::from_be_bytes([
            d[pos],
            d[pos + 1],
            d[pos + 2],
            d[pos + 3],
            d[pos + 4],
            d[pos + 5],
            d[pos + 6],
            d[pos + 7],
        ]);
        let size = u32::from_be_bytes([d[pos + 8], d[pos + 9], d[pos + 10], d[pos + 11]]);
        let comp_size = u32::from_be_bytes([d[pos + 12], d[pos + 13], d[pos + 14], d[pos + 15]]);
        let patch_num = d[pos + 20];
        pos += 21;
        entries.push(IdTech6Entry {
            path,
            offset,
            size,
            comp_size,
            patch_num,
        });
    }
    if pos != d.len() {
        return Err(bad(
            label,
            format!("unexpected \\x05SER index length {pos} != {}", d.len()),
        ));
    }
    Ok(entries)
}

/// Groups `.sb` shader bundle entries with `size > 0` by `patch_num` in deterministic order.
pub(super) fn group_shader_entries(entries: &[IdTech6Entry]) -> BTreeMap<u8, Vec<&IdTech6Entry>> {
    let mut by_data: BTreeMap<u8, Vec<&IdTech6Entry>> = BTreeMap::new();
    for entry in entries {
        if entry.path.ends_with(".sb") && entry.size > 0 {
            by_data.entry(entry.patch_num).or_default().push(entry);
        }
    }
    by_data
}

fn inflate_raw_exact(raw: &[u8], expected: usize, label: &str) -> Result<Vec<u8>, SplitError> {
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut out_buf = vec![0u8; expected.saturating_add(1)];
    let mut in_pos = 0usize;
    let mut out_pos = 0usize;
    loop {
        let res = inflate(
            &mut state,
            &raw[in_pos..],
            &mut out_buf[out_pos..],
            MZFlush::None,
        );
        in_pos = in_pos.saturating_add(res.bytes_consumed);
        out_pos = out_pos.saturating_add(res.bytes_written);
        if out_pos > expected {
            return Err(bad(
                label,
                format!("inflated size exceeds expected {expected}"),
            ));
        }
        match res.status {
            Ok(MZStatus::StreamEnd) => break,
            Ok(MZStatus::Ok) => {
                // Stop if inflate made no progress (e.g. Z_SYNC_FLUSH streams without BFINAL=1).
                if res.bytes_consumed == 0 && res.bytes_written == 0 {
                    break;
                }
            }
            Ok(MZStatus::NeedDict) => {
                return Err(bad(label, "raw deflate unexpectedly needs a dictionary"));
            }
            // id Tech 6 raw-deflate .sb entries can omit the final BFINAL=1 EOF block;
            // once all input is consumed and all expected bytes are emitted, miniz_oxide
            // reports NeedsMoreInput (MZError::Buf) on the probe for extra output.
            Err(MZError::Buf) if in_pos == raw.len() && out_pos == expected => break,
            Err(err) => {
                return Err(bad(
                    label,
                    format!("raw deflate failed: {err:?} (wrote {out_pos} of {expected})"),
                ));
            }
        }
    }
    if out_pos != expected {
        return Err(bad(label, format!("inflated size {out_pos} != {expected}")));
    }
    out_buf.truncate(expected);
    Ok(out_buf)
}

/// Streams `.sb` shader bundles from a single `.resources`/`.patch` archive.
pub fn scan_idtech6_entries_reader<R: Read + Seek>(
    mut reader: R,
    data_size: u64,
    entries: &[&IdTech6Entry],
    label: &str,
    out: &mut ShaderCollector,
    max_blob_bytes: usize,
) -> Result<(), SplitError> {
    let mut sorted: Vec<&IdTech6Entry> = entries
        .iter()
        .copied()
        .filter(|e| e.path.ends_with(".sb") && e.size > 0)
        .collect();
    sorted.sort_by_key(|e| e.offset);

    for e in sorted {
        let entry_label = format!("{label}#{}", e.path);
        let read_sz = if e.comp_size != 0 {
            e.comp_size as usize
        } else {
            e.size as usize
        };
        if read_sz > max_blob_bytes || (e.size as usize) > max_blob_bytes {
            return Err(bad(
                &entry_label,
                format!(
                    "entry size (stored {read_sz}, inflated {}) exceeds scan limit {max_blob_bytes}",
                    e.size
                ),
            ));
        }
        if e.offset > data_size || (read_sz as u64) > data_size - e.offset {
            return Err(bad(
                &entry_label,
                format!(
                    "short read / out of bounds: offset {} + {read_sz} > {data_size}",
                    e.offset
                ),
            ));
        }
        reader.seek(SeekFrom::Start(e.offset))?;
        let mut raw = vec![0u8; read_sz];
        reader.read_exact(&mut raw)?;
        let dec = if e.comp_size == 0 || e.comp_size == e.size {
            raw
        } else {
            inflate_raw_exact(&raw, e.size as usize, &entry_label)?
        };
        let shaders = extract_glslc(&dec, &entry_label, false)?;
        out.extend(shaders)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dedup::SplitConfig;
    use crate::extract::scan_directory;
    use crate::synth::{build_glslc_single, build_nvn_ctl, build_nvn_gfx_code};
    use crate::types::ShaderStage;
    use miniz_oxide::deflate::compress_to_vec;
    use std::io::Cursor;

    fn synthetic_glslc(seed: u32) -> Vec<u8> {
        let code = build_nvn_gfx_code(ShaderStage::Vs, 0, &[seed; 16]);
        let ctl = build_nvn_ctl(code.len() as u32, None, 0, 1);
        build_glslc_single(&ctl, &code)
    }

    fn build_ser_index(entries: &[(&str, &str, &str, u64, u32, u32, u8)]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for (i, &(kind, name, epath, off, sz, csz, pnum)) in entries.iter().enumerate() {
            body.extend_from_slice(&(i as u32).to_le_bytes());
            body.extend_from_slice(&(kind.len() as u32).to_le_bytes());
            body.extend_from_slice(kind.as_bytes());
            body.extend_from_slice(&(name.len() as u32).to_le_bytes());
            body.extend_from_slice(name.as_bytes());
            body.extend_from_slice(&(epath.len() as u32).to_le_bytes());
            body.extend_from_slice(epath.as_bytes());
            body.extend_from_slice(&off.to_be_bytes());
            body.extend_from_slice(&sz.to_be_bytes());
            body.extend_from_slice(&csz.to_be_bytes());
            body.extend_from_slice(&0u32.to_be_bytes());
            body.push(pnum);
        }
        let mut idx = Vec::with_capacity(32 + body.len());
        idx.extend_from_slice(&IDTECH6_SER_MAGIC);
        idx.extend_from_slice(&(body.len() as u32).to_be_bytes());
        idx.extend_from_slice(&[0u8; 24]);
        idx.extend_from_slice(&body);
        idx
    }

    #[test]
    fn parse_names_and_grouping_newest_index_wins() {
        assert_eq!(
            parse_index_name("base/gameresources.index"),
            Some(("base/gameresources", 0))
        );
        assert_eq!(
            parse_index_name("base/gameresources.pindex"),
            Some(("base/gameresources", 1))
        );
        assert_eq!(
            parse_index_name("base/gameresources_003.pindex"),
            Some(("base/gameresources", 3))
        );
        assert_eq!(
            parse_data_name("base/gameresources.resources"),
            Some(("base/gameresources", 0))
        );
        assert_eq!(
            parse_data_name("base/gameresources.patch"),
            Some(("base/gameresources", 1))
        );
        assert_eq!(
            parse_data_name("base/gameresources_002.patch"),
            Some(("base/gameresources", 2))
        );

        let paths = [
            "base/gameresources.index",
            "base/gameresources.pindex",
            "base/gameresources_003.pindex",
            "base/gameresources.resources",
            "base/gameresources_002.patch",
            "base/orphan.index",
        ];
        let groups = collect_groups(paths.into_iter());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].newest_index, 2);
        assert_eq!(groups[0].all_indices, vec![0, 1, 2]);
        assert_eq!(groups[0].data_files.get(&0), Some(&3));
        assert_eq!(groups[0].data_files.get(&2), Some(&4));
    }

    #[test]
    fn scan_stored_zero_csz_and_raw_deflate_entries() {
        let sh0 = synthetic_glslc(1);
        let sh1 = synthetic_glslc(3);
        let sh2 = synthetic_glslc(2);
        let z_sh2 = compress_to_vec(&sh2, 6);

        let mut res = b"HDR".to_vec();
        let sh0_off = res.len() as u64;
        res.extend_from_slice(&sh0);
        let sh1_off = res.len() as u64;
        res.extend_from_slice(&sh1);
        let mut patch2 = b"PAD".to_vec();
        patch2.extend_from_slice(&z_sh2);
        patch2.extend_from_slice(b"ignored_non_sb");

        let idx_bytes = build_ser_index(&[
            (
                "shader",
                "s0",
                "generated/nx/s0.sb",
                sh0_off,
                sh0.len() as u32,
                sh0.len() as u32,
                0,
            ),
            (
                "shader",
                "s1",
                "generated/nx/s1.sb",
                sh1_off,
                sh1.len() as u32,
                0,
                0,
            ),
            (
                "shader",
                "s2",
                "generated/nx/s2.sb",
                3,
                sh2.len() as u32,
                z_sh2.len() as u32,
                2,
            ),
            (
                "tex",
                "t0",
                "generated/nx/tex.bimage",
                (3 + z_sh2.len()) as u64,
                14,
                14,
                2,
            ),
        ]);
        let entries = parse_index(&idx_bytes, "/base/gameresources_002.pindex").unwrap();
        let grouped = group_shader_entries(&entries);
        assert_eq!(grouped.len(), 2);

        let mut out = ShaderCollector::new(SplitConfig::default());
        scan_idtech6_entries_reader(
            Cursor::new(&res),
            res.len() as u64,
            &grouped[&0],
            "/base/gameresources.resources",
            &mut out,
            64 * 1024 * 1024,
        )
        .unwrap();
        scan_idtech6_entries_reader(
            Cursor::new(&patch2),
            patch2.len() as u64,
            &grouped[&2],
            "/base/gameresources_002.patch",
            &mut out,
            64 * 1024 * 1024,
        )
        .unwrap();

        let srcs: Vec<&str> = out
            .unique_shaders()
            .values()
            .map(|s| s.source.as_str())
            .collect();
        assert!(
            srcs.iter()
                .any(|s| s.starts_with("/base/gameresources.resources#generated/nx/s0.sb#GLSLC@")),
            "unexpected sources: {srcs:?}"
        );
        assert!(
            srcs.iter()
                .any(|s| s.starts_with("/base/gameresources.resources#generated/nx/s1.sb#GLSLC@")),
            "unexpected sources: {srcs:?}"
        );
        assert!(
            srcs.iter()
                .any(|s| s.starts_with("/base/gameresources_002.patch#generated/nx/s2.sb#GLSLC@")),
            "unexpected sources: {srcs:?}"
        );
    }

    #[test]
    fn inflate_raw_exact_handles_large_high_compression_and_rejects_overlong() {
        let mut big = synthetic_glslc(7);
        big.resize(65 * 1024, 0);
        let z_big = compress_to_vec(&big, 9);
        let out = inflate_raw_exact(&z_big, big.len(), "/big.sb").unwrap();
        assert_eq!(out.len(), big.len());
        assert_eq!(out, big);

        // Overlong stream must fail rather than silently truncating to expected.
        assert!(inflate_raw_exact(&z_big, big.len() - 16, "/overlong.sb").is_err());
    }

    #[test]
    fn malformed_index_and_bad_entries_fail_cleanly() {
        assert!(parse_index(b"NOPE", "/bad.index").is_err());
        let mut trunc = build_ser_index(&[("shader", "s0", "a.sb", 0, 10, 10, 0)]);
        trunc.pop();
        assert!(parse_index(&trunc, "/trunc.index").is_err());

        let mut out = ShaderCollector::new(SplitConfig::default());
        let oob = IdTech6Entry {
            path: "a.sb".to_string(),
            offset: 100,
            size: 16,
            comp_size: 16,
            patch_num: 0,
        };
        assert!(
            scan_idtech6_entries_reader(
                Cursor::new(vec![0u8; 10]),
                10,
                &[&oob],
                "/a.resources",
                &mut out,
                1024
            )
            .is_err()
        );

        let bad_deflate = IdTech6Entry {
            path: "b.sb".to_string(),
            offset: 0,
            size: 32,
            comp_size: 4,
            patch_num: 0,
        };
        assert!(
            scan_idtech6_entries_reader(
                Cursor::new(vec![0xffu8; 4]),
                4,
                &[&bad_deflate],
                "/b.resources",
                &mut out,
                1024
            )
            .is_err()
        );

        let valid_z = compress_to_vec(b"hello world", 6);
        let size_mismatch = IdTech6Entry {
            path: "c.sb".to_string(),
            offset: 0,
            size: 99,
            comp_size: valid_z.len() as u32,
            patch_num: 0,
        };
        assert!(
            scan_idtech6_entries_reader(
                Cursor::new(&valid_z),
                valid_z.len() as u64,
                &[&size_mismatch],
                "/c.resources",
                &mut out,
                1024
            )
            .is_err()
        );
    }

    #[test]
    fn scan_directory_handles_ser_and_ignores_non_ser() {
        let sh = synthetic_glslc(1);
        let z_sh = compress_to_vec(&sh, 6);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("idtech6_test_{stamp}_{}", std::process::id()));
        let base = tmp.join("base");
        std::fs::create_dir_all(&base).unwrap();

        std::fs::write(base.join("gameresources.resources"), &sh).unwrap();
        std::fs::write(base.join("gameresources_003.patch"), &z_sh).unwrap();
        std::fs::write(
            base.join("gameresources.index"),
            build_ser_index(&[(
                "shader",
                "old",
                "generated/nx/old.sb",
                0,
                sh.len() as u32,
                sh.len() as u32,
                0,
            )]),
        )
        .unwrap();
        std::fs::write(
            base.join("gameresources_003.pindex"),
            build_ser_index(&[(
                "shader",
                "new",
                "generated/nx/new.sb",
                0,
                sh.len() as u32,
                z_sh.len() as u32,
                3,
            )]),
        )
        .unwrap();
        std::fs::write(base.join("other.index"), b"NOT_SER_MAGIC_BYTES_HERE").unwrap();
        std::fs::write(base.join("other.resources"), b"dummy").unwrap();
        std::fs::write(
            base.join("false_positive.index"),
            b"\x05SERnot_a_real_idtech6_index",
        )
        .unwrap();
        std::fs::write(base.join("false_positive.resources"), b"dummy").unwrap();

        let mut out = ShaderCollector::new(SplitConfig::default());
        let res = scan_directory(&tmp, &mut out, 64 * 1024 * 1024);
        let _ = std::fs::remove_dir_all(&tmp);
        res.unwrap();

        let srcs: Vec<&str> = out
            .unique_shaders()
            .values()
            .map(|s| s.source.as_str())
            .collect();
        assert_eq!(
            srcs.len(),
            1,
            "expected only newest index shader, got {srcs:?}"
        );
        assert!(
            srcs[0].starts_with("/base/gameresources_003.patch#generated/nx/new.sb#GLSLC@"),
            "unexpected source: {}",
            srcs[0]
        );
    }
}
