// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//
// Integrity verifier (`--check` equivalent) for `.nup`, NSP, XCI, NSZ, XCZ, and NCA files.
// Verifies NCA fs header SHA-256, IVFC RomFS hash trees (zero-padded short last blocks,
// bottom-up slack rule for compressed sections), HierarchicalSha256 ExeFS hash tables, CNMT
// content SHA-256 records, and `.nup` superblock/TOC/extent/TLV integrity with bounded streaming
// buffers and cooperative cancellation.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use super::container::{Container, Entry, Kind};
use super::keys::Keys;
use super::nca::{CRYPT_BKTR, FS_PFS0, FS_ROMFS, Nca};
use super::ncz::NczReader;
use super::read_at::{FileAt, ReadAt, u32le, u64le};
use super::titles::{TitleKind, titles_detailed};
use super::{NxError, Result};
use crate::nup::{NUP_MAGIC, NupCodec, NupFileRecord, NupNode, NupReader};
use crate::zstd_dec::ZstdDecoder;

/// Streaming chunk size for SHA-256 verification.
const STREAM_BUF_SIZE: usize = 1 << 20;

/// Maximum hash level buffer allowed during NCA layer verification (256 MiB for IVFC, 64 MiB for PFS0).
const MAX_IVFC_LEVEL_BYTES: u64 = 256 << 20;
const MAX_PFS0_TABLE_BYTES: u64 = 64 << 20;

/// Maximum number of parallel verification worker threads.
const MAX_VERIFY_THREADS: usize = 4;

/// Summary produced by verifying a container or `.nup` archive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerifyReport {
    pub format: String,
    pub packages_checked: usize,
    pub files_checked: usize,
    pub bytes_checked: u64,
    pub sections_checked: usize,
    pub blocks_checked: u64,
}

/// Statistics for one verified NCA section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SectionHashStats {
    pub hash_type: u8,
    pub checked: bool,
    pub levels_checked: usize,
    pub blocks_checked: u64,
}

#[derive(Clone, Copy, Default)]
struct HashLevel {
    off: u64,
    size: u64,
    blocks: u64,
    block_size: u32,
}

struct HashLayers {
    master: [u8; 32],
    hash_levels: Vec<HashLevel>,
    data: HashLevel,
    zero_pad_last: bool,
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(NxError("verification was stopped".into()));
    }
    Ok(())
}

fn verify_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_VERIFY_THREADS)
}

fn blocks_of(size: u64, block_size: u32) -> u64 {
    if size == 0 || block_size == 0 {
        return 0;
    }
    let bs = u64::from(block_size);
    size.div_ceil(bs)
}

fn hash_block(data: &[u8], target_len: usize) -> [u8; 32] {
    static ZEROS: [u8; 4096] = [0u8; 4096];
    let mut h = Sha256::new();
    h.update(data);
    let mut rem = target_len.saturating_sub(data.len());
    while rem > 0 {
        let take = rem.min(ZEROS.len());
        h.update(&ZEROS[..take]);
        rem -= take;
    }
    h.finalize().into()
}

fn parse_ivfc(fh: &[u8], raw_size: u64, what: &str) -> Result<Option<HashLayers>> {
    let p = &fh[8..];
    if &p[0..4] != b"IVFC" || u32le(p, 8) != 0x20 || u32le(p, 0xC) != 7 {
        return Ok(None);
    }
    let mut levels = [HashLevel::default(); 6];
    for (i, slot) in levels.iter_mut().enumerate() {
        let r = &p[0x10 + 0x18 * i..];
        let order = u32le(r, 16);
        if !(4..=24).contains(&order) {
            return Ok(None);
        }
        let off = u64le(r, 0);
        let size = u64le(r, 8);
        let block_size = 1u32 << order;
        if off > raw_size || size > raw_size - off {
            return Err(NxError(format!(
                "{what} is damaged: IVFC level {i} ({off:#x} + {size:#x}) lies outside section ({raw_size:#x})"
            )));
        }
        if i < 5 && size > MAX_IVFC_LEVEL_BYTES {
            return Err(NxError(format!(
                "{what} is damaged: IVFC hash level {i} ({size} bytes) exceeds limit"
            )));
        }
        *slot = HashLevel {
            off,
            size,
            blocks: 0,
            block_size,
        };
    }
    let mut master = [0u8; 32];
    master.copy_from_slice(&p[0xC0..0xE0]);

    let mut data = levels[5];
    data.blocks = blocks_of(data.size, data.block_size);
    let mut below = data.blocks;
    let mut hash_levels = levels[..5].to_vec();
    for lv in hash_levels.iter_mut().rev() {
        let used_bytes = below.saturating_mul(32).min(lv.size);
        lv.blocks = blocks_of(used_bytes, lv.block_size);
        below = lv.blocks;
    }

    Ok(Some(HashLayers {
        master,
        hash_levels,
        data,
        zero_pad_last: true,
    }))
}

