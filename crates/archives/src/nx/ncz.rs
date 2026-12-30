// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//
// Streaming NCZ decoder (solid Zstd stream and block Zstd frames) for NSZ and XCZ containers.
// Layout follows the public NCZ format specification (0x4000 raw NCA header, "NCZSECTN" range
// table, optional "NCZBLOCK" frame table, or a single solid Zstd stream). Implements `ReadAt` so
// `Nca::open` reads and verifies compressed NCAs without expanding block dumps to disk.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use super::container::{Container, Entry};
use super::crypto::{Aes128Key, ctr_apply};
use super::read_at::{ReadAt, u32le, u64le};
use super::{NxError, Result};
use crate::zstd_dec::ZstdDecoder;

/// Raw uncompressed NCA header prefix preserved verbatim at the start of every NCZ.
pub const NCZ_HEADER_SIZE: u64 = 0x4000;

/// Maximum number of `NCZSECTN` entries accepted (prevents OOM on crafted headers).
pub const NCZ_MAX_RANGES: usize = 0x10000;

/// Maximum number of `NCZBLOCK` entries accepted (caps table RAM to ~48 MiB).
pub const NCZ_MAX_BLOCKS: u32 = 1 << 22;

/// Maximum Zstandard window exponent allowed for solid NCZ streams (2^27 = 128 MiB).
pub const NCZ_MAX_WINDOW_LOG: i32 = 27;

/// Minimum and maximum `NCZBLOCK` block size exponents (512 B to 16 MiB).
const BLOCK_EXP_MIN: u8 = 9;
const BLOCK_EXP_MAX: u8 = 24;

/// Maximum decompressed block bytes kept in memory per `NczReader` (16 MiB).
const BLOCK_CACHE_BYTES: usize = 16 << 20;

/// Streaming buffer sizes for solid decompression and whole-stream verification.
const STREAM_IN_BUF: usize = 1 << 20;
const STREAM_OUT_BUF: usize = 4 << 20;

const SECTION_MAGIC: &[u8; 8] = b"NCZSECTN";
const SECTION_MAGIC_V2: &[u8; 8] = b"NCZSECT2";
const BLOCK_MAGIC: &[u8; 8] = b"NCZBLOCK";
const SECTION_REC_SIZE: u64 = 0x40;
const BLOCK_HDR_SIZE: u64 = 0x18;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Compression layout of an NCZ stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NczMode {
    /// Single solid Zstandard stream covering `[0x4000, nca_size)`.
    Solid,
    /// Random-access `NCZBLOCK` frames (raw when `stored == block_len`).
    Block { block_exp: u8, block_count: u32 },
}

/// Public summary of a parsed `NCZSECTN` entry (never exposes AES keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NczSectionRange {
    pub offset: u64,
    pub size: u64,
    pub crypto_type: u32,
    pub has_key: bool,
}

#[derive(Clone, Copy)]
struct RangeEntry {
    off: u64,
    end: u64,
    crypt: u32,
    key_idx: Option<usize>,
    ctr_hi: [u8; 8],
}

struct BlockTable {
    block_exp: u8,
    block_offsets: Vec<u64>,
    block_stored: Vec<u32>,
}

impl BlockTable {
    fn block_len(&self, index: u32, body_size: u64) -> u64 {
        let start = u64::from(index) << self.block_exp;
        let max_len = 1u64 << self.block_exp;
        max_len.min(body_size.saturating_sub(start))
    }
}

struct SolidBody {
    // Dropped before `path` is unlinked so Windows releases the handle first.
    file: Option<File>,
    path: PathBuf,
    len: u64,
}

