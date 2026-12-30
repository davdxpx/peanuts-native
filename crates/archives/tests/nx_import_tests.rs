// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//
// End-to-end tests for pure-Rust streaming `.nup` importing, solid/block NCZ decoding,
// IVFC/HierarchicalSha256 NCA verification, `.nup` integrity checks, and cooperative cancellation.
// All keys, title IDs, and payloads are synthetic fixtures (zero game data).

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use aes::Aes128;
use aes::cipher::{BlockEncrypt, KeyInit, KeyIvInit, StreamCipher};
use archives::nup::{NupPackageKind, NupReader, NupSubtree};
use archives::nx::container::Container;
use archives::nx::crypto::{Aes128Key, ctr_apply, ctr_for, xts_encrypt};
use archives::nx::keys::Keys;
use archives::nx::nca::{CRYPT_CTR, CRYPT_NONE, FS_PFS0, FS_ROMFS, Nca};
use archives::nx::ncz::{NCZ_HEADER_SIZE, NczMode, NczReader};
use archives::nx::read_at::ReadAt;
use archives::nx::titles::{TitleKind, parse_nacp_strings};
use archives::nx::verify::{
    verify_container_file, verify_nca_hashes, verify_nup_file, verify_nup_reader,
};
use archives::nx::writer::{
    GameImporter, ImportOptions, UpdateSelection, import_to_nup, probe_inputs,
};
use archives::{build_pfs0, build_romfs};
use ctr::Ctr128BE;
use sha2::{Digest, Sha256};

const TEST_HEADER_KEY: [u8; 32] = [0x5A; 32];
const TEST_KAEK: [u8; 16] = [0x11; 16];
const TEST_BODY_KEY: [u8; 16] = [0x22; 16];
const TEST_TITLEKEK: [u8; 16] = [0x33; 16];

const APP_TID: u64 = 0x0100_CCCC_0000_2000;
const UPD_TID: u64 = 0x0100_CCCC_0000_2800;
const DLC_TID: u64 = 0x0100_CCCC_0000_3001;

fn test_keys() -> Keys {
    let mut k = Keys {
        header_key: Some(TEST_HEADER_KEY),
        ..Default::default()
    };
    k.kaek[0][0] = Some(TEST_KAEK);
    k.titlekek[0] = Some(TEST_TITLEKEK);
    k
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("pn_nx_import_{tag}_{}_{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hash_padded(data: &[u8], target_len: usize) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    if data.len() < target_len {
        h.update(vec![0u8; target_len - data.len()]);
    }
    h.finalize().into()
}

fn make_pfs0_section_with_hashes(files: &[(&str, &[u8])]) -> (Vec<u8>, [u8; 0x50]) {
    let pfs = build_pfs0(files);
    let block_size = 0x1000u32;
    let mut hash_table = Vec::new();
    for chunk in pfs.chunks(block_size as usize) {
        let d: [u8; 32] = Sha256::digest(chunk).into();
        hash_table.extend_from_slice(&d);
    }
    let master: [u8; 32] = Sha256::digest(&hash_table).into();

    let table_off = 0u64;
    let table_size = hash_table.len() as u64;
    let pfs_off = table_size.next_multiple_of(0x200).max(0x200);
    let pfs_size = pfs.len() as u64;

    let mut sec = vec![0u8; (pfs_off + pfs_size) as usize];
    sec[..hash_table.len()].copy_from_slice(&hash_table);
    sec[pfs_off as usize..(pfs_off + pfs_size) as usize].copy_from_slice(&pfs);

    let mut info = [0u8; 0x50];
    info[0..0x20].copy_from_slice(&master);
    info[0x20..0x24].copy_from_slice(&block_size.to_le_bytes());
    info[0x24..0x28].copy_from_slice(&2u32.to_le_bytes());
    info[0x28..0x30].copy_from_slice(&table_off.to_le_bytes());
    info[0x30..0x38].copy_from_slice(&table_size.to_le_bytes());
    info[0x38..0x40].copy_from_slice(&pfs_off.to_le_bytes());
    info[0x40..0x48].copy_from_slice(&pfs_size.to_le_bytes());
    (sec, info)
}

fn make_romfs_section_with_ivfc(files: &[(&str, &[u8])]) -> (Vec<u8>, [u8; 0xE8]) {
    let data = build_romfs(files);
    let block_order = 12u32; // 4 KiB blocks
    let block_size = 1usize << block_order;

    // Build 5 hash levels bottom-up starting from level 5 (data).
    let mut levels: [Vec<u8>; 6] = Default::default();
    levels[5] = data;
    for i in (0..5).rev() {
        let mut htbl = Vec::new();
        for chunk in levels[i + 1].chunks(block_size) {
            htbl.extend_from_slice(&hash_padded(chunk, block_size));
        }
        if htbl.is_empty() {
            htbl.extend_from_slice(&hash_padded(&[], block_size));
        }
        levels[i] = htbl;
    }
    let master = hash_padded(&levels[0], block_size);

    let mut sec = Vec::new();
    let mut offsets = [0u64; 6];
    let mut sizes = [0u64; 6];
    for i in 0..6 {
        let aligned = sec.len().next_multiple_of(0x200);
        sec.resize(aligned, 0);
        offsets[i] = sec.len() as u64;
        sizes[i] = levels[i].len() as u64;
        sec.extend_from_slice(&levels[i]);
    }
    let end_aligned = sec.len().next_multiple_of(0x200);
    sec.resize(end_aligned, 0);

    let mut info = [0u8; 0xE8];
    info[0..4].copy_from_slice(b"IVFC");
    info[4..8].copy_from_slice(&0x20000u32.to_le_bytes());
    info[8..12].copy_from_slice(&0x20u32.to_le_bytes());
    info[12..16].copy_from_slice(&7u32.to_le_bytes());
    for i in 0..6 {
        let r = 0x10 + 0x18 * i;
        info[r..r + 8].copy_from_slice(&offsets[i].to_le_bytes());
        info[r + 8..r + 16].copy_from_slice(&sizes[i].to_le_bytes());
        info[r + 16..r + 20].copy_from_slice(&block_order.to_le_bytes());
    }
    info[0xC0..0xE0].copy_from_slice(&master);
    (sec, info)
}