fn parse_hierarchical_sha256(fh: &[u8], raw_size: u64, what: &str) -> Result<Option<HashLayers>> {
    let p = &fh[8..];
    let block_size = u32le(p, 0x20);
    if u32le(p, 0x24) != 2 || block_size == 0 || block_size > (16 << 20) {
        return Ok(None);
    }
    let toff = u64le(p, 0x28);
    let tsize = u64le(p, 0x30);
    let doff = u64le(p, 0x38);
    let dsize = u64le(p, 0x40);
    if toff > raw_size
        || tsize > raw_size - toff
        || doff > raw_size
        || dsize > raw_size - doff
        || tsize > MAX_PFS0_TABLE_BYTES
    {
        return Err(NxError(format!(
            "{what} is damaged: PFS0 hash table lies outside section ({raw_size:#x})"
        )));
    }
    let mut master = [0u8; 32];
    master.copy_from_slice(&p[0..0x20]);
    let hash_level = HashLevel {
        off: toff,
        size: tsize,
        blocks: 1,
        block_size: tsize as u32,
    };
    let data = HashLevel {
        off: doff,
        size: dsize,
        blocks: blocks_of(dsize, block_size),
        block_size,
    };
    Ok(Some(HashLayers {
        master,
        hash_levels: vec![hash_level],
        data,
        zero_pad_last: false,
    }))
}

fn verify_level_bytes(
    lv: &HashLevel,
    data: &[u8],
    expected_hashes: &[u8],
    what: &str,
    level_name: &str,
) -> Result<()> {
    let bs = lv.block_size as usize;
    for b in 0..lv.blocks {
        let start = (b as usize).saturating_mul(bs);
        let len = (lv.size as usize - start).min(bs);
        let want_off = (b as usize).saturating_mul(32);
        if want_off + 32 > expected_hashes.len() {
            return Err(NxError(format!(
                "{what} is damaged: {level_name} block {b} has no parent hash"
            )));
        }
        let got = hash_block(&data[start..start + len], bs);
        if got != expected_hashes[want_off..want_off + 32] {
            return Err(NxError(format!(
                "{what} is damaged: {level_name} block {b} SHA-256 mismatch"
            )));
        }
    }
    Ok(())
}