impl SolidBody {
    fn create(dir: &Path, len: u64) -> Result<(Self, File)> {
        std::fs::create_dir_all(dir)
            .map_err(|e| NxError(format!("cannot create temp dir {}: {e}", dir.display())))?;
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = dir.join(format!("ncz-{pid}-{seq}.body.tmp"));
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| NxError(format!("cannot create temp file {}: {e}", path.display())))?;
        let read_handle = file
            .try_clone()
            .map_err(|e| NxError(format!("cannot clone temp file {}: {e}", path.display())))?;
        Ok((
            Self {
                file: Some(read_handle),
                path,
                len,
            },
            file,
        ))
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Err(io::Error::other("solid NCZ temp body is closed"));
        };
        if off
            .checked_add(buf.len() as u64)
            .is_none_or(|e| e > self.len)
        {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!(
                    "read past solid NCZ body ({off:#x} + {} > {:#x})",
                    buf.len(),
                    self.len
                ),
            ));
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::read_exact_at(file, buf, off)
        }
        #[cfg(windows)]
        {
            let mut done = 0;
            while done < buf.len() {
                let n = std::os::windows::fs::FileExt::seek_read(
                    file,
                    &mut buf[done..],
                    off + done as u64,
                )?;
                if n == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        format!("short read from solid NCZ body at {off:#x}"),
                    ));
                }
                done += n;
            }
            Ok(())
        }
    }
}

impl Drop for SolidBody {
    fn drop(&mut self) {
        self.file.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Default)]
struct BlockCache {
    items: Vec<(u32, Arc<Vec<u8>>, u64)>,
    held: usize,
    clock: u64,
}

impl BlockCache {
    fn get(&mut self, idx: u32) -> Option<Arc<Vec<u8>>> {
        self.clock += 1;
        let stamp = self.clock;
        self.items.iter_mut().find(|x| x.0 == idx).map(|x| {
            x.2 = stamp;
            x.1.clone()
        })
    }

    fn put(&mut self, idx: u32, data: Arc<Vec<u8>>) {
        let len = Vec::len(&data);
        if len > BLOCK_CACHE_BYTES / 4 || self.items.iter().any(|x| x.0 == idx) {
            return;
        }
        while self.held.saturating_add(len) > BLOCK_CACHE_BYTES && !self.items.is_empty() {
            let old = (0..self.items.len())
                .min_by_key(|&i| self.items[i].2)
                .unwrap();
            self.held -= Vec::len(&self.items.swap_remove(old).1);
        }
        self.clock += 1;
        self.held += len;
        self.items.push((idx, data, self.clock));
    }
}

/// Streaming reader for an NCZ entry inside an NSZ or XCZ container.
///
/// For `NCZBLOCK` entries, implements random-access `ReadAt` directly over the compressed container
/// with a bounded 16 MiB LRU plaintext block cache. For solid streams, call [`prepare_solid`]
/// first to stream-decompress into a RAII-managed temporary file.
pub struct NczReader {
    label: String,
    source: Arc<dyn ReadAt>,
    base_off: u64,
    comp_size: u64,
    header: Box<[u8; NCZ_HEADER_SIZE as usize]>,
    ranges: Vec<RangeEntry>,
    keys: Vec<[u8; 16]>,
    ciphers: Vec<Aes128Key>,
    nca_size: u64,
    data_off: u64,
    blocks: Option<BlockTable>,
    solid: Option<SolidBody>,
    cache: Mutex<BlockCache>,
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(NxError("the import was stopped".into()));
    }
    Ok(())
}

fn is_window_error(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    lower.contains("frame requires too much memory") || lower.contains("window")
}

fn ctr_xor_range(cipher: &Aes128Key, high: [u8; 8], nca_off: u64, mut buf: &mut [u8]) {
    let mut ctr = u128::from(u64::from_be_bytes(high)) << 64 | u128::from(nca_off >> 4);
    let inside = (nca_off & 15) as usize;
    if inside != 0 {
        let mut ks = ctr.to_be_bytes();
        cipher.encrypt_block_in_place(&mut ks);
        let take = (16 - inside).min(buf.len());
        for (b, k) in buf[..take].iter_mut().zip(&ks[inside..inside + take]) {
            *b ^= k;
        }
        buf = &mut buf[take..];
        ctr = ctr.wrapping_add(1);
    }
    if !buf.is_empty() {
        ctr_apply(cipher, ctr.to_be_bytes(), buf);
    }
}