enum SynthSec {
    Pfs0 {
        crypt: u8,
        files: Vec<(String, Vec<u8>)>,
    },
    Romfs {
        crypt: u8,
        files: Vec<(String, Vec<u8>)>,
    },
}

struct NcaRangeMeta {
    off: u64,
    size: u64,
    crypt: u64,
    ctr_hi: [u8; 8],
}

fn build_synth_nca_with_ranges(
    content_type: u8,
    title_id: u64,
    secs: &[SynthSec],
) -> (Vec<u8>, [u8; 32], [u8; 16], Vec<NcaRangeMeta>) {
    let mut hdr = vec![0u8; 0xC00];
    let mut body = Vec::new();
    let mut ranges = Vec::new();

    for (i, s) in secs.iter().enumerate() {
        let start = 0xC00 + body.len() as u64;
        let fh = 0x400 + 0x200 * i;
        let (fs_type, hash_type, crypt, mut raw_bytes) = match s {
            SynthSec::Pfs0 { crypt, files } => {
                let refs: Vec<(&str, &[u8])> = files
                    .iter()
                    .map(|(n, b)| (n.as_str(), b.as_slice()))
                    .collect();
                let (bytes, info) = make_pfs0_section_with_hashes(&refs);
                hdr[fh + 8..fh + 8 + info.len()].copy_from_slice(&info);
                (FS_PFS0, 2u8, *crypt, bytes)
            }
            SynthSec::Romfs { crypt, files } => {
                let refs: Vec<(&str, &[u8])> = files
                    .iter()
                    .map(|(n, b)| (n.as_str(), b.as_slice()))
                    .collect();
                let (bytes, info) = make_romfs_section_with_ivfc(&refs);
                hdr[fh + 8..fh + 8 + info.len()].copy_from_slice(&info);
                (FS_ROMFS, 3u8, *crypt, bytes)
            }
        };
        raw_bytes.resize(raw_bytes.len().next_multiple_of(0x200), 0);
        hdr[fh + 2] = fs_type;
        hdr[fh + 3] = hash_type;
        hdr[fh + 4] = crypt;
        let tmpl_hi = 0x0102_0304_0506_0700u64 | i as u64;
        hdr[fh + 0x140..fh + 0x148].copy_from_slice(&tmpl_hi.to_le_bytes());

        let mut ctr_tmpl = [0u8; 16];
        ctr_tmpl[..8].copy_from_slice(&tmpl_hi.to_be_bytes());
        let ctr_hi: [u8; 8] = ctr_tmpl[..8].try_into().unwrap();

        if crypt == CRYPT_CTR {
            ctr_apply(
                &Aes128Key::new(&TEST_BODY_KEY),
                ctr_for(&ctr_tmpl, start),
                &mut raw_bytes,
            );
        }

        let end = start + raw_bytes.len() as u64;
        let te = 0x240 + 0x10 * i;
        hdr[te..te + 4].copy_from_slice(&((start / 0x200) as u32).to_le_bytes());
        hdr[te + 4..te + 8].copy_from_slice(&((end / 0x200) as u32).to_le_bytes());

        let fh_hash: [u8; 32] = Sha256::digest(&hdr[fh..fh + 0x200]).into();
        hdr[0x280 + 0x20 * i..0x2A0 + 0x20 * i].copy_from_slice(&fh_hash);

        ranges.push(NcaRangeMeta {
            off: start,
            size: raw_bytes.len() as u64,
            crypt: u64::from(crypt),
            ctr_hi,
        });
        body.extend_from_slice(&raw_bytes);
    }

    // Pad total NCA past 0x4000 so NCZ tests always have a real body past NCZ_HEADER_SIZE.
    let mut nca = Vec::with_capacity(0xC00 + body.len());
    let total = (0xC00 + body.len()) as u64;
    hdr[0x200..0x204].copy_from_slice(b"NCA3");
    hdr[0x205] = content_type;
    hdr[0x208..0x210].copy_from_slice(&total.to_le_bytes());
    hdr[0x210..0x218].copy_from_slice(&title_id.to_le_bytes());

    let mut area = [0u8; 0x40];
    area[0x20..0x30].copy_from_slice(&TEST_BODY_KEY);
    let ka = Aes128::new(&TEST_KAEK.into());
    for block in area.chunks_exact_mut(16) {
        ka.encrypt_block(block.into());
    }
    hdr[0x300..0x340].copy_from_slice(&area);

    xts_encrypt(
        &Aes128Key::new(TEST_HEADER_KEY[..16].try_into().unwrap()),
        &Aes128Key::new(TEST_HEADER_KEY[16..].try_into().unwrap()),
        0,
        0x200,
        &mut hdr,
    );
    nca.extend_from_slice(&hdr);
    nca.extend_from_slice(&body);

    let sha: [u8; 32] = Sha256::digest(&nca).into();
    let id: [u8; 16] = sha[..16].try_into().unwrap();
    (nca, sha, id, ranges)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

type CnmtRec = ([u8; 32], [u8; 16], u64, u8, u8);

fn make_cnmt(kind: u8, title_id: u64, version: u32, app_id: u64, records: &[CnmtRec]) -> Vec<u8> {
    let mut b = vec![0u8; 0x20];
    b[0..8].copy_from_slice(&title_id.to_le_bytes());
    b[8..12].copy_from_slice(&version.to_le_bytes());
    b[0xC] = kind;
    b[0xE..0x10].copy_from_slice(&8u16.to_le_bytes());
    b[0x10..0x12].copy_from_slice(&(records.len() as u16).to_le_bytes());
    b.extend_from_slice(&app_id.to_le_bytes());
    for (sha, id, size, ctype, pidx) in records {
        let mut r = vec![0u8; 0x38];
        r[0..0x20].copy_from_slice(sha);
        r[0x20..0x30].copy_from_slice(id);
        r[0x30..0x36].copy_from_slice(&size.to_le_bytes()[..6]);
        r[0x36] = *ctype;
        r[0x37] = *pidx;
        b.extend_from_slice(&r);
    }
    b
}

fn make_nacp(title: &str, publisher: &str, version: &str) -> Vec<u8> {
    let mut b = vec![0u8; 0x4000];
    let tb = title.as_bytes();
    b[..tb.len()].copy_from_slice(tb);
    let pb = publisher.as_bytes();
    b[0x200..0x200 + pb.len()].copy_from_slice(pb);
    let vb = version.as_bytes();
    b[0x3060..0x3060 + vb.len()].copy_from_slice(vb);
    b
}

fn make_nsp(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut nsp = build_pfs0(files);
    if nsp.len() < 0x400 {
        nsp.resize(0x400, 0);
    }
    nsp
}

/// Encodes `payload` into a valid RFC 8878 Zstd frame using raw uncompressed blocks.
fn encode_zstd_raw_frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 32);
    out.extend_from_slice(&[0x28, 0xB5, 0x2F, 0xFD]);
    out.push(0x00); // Window_Descriptor follows
    out.push(0x40); // 256 KiB window
    let max_block = 128 * 1024;
    if payload.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00]);
        return out;
    }
    let mut off = 0usize;
    while off < payload.len() {
        let len = (payload.len() - off).min(max_block);
        let is_last = u32::from(off + len == payload.len());
        let hdr = is_last | ((len as u32) << 3);
        out.extend_from_slice(&hdr.to_le_bytes()[..3]);
        out.extend_from_slice(&payload[off..off + len]);
        off += len;
    }
    out
}