/// Verifies an NCA section's fs header SHA-256 and integrity hash tree (IVFC or HierarchicalSha256).
///
/// Reads raw section bytes (decrypted, BKTR-patched if loaded, stored/compressed bytes for compressed
/// sections) in bounded chunks and verifies data blocks in parallel when profitable.
pub fn verify_nca_hashes(
    nca: &Nca,
    sec: usize,
    what: &str,
    cancel: Option<&AtomicBool>,
) -> Result<SectionHashStats> {
    let Some(section) = nca.sections.get(sec).and_then(Option::as_ref) else {
        return Err(NxError(format!("{what}: no section {sec}")));
    };
    check_cancelled(cancel)?;

    let fh = &nca.hdr[0x400 + 0x200 * sec..0x600 + 0x200 * sec];
    let expected_fh_hash = &nca.hdr[0x280 + 0x20 * sec..0x2A0 + 0x20 * sec];
    let got_fh_hash: [u8; 32] = Sha256::digest(fh).into();
    if got_fh_hash != expected_fh_hash {
        return Err(NxError(format!(
            "{what} is damaged: section {sec} fs header SHA-256 mismatch"
        )));
    }

    let hash_type = section.hash_type;
    if nca.is_sparse(sec) || (hash_type != 2 && hash_type != 3) {
        return Ok(SectionHashStats {
            hash_type,
            checked: false,
            levels_checked: 0,
            blocks_checked: 0,
        });
    }
    if section.crypt_type == CRYPT_BKTR && !nca.has_bktr(sec) {
        return Err(NxError(format!(
            "{what}: patch section {sec} requires its base NCA before verifying"
        )));
    }

    let raw_size = nca.raw_size(sec)?;
    let layers = match hash_type {
        3 => parse_ivfc(fh, raw_size, what)?,
        2 => parse_hierarchical_sha256(fh, raw_size, what)?,
        _ => None,
    };
    let Some(layers) = layers else {
        return Ok(SectionHashStats {
            hash_type,
            checked: false,
            levels_checked: 0,
            blocks_checked: 0,
        });
    };

    // Walk hash levels top-down (master hash -> level 0 -> ... -> leaf hash table).
    let mut parent_hashes: Vec<u8> = layers.master.to_vec();
    for (idx, lv) in layers.hash_levels.iter().enumerate() {
        check_cancelled(cancel)?;
        let mut level_buf = vec![0u8; lv.size as usize];
        if !level_buf.is_empty() {
            nca.read_raw(sec, lv.off, &mut level_buf)?;
        }
        verify_level_bytes(
            lv,
            &level_buf,
            &parent_hashes,
            what,
            &format!("hash level {idx}"),
        )?;
        parent_hashes = level_buf;
    }

    // Stream data blocks in bounded batches, hashing blocks in parallel inside each batch.
    let d = &layers.data;
    let bs = d.block_size as usize;
    let batch_blocks = (STREAM_BUF_SIZE / bs.max(1)).clamp(1, 1024) as u64;
    let n_threads = verify_threads();
    let mut checked = 0u64;
    let mut b = 0u64;
    let mut batch_buf = Vec::new();

    while b < d.blocks {
        check_cancelled(cancel)?;
        let count = (d.blocks - b).min(batch_blocks);
        let batch_off = d.off + b * u64::from(d.block_size);
        let batch_end = (batch_off + count * u64::from(d.block_size)).min(d.off + d.size);
        let batch_len = (batch_end - batch_off) as usize;
        batch_buf.resize(batch_len, 0);
        if batch_len > 0 {
            nca.read_raw(sec, batch_off, &mut batch_buf)?;
        }

        let check_one = |local_idx: u64| -> Result<()> {
            let block_idx = b + local_idx;
            let rel_start = (local_idx as usize) * bs;
            let actual_len = (batch_len - rel_start).min(bs);
            let want_off = (block_idx as usize).saturating_mul(32);
            if want_off + 32 > parent_hashes.len() {
                return Err(NxError(format!(
                    "{what} is damaged: data block {block_idx} has no hash entry"
                )));
            }
            let target_len = if layers.zero_pad_last { bs } else { actual_len };
            let got = hash_block(&batch_buf[rel_start..rel_start + actual_len], target_len);
            if got != parent_hashes[want_off..want_off + 32] {
                return Err(NxError(format!(
                    "{what} is damaged: data block {block_idx} SHA-256 mismatch"
                )));
            }
            Ok(())
        };

        if count >= 16 && n_threads > 1 {
            let next = AtomicU64::new(0);
            let first_err: Mutex<Option<NxError>> = Mutex::new(None);
            std::thread::scope(|scope| {
                for _ in 0..n_threads.min(count as usize) {
                    scope.spawn(|| {
                        loop {
                            if first_err
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .is_some()
                                || cancel.is_some_and(|c| c.load(Ordering::Relaxed))
                            {
                                break;
                            }
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= count {
                                break;
                            }
                            if let Err(e) = check_one(i) {
                                let mut slot = first_err.lock().unwrap_or_else(|p| p.into_inner());
                                if slot.is_none() {
                                    *slot = Some(e);
                                }
                                break;
                            }
                        }
                    });
                }
            });
            check_cancelled(cancel)?;
            if let Some(e) = first_err.into_inner().unwrap_or_else(|p| p.into_inner()) {
                return Err(e);
            }
        } else {
            for i in 0..count {
                check_one(i)?;
            }
        }

        checked += count;
        b += count;
    }

    Ok(SectionHashStats {
        hash_type,
        checked: true,
        levels_checked: layers.hash_levels.len() + 1,
        blocks_checked: checked,
    })
}