fn encrypt_in_place(
    ranges: &[RangeEntry],
    ciphers: &[Aes128Key],
    mut off: u64,
    mut buf: &mut [u8],
) {
    if buf.is_empty() {
        return;
    }
    let start_idx = ranges.partition_point(|r| r.end <= off);
    for r in &ranges[start_idx..] {
        if r.off > off {
            let skip = (r.off - off).min(buf.len() as u64) as usize;
            buf = &mut buf[skip..];
            off += skip as u64;
            if buf.is_empty() {
                return;
            }
        }
        let take = (r.end - off).min(buf.len() as u64) as usize;
        let (part, rest) = buf.split_at_mut(take);
        if matches!(r.crypt, 3 | 4) {
            if let Some(idx) = r.key_idx {
                ctr_xor_range(&ciphers[idx], r.ctr_hi, off, part);
            }
        }
        buf = rest;
        off += take as u64;
        if buf.is_empty() {
            return;
        }
    }
}

struct ParsedRanges {
    ranges: Vec<RangeEntry>,
    keys: Vec<[u8; 16]>,
    ciphers: Vec<Aes128Key>,
    nca_size: u64,
}

fn parse_ranges(label: &str, raw: &[u8]) -> Result<ParsedRanges> {
    let count = raw.len() / SECTION_REC_SIZE as usize;
    let mut ranges = Vec::with_capacity(count.saturating_add(1));
    let mut keys: Vec<[u8; 16]> = Vec::new();
    let mut ciphers: Vec<Aes128Key> = Vec::new();
    let mut prev_end: Option<u64> = None;

    for chunk in raw.chunks_exact(SECTION_REC_SIZE as usize) {
        let off = u64le(chunk, 0);
        let size = u64le(chunk, 8);
        let crypt = u64le(chunk, 0x10);
        match crypt {
            1 | 3..=6 => {}
            2 => {
                return Err(NxError(format!(
                    "{label}: AES-XTS range in NCZ is not supported"
                )));
            }
            _ => {
                return Err(NxError(format!(
                    "{label}: unknown encryption type {crypt} in NCZ range table"
                )));
            }
        }
        if size == 0 {
            continue;
        }
        let stop = off
            .checked_add(size)
            .ok_or_else(|| NxError(format!("{label}: bad range table (offset overflow)")))?;
        if prev_end.is_none() && off > NCZ_HEADER_SIZE {
            // Bytes between 0x4000 and the first encrypted range are stored plaintext.
            ranges.push(RangeEntry {
                off: NCZ_HEADER_SIZE,
                end: off,
                crypt: 1,
                key_idx: None,
                ctr_hi: [0; 8],
            });
        }
        if prev_end.is_some_and(|e| e != off) {
            return Err(NxError(format!(
                "{label}: NCZ range table has a gap or an overlap at {off:#x}"
            )));
        }
        let key_idx = if matches!(crypt, 3 | 4) {
            let raw_key: [u8; 16] = chunk[0x20..0x30].try_into().unwrap();
            if let Some(pos) = keys.iter().position(|k| *k == raw_key) {
                Some(pos)
            } else {
                let pos = keys.len();
                keys.push(raw_key);
                ciphers.push(Aes128Key::new(&raw_key));
                Some(pos)
            }
        } else {
            None
        };
        let ctr_hi: [u8; 8] = chunk[0x30..0x38].try_into().unwrap();
        ranges.push(RangeEntry {
            off,
            end: stop,
            crypt: crypt as u32,
            key_idx,
            ctr_hi,
        });
        prev_end = Some(stop);
    }

    let Some(nca_size) = prev_end.filter(|&end| end > NCZ_HEADER_SIZE) else {
        return Err(NxError(format!("{label}: NCZ has no body past 0x4000")));
    };
    Ok(ParsedRanges {
        ranges,
        keys,
        ciphers,
        nca_size,
    })
}