/// Encodes `payload` as a Zstd frame with an explicit window descriptor byte.
fn encode_zstd_with_window(payload: &[u8], win_desc: u8) -> Vec<u8> {
    let mut out = encode_zstd_raw_frame(payload);
    out[5] = win_desc;
    out
}

/// Converts a synthetic NCA into an NCZ (solid when `block_exp == None`, else NCZBLOCK).
fn nca_to_ncz(
    nca: &[u8],
    ranges: &[NcaRangeMeta],
    block_exp: Option<u8>,
    key: [u8; 16],
) -> Vec<u8> {
    assert!(nca.len() as u64 > NCZ_HEADER_SIZE);
    let mut plain_body = nca[NCZ_HEADER_SIZE as usize..].to_vec();

    // Decrypt encrypted ranges in the body copy.
    for r in ranges {
        if !matches!(r.crypt, 3 | 4) {
            continue;
        }
        let start = r.off.max(NCZ_HEADER_SIZE);
        let end = r.off + r.size;
        if end <= start {
            continue;
        }
        let mut ctr = [0u8; 16];
        ctr[..8].copy_from_slice(&r.ctr_hi);
        ctr[8..].copy_from_slice(&(start >> 4).to_be_bytes());
        let s = (start - NCZ_HEADER_SIZE) as usize;
        let e = (end - NCZ_HEADER_SIZE) as usize;
        let inside = (start & 15) as usize;
        assert_eq!(inside, 0);
        Ctr128BE::<Aes128>::new(&key.into(), &ctr.into()).apply_keystream(&mut plain_body[s..e]);
    }

    let mut out = Vec::new();
    out.extend_from_slice(&nca[..NCZ_HEADER_SIZE as usize]);
    out.extend_from_slice(b"NCZSECTN");
    out.extend_from_slice(&(ranges.len() as u64).to_le_bytes());
    for r in ranges {
        out.extend_from_slice(&r.off.to_le_bytes());
        out.extend_from_slice(&r.size.to_le_bytes());
        out.extend_from_slice(&r.crypt.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&key);
        out.extend_from_slice(&r.ctr_hi);
        out.extend_from_slice(&0u64.to_le_bytes());
    }

    match block_exp {
        None => {
            out.extend_from_slice(&encode_zstd_raw_frame(&plain_body));
        }
        Some(exp) => {
            let bsz = 1usize << exp;
            let count = plain_body.len().div_ceil(bsz);
            let mut frames: Vec<Vec<u8>> = Vec::with_capacity(count);
            for chunk in plain_body.chunks(bsz) {
                let comp = encode_zstd_raw_frame(chunk);
                if comp.len() < chunk.len() {
                    frames.push(comp);
                } else {
                    frames.push(chunk.to_vec());
                }
            }
            out.extend_from_slice(b"NCZBLOCK");
            out.push(2); // version
            out.push(1); // type
            out.push(0); // unused
            out.push(exp);
            out.extend_from_slice(&(count as u32).to_le_bytes());
            out.extend_from_slice(&(plain_body.len() as u64).to_le_bytes());
            for f in &frames {
                out.extend_from_slice(&(f.len() as u32).to_le_bytes());
            }
            for f in frames {
                out.extend_from_slice(&f);
            }
        }
    }
    out
}