fn verify_nup_meta_tlvs(
    src: &dyn ReadAt,
    meta_offset: u64,
    meta_size: u32,
    pkg_idx: usize,
) -> Result<()> {
    if meta_offset == 0 || meta_size == 0 {
        return Ok(());
    }
    let mut pos = 0u64;
    let end = u64::from(meta_size);
    let mut hdr = [0u8; 8];
    while pos < end {
        if end - pos < 8 {
            return Err(NxError(format!(
                "NUP package {pkg_idx} meta block has truncated TLV header"
            )));
        }
        src.read_at(meta_offset + pos, &mut hdr)
            .map_err(|e| NxError(format!("NUP package {pkg_idx} meta read failed: {e}")))?;
        let tlv_len = u64::from(u32le(&hdr, 4));
        pos += 8;
        if tlv_len > end - pos {
            return Err(NxError(format!(
                "NUP package {pkg_idx} meta TLV exceeds meta block size"
            )));
        }
        pos += tlv_len;
    }
    Ok(())
}

fn hash_nup_extent(
    src: &dyn ReadAt,
    file: &NupFileRecord,
    label: &str,
    cancel: Option<&AtomicBool>,
) -> Result<()> {
    check_cancelled(cancel)?;
    let mut hasher = Sha256::new();
    if file.size == 0 {
        let got: [u8; 32] = hasher.finalize().into();
        if got != file.sha256 {
            return Err(NxError(format!(
                "NUP file {label} SHA-256 mismatch (empty file)"
            )));
        }
        return Ok(());
    }
    match file.codec {
        NupCodec::Raw => {
            let mut buf = vec![0u8; STREAM_BUF_SIZE.min(file.size as usize).max(1)];
            let mut done = 0u64;
            while done < file.size {
                check_cancelled(cancel)?;
                let take = (file.size - done).min(buf.len() as u64) as usize;
                src.read_at(file.extent_offset + done, &mut buf[..take])
                    .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
                hasher.update(&buf[..take]);
                done += take as u64;
            }
        }
        NupCodec::Zstd => {
            let mut decoder =
                ZstdDecoder::new(None).map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
            let mut in_buf = vec![0u8; 256 * 1024];
            let mut out_buf = vec![0u8; 256 * 1024];
            let mut src_done = 0u64;
            let mut in_pos = 0usize;
            let mut in_len = 0usize;
            let mut out_done = 0u64;
            let mut last_ret = 1usize;
            while out_done < file.size || last_ret != 0 {
                check_cancelled(cancel)?;
                if in_pos == in_len && src_done < file.extent_stored {
                    let take = (file.extent_stored - src_done).min(in_buf.len() as u64) as usize;
                    src.read_at(file.extent_offset + src_done, &mut in_buf[..take])
                        .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
                    src_done += take as u64;
                    in_pos = 0;
                    in_len = take;
                }
                let rem = file.size - out_done;
                let dst_cap = if rem > 0 {
                    rem.min(out_buf.len() as u64) as usize
                } else {
                    1
                };
                let (consumed, produced, ret) = decoder
                    .decompress_chunk(&in_buf[in_pos..in_len], &mut out_buf[..dst_cap])
                    .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
                in_pos += consumed;
                last_ret = ret;
                if rem == 0 && produced > 0 {
                    return Err(NxError(format!(
                        "NUP file {label}: Zstd stream exceeds declared size {}",
                        file.size
                    )));
                }
                if produced > 0 {
                    hasher.update(&out_buf[..produced]);
                    out_done += produced as u64;
                }
                if consumed == 0 && produced == 0 {
                    return Err(NxError(format!(
                        "NUP file {label}: truncated or corrupt Zstd stream ({out_done} of {} bytes)",
                        file.size
                    )));
                }
            }
            if out_done != file.size {
                return Err(NxError(format!(
                    "NUP file {label}: Zstd stream decoded to {out_done} bytes, expected {}",
                    file.size
                )));
            }
        }
    }
    let got: [u8; 32] = hasher.finalize().into();
    if got != file.sha256 {
        return Err(NxError(format!("NUP file {label} SHA-256 mismatch")));
    }
    Ok(())
}