impl NczReader {
    /// Opens an NCZ entry from a container, validating its `NCZSECTN` and optional `NCZBLOCK` headers.
    pub fn open_entry(container: &Container, entry: &Entry) -> Result<Self> {
        let label = format!("{}: {}", container.leaf(), entry.name);
        Self::open_labeled(label, container.file.clone(), entry.off, entry.size)
    }

    /// Opens an NCZ stored at `[off, off + size)` inside `source`.
    pub fn open(source: Arc<dyn ReadAt>, off: u64, size: u64) -> Result<Self> {
        Self::open_labeled("ncz".to_string(), source, off, size)
    }

    fn open_labeled(
        label: String,
        source: Arc<dyn ReadAt>,
        base_off: u64,
        comp_size: u64,
    ) -> Result<Self> {
        let src_len = source.len();
        if base_off.checked_add(comp_size).is_none_or(|e| e > src_len) {
            return Err(NxError(format!(
                "{label}: lies outside its file ({base_off} + {comp_size} > {src_len} bytes): the file is cut off"
            )));
        }
        if comp_size < NCZ_HEADER_SIZE + 16 {
            return Err(NxError(format!(
                "{label}: not a compressed NCA (too small)"
            )));
        }

        let mut header = Box::new([0u8; NCZ_HEADER_SIZE as usize]);
        source
            .read_at(base_off, &mut header[..])
            .map_err(|e| NxError(format!("{label}: {e}")))?;

        let mut sh = [0u8; 16];
        source
            .read_at(base_off + NCZ_HEADER_SIZE, &mut sh)
            .map_err(|e| NxError(format!("{label}: {e}")))?;
        if &sh[..8] == SECTION_MAGIC_V2 {
            return Err(NxError(format!(
                "{label}: NCZSECT2 (NXPress) is not supported"
            )));
        }
        if &sh[..8] != SECTION_MAGIC {
            return Err(NxError(format!(
                "{label}: not a compressed NCA (missing NCZSECTN)"
            )));
        }
        let sec_count_u64 = u64le(&sh, 8);
        let after_sh = NCZ_HEADER_SIZE + 16;
        let max_fit = (comp_size - after_sh) / SECTION_REC_SIZE;
        if sec_count_u64 == 0 || sec_count_u64 > NCZ_MAX_RANGES as u64 || sec_count_u64 > max_fit {
            return Err(NxError(format!("{label}: bad range table")));
        }
        let tab_bytes = sec_count_u64
            .checked_mul(SECTION_REC_SIZE)
            .ok_or_else(|| NxError(format!("{label}: bad range table")))?;
        let mut raw_tab = vec![0u8; tab_bytes as usize];
        source
            .read_at(base_off + after_sh, &mut raw_tab)
            .map_err(|e| NxError(format!("{label}: {e}")))?;

        let ParsedRanges {
            ranges,
            keys,
            ciphers,
            nca_size,
        } = parse_ranges(&label, &raw_tab)?;
        let body_size = nca_size - NCZ_HEADER_SIZE;
        let mut data_off = after_sh + tab_bytes;

        if data_off >= comp_size {
            return Err(NxError(format!("{label}: NCZ has no compressed data")));
        }

        // Peek up to 0x18 bytes to check for optional NCZBLOCK header.
        let avail = comp_size - data_off;
        let mut blk_hdr = [0u8; BLOCK_HDR_SIZE as usize];
        let peek = (avail.min(BLOCK_HDR_SIZE)) as usize;
        source
            .read_at(base_off + data_off, &mut blk_hdr[..peek])
            .map_err(|e| NxError(format!("{label}: {e}")))?;

        let blocks = if peek >= 8 && &blk_hdr[..8] == BLOCK_MAGIC {
            if avail < BLOCK_HDR_SIZE {
                return Err(NxError(format!("{label}: NCZ block table is cut off")));
            }
            let version = blk_hdr[8];
            let kind = blk_hdr[9];
            let exp = blk_hdr[11];
            let count = u32le(&blk_hdr, 12);
            let claimed_body = u64le(&blk_hdr, 16);
            if version != 2 || kind != 1 {
                return Err(NxError(format!(
                    "{label}: unsupported NCZBLOCK layout (version {version}, type {kind})"
                )));
            }
            if !(BLOCK_EXP_MIN..=BLOCK_EXP_MAX).contains(&exp) {
                return Err(NxError(format!(
                    "{label}: unsupported NCZBLOCK block size exponent {exp}"
                )));
            }
            let block_size = 1u64 << exp;
            let expected_count =
                (body_size >> exp) + u64::from((body_size & (block_size - 1)) != 0);
            if claimed_body != body_size || u64::from(count) != expected_count {
                return Err(NxError(format!(
                    "{label}: NCZ block table does not match its range table"
                )));
            }
            if count > NCZ_MAX_BLOCKS {
                return Err(NxError(format!(
                    "{label}: NCZ block count {count} exceeds maximum {NCZ_MAX_BLOCKS}"
                )));
            }
            let sizes_len = u64::from(count)
                .checked_mul(4)
                .ok_or_else(|| NxError(format!("{label}: bad NCZ block table size")))?;
            let first_block_off = data_off
                .checked_add(BLOCK_HDR_SIZE)
                .and_then(|v| v.checked_add(sizes_len))
                .filter(|&v| v <= comp_size)
                .ok_or_else(|| NxError(format!("{label}: NCZ block table is cut off")))?;

            let mut raw_sizes = vec![0u8; sizes_len as usize];
            source
                .read_at(base_off + data_off + BLOCK_HDR_SIZE, &mut raw_sizes)
                .map_err(|e| NxError(format!("{label}: {e}")))?;

            let mut block_offsets = Vec::with_capacity(count as usize);
            let mut block_stored = Vec::with_capacity(count as usize);
            let mut cur = first_block_off;
            for i in 0..count {
                let stored = u32le(&raw_sizes, (i as usize) * 4);
                let start = u64::from(i) << exp;
                let logical_len = block_size.min(body_size.saturating_sub(start));
                if stored == 0 || u64::from(stored) > logical_len {
                    return Err(NxError(format!(
                        "{label}: block {i} claims {stored} bytes (expected 1..={logical_len})"
                    )));
                }
                block_offsets.push(cur);
                block_stored.push(stored);
                cur = cur
                    .checked_add(u64::from(stored))
                    .ok_or_else(|| NxError(format!("{label}: block offset overflow")))?;
            }
            if cur > comp_size {
                return Err(NxError(format!(
                    "{label}: NCZ is cut off (needs {cur} bytes, has {comp_size})"
                )));
            }
            data_off = first_block_off;
            Some(BlockTable {
                block_exp: exp,
                block_offsets,
                block_stored,
            })
        } else {
            None
        };

        Ok(Self {
            label,
            source,
            base_off,
            comp_size,
            header,
            ranges,
            keys,
            ciphers,
            nca_size,
            data_off,
            blocks,
            solid: None,
            cache: Mutex::new(BlockCache::default()),
        })
    }