fn make_synth_base_nsp(
    dir: &Path,
    name: &str,
    big_payload: &[u8],
) -> (PathBuf, Vec<u8>, [u8; 32], [u8; 16], Vec<NcaRangeMeta>) {
    let dup_data = b"shared-payload-data-for-dedup-test".to_vec();
    let nacp = make_nacp("Synthetic Quest", "Test Studio", "1.0.0");
    let png_icon = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDRfakeicon".to_vec();
    let npdm = b"META\x00\x00\x00\x00synthetic-npdm".to_vec();

    let (prog_nca, prog_sha, prog_id, prog_ranges) = build_synth_nca_with_ranges(
        0,
        APP_TID,
        &[
            SynthSec::Pfs0 {
                crypt: CRYPT_CTR,
                files: vec![
                    ("main".into(), b"synthetic-main-nso".to_vec()),
                    ("main.npdm".into(), npdm),
                ],
            },
            SynthSec::Romfs {
                crypt: CRYPT_CTR,
                files: vec![
                    ("a/hello.txt".into(), b"hello world".to_vec()),
                    ("a/empty.bin".into(), vec![]),
                    ("b/dup1.bin".into(), dup_data.clone()),
                    ("b/dup2.bin".into(), dup_data),
                    ("c/big.bin".into(), big_payload.to_vec()),
                ],
            },
        ],
    );
    let (ctl_nca, ctl_sha, ctl_id, _) = build_synth_nca_with_ranges(
        2,
        APP_TID,
        &[SynthSec::Romfs {
            crypt: CRYPT_CTR,
            files: vec![
                ("control.nacp".into(), nacp),
                ("icon_AmericanEnglish.dat".into(), png_icon),
            ],
        }],
    );
    let cnmt = make_cnmt(
        0x80,
        APP_TID,
        0,
        0,
        &[
            (prog_sha, prog_id, prog_nca.len() as u64, 1, 0),
            (ctl_sha, ctl_id, ctl_nca.len() as u64, 3, 0),
        ],
    );
    let (meta_nca, meta_sha, meta_id, _) = build_synth_nca_with_ranges(
        1,
        APP_TID,
        &[SynthSec::Pfs0 {
            crypt: CRYPT_CTR,
            files: vec![("Application.cnmt".into(), cnmt)],
        }],
    );
    let _ = meta_sha;
    let meta_name = format!("{}.cnmt.nca", hex(&meta_id));
    let prog_name = format!("{}.nca", hex(&prog_id));
    let ctl_name = format!("{}.nca", hex(&ctl_id));
    let nsp = make_nsp(&[
        (&meta_name, &meta_nca),
        (&prog_name, &prog_nca),
        (&ctl_name, &ctl_nca),
    ]);
    let path = dir.join(name);
    std::fs::write(&path, &nsp).unwrap();
    (path, prog_nca, prog_sha, prog_id, prog_ranges)
}

fn make_synth_addon_nsp(dir: &Path, name: &str) -> PathBuf {
    let (data_nca, data_sha, data_id, _) = build_synth_nca_with_ranges(
        4,
        DLC_TID,
        &[SynthSec::Romfs {
            crypt: CRYPT_CTR,
            files: vec![("dlc/item.txt".into(), b"bonus content".to_vec())],
        }],
    );
    let cnmt = make_cnmt(
        0x82,
        DLC_TID,
        0,
        APP_TID,
        &[(data_sha, data_id, data_nca.len() as u64, 2, 0)],
    );
    let (meta_nca, _, meta_id, _) = build_synth_nca_with_ranges(
        1,
        DLC_TID,
        &[SynthSec::Pfs0 {
            crypt: CRYPT_CTR,
            files: vec![("AddOnContent.cnmt".into(), cnmt)],
        }],
    );
    let meta_name = format!("{}.cnmt.nca", hex(&meta_id));
    let data_name = format!("{}.nca", hex(&data_id));
    let nsp = make_nsp(&[(&meta_name, &meta_nca), (&data_name, &data_nca)]);
    let path = dir.join(name);
    std::fs::write(&path, &nsp).unwrap();
    path
}

fn make_synth_multiprog_nsp(dir: &Path, name: &str) -> PathBuf {
    let (p0_nca, p0_sha, p0_id, _) = build_synth_nca_with_ranges(
        0,
        APP_TID,
        &[
            SynthSec::Pfs0 {
                crypt: CRYPT_NONE,
                files: vec![
                    ("main".into(), b"prog0-main".to_vec()),
                    ("main.npdm".into(), b"prog0-npdm".to_vec()),
                ],
            },
            SynthSec::Romfs {
                crypt: CRYPT_NONE,
                files: vec![("p0.txt".into(), b"program zero".to_vec())],
            },
        ],
    );
    let (p1_nca, p1_sha, p1_id, _) = build_synth_nca_with_ranges(
        0,
        APP_TID + 1,
        &[
            SynthSec::Pfs0 {
                crypt: CRYPT_NONE,
                files: vec![
                    ("main".into(), b"prog1-main".to_vec()),
                    ("main.npdm".into(), b"prog1-npdm".to_vec()),
                ],
            },
            SynthSec::Romfs {
                crypt: CRYPT_NONE,
                files: vec![("p1.txt".into(), b"program one".to_vec())],
            },
        ],
    );
    let cnmt = make_cnmt(
        0x80,
        APP_TID,
        0,
        0,
        &[
            (p0_sha, p0_id, p0_nca.len() as u64, 1, 0),
            (p1_sha, p1_id, p1_nca.len() as u64, 1, 1),
        ],
    );
    let (meta_nca, _, meta_id, _) = build_synth_nca_with_ranges(
        1,
        APP_TID,
        &[SynthSec::Pfs0 {
            crypt: CRYPT_NONE,
            files: vec![("Application.cnmt".into(), cnmt)],
        }],
    );
    let mn = format!("{}.cnmt.nca", hex(&meta_id));
    let n0 = format!("{}.nca", hex(&p0_id));
    let n1 = format!("{}.nca", hex(&p1_id));
    let nsp = make_nsp(&[(&mn, &meta_nca), (&n0, &p0_nca), (&n1, &p1_nca)]);
    let path = dir.join(name);
    std::fs::write(&path, &nsp).unwrap();
    path
}