fn collect_nup_files<R: Read + Seek>(
    nup: &mut NupReader<R>,
    cancel: Option<&AtomicBool>,
) -> Result<(usize, Vec<(String, NupFileRecord)>)> {
    let packages = nup.packages().to_vec();
    let mut visited_dirs = HashSet::new();
    let mut files = Vec::new();
    for pkg in &packages {
        let mut stack = vec![(pkg.root_dir, format!("{:016x}", pkg.title_id))];
        while let Some((dir_id, prefix)) = stack.pop() {
            check_cancelled(cancel)?;
            if !visited_dirs.insert(dir_id) {
                continue;
            }
            let children = nup
                .list_dir_nodes(dir_id)
                .map_err(|e| NxError(format!("NUP directory read failed: {e}")))?;
            for child in children {
                match child {
                    NupNode::Dir(d) => stack.push((d.id, format!("{prefix}/{}", d.name))),
                    NupNode::File(f) => files.push((format!("{prefix}/{}", f.name), f)),
                }
            }
        }
    }
    Ok((packages.len(), files))
}

/// Verifies a `.nup` file on disk: superblock, TOC SHA-256, directory tree, meta TLV records,
/// and every file extent's SHA-256 (deduplicating shared extents, streaming in parallel).
pub fn verify_nup_file(path: &Path, cancel: Option<&AtomicBool>) -> Result<VerifyReport> {
    check_cancelled(cancel)?;
    let file =
        File::open(path).map_err(|e| NxError(format!("cannot open {}: {e}", path.display())))?;
    let mut nup = NupReader::open(file).map_err(|e| NxError(format!("{}: {e}", path.display())))?;
    let packages = nup.packages().to_vec();
    let (pkg_count, files) = collect_nup_files(&mut nup, cancel)?;
    drop(nup);

    let src: Arc<dyn ReadAt> = Arc::new(
        FileAt::open(path)
            .map_err(|e| NxError(format!("cannot reopen {}: {e}", path.display())))?,
    );
    for pkg in &packages {
        check_cancelled(cancel)?;
        verify_nup_meta_tlvs(&*src, pkg.meta_offset, pkg.meta_size, pkg.index as usize)?;
    }

    let mut seen_extents: HashSet<(u64, u64, u64, u8, [u8; 32])> = HashSet::new();
    let mut unique_files = Vec::new();
    let mut total_bytes = 0u64;
    for (label, f) in files {
        total_bytes = total_bytes.saturating_add(f.size);
        let key = (
            f.extent_offset,
            f.extent_stored,
            f.size,
            f.codec as u8,
            f.sha256,
        );
        if seen_extents.insert(key) {
            unique_files.push((label, f));
        }
    }

    let n_threads = verify_threads();
    if unique_files.len() >= 4 && n_threads > 1 {
        let next = AtomicUsize::new(0);
        let first_err: Mutex<Option<NxError>> = Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..n_threads.min(unique_files.len()) {
                scope.spawn(|| {
                    loop {
                        if first_err
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .is_some()
                            || cancel.is_some_and(|c| c.load(Ordering::Relaxed))
                        {
                            break;
                        }
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        if idx >= unique_files.len() {
                            break;
                        }
                        let (label, f) = &unique_files[idx];
                        if let Err(e) = hash_nup_extent(&*src, f, label, cancel) {
                            let mut slot = first_err.lock().unwrap_or_else(|p| p.into_inner());
                            if slot.is_none() {
                                *slot = Some(e);
                            }
                            break;
                        }
                    }
                });
            }
        });
        check_cancelled(cancel)?;
        if let Some(e) = first_err.into_inner().unwrap_or_else(|p| p.into_inner()) {
            return Err(e);
        }
    } else {
        for (label, f) in &unique_files {
            hash_nup_extent(&*src, f, label, cancel)?;
        }
    }

    Ok(VerifyReport {
        format: "NUP".to_string(),
        packages_checked: pkg_count,
        files_checked: unique_files.len(),
        bytes_checked: total_bytes,
        sections_checked: 0,
        blocks_checked: 0,
    })
}