    pub fn mode(&self) -> NczMode {
        match &self.blocks {
            None => NczMode::Solid,
            Some(bt) => NczMode::Block {
                block_exp: bt.block_exp,
                block_count: bt.block_offsets.len() as u32,
            },
        }
    }

    pub fn is_solid(&self) -> bool {
        self.blocks.is_none()
    }

    pub fn nca_size(&self) -> u64 {
        self.nca_size
    }

    pub fn body_size(&self) -> u64 {
        self.nca_size - NCZ_HEADER_SIZE
    }

    pub fn sections(&self) -> Vec<NczSectionRange> {
        self.ranges
            .iter()
            .map(|r| NczSectionRange {
                offset: r.off,
                size: r.end - r.off,
                crypto_type: r.crypt,
                has_key: r.key_idx.is_some(),
            })
            .collect()
    }

    /// Returns a `ReadAt` view exposing the raw `0x4000`-byte header prefix while reporting
    /// `nca_size` as its logical length (for header/key validation before solid unpacking).
    pub(crate) fn header_view(&self) -> Arc<dyn ReadAt> {
        struct HeaderView {
            bytes: Box<[u8; NCZ_HEADER_SIZE as usize]>,
            logical_len: u64,
        }
        impl ReadAt for HeaderView {
            fn len(&self) -> u64 {
                self.logical_len
            }
            fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
                self.bytes.as_slice().read_at(off, buf)
            }
        }
        Arc::new(HeaderView {
            bytes: self.header.clone(),
            logical_len: self.nca_size,
        })
    }

    /// True when every encrypted range in the NCZ carries `key`.
    pub fn matches_key(&self, key: &[u8; 16]) -> bool {
        self.keys.iter().all(|k| k == key)
    }

    /// True when every encrypted range in the NCZ carries the same key resolved for `nca`.
    pub(crate) fn matches_key_of(&self, nca: &super::nca::Nca) -> bool {
        self.keys.iter().all(|k| nca.matches_key(k))
    }

    /// Streams and decompresses a solid NCZ into a temporary file under `tmp_dir` (or OS temp dir),
    /// re-encrypting CTR ranges along the way and returning the SHA-256 of the full rebuilt NCA.
    pub fn prepare_solid(
        &mut self,
        tmp_dir: Option<&Path>,
        cancel: Option<&AtomicBool>,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<[u8; 32]> {
        if !self.is_solid() {
            return Err(NxError(format!(
                "{}: prepare_solid called on a block NCZ",
                self.label
            )));
        }
        let body_size = self.body_size();
        let default_dir;
        let dir = match tmp_dir {
            Some(d) => d,
            None => {
                default_dir = std::env::temp_dir();
                &default_dir
            }
        };
        let (solid_body, mut writer) = SolidBody::create(dir, body_size)?;
        let mut decoder = ZstdDecoder::new(Some(NCZ_MAX_WINDOW_LOG))
            .map_err(|e| NxError(format!("{}: {e}", self.label)))?;

        let mut in_buf = vec![0u8; STREAM_IN_BUF];
        let mut out_buf = vec![0u8; STREAM_OUT_BUF];
        let mut hasher = Sha256::new();
        hasher.update(&self.header[..]);

        let mut src_pos = self.data_off;
        let src_end = self.comp_size;
        let mut in_pos = 0usize;
        let mut in_len = 0usize;
        let mut body_done = 0u64;
        let mut last_ret = 1usize;

        while body_done < body_size || last_ret != 0 {
            check_cancelled(cancel)?;
            if in_pos == in_len && src_pos < src_end {
                let take = (src_end - src_pos).min(in_buf.len() as u64) as usize;
                self.source
                    .read_at(self.base_off + src_pos, &mut in_buf[..take])
                    .map_err(|e| NxError(format!("{}: {e}", self.label)))?;
                src_pos += take as u64;
                in_pos = 0;
                in_len = take;
            }
            let remaining = body_size - body_done;
            let dst_cap = if remaining > 0 {
                remaining.min(out_buf.len() as u64) as usize
            } else {
                1
            };
            let (consumed, produced, ret) = decoder
                .decompress_chunk(&in_buf[in_pos..in_len], &mut out_buf[..dst_cap])
                .map_err(|e| {
                    let msg = e.to_string();
                    if is_window_error(&msg) {
                        NxError(format!(
                            "{}: solid Zstd stream uses a window larger than 128 MiB",
                            self.label
                        ))
                    } else {
                        NxError(format!("{}: {msg}", self.label))
                    }
                })?;
            in_pos += consumed;
            last_ret = ret;

            if remaining == 0 && produced > 0 {
                return Err(NxError(format!(
                    "{}: decompressed solid stream exceeds expected body size {body_size}",
                    self.label
                )));
            }
            if produced > 0 {
                let chunk = &mut out_buf[..produced];
                encrypt_in_place(
                    &self.ranges,
                    &self.ciphers,
                    NCZ_HEADER_SIZE + body_done,
                    chunk,
                );
                writer
                    .write_all(chunk)
                    .map_err(|e| NxError(format!("{}: temp write failed: {e}", self.label)))?;
                hasher.update(&*chunk);
                body_done += produced as u64;
                progress(body_done, body_size);
            }
            if consumed == 0 && produced == 0 {
                if src_pos >= src_end {
                    return Err(NxError(format!(
                        "{}: solid NCZ stream is cut off ({body_done} of {body_size} bytes)",
                        self.label
                    )));
                }
                return Err(NxError(format!(
                    "{}: Zstd decoder made no progress",
                    self.label
                )));
            }
        }
        writer
            .flush()
            .map_err(|e| NxError(format!("{}: temp flush failed: {e}", self.label)))?;
        drop(writer);

        if body_done != body_size {
            return Err(NxError(format!(
                "{}: solid NCZ stream is cut off ({body_done} of {body_size} bytes)",
                self.label
            )));
        }
        if in_pos < in_len || src_pos < src_end {
            return Err(NxError(format!(
                "{}: unexpected trailing bytes after solid Zstd stream",
                self.label
            )));
        }
        self.solid = Some(solid_body);
        Ok(hasher.finalize().into())
    }

    fn decode_block_plain(&self, bt: &BlockTable, index: u32) -> Result<Arc<Vec<u8>>> {
        if let Some(hit) = self
            .cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(index)
        {
            return Ok(hit);
        }
        let body_size = self.body_size();
        let logical_len = bt.block_len(index, body_size) as usize;
        let stored_len = bt.block_stored[index as usize] as usize;
        let off = self.base_off + bt.block_offsets[index as usize];

        let mut plain = vec![0u8; logical_len];
        if stored_len == logical_len {
            self.source
                .read_at(off, &mut plain)
                .map_err(|e| NxError(format!("{}: block {index}: {e}", self.label)))?;
        } else {
            let mut comp = vec![0u8; stored_len];
            self.source
                .read_at(off, &mut comp)
                .map_err(|e| NxError(format!("{}: block {index}: {e}", self.label)))?;
            let mut decoder = ZstdDecoder::new(Some(NCZ_MAX_WINDOW_LOG))
                .map_err(|e| NxError(format!("{}: block {index}: {e}", self.label)))?;
            let mut src_pos = 0usize;
            let mut dst_pos = 0usize;
            let mut last_ret = 1usize;
            while dst_pos < logical_len || last_ret != 0 {
                let mut probe = [0u8; 1];
                let dst = if dst_pos < logical_len {
                    &mut plain[dst_pos..]
                } else {
                    &mut probe[..]
                };
                let (consumed, produced, ret) = decoder
                    .decompress_chunk(&comp[src_pos..], dst)
                    .map_err(|e| NxError(format!("{}: block {index}: {e}", self.label)))?;
                src_pos += consumed;
                last_ret = ret;
                if dst_pos == logical_len && produced > 0 {
                    return Err(NxError(format!(
                        "{}: block {index} claims more bytes than {logical_len}",
                        self.label
                    )));
                }
                dst_pos += produced;
                if consumed == 0 && produced == 0 {
                    return Err(NxError(format!(
                        "{}: block {index} is truncated or corrupt ({dst_pos} of {logical_len} bytes)",
                        self.label
                    )));
                }
            }
            if dst_pos != logical_len {
                return Err(NxError(format!(
                    "{}: block {index} decoded to {dst_pos} bytes, expected {logical_len}",
                    self.label
                )));
            }
            if src_pos < comp.len() {
                return Err(NxError(format!(
                    "{}: block {index} has {} unexpected trailing bytes after Zstd frame",
                    self.label,
                    comp.len() - src_pos
                )));
            }
        }
        let arc = Arc::new(plain);
        self.cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .put(index, arc.clone());
        Ok(arc)
    }

    /// Streams and re-encrypts the entire rebuilt NCA, returning its SHA-256 digest.
    ///
    /// For `NCZBLOCK` entries, decompresses and validates every block once. For solid entries,
    /// hashes the already-prepared temp body.
    pub fn verify_whole(
        &self,
        cancel: Option<&AtomicBool>,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<[u8; 32]> {
        let body_size = self.body_size();
        let mut hasher = Sha256::new();
        hasher.update(&self.header[..]);
        if let Some(bt) = &self.blocks {
            let mut done = 0u64;
            let mut scratch = Vec::new();
            for i in 0..bt.block_offsets.len() as u32 {
                check_cancelled(cancel)?;
                let plain = self.decode_block_plain(bt, i)?;
                scratch.clear();
                scratch.extend_from_slice(&plain);
                encrypt_in_place(
                    &self.ranges,
                    &self.ciphers,
                    NCZ_HEADER_SIZE + done,
                    &mut scratch,
                );
                hasher.update(&scratch);
                done += scratch.len() as u64;
                progress(done, body_size);
            }
            Ok(hasher.finalize().into())
        } else if let Some(solid) = &self.solid {
            let mut buf = vec![0u8; STREAM_IN_BUF];
            let mut done = 0u64;
            while done < body_size {
                check_cancelled(cancel)?;
                let take = (body_size - done).min(buf.len() as u64) as usize;
                solid
                    .read_at(done, &mut buf[..take])
                    .map_err(|e| NxError(format!("{}: {e}", self.label)))?;
                hasher.update(&buf[..take]);
                done += take as u64;
                progress(done, body_size);
            }
            Ok(hasher.finalize().into())
        } else {
            Err(NxError(format!(
                "{}: solid NCZ must be prepared before reading",
                self.label
            )))
        }
    }
}

impl ReadAt for NczReader {
    fn len(&self) -> u64 {
        self.nca_size
    }

    fn read_at(&self, mut off: u64, mut buf: &mut [u8]) -> io::Result<()> {
        if off
            .checked_add(buf.len() as u64)
            .is_none_or(|e| e > self.nca_size)
        {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!(
                    "{}: read of {} bytes at {off:#x} past end ({:#x})",
                    self.label,
                    buf.len(),
                    self.nca_size
                ),
            ));
        }
        if buf.is_empty() {
            return Ok(());
        }
        if off < NCZ_HEADER_SIZE {
            let take = ((NCZ_HEADER_SIZE - off) as usize).min(buf.len());
            buf[..take].copy_from_slice(&self.header[off as usize..off as usize + take]);
            buf = &mut buf[take..];
            off += take as u64;
            if buf.is_empty() {
                return Ok(());
            }
        }
        if let Some(bt) = &self.blocks {
            let body_size = self.body_size();
            let block_size = 1u64 << bt.block_exp;
            let mask = block_size - 1;
            while !buf.is_empty() {
                let body_pos = off - NCZ_HEADER_SIZE;
                let idx = (body_pos >> bt.block_exp) as u32;
                let in_blk = (body_pos & mask) as usize;
                let blk_len = bt.block_len(idx, body_size) as usize;
                let take = (blk_len - in_blk).min(buf.len());
                let plain = self
                    .decode_block_plain(bt, idx)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.0))?;
                let (part, rest) = buf.split_at_mut(take);
                part.copy_from_slice(&plain[in_blk..in_blk + take]);
                encrypt_in_place(&self.ranges, &self.ciphers, off, part);
                buf = rest;
                off += take as u64;
            }
            Ok(())
        } else if let Some(solid) = &self.solid {
            solid.read_at(off - NCZ_HEADER_SIZE, buf)
        } else {
            Err(io::Error::other(format!(
                "{}: solid NCZ must be prepared before reading",
                self.label
            )))
        }
    }
}