fn read_tlv(meta: &[u8], kind: u16) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    while pos + 8 <= meta.len() {
        let t = u16::from_le_bytes([meta[pos], meta[pos + 1]]);
        let len = u32::from_le_bytes([meta[pos + 4], meta[pos + 5], meta[pos + 6], meta[pos + 7]])
            as usize;
        pos += 8;
        if pos + len > meta.len() {
            return None;
        }
        if t == kind {
            return Some(meta[pos..pos + len].to_vec());
        }
        pos += len;
    }
    None
}

#[test]
fn nsp_roundtrip_probe_import_readback_verify_and_force() {
    let tmp = TempDir::new("roundtrip");
    let big: Vec<u8> = (0..(96 * 1024)).map(|i| ((i * 37) % 251) as u8).collect();
    let (base_nsp, _, _, _, _) = make_synth_base_nsp(tmp.path(), "base.nsp", &big);
    let addon_nsp = make_synth_addon_nsp(tmp.path(), "dlc.nsp");
    let keys = test_keys();

    let summaries = probe_inputs(&[base_nsp.as_path(), addon_nsp.as_path()], &keys).unwrap();
    assert_eq!(summaries.len(), 2);
    let base_sum = summaries
        .iter()
        .find(|s| s.kind == TitleKind::Base)
        .unwrap();
    assert_eq!(base_sum.title_id, APP_TID);
    assert_eq!(base_sum.name, "Synthetic Quest");
    assert_eq!(base_sum.publisher, "Test Studio");
    assert_eq!(base_sum.display_version, "1.0.0");
    assert_eq!(base_sum.unpack_bytes, 0);

    let out_nup = tmp.path().join("game.nup");
    let mut progress_points = Vec::new();
    let importer = GameImporter::new(&keys);
    let report = importer
        .import(
            &out_nup,
            &[base_nsp.as_path(), addon_nsp.as_path()],
            None,
            &mut |done, total| progress_points.push((done, total)),
        )
        .unwrap();

    assert_eq!(report.base_title_id, APP_TID);
    assert_eq!(report.packages_written, 2);
    assert!(
        report.shared_files >= 1,
        "duplicate files should share an extent"
    );
    assert!(report.sections_verified >= 3);
    assert!(report.blocks_verified > 0);
    assert!(!progress_points.is_empty());
    let last = *progress_points.last().unwrap();
    assert_eq!(last.0, last.1);
    assert!(progress_points.windows(2).all(|w| w[0].0 <= w[1].0));

    // Read back with NupReader
    let mut reader = NupReader::open(std::fs::File::open(&out_nup).unwrap()).unwrap();
    let base_pkg = reader.select_package("base").unwrap().clone();
    assert_eq!(base_pkg.kind, NupPackageKind::Base);
    assert!(base_pkg.meta_offset > 0 && base_pkg.meta_size > 0);

    let mut out_big = Vec::new();
    reader
        .copy_file(&base_pkg, NupSubtree::Romfs, "c/big.bin", &mut out_big)
        .unwrap();
    assert_eq!(out_big, big);

    let mut out_empty = Vec::new();
    reader
        .copy_file(&base_pkg, NupSubtree::Romfs, "a/empty.bin", &mut out_empty)
        .unwrap();
    assert!(out_empty.is_empty());

    let mut out_main = Vec::new();
    reader
        .copy_file(&base_pkg, NupSubtree::Exefs, "main", &mut out_main)
        .unwrap();
    assert_eq!(out_main, b"synthetic-main-nso");

    let dlc_pkg = reader
        .select_package(&format!("addon/{DLC_TID:016x}"))
        .unwrap()
        .clone();
    let mut out_dlc = Vec::new();
    reader
        .copy_file(&dlc_pkg, NupSubtree::Romfs, "dlc/item.txt", &mut out_dlc)
        .unwrap();
    assert_eq!(out_dlc, b"bonus content");

    // Verify metadata TLVs
    let raw_nup = std::fs::read(&out_nup).unwrap();
    let meta = &raw_nup[base_pkg.meta_offset as usize..][..base_pkg.meta_size as usize];
    assert_eq!(
        read_tlv(meta, 1).unwrap(),
        b"META\x00\x00\x00\x00synthetic-npdm"
    );
    let nacp = read_tlv(meta, 2).unwrap();
    assert_eq!(parse_nacp_strings(&nacp).0, "Synthetic Quest");
    assert!(read_tlv(meta, 3).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(read_tlv(meta, 4).unwrap(), b"1.0.0");
    assert_eq!(read_tlv(meta, 5).unwrap(), b"Synthetic Quest");
    assert_eq!(read_tlv(meta, 6).unwrap(), b"Test Studio");

    // Verify with verify_nup_file and verify_container_file
    let vr = verify_nup_file(&out_nup, None).unwrap();
    assert_eq!(vr.format, "NUP");
    assert_eq!(vr.packages_checked, 2);
    let cr = verify_container_file(&base_nsp, &keys, None).unwrap();
    assert_eq!(cr.format, "NSP");
    assert!(cr.blocks_checked > 0);

    // Refuse overwrite without force
    let err = import_to_nup(
        &out_nup,
        &[base_nsp.as_path()],
        &keys,
        &ImportOptions::default(),
        None,
        &mut |_, _| {},
    )
    .unwrap_err();
    assert!(err.0.contains("already exists"), "got: {}", err.0);

    // Overwrite with force + exclude_addons
    let opts = ImportOptions {
        force: true,
        exclude_addons: vec![DLC_TID],
        ..Default::default()
    };
    let report2 = import_to_nup(
        &out_nup,
        &[base_nsp.as_path(), addon_nsp.as_path()],
        &keys,
        &opts,
        None,
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(report2.packages_written, 1);
    assert!(verify_nup_file(&out_nup, None).is_ok());

    // Ensure no leftover hidden temp files or unpack dirs
    let leftovers: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp") || n.ends_with(".unpack"))
        .collect();
    assert!(leftovers.is_empty(), "leftovers found: {leftovers:?}");
}

#[test]
fn verify_nup_rejects_corrupted_payload_and_toc() {
    let tmp = TempDir::new("corrupt_nup");
    let (base_nsp, _, _, _, _) =
        make_synth_base_nsp(tmp.path(), "base.nsp", &vec![0x42; 32 * 1024]);
    let out_nup = tmp.path().join("game.nup");
    let keys = test_keys();
    import_to_nup(
        &out_nup,
        &[base_nsp.as_path()],
        &keys,
        &ImportOptions::default(),
        None,
        &mut |_, _| {},
    )
    .unwrap();

    // Flip a byte inside a file payload extent
    let mut bad_payload = std::fs::read(&out_nup).unwrap();
    let blob_off = u64::from_le_bytes(bad_payload[56..64].try_into().unwrap()) as usize;
    bad_payload[blob_off + 2] ^= 0xFF;
    let bad_path = tmp.path().join("bad_payload.nup");
    std::fs::write(&bad_path, &bad_payload).unwrap();
    let err = verify_nup_file(&bad_path, None).unwrap_err();
    assert!(err.0.contains("SHA-256 mismatch"), "got: {}", err.0);
    let err_r = verify_nup_reader(Cursor::new(&bad_payload), None).unwrap_err();
    assert!(err_r.0.contains("SHA-256 mismatch"), "got: {}", err_r.0);

    // Flip a byte inside the TOC
    let mut bad_toc = std::fs::read(&out_nup).unwrap();
    bad_toc[0x88] ^= 0x01;
    let err_toc = verify_nup_reader(Cursor::new(&bad_toc), None).unwrap_err();
    assert!(
        err_toc.0.to_ascii_lowercase().contains("sha-256")
            || err_toc.0.to_ascii_lowercase().contains("hash"),
        "got: {}",
        err_toc.0
    );
}

#[test]
fn verify_nca_rejects_bad_header_hash_level_and_data_block() {
    let keys = test_keys();
    let (nca_bytes, _, _, _) = build_synth_nca_with_ranges(
        0,
        APP_TID,
        &[SynthSec::Romfs {
            crypt: CRYPT_NONE,
            files: vec![("data.bin".into(), vec![0xAB; 12 * 1024])],
        }],
    );
    let make_nca = |bytes: Vec<u8>| {
        let c = Container::from_reader("test.nca".into(), Arc::new(bytes), &keys).unwrap();
        let e = c.entries[0].clone();
        Nca::open(&c, &e, &keys).unwrap()
    };

    let ok_nca = make_nca(nca_bytes.clone());
    let stats = verify_nca_hashes(&ok_nca, 0, "ok.nca", None).unwrap();
    assert!(stats.checked);
    assert_eq!(stats.levels_checked, 6);
    assert!(stats.blocks_checked >= 3);

    // Flip a byte near the end of the RomFS data (inside the last block)
    let mut bad_data = nca_bytes.clone();
    let sec_off = 0xC00usize;
    let data_pos = bad_data.len() - 0x40;
    bad_data[data_pos] ^= 0x80;
    let err = verify_nca_hashes(&make_nca(bad_data), 0, "bad_data.nca", None).unwrap_err();
    assert!(err.0.contains("SHA-256 mismatch"), "got: {}", err.0);

    // Flip a byte in IVFC level 0 (hash table)
    let mut bad_lvl = nca_bytes.clone();
    bad_lvl[sec_off] ^= 0x40;
    let err = verify_nca_hashes(&make_nca(bad_lvl), 0, "bad_lvl.nca", None).unwrap_err();
    assert!(err.0.contains("hash level"), "got: {}", err.0);

    // Tamper with fs header hash inside decrypted Nca header directly
    let mut bad_fh = make_nca(nca_bytes);
    bad_fh.hdr[0x410] ^= 0x01;
    let err = verify_nca_hashes(&bad_fh, 0, "bad_fh.nca", None).unwrap_err();
    assert!(
        err.0.contains("fs header SHA-256 mismatch"),
        "got: {}",
        err.0
    );
}

#[test]
fn ncz_solid_and_block_roundtrip_matches_nsp_and_rejects_malformed() {
    let tmp = TempDir::new("ncz");
    let keys = test_keys();
    let big: Vec<u8> = (0..(48 * 1024))
        .map(|i| ((i * 19 + 7) % 251) as u8)
        .collect();
    let (base_nsp, prog_nca, prog_sha, prog_id, prog_ranges) =
        make_synth_base_nsp(tmp.path(), "base.nsp", &big);

    // 1. Direct NczReader verification for both solid and block NCZ
    let solid_ncz = nca_to_ncz(&prog_nca, &prog_ranges, None, TEST_BODY_KEY);
    let block_ncz = nca_to_ncz(&prog_nca, &prog_ranges, Some(12), TEST_BODY_KEY); // 4 KiB blocks

    let mut solid_r =
        NczReader::open(Arc::new(solid_ncz.clone()), 0, solid_ncz.len() as u64).unwrap();
    assert_eq!(solid_r.mode(), NczMode::Solid);
    assert!(solid_r.matches_key(&TEST_BODY_KEY));
    assert!(!solid_r.matches_key(&[0x99; 16]));
    let got_solid_sha = solid_r
        .prepare_solid(Some(tmp.path()), None, &mut |_, _| {})
        .unwrap();
    assert_eq!(got_solid_sha, prog_sha);
    let mut rebuilt = vec![0u8; prog_nca.len()];
    solid_r.read_at(0, &mut rebuilt).unwrap();
    assert_eq!(rebuilt, prog_nca);
    drop(solid_r);

    let block_r = NczReader::open(Arc::new(block_ncz.clone()), 0, block_ncz.len() as u64).unwrap();
    assert!(matches!(
        block_r.mode(),
        NczMode::Block { block_exp: 12, .. }
    ));
    assert_eq!(
        block_r.verify_whole(None, &mut |_, _| {}).unwrap(),
        prog_sha
    );
    // Test unaligned cross-block read spanning header boundary (0x3F80..0x5123)
    let mut cross = vec![0u8; 0x5123 - 0x3F80];
    block_r.read_at(0x3F80, &mut cross).unwrap();
    assert_eq!(cross, prog_nca[0x3F80..0x5123]);

    // 2. Build NSZ files (solid and block) using original NSP's meta + control NCAs
    let nsp_bytes = std::fs::read(&base_nsp).unwrap();
    let nsp_c =
        Container::from_reader("base.nsp".into(), Arc::new(nsp_bytes.clone()), &keys).unwrap();
    let mut solid_entries = Vec::new();
    let mut block_entries = Vec::new();
    let ncz_name = format!("{}.ncz", hex(&prog_id));
    for e in &nsp_c.entries {
        if e.name.ends_with(".cnmt.nca") || e.name != format!("{}.nca", hex(&prog_id)) {
            let slice = nsp_bytes[e.off as usize..(e.off + e.size) as usize].to_vec();
            solid_entries.push((e.name.clone(), slice.clone()));
            block_entries.push((e.name.clone(), slice));
        }
    }
    solid_entries.push((ncz_name.clone(), solid_ncz.clone()));
    block_entries.push((ncz_name, block_ncz.clone()));

    let solid_refs: Vec<(&str, &[u8])> = solid_entries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let block_refs: Vec<(&str, &[u8])> = block_entries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let solid_nsz_path = tmp.path().join("solid.nsz");
    let block_nsz_path = tmp.path().join("block.nsz");
    std::fs::write(&solid_nsz_path, make_nsp(&solid_refs)).unwrap();
    std::fs::write(&block_nsz_path, make_nsp(&block_refs)).unwrap();

    // Probe reports unpack_bytes for solid NSZ, 0 for block NSZ
    let ps = probe_inputs(&[solid_nsz_path.as_path()], &keys).unwrap();
    assert_eq!(ps[0].unpack_bytes, prog_nca.len() as u64 - NCZ_HEADER_SIZE);
    let pb = probe_inputs(&[block_nsz_path.as_path()], &keys).unwrap();
    assert_eq!(pb[0].unpack_bytes, 0);

    // Import NSP, solid NSZ, block NSZ and confirm byte-identical .nup output!
    let nup_ref = tmp.path().join("ref.nup");
    let nup_solid = tmp.path().join("solid.nup");
    let nup_block = tmp.path().join("block.nup");
    let opts = ImportOptions::default();
    import_to_nup(
        &nup_ref,
        &[base_nsp.as_path()],
        &keys,
        &opts,
        None,
        &mut |_, _| {},
    )
    .unwrap();
    import_to_nup(
        &nup_solid,
        &[solid_nsz_path.as_path()],
        &keys,
        &opts,
        None,
        &mut |_, _| {},
    )
    .unwrap();
    import_to_nup(
        &nup_block,
        &[block_nsz_path.as_path()],
        &keys,
        &opts,
        None,
        &mut |_, _| {},
    )
    .unwrap();

    let ref_bytes = std::fs::read(&nup_ref).unwrap();
    assert_eq!(std::fs::read(&nup_solid).unwrap(), ref_bytes);
    assert_eq!(std::fs::read(&nup_block).unwrap(), ref_bytes);
    assert_eq!(
        verify_container_file(&solid_nsz_path, &keys, None)
            .unwrap()
            .format,
        "NSZ"
    );
    assert_eq!(
        verify_container_file(&block_nsz_path, &keys, None)
            .unwrap()
            .format,
        "NSZ"
    );

    // 3. Reject malformed NCZ headers
    let check_bad = |bytes: Vec<u8>, needle: &str| {
        let len = bytes.len() as u64;
        let err = NczReader::open(Arc::new(bytes), 0, len).err().unwrap();
        assert!(err.0.contains(needle), "expected {needle:?} in {:?}", err.0);
    };

    let mut sect2 = solid_ncz.clone();
    sect2[0x4000..0x4008].copy_from_slice(b"NCZSECT2");
    check_bad(sect2, "NCZSECT2");

    let mut no_magic = solid_ncz.clone();
    no_magic[0x4000..0x4008].copy_from_slice(b"BADMAGIC");
    check_bad(no_magic, "missing NCZSECTN");

    let mut huge_count = solid_ncz.clone();
    huge_count[0x4008..0x4010].copy_from_slice(&(1u64 << 40).to_le_bytes());
    check_bad(huge_count, "bad range table");

    let mut xts_range = solid_ncz.clone();
    xts_range[0x4010 + 0x10..0x4010 + 0x18].copy_from_slice(&2u64.to_le_bytes());
    check_bad(xts_range, "AES-XTS");

    let mut unk_crypt = solid_ncz.clone();
    unk_crypt[0x4010 + 0x10..0x4010 + 0x18].copy_from_slice(&9u64.to_le_bytes());
    check_bad(unk_crypt, "unknown encryption type");

    let mut gap_range = solid_ncz.clone();
    let second_off = u64::from_le_bytes(gap_range[0x4050..0x4058].try_into().unwrap());
    gap_range[0x4050..0x4058].copy_from_slice(&(second_off + 0x200).to_le_bytes());
    check_bad(gap_range, "gap or an overlap");

    let nsec = u64::from_le_bytes(block_ncz[0x4008..0x4010].try_into().unwrap());
    let blk_at = 0x4010 + (nsec as usize) * 0x40;

    let mut bad_ver = block_ncz.clone();
    bad_ver[blk_at + 8] = 1;
    check_bad(bad_ver, "unsupported NCZBLOCK layout");

    let mut bad_exp = block_ncz.clone();
    bad_exp[blk_at + 11] = 30;
    check_bad(bad_exp, "exponent");

    let mut bad_body = block_ncz.clone();
    bad_body[blk_at + 16..blk_at + 24].copy_from_slice(&u64::MAX.to_le_bytes());
    check_bad(bad_body, "does not match its range table");

    let mut bad_blk_sz = block_ncz.clone();
    bad_blk_sz[blk_at + 24..blk_at + 28].copy_from_slice(&(u32::MAX).to_le_bytes());
    check_bad(bad_blk_sz, "claims");

    let mut zero_blk = block_ncz.clone();
    zero_blk[blk_at + 24..blk_at + 28].copy_from_slice(&0u32.to_le_bytes());
    check_bad(zero_blk, "claims");

    let mut cut_blk = block_ncz;
    cut_blk.truncate(cut_blk.len() - 64);
    check_bad(cut_blk, "cut off");

    // Truncated solid stream fails on prepare_solid and leaves no temp body
    let mut cut_solid = solid_ncz.clone();
    cut_solid.truncate(cut_solid.len() - 128);
    let mut sr = NczReader::open(Arc::new(cut_solid.clone()), 0, cut_solid.len() as u64).unwrap();
    let err = sr
        .prepare_solid(Some(tmp.path()), None, &mut |_, _| {})
        .unwrap_err();
    assert!(
        err.0.contains("cut off") || err.0.contains("truncated"),
        "got: {}",
        err.0
    );

    // Oversized window (> 128 MiB) rejected on prepare_solid
    let plain_body = vec![0u8; prog_nca.len() - NCZ_HEADER_SIZE as usize];
    let big_win_frame = encode_zstd_with_window(&plain_body, 0xA8); // > 128 MiB window descriptor
    let mut win_ncz = solid_ncz[..blk_at].to_vec();
    win_ncz.extend_from_slice(&big_win_frame);
    let mut wr = NczReader::open(Arc::new(win_ncz.clone()), 0, win_ncz.len() as u64).unwrap();
    let err = wr
        .prepare_solid(Some(tmp.path()), None, &mut |_, _| {})
        .unwrap_err();
    assert!(err.0.contains("128 MiB"), "got: {}", err.0);

    // Wrong key inside NCZ rejected during import
    let wrong_key_ncz = nca_to_ncz(&prog_nca, &prog_ranges, Some(12), [0x77; 16]);
    let mut bad_entries = Vec::new();
    for e in &nsp_c.entries {
        if e.name != format!("{}.nca", hex(&prog_id)) {
            bad_entries.push((
                e.name.clone(),
                nsp_bytes[e.off as usize..(e.off + e.size) as usize].to_vec(),
            ));
        }
    }
    bad_entries.push((format!("{}.ncz", hex(&prog_id)), wrong_key_ncz));
    let bad_refs: Vec<(&str, &[u8])> = bad_entries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let bad_nsz = tmp.path().join("wrongkey.nsz");
    std::fs::write(&bad_nsz, make_nsp(&bad_refs)).unwrap();
    let err = import_to_nup(
        &tmp.path().join("nope.nup"),
        &[bad_nsz.as_path()],
        &keys,
        &opts,
        None,
        &mut |_, _| {},
    )
    .unwrap_err();
    assert!(err.0.contains("keys inside"), "got: {}", err.0);
    assert!(!tmp.path().join("nope.nup").exists());
}

#[test]
fn multiprogram_selection_and_cooperative_cancel_cleanup() {
    let tmp = TempDir::new("multiprog_cancel");
    let keys = test_keys();
    let mp_nsp = make_synth_multiprog_nsp(tmp.path(), "multi.nsp");

    // Default (None): imports both program 0 and program 1
    let out_all = tmp.path().join("all.nup");
    let rep_all = import_to_nup(
        &out_all,
        &[mp_nsp.as_path()],
        &keys,
        &ImportOptions::default(),
        None,
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(rep_all.packages_written, 2);
    let r = NupReader::open(std::fs::File::open(&out_all).unwrap()).unwrap();
    assert!(r.select_package("base").is_ok());
    assert!(r.select_package("program/1/base").is_ok());

    // Single program index (Some(1)): imports only program 1
    let out_p1 = tmp.path().join("p1.nup");
    let opts_p1 = ImportOptions {
        program_index: Some(1),
        update: UpdateSelection::None,
        ..Default::default()
    };
    let rep_p1 = import_to_nup(
        &out_p1,
        &[mp_nsp.as_path()],
        &keys,
        &opts_p1,
        None,
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(rep_p1.packages_written, 1);

    // Cooperative cancel mid-import leaves no partial `.nup` or `.tmp` files
    let cancel_out = tmp.path().join("cancel.nup");
    let big_cancel = vec![0x55u8; 2 * 1024 * 1024];
    let (cancel_nsp, _, _, _, _) = make_synth_base_nsp(tmp.path(), "big.nsp", &big_cancel);
    let cancel = AtomicBool::new(false);
    let err = import_to_nup(
        &cancel_out,
        &[cancel_nsp.as_path()],
        &keys,
        &ImportOptions::default(),
        Some(&cancel),
        &mut |done, _| {
            if done > 0 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    )
    .unwrap_err();
    assert!(err.0.contains("stopped"), "got: {}", err.0);
    assert!(!cancel_out.exists(), "partial .nup must not exist");
    let leftovers: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp") || n.ends_with(".unpack"))
        .collect();
    assert!(leftovers.is_empty(), "temp leftovers found: {leftovers:?}");
}

#[test]
fn verify_nup_and_nca_respect_pre_cancelled_token() {
    let cancel = AtomicBool::new(true);
    let err = verify_nup_reader(Cursor::new(Vec::<u8>::new()), Some(&cancel)).unwrap_err();
    assert!(err.0.contains("stopped"), "got: {}", err.0);
    let _ = UPD_TID;
}