/// Verifies a `.nup` from any `Read + Seek` stream (single-threaded, bounded memory).
pub fn verify_nup_reader<R: Read + Seek>(
    reader: R,
    cancel: Option<&AtomicBool>,
) -> Result<VerifyReport> {
    check_cancelled(cancel)?;
    let mut nup = NupReader::open(reader).map_err(|e| NxError(e.to_string()))?;
    let packages = nup.packages().to_vec();
    let (pkg_count, files) = collect_nup_files(&mut nup, cancel)?;
    let mut inner = nup.into_inner();

    for pkg in &packages {
        if pkg.meta_offset != 0 && pkg.meta_size > 0 {
            let mut pos = 0u64;
            let end = u64::from(pkg.meta_size);
            let mut hdr = [0u8; 8];
            while pos < end {
                if end - pos < 8 {
                    return Err(NxError(format!(
                        "NUP package {} meta block has truncated TLV header",
                        pkg.index
                    )));
                }
                crate::bounded::read_exact_at(&mut inner, pkg.meta_offset + pos, &mut hdr)
                    .map_err(|e| NxError(e.to_string()))?;
                let len = u64::from(u32le(&hdr, 4));
                pos += 8;
                if len > end - pos {
                    return Err(NxError(format!(
                        "NUP package {} meta TLV exceeds meta block size",
                        pkg.index
                    )));
                }
                pos += len;
            }
        }
    }

    let mut seen_extents: HashSet<(u64, u64, u64, u8, [u8; 32])> = HashSet::new();
    let mut checked_files = 0usize;
    let mut total_bytes = 0u64;
    for (label, f) in files {
        check_cancelled(cancel)?;
        total_bytes = total_bytes.saturating_add(f.size);
        let key = (
            f.extent_offset,
            f.extent_stored,
            f.size,
            f.codec as u8,
            f.sha256,
        );
        if !seen_extents.insert(key) {
            continue;
        }
        let mut hasher = Sha256::new();
        if f.size > 0 {
            let mut stream =
                crate::bounded::BoundedReader::new(&mut inner, f.extent_offset, f.extent_stored)
                    .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
            match f.codec {
                NupCodec::Raw => {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        check_cancelled(cancel)?;
                        let n = stream
                            .read(&mut buf)
                            .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
                        if n == 0 {
                            break;
                        }
                        hasher.update(&buf[..n]);
                    }
                }
                NupCodec::Zstd => {
                    let mut decoder = ZstdDecoder::new(None)
                        .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
                    let mut in_buf = vec![0u8; 64 * 1024];
                    let mut out_buf = vec![0u8; 64 * 1024];
                    let mut in_pos = 0usize;
                    let mut in_len = 0usize;
                    let mut out_done = 0u64;
                    let mut last_ret = 1usize;
                    while out_done < f.size || last_ret != 0 {
                        check_cancelled(cancel)?;
                        if in_pos == in_len {
                            let n = stream
                                .read(&mut in_buf)
                                .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
                            in_pos = 0;
                            in_len = n;
                        }
                        let rem = f.size - out_done;
                        let dst_cap = if rem > 0 {
                            rem.min(out_buf.len() as u64) as usize
                        } else {
                            1
                        };
                        let (consumed, produced, ret) = decoder
                            .decompress_chunk(&in_buf[in_pos..in_len], &mut out_buf[..dst_cap])
                            .map_err(|e| NxError(format!("NUP file {label}: {e}")))?;
                        in_pos += consumed;
                        last_ret = ret;
                        if rem == 0 && produced > 0 {
                            return Err(NxError(format!(
                                "NUP file {label}: Zstd stream exceeds declared size {}",
                                f.size
                            )));
                        }
                        if produced > 0 {
                            hasher.update(&out_buf[..produced]);
                            out_done += produced as u64;
                        }
                        if consumed == 0 && produced == 0 {
                            return Err(NxError(format!(
                                "NUP file {label}: truncated or corrupt Zstd stream"
                            )));
                        }
                    }
                }
            }
        }
        let got: [u8; 32] = hasher.finalize().into();
        if got != f.sha256 {
            return Err(NxError(format!("NUP file {label} SHA-256 mismatch")));
        }
        checked_files += 1;
    }

    Ok(VerifyReport {
        format: "NUP".to_string(),
        packages_checked: pkg_count,
        files_checked: checked_files,
        bytes_checked: total_bytes,
        sections_checked: 0,
        blocks_checked: 0,
    })
}

fn hex_prefix_16(name: &str) -> Option<[u8; 16]> {
    let prefix = name.get(..32)?;
    if !prefix.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&prefix[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

pub(crate) fn verify_entry_sha256(
    c: &Container,
    entry: &Entry,
    expected: Option<&[u8; 32]>,
    check_name_prefix: bool,
    cancel: Option<&AtomicBool>,
) -> Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_BUF_SIZE.min(entry.size as usize).max(1)];
    let mut off = 0u64;
    while off < entry.size {
        check_cancelled(cancel)?;
        let take = (entry.size - off).min(buf.len() as u64) as usize;
        c.file
            .read_at(entry.off + off, &mut buf[..take])
            .map_err(|e| NxError(format!("{}: {}: {e}", c.leaf(), entry.name)))?;
        hasher.update(&buf[..take]);
        off += take as u64;
    }
    let got: [u8; 32] = hasher.finalize().into();
    if check_name_prefix {
        if let Some(prefix) = hex_prefix_16(&entry.name) {
            if got[..16] != prefix {
                return Err(NxError(format!(
                    "{}: {} does not match its checksum: the file is damaged or incomplete",
                    c.leaf(),
                    entry.name
                )));
            }
        }
    }
    if let Some(want) = expected {
        if *want != [0u8; 32] && &got != want {
            return Err(NxError(format!(
                "{}: {} does not match its checksum in CNMT",
                c.leaf(),
                entry.name
            )));
        }
    }
    Ok(got)
}

fn is_ncz_name(name: &str) -> bool {
    name.len() > 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".ncz")
}

/// Verifies a `.nup`, NSP, XCI, NSZ, XCZ, or bare NCA file on disk.
pub fn verify_container_file(
    path: &Path,
    keys: &Keys,
    cancel: Option<&AtomicBool>,
) -> Result<VerifyReport> {
    check_cancelled(cancel)?;
    let mut probe = [0u8; 4];
    {
        let mut f = File::open(path)
            .map_err(|e| NxError(format!("cannot open {}: {e}", path.display())))?;
        let n = f.read(&mut probe)?;
        if n == 4 && probe == NUP_MAGIC {
            drop(f);
            return verify_nup_file(path, cancel);
        }
    }

    let c = Container::open(path, keys)?;
    let has_ncz = c.entries.iter().any(|e| is_ncz_name(&e.name));
    let format = match (c.kind, has_ncz) {
        (Kind::Nsp, false) => "NSP",
        (Kind::Nsp, true) => "NSZ",
        (Kind::Xci, false) => "XCI",
        (Kind::Xci, true) => "XCZ",
        (Kind::BareNca, _) => "NCA",
    }
    .to_string();

    let titles = titles_detailed(&c, keys, 0)?;
    let mut report = VerifyReport {
        format,
        packages_checked: titles.len(),
        ..Default::default()
    };

    for t in &titles {
        check_cancelled(cancel)?;
        if let Some(meta) = &t.meta_entry {
            verify_entry_sha256(&c, meta, None, true, cancel)?;
            report.files_checked += 1;
            report.bytes_checked = report.bytes_checked.saturating_add(meta.size);
        }
        if !t.title.control.is_empty() {
            let cn = format!("{}.nca", t.title.control);
            if let Some(ce) = c.find(&cn) {
                verify_entry_sha256(&c, ce, Some(&t.control_sha), true, cancel)?;
                report.files_checked += 1;
                report.bytes_checked = report.bytes_checked.saturating_add(ce.size);
            }
        }
        let (id, want_sha, want_size) = if t.title.kind == TitleKind::AddOn {
            (&t.title.data, &t.data_sha, t.data_size)
        } else {
            (&t.title.program, &t.program_sha, t.program_size)
        };
        if id.is_empty() {
            continue;
        }
        let nca_name = format!("{id}.nca");
        let ncz_name = format!("{id}.ncz");
        let (entry, is_ncz) = if let Some(e) = c.find(&nca_name) {
            (e.clone(), false)
        } else if let Some(e) = c.find(&ncz_name) {
            (e.clone(), true)
        } else {
            return Err(NxError(format!("{}: {nca_name} is missing", c.leaf())));
        };

        let what = format!("{}: {}", c.leaf(), entry.name);
        let (nca, ncz_opt) = if is_ncz {
            let mut ncz = NczReader::open_entry(&c, &entry)?;
            if want_size != 0 && ncz.nca_size() != want_size {
                return Err(NxError(format!(
                    "{what} is damaged: rebuilt size {} != CNMT size {want_size}",
                    ncz.nca_size()
                )));
            }
            if ncz.is_solid() {
                let got_sha = ncz.prepare_solid(None, cancel, &mut |_, _| {})?;
                if *want_sha != [0u8; 32] && got_sha != *want_sha {
                    return Err(NxError(format!(
                        "{what} does not match its checksum in CNMT"
                    )));
                }
            }
            let ncz_arc = Arc::new(ncz);
            let wrap = Container {
                path: c.path.clone(),
                file: ncz_arc.clone(),
                kind: Kind::BareNca,
                entries: vec![Entry {
                    name: entry.name.clone(),
                    off: 0,
                    size: ncz_arc.nca_size(),
                }],
                tickets: c.tickets.clone(),
                personal: c.personal,
            };
            let n = Nca::open(&wrap, &wrap.entries[0], keys)?;
            (n, Some(ncz_arc))
        } else {
            if want_size != 0 && entry.size != want_size {
                return Err(NxError(format!(
                    "{what} is damaged: size {} != CNMT size {want_size}",
                    entry.size
                )));
            }
            (Nca::open(&c, &entry, keys)?, None)
        };

        if !nca.key_ok() {
            return Err(NxError(format!("{what}: {}", nca.key_why)));
        }
        if let Some(ncz_arc) = &ncz_opt {
            if !ncz_arc.matches_key_of(&nca) {
                return Err(NxError(format!(
                    "{what}: the keys inside the NCZ do not match the ticket and prod.keys"
                )));
            }
        }
        let header_size = u64le(&nca.hdr[..], 0x208);
        if header_size != nca.size {
            return Err(NxError(format!(
                "{what} is damaged: size {} != header size {header_size}",
                nca.size
            )));
        }

        let mut any_checked = false;
        for fs_type in [FS_PFS0, FS_ROMFS] {
            let Some(sec) = nca.find_section(fs_type) else {
                continue;
            };
            if nca.sections[sec]
                .as_ref()
                .is_some_and(|s| s.crypt_type == CRYPT_BKTR)
            {
                continue;
            }
            let stats = verify_nca_hashes(&nca, sec, &what, cancel)?;
            report.sections_checked += 1;
            report.blocks_checked = report.blocks_checked.saturating_add(stats.blocks_checked);
            any_checked |= stats.checked;
        }
        if let Some(ncz_arc) = &ncz_opt {
            if !ncz_arc.is_solid() && !any_checked {
                let got_sha = ncz_arc.verify_whole(cancel, &mut |_, _| {})?;
                if *want_sha != [0u8; 32] && got_sha != *want_sha {
                    return Err(NxError(format!(
                        "{what} does not match its checksum in CNMT"
                    )));
                }
            }
        }
        report.files_checked += 1;
        report.bytes_checked = report.bytes_checked.saturating_add(nca.size);
    }

    Ok(report)
}
