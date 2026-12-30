// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//
// Pure-Rust streaming `.nup` importer for NSP, XCI, NSZ, and XCZ containers.
// Writes SPEC 1.0-draft `.nup` archives (raw codec 0 extents, deduplicated by SHA-256, with
// SPEC §5 TLV metadata blocks) atomically via a RAII-guarded `.tmp` file so errors or
// cooperative cancellations never leave partial `.nup` or leftover temporary files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use super::container::{Container, Entry, Kind};
use super::direct::romfs_files;
use super::keys::Keys;
use super::nca::{CRYPT_BKTR, FS_PFS0, FS_ROMFS, Nca};
use super::ncz::NczReader;
use super::read_at::u64le;
use super::titles::{TitleDetail, TitleKind, open_control_nca, titles_detailed};
use super::verify::{verify_entry_sha256, verify_nca_hashes, verify_sha_against_name_and_cnmt};
use super::{NxError, Result};
use crate::nup::{
    NUP_DIR_RECORD_SIZE, NUP_FILE_RECORD_SIZE, NUP_MAGIC, NUP_NONE, NUP_PACKAGE_RECORD_SIZE,
    NUP_SUPERBLOCK_SIZE, NUP_TOC_HEADER_SIZE, NupPackageKind, TOC_MAGIC,
};

/// Chunk size used for streaming file payloads and progress callbacks (1 MiB).
const STREAM_CHUNK_SIZE: usize = 1 << 20;

/// Metadata TLV record types (SPEC §5).
const TLV_NPDM: u16 = 1;
const TLV_NACP: u16 = 2;
const TLV_ICON: u16 = 3;
const TLV_VERSION: u16 = 4;
const TLV_TITLE: u16 = 5;
const TLV_PUBLISHER: u16 = 6;

const META_NPDM_MAX: u64 = 1 << 20;
const META_ICON_MAX: u64 = 4 << 20;

/// Maximum TOC size permitted when writing (matches reader safety bounds).
const MAX_WRITE_TOC_SIZE: u64 = 1 << 31;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Which update packages to include when importing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateSelection {
    /// Include every update present in the inputs (default).
    #[default]
    All,
    /// Include only the newest update present in the inputs.
    Newest,
    /// Exclude all updates (base/add-ons only).
    None,
    /// Include only the update with this exact CNMT version number.
    Version(u32),
}

/// Summary of one title discovered by [`probe_inputs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleSummary {
    pub title_id: u64,
    pub app_id: u64,
    pub kind: TitleKind,
    pub version: u32,
    pub name: String,
    pub publisher: String,
    pub display_version: String,
    /// Approximate uncompressed content size in bytes (from CNMT records).
    pub size: u64,
    /// Bytes of solid NCZ bodies that require temporary unpacking during import.
    pub unpack_bytes: u64,
    /// Bitmask of program indices present in the CNMT (`1 << n` for program `n`).
    pub programs: u32,
    /// Display path of the source container.
    pub source: String,
}

/// Configuration for [`import_to_nup`].
#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// Base application title ID to import; `None` auto-selects when inputs hold a single app.
    pub base_title_id: Option<u64>,
    /// Which updates to include.
    pub update: UpdateSelection,
    /// Add-on title IDs to omit.
    pub exclude_addons: Vec<u64>,
    /// `None` imports program 0 plus any sibling programs `1..=15`; `Some(n)` imports only `n`.
    pub program_index: Option<u8>,
    /// Keep the base package even when the newest update carries a standalone ExeFS + RomFS.
    pub keep_base: bool,
    /// Overwrite an existing output `.nup` file.
    pub force: bool,
    /// Verify NCA header/section hashes and CNMT SHA-256 records while importing.
    pub verify_hashes: bool,
    /// Optional directory for unpacking solid NCZ bodies (defaults to a hidden dir beside output).
    pub tmp_dir: Option<PathBuf>,
    /// Reserved worker count hint (`0` = automatic).
    pub threads: usize,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            base_title_id: None,
            update: UpdateSelection::All,
            exclude_addons: Vec::new(),
            program_index: None,
            keep_base: false,
            force: false,
            verify_hashes: true,
            tmp_dir: None,
            threads: 0,
        }
    }
}

/// Report returned by a completed [`import_to_nup`] run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub output: PathBuf,
    pub base_title_id: u64,
    pub packages_written: usize,
    pub files_written: usize,
    pub shared_files: usize,
    pub bytes_written: u64,
    pub file_size: u64,
    pub sections_verified: usize,
    pub blocks_verified: u64,
}

/// Reusable importer facade binding `Keys` and `ImportOptions`.
pub struct GameImporter<'a> {
    keys: &'a Keys,
    options: ImportOptions,
}

impl<'a> GameImporter<'a> {
    pub fn new(keys: &'a Keys) -> Self {
        Self {
            keys,
            options: ImportOptions::default(),
        }
    }

    pub fn with_options(mut self, options: ImportOptions) -> Self {
        self.options = options;
        self
    }

    pub fn probe(&self, inputs: &[&Path]) -> Result<Vec<TitleSummary>> {
        probe_inputs(inputs, self.keys)
    }

    pub fn import(
        &self,
        out_nup: &Path,
        inputs: &[&Path],
        cancel: Option<&AtomicBool>,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<ImportReport> {
        import_to_nup(out_nup, inputs, self.keys, &self.options, cancel, progress)
    }
}

/// RAII guard for an atomic `.tmp` output file; closes the handle before unlinking on drop.
struct TmpFileGuard {
    file: Option<File>,
    path: PathBuf,
    keep: bool,
}

impl TmpFileGuard {
    fn create(out_nup: &Path) -> Result<Self> {
        if let Some(parent) = out_nup.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    NxError(format!(
                        "cannot create output directory {}: {e}",
                        parent.display()
                    ))
                })?;
            }
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let file_name = out_nup
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("output.nup");
        let tmp_name = format!(".{file_name}.{pid}.{seq}.tmp");
        let path = match out_nup.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.join(tmp_name),
            _ => PathBuf::from(tmp_name),
        };
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| NxError(format!("cannot create temp file {}: {e}", path.display())))?;
        Ok(Self {
            file: Some(file),
            path,
            keep: false,
        })
    }

    fn file_mut(&mut self) -> Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| NxError("temp output file is already closed".into()))
    }

    fn commit(mut self, dest: &Path) -> Result<()> {
        if let Some(mut f) = self.file.take() {
            f.flush()
                .map_err(|e| NxError(format!("flush failed for {}: {e}", self.path.display())))?;
            f.sync_all()
                .map_err(|e| NxError(format!("fsync failed for {}: {e}", self.path.display())))?;
            drop(f);
        }
        std::fs::rename(&self.path, dest).map_err(|e| {
            NxError(format!(
                "cannot move {} to {}: {e}",
                self.path.display(),
                dest.display()
            ))
        })?;
        self.keep = true;
        Ok(())
    }
}

impl Drop for TmpFileGuard {
    fn drop(&mut self) {
        self.file.take();
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// RAII guard for a temporary unpacking folder created for solid NCZ inputs.
struct TempDirGuard {
    path: PathBuf,
    created: bool,
}

impl TempDirGuard {
    fn new(path: PathBuf, owned: bool) -> Self {
        let created = if owned && !path.exists() {
            std::fs::create_dir_all(&path).is_ok()
        } else {
            false
        };
        Self { path, created }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.created {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(NxError("the import was stopped".into()));
    }
    Ok(())
}

fn solid_unpack_size(c: &Container, id: &str) -> u64 {
    if id.is_empty() {
        return 0;
    }
    if c.find(&format!("{id}.nca")).is_some() {
        return 0;
    }
    let Some(entry) = c.find(&format!("{id}.ncz")) else {
        return 0;
    };
    let Ok(ncz) = NczReader::open_entry(c, entry) else {
        return 0;
    };
    if ncz.is_solid() { ncz.body_size() } else { 0 }
}

/// Scans one or more NSP/XCI/NSZ/XCZ/NCA inputs and returns metadata summaries for every title.
pub fn probe_inputs(inputs: &[&Path], keys: &Keys) -> Result<Vec<TitleSummary>> {
    if keys.header_key.is_none() {
        return Err(NxError("keys not loaded (missing header_key)".into()));
    }
    let mut out = Vec::new();
    for path in inputs {
        let c = Container::open(path, keys)?;
        let titles = titles_detailed(&c, keys, 0)?;
        for d in titles {
            let unpack_bytes = solid_unpack_size(&c, &d.title.program)
                .saturating_add(solid_unpack_size(&c, &d.title.data));
            out.push(TitleSummary {
                title_id: d.title.title_id,
                app_id: d.title.app_id,
                kind: d.title.kind,
                version: d.title.version,
                name: d.name,
                publisher: d.publisher,
                display_version: d.display_version,
                size: d.program_size.saturating_add(d.data_size),
                unpack_bytes,
                programs: d.programs,
                source: c.path.clone(),
            });
        }
    }
    Ok(out)
}

#[derive(Default)]
struct DirTree {
    dirs: BTreeMap<Vec<u8>, DirTree>,
    files: BTreeMap<Vec<u8>, FileSource>,
}

struct FileSource {
    nca_idx: usize,
    sec: usize,
    off: u64,
    size: u64,
}

impl DirTree {
    fn insert_file(&mut self, rel_path: &str, src: FileSource) -> Result<()> {
        let mut parts = rel_path.split('/').filter(|s| !s.is_empty() && *s != ".");
        let Some(fname) = parts.next_back() else {
            return Err(NxError(format!("invalid empty file path {rel_path:?}")));
        };
        if fname == ".." || fname.contains(['\0', '\\']) {
            return Err(NxError(format!("unsafe file name {fname:?}")));
        }
        let mut cur = self;
        for seg in parts {
            if seg == ".." || seg.contains(['\0', '\\']) {
                return Err(NxError(format!("unsafe path segment {seg:?}")));
            }
            cur = cur.dirs.entry(seg.as_bytes().to_vec()).or_default();
        }
        cur.files.insert(fname.as_bytes().to_vec(), src);
        Ok(())
    }

    fn find_file(&self, rel_path: &str) -> Option<&FileSource> {
        let mut parts = rel_path.split('/').filter(|s| !s.is_empty() && *s != ".");
        let fname = parts.next_back()?;
        let mut cur = self;
        for seg in parts {
            cur = cur.dirs.get(seg.as_bytes())?;
        }
        cur.files.get(fname.as_bytes())
    }
}

struct LoadedSource {
    container: Container,
    titles: Vec<TitleDetail>,
}

struct StagedPackage {
    kind: NupPackageKind,
    title_id: u64,
    version: u32,
    flags: u8,
    program_index: u8,
    exefs: Option<DirTree>,
    romfs: Option<DirTree>,
    meta: Vec<u8>,
}

fn merge_missing_app_tlvs(dst: &mut Vec<u8>, src: &[u8]) {
    let mut records: Vec<(u16, Vec<u8>)> = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= dst.len() {
        let t = u16::from_le_bytes([dst[pos], dst[pos + 1]]);
        let len =
            u32::from_le_bytes([dst[pos + 4], dst[pos + 5], dst[pos + 6], dst[pos + 7]]) as usize;
        let Some(rec_end) = pos.checked_add(8).and_then(|v| v.checked_add(len)) else {
            break;
        };
        if rec_end > dst.len() {
            break;
        }
        records.push((t, dst[pos..rec_end].to_vec()));
        pos = rec_end;
    }

    let mut spos = 0usize;
    while spos + 8 <= src.len() {
        let t = u16::from_le_bytes([src[spos], src[spos + 1]]);
        let len = u32::from_le_bytes([src[spos + 4], src[spos + 5], src[spos + 6], src[spos + 7]])
            as usize;
        let Some(rec_end) = spos.checked_add(8).and_then(|v| v.checked_add(len)) else {
            break;
        };
        if rec_end > src.len() {
            break;
        }
        if matches!(t, TLV_ICON | TLV_TITLE | TLV_PUBLISHER)
            && !records.iter().any(|(k, _)| *k == t)
        {
            records.push((t, src[spos..rec_end].to_vec()));
        }
        spos = rec_end;
    }

    records.sort_by_key(|(t, _)| *t);
    dst.clear();
    for (_, raw) in records {
        dst.extend_from_slice(&raw);
    }
}

fn tlv_push(buf: &mut Vec<u8>, kind: u16, data: &[u8]) {
    if data.is_empty() {
        return;
    }
    buf.extend_from_slice(&kind.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
    buf.extend_from_slice(data);
}

fn build_package_meta(
    c: &Container,
    detail: &TitleDetail,
    keys: &Keys,
    exefs_src: Option<(&[Arc<Nca>], &DirTree)>,
    include_app_records: bool,
) -> Vec<u8> {
    let mut meta = Vec::new();

    // 1. main.npdm
    if let Some((ncas, exefs)) = exefs_src {
        if let Some(npdm_src) = exefs.find_file("main.npdm") {
            if npdm_src.size > 0 && npdm_src.size <= META_NPDM_MAX {
                let mut buf = vec![0u8; npdm_src.size as usize];
                if ncas[npdm_src.nca_idx]
                    .read(npdm_src.sec, npdm_src.off, &mut buf)
                    .is_ok()
                {
                    tlv_push(&mut meta, TLV_NPDM, &buf);
                }
            }
        }
    }

    // 2. control.nacp & 3. icon & 4. display version
    let mut nacp_bytes = Vec::new();
    let mut icon_bytes = Vec::new();
    let mut version_str = detail.display_version.clone();
    if let Some(mut ctl) = open_control_nca(c, detail, keys) {
        if let Some(sec) = ctl.find_section(FS_ROMFS) {
            if ctl.prepare(sec).is_ok() {
                if let Ok(files) = romfs_files(&ctl, sec) {
                    if let Some((_, off, size)) = files
                        .iter()
                        .find(|(p, _, _)| p.eq_ignore_ascii_case("control.nacp"))
                    {
                        if (0x3000..=0x4000).contains(size) {
                            let mut buf = vec![0u8; *size as usize];
                            if ctl.read(sec, *off, &mut buf).is_ok() {
                                if version_str.is_empty() {
                                    version_str = super::titles::parse_nacp_strings(&buf).2;
                                }
                                nacp_bytes = buf;
                            }
                        }
                    }
                    if include_app_records {
                        let icon_entry = files
                            .iter()
                            .find(|(p, _, _)| p.eq_ignore_ascii_case("icon_AmericanEnglish.dat"))
                            .or_else(|| files.iter().find(|(p, _, _)| p.starts_with("icon_")));
                        if let Some((_, off, size)) = icon_entry {
                            if (8..=META_ICON_MAX).contains(size) {
                                let mut buf = vec![0u8; *size as usize];
                                if ctl.read(sec, *off, &mut buf).is_ok() {
                                    let is_jpeg = buf[0] == 0xFF && buf[1] == 0xD8;
                                    let is_png = buf.starts_with(b"\x89PNG\r\n\x1a\n");
                                    if is_jpeg || is_png {
                                        icon_bytes = buf;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    tlv_push(&mut meta, TLV_NACP, &nacp_bytes);
    if include_app_records {
        tlv_push(&mut meta, TLV_ICON, &icon_bytes);
    }
    if !version_str.is_empty() {
        tlv_push(&mut meta, TLV_VERSION, version_str.as_bytes());
    }
    if include_app_records {
        tlv_push(&mut meta, TLV_TITLE, detail.name.as_bytes());
        tlv_push(&mut meta, TLV_PUBLISHER, detail.publisher.as_bytes());
    }
    meta
}

struct OpenedContent {
    nca: Arc<Nca>,
    ncz: Option<Arc<NczReader>>,
    solid_verified: bool,
    sections_verified: usize,
    blocks_verified: u64,
}

struct OpenCtx<'a> {
    keys: &'a Keys,
    verify: bool,
    tmp_dir: &'a Path,
    cancel: Option<&'a AtomicBool>,
}

fn open_content_nca(
    c: &Container,
    detail: &TitleDetail,
    id: &str,
    want_sha: &[u8; 32],
    want_size: u64,
    ctx: &OpenCtx<'_>,
) -> Result<OpenedContent> {
    let keys = ctx.keys;
    let verify = ctx.verify;
    let tmp_dir = ctx.tmp_dir;
    let cancel = ctx.cancel;
    if id.is_empty() {
        return Err(NxError(format!(
            "{}: title {:016x} has no content NCA in CNMT",
            c.leaf(),
            detail.title.title_id
        )));
    }
    let nca_name = format!("{id}.nca");
    let ncz_name = format!("{id}.ncz");
    let (entry, is_ncz) = if let Some(e) = c.find(&nca_name) {
        (e.clone(), false)
    } else if let Some(e) = c.find(&ncz_name) {
        (e.clone(), true)
    } else {
        return Err(NxError(format!("{} is not in {}", nca_name, c.path)));
    };

    let what = match detail.title.kind {
        TitleKind::Base => format!("{}: the base game", c.leaf()),
        TitleKind::Update => format!("{}: the update v{}", c.leaf(), detail.title.version),
        TitleKind::AddOn => format!("{}: the DLC {:016x}", c.leaf(), detail.title.title_id),
    };

    let mut solid_already_verified = false;
    let (nca, ncz_arc) = if is_ncz {
        let mut ncz = NczReader::open_entry(c, &entry)?;
        if want_size != 0 && ncz.nca_size() != want_size {
            return Err(NxError(format!(
                "{what} is damaged: {} is {} bytes, its title's metadata says {want_size}",
                entry.name,
                ncz.nca_size()
            )));
        }
        // Validate NCA header, key resolution, size, NCZ key match, and meta/control SHA-256
        // BEFORE unpacking a solid stream to disk.
        let hdr_wrap = Container {
            path: c.path.clone(),
            file: ncz.header_view(),
            kind: Kind::BareNca,
            entries: vec![Entry {
                name: entry.name.clone(),
                off: 0,
                size: ncz.nca_size(),
            }],
            tickets: c.tickets.clone(),
            personal: c.personal,
        };
        let pre_nca = Nca::open_header_only(&hdr_wrap, &hdr_wrap.entries[0], keys)?;
        if !pre_nca.key_ok() {
            return Err(NxError(format!(
                "{} in {}: {}",
                entry.name, c.path, pre_nca.key_why
            )));
        }
        let header_size = u64le(&pre_nca.hdr[..], 0x208);
        if header_size != pre_nca.size {
            return Err(NxError(format!(
                "{what} is damaged: {} is {} bytes, its header says {header_size}",
                entry.name, pre_nca.size
            )));
        }
        if !ncz.matches_key_of(&pre_nca) {
            return Err(NxError(format!(
                "{}: the keys inside {} do not match the ones from its ticket and your keys",
                c.leaf(),
                entry.name
            )));
        }
        if verify {
            if let Some(meta) = &detail.meta_entry {
                verify_entry_sha256(c, meta, None, true, cancel)?;
            }
            if !detail.title.control.is_empty() {
                let cn = format!("{}.nca", detail.title.control);
                if let Some(ce) = c.find(&cn) {
                    verify_entry_sha256(c, ce, Some(&detail.control_sha), true, cancel)?;
                }
            }
        }
        if ncz.is_solid() {
            let got = ncz.prepare_solid(Some(tmp_dir), cancel, &mut |_, _| {})?;
            verify_sha_against_name_and_cnmt(
                &format!("{}: {}", c.leaf(), entry.name),
                &entry.name,
                &got,
                want_sha,
            )?;
            solid_already_verified = true;
        }
        let arc = Arc::new(ncz);
        let wrap = Container {
            path: c.path.clone(),
            file: arc.clone(),
            kind: Kind::BareNca,
            entries: vec![Entry {
                name: entry.name.clone(),
                off: 0,
                size: arc.nca_size(),
            }],
            tickets: c.tickets.clone(),
            personal: c.personal,
        };
        let n = Nca::open(&wrap, &wrap.entries[0], keys)?;
        (n, Some(arc))
    } else {
        if want_size != 0 && entry.size != want_size {
            return Err(NxError(format!(
                "{what} is damaged: {} is {} bytes, its title's metadata says {want_size}",
                entry.name, entry.size
            )));
        }
        let n = Nca::open(c, &entry, keys)?;
        if !n.key_ok() {
            return Err(NxError(format!(
                "{} in {}: {}",
                entry.name, c.path, n.key_why
            )));
        }
        let header_size = u64le(&n.hdr[..], 0x208);
        if header_size != n.size {
            return Err(NxError(format!(
                "{what} is damaged: {} is {} bytes, its header says {header_size}",
                entry.name, n.size
            )));
        }
        (n, None)
    };

    let mut sections_verified = 0usize;
    let mut blocks_verified = 0u64;
    if verify && !solid_already_verified {
        let mut any_hash_layer = false;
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
            if stats.checked {
                any_hash_layer = true;
                sections_verified += 1;
                blocks_verified = blocks_verified.saturating_add(stats.blocks_checked);
            }
        }
        if let Some(arc) = &ncz_arc {
            if !any_hash_layer {
                let got = arc.verify_whole(cancel, &mut |_, _| {})?;
                verify_sha_against_name_and_cnmt(
                    &format!("{}: {}", c.leaf(), entry.name),
                    &entry.name,
                    &got,
                    want_sha,
                )?;
            }
        }
    }

    Ok(OpenedContent {
        nca: Arc::new(nca),
        ncz: ncz_arc,
        solid_verified: solid_already_verified,
        sections_verified,
        blocks_verified,
    })
}

fn build_exefs_tree(nca: &mut Nca, nca_idx: usize) -> Result<Option<DirTree>> {
    let Some(sec) = nca.find_section(FS_PFS0) else {
        return Ok(None);
    };
    nca.prepare(sec)?;
    let files = nca.pfs0_files(sec)?;
    let mut tree = DirTree::default();
    for (name, off, size) in files {
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
            return Err(NxError(format!("invalid PFS0 entry name {name:?}")));
        }
        tree.insert_file(
            &name,
            FileSource {
                nca_idx,
                sec,
                off,
                size,
            },
        )?;
    }
    Ok(Some(tree))
}

fn build_romfs_tree(nca: &mut Nca, nca_idx: usize, sec: usize) -> Result<DirTree> {
    nca.prepare(sec)?;
    let files = romfs_files(nca, sec)?;
    let mut tree = DirTree::default();
    for (path, off, size) in files {
        tree.insert_file(
            &path,
            FileSource {
                nca_idx,
                sec,
                off,
                size,
            },
        )?;
    }
    Ok(tree)
}

fn pick_base_title_id(sources: &[LoadedSource], requested: Option<u64>) -> Result<u64> {
    if let Some(tid) = requested {
        return Ok(tid);
    }
    let mut apps: Vec<u64> = Vec::new();
    for s in sources {
        for d in &s.titles {
            let app = if d.title.kind == TitleKind::Base {
                d.title.title_id
            } else {
                d.title.app_id
            };
            if app != 0 && !apps.contains(&app) {
                apps.push(app);
            }
        }
    }
    match apps.len() {
        0 => Err(NxError("no title found in inputs".into())),
        1 => Ok(apps[0]),
        _ => Err(NxError(format!(
            "multiple applications found in inputs ({}); specify base_title_id",
            apps.iter()
                .map(|a| format!("{a:016x}"))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

fn update_allowed(version: u32, selection: UpdateSelection, newest_ver: Option<u32>) -> bool {
    match selection {
        UpdateSelection::All => true,
        UpdateSelection::None => false,
        UpdateSelection::Version(v) => version == v,
        UpdateSelection::Newest => newest_ver == Some(version),
    }
}

struct FlatDir {
    name_off: u32,
    name_len: u32,
    first_kid: u32,
    kid_count: u32,
}

struct FlatFile {
    name_off: u32,
    name_len: u32,
    src: FileSource,
    extent_offset: u64,
    sha256: [u8; 32],
}

fn intern_name(
    pool: &mut Vec<u8>,
    map: &mut HashMap<Vec<u8>, (u32, u32)>,
    name: &[u8],
) -> (u32, u32) {
    if let Some(&pair) = map.get(name) {
        return pair;
    }
    let off = pool.len() as u32;
    let len = name.len() as u32;
    pool.extend_from_slice(name);
    map.insert(name.to_vec(), (off, len));
    (off, len)
}

/// Imports one game (base + selected update(s) + add-ons + optional sibling programs) from
/// NSP/XCI/NSZ/XCZ inputs into an atomic `.nup` file verified readable by `NupReader`.
pub fn import_to_nup(
    out_nup: &Path,
    inputs: &[&Path],
    keys: &Keys,
    opts: &ImportOptions,
    cancel: Option<&AtomicBool>,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<ImportReport> {
    if keys.header_key.is_none() {
        return Err(NxError("keys not loaded (missing header_key)".into()));
    }
    if inputs.is_empty() {
        return Err(NxError("no inputs provided".into()));
    }
    if out_nup.exists() && !opts.force {
        return Err(NxError(format!(
            "output {} already exists (pass --force to overwrite)",
            out_nup.display()
        )));
    }
    check_cancelled(cancel)?;

    let mut sources = Vec::with_capacity(inputs.len());
    let req_prog = opts.program_index.unwrap_or(0);
    for path in inputs {
        check_cancelled(cancel)?;
        let c = Container::open(path, keys)?;
        let titles = titles_detailed(&c, keys, req_prog)?;
        sources.push(LoadedSource {
            container: c,
            titles,
        });
    }

    let base_tid = pick_base_title_id(&sources, opts.base_title_id)?;
    let newest_update_ver = sources
        .iter()
        .flat_map(|s| s.titles.iter())
        .filter(|d| d.title.kind == TitleKind::Update && d.title.app_id == base_tid)
        .map(|d| d.title.version)
        .max();

    let (tmp_dir_path, tmp_dir_owned) = match &opts.tmp_dir {
        Some(dir) => (dir.clone(), false),
        None => {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let name = out_nup
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("output.nup");
            let hidden = format!(".{name}.{pid}.{seq}.unpack");
            let p = match out_nup.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent.join(hidden),
                _ => PathBuf::from(hidden),
            };
            (p, true)
        }
    };
    let _unpack_guard = TempDirGuard::new(tmp_dir_path.clone(), tmp_dir_owned);

    let mut ncas: Vec<Arc<Nca>> = Vec::new();
    let mut _ncz_holders: Vec<Arc<NczReader>> = Vec::new();
    let mut staged: Vec<StagedPackage> = Vec::new();
    let mut sections_verified = 0usize;
    let mut blocks_verified = 0u64;

    // Collect sibling program indices when caller didn't restrict to a single program.
    let mut max_prog = 0u8;
    if opts.program_index.is_none() {
        for s in &sources {
            for d in &s.titles {
                if d.title.app_id == base_tid || d.title.title_id == base_tid {
                    let mask = d.programs;
                    for bit in 1..16u8 {
                        if (mask & (1u32 << bit)) != 0 {
                            max_prog = max_prog.max(bit);
                        }
                    }
                }
            }
        }
    }

    // Build program 0 (or explicitly selected program_index) first, then sibling programs 1..=max_prog.
    let mut prog_list = vec![req_prog];
    if opts.program_index.is_none() {
        prog_list.extend(1..=max_prog);
    }

    let mut seen_updates: HashSet<(u8, u32)> = HashSet::new();
    let mut seen_addons: HashSet<u64> = HashSet::new();
    let exclude_set: HashSet<u64> = opts.exclude_addons.iter().copied().collect();

    for prog_idx in prog_list {
        check_cancelled(cancel)?;
        let prog_sources: Vec<(&Container, Vec<TitleDetail>)> = if prog_idx == req_prog {
            sources
                .iter()
                .map(|s| (&s.container, s.titles.clone()))
                .collect()
        } else {
            let mut v = Vec::with_capacity(sources.len());
            for s in &sources {
                let ts = titles_detailed(&s.container, keys, prog_idx)?;
                v.push((&s.container, ts));
            }
            v
        };

        // Locate base title for this program.
        let mut base_match: Option<(&Container, TitleDetail)> = None;
        for (c, ts) in &prog_sources {
            if let Some(d) = ts
                .iter()
                .find(|d| d.title.kind == TitleKind::Base && d.title.title_id == base_tid)
            {
                base_match = Some((*c, d.clone()));
                break;
            }
        }

        let mut base_nca_opt: Option<Arc<Nca>> = None;
        let mut base_romfs_sec: Option<usize> = None;
        let mut base_pkg_idx: Option<usize> = None;

        if let Some((bc, bd)) = &base_match {
            if !bd.title.program.is_empty() {
                let opened = open_content_nca(
                    bc,
                    bd,
                    &bd.title.program,
                    &bd.program_sha,
                    bd.program_size,
                    &OpenCtx {
                        keys,
                        verify: opts.verify_hashes,
                        tmp_dir: &tmp_dir_path,
                        cancel,
                    },
                )?;
                let (nca, ncz_opt, sv, bv) = (
                    opened.nca,
                    opened.ncz,
                    opened.sections_verified,
                    opened.blocks_verified,
                );
                sections_verified += sv;
                blocks_verified = blocks_verified.saturating_add(bv);
                if let Some(z) = ncz_opt {
                    _ncz_holders.push(z);
                }
                base_romfs_sec = nca.find_section(FS_ROMFS);
                let nca_idx = ncas.len();
                let mut nca_mut = Arc::try_unwrap(nca).unwrap_or_else(|_| unreachable!());
                let exefs = build_exefs_tree(&mut nca_mut, nca_idx)?;
                let romfs = match base_romfs_sec {
                    Some(sec) if !nca_mut.is_sparse(sec) => {
                        Some(build_romfs_tree(&mut nca_mut, nca_idx, sec)?)
                    }
                    _ => None,
                };
                let nca_arc = Arc::new(nca_mut);
                ncas.push(nca_arc.clone());
                base_nca_opt = Some(nca_arc);

                let meta = build_package_meta(
                    bc,
                    bd,
                    keys,
                    exefs.as_ref().map(|e| (ncas.as_slice(), e)),
                    true,
                );
                base_pkg_idx = Some(staged.len());
                staged.push(StagedPackage {
                    kind: NupPackageKind::Base,
                    title_id: bd.title.title_id + u64::from(prog_idx),
                    version: bd.title.version,
                    flags: 0,
                    program_index: prog_idx,
                    exefs,
                    romfs,
                    meta,
                });
            } else if prog_idx == req_prog {
                return Err(NxError(format!(
                    "the base {base_tid:016x} has no program {prog_idx}"
                )));
            }
        }

        // Collect updates for this program.
        let mut updates: Vec<(&Container, TitleDetail)> = Vec::new();
        for (c, ts) in &prog_sources {
            for d in ts {
                if d.title.kind != TitleKind::Update || d.title.app_id != base_tid {
                    continue;
                }
                if !update_allowed(d.title.version, opts.update, newest_update_ver) {
                    continue;
                }
                if !seen_updates.insert((prog_idx, d.title.version)) {
                    continue;
                }
                if d.title.program.is_empty() {
                    if prog_idx == req_prog {
                        return Err(NxError(format!(
                            "update {:016x} v{} has no program {prog_idx}",
                            d.title.title_id, d.title.version
                        )));
                    }
                    continue;
                }
                updates.push((*c, d.clone()));
            }
        }
        updates.sort_by_key(|(_, d)| d.title.version);

        let mut upd_indices: Vec<usize> = Vec::new();
        for (uc, ud) in updates {
            check_cancelled(cancel)?;
            let opened = open_content_nca(
                uc,
                &ud,
                &ud.title.program,
                &ud.program_sha,
                ud.program_size,
                &OpenCtx {
                    keys,
                    verify: opts.verify_hashes,
                    tmp_dir: &tmp_dir_path,
                    cancel,
                },
            )?;
            let (nca, ncz_opt, solid_ok, sv, bv) = (
                opened.nca,
                opened.ncz,
                opened.solid_verified,
                opened.sections_verified,
                opened.blocks_verified,
            );
            sections_verified += sv;
            blocks_verified = blocks_verified.saturating_add(bv);
            let mut nca_mut = Arc::try_unwrap(nca).unwrap_or_else(|_| unreachable!());
            let rom_sec = nca_mut.find_section(FS_ROMFS);
            if let Some(sec) = rom_sec {
                if nca_mut.sections[sec]
                    .as_ref()
                    .is_some_and(|s| s.crypt_type == CRYPT_BKTR)
                {
                    let Some(base_arc) = &base_nca_opt else {
                        if prog_idx != req_prog {
                            continue;
                        }
                        return Err(NxError(format!(
                            "the update v{} patches the base game's RomFS: the base {base_tid:016x} must be among the inputs",
                            ud.title.version
                        )));
                    };
                    let base_pair = base_romfs_sec.map(|bs| (base_arc.clone(), bs));
                    nca_mut.set_base_arc(sec, base_pair)?;
                    if opts.verify_hashes && !solid_ok {
                        let what = format!("{}: the update v{}", uc.leaf(), ud.title.version);
                        let stats = verify_nca_hashes(&nca_mut, sec, &what, cancel)?;
                        if stats.checked {
                            sections_verified += 1;
                            blocks_verified = blocks_verified.saturating_add(stats.blocks_checked);
                        } else if let Some(arc) = &ncz_opt {
                            let got = arc.verify_whole(cancel, &mut |_, _| {})?;
                            let entry_name = format!("{}.ncz", ud.title.program);
                            verify_sha_against_name_and_cnmt(
                                &what,
                                &entry_name,
                                &got,
                                &ud.program_sha,
                            )?;
                        }
                    }
                }
            }
            if let Some(z) = ncz_opt {
                _ncz_holders.push(z);
            }

            let nca_idx = ncas.len();
            let exefs = build_exefs_tree(&mut nca_mut, nca_idx)?;
            let romfs = match rom_sec {
                Some(sec) => Some(build_romfs_tree(&mut nca_mut, nca_idx, sec)?),
                None => None,
            };
            ncas.push(Arc::new(nca_mut));

            let has_base = base_pkg_idx.is_some();
            let include_app = !has_base && upd_indices.is_empty();
            let meta = build_package_meta(
                uc,
                &ud,
                keys,
                exefs.as_ref().map(|e| (ncas.as_slice(), e)),
                include_app,
            );
            upd_indices.push(staged.len());
            staged.push(StagedPackage {
                kind: NupPackageKind::Update,
                title_id: ud.title.title_id + u64::from(prog_idx),
                version: ud.title.version,
                flags: if has_base { 0 } else { 1 },
                program_index: prog_idx,
                exefs,
                romfs,
                meta,
            });
        }

        // Match nximport.c: a sparse base holds only fragments and requires an update.
        if opts.update == UpdateSelection::None {
            if let (Some(base_arc), Some(bs)) = (&base_nca_opt, base_romfs_sec) {
                if base_arc.is_sparse(bs) {
                    return Err(NxError(format!(
                        "the base game of {base_tid:016x} holds only a part of its data: it needs its update"
                    )));
                }
            }
        }

        // Default `keep_base == false`: drop the redundant base package if newest update is standalone.
        if !opts.keep_base {
            if let (Some(bi), Some(&last_ui)) = (base_pkg_idx, upd_indices.last()) {
                let newest = &staged[last_ui];
                let standalone = newest.exefs.as_ref().is_some_and(|e| {
                    e.find_file("main").is_some() && e.find_file("main.npdm").is_some()
                }) && newest
                    .romfs
                    .as_ref()
                    .is_some_and(|r| !r.files.is_empty() || !r.dirs.is_empty());
                if standalone {
                    // Carry over base app metadata (icon/title/publisher) missing from the update.
                    let base_meta = staged[bi].meta.clone();
                    if !base_meta.is_empty() {
                        merge_missing_app_tlvs(&mut staged[last_ui].meta, &base_meta);
                    }
                    staged[last_ui].flags = 1;
                    for &ui in &upd_indices {
                        staged[ui].flags = 1;
                    }
                    staged.remove(bi);
                }
            }
        }
    }

    // Collect add-ons (independent of program index).
    for s in &sources {
        for d in &s.titles {
            if d.title.kind != TitleKind::AddOn || d.title.app_id != base_tid {
                continue;
            }
            if exclude_set.contains(&d.title.title_id) {
                continue;
            }
            if !seen_addons.insert(d.title.title_id) {
                continue;
            }
            check_cancelled(cancel)?;
            if d.title.data.is_empty() {
                return Err(NxError(format!(
                    "add-on {:016x} has no data NCA",
                    d.title.title_id
                )));
            }
            let opened = open_content_nca(
                &s.container,
                d,
                &d.title.data,
                &d.data_sha,
                d.data_size,
                &OpenCtx {
                    keys,
                    verify: opts.verify_hashes,
                    tmp_dir: &tmp_dir_path,
                    cancel,
                },
            )?;
            let (nca, ncz_opt, sv, bv) = (
                opened.nca,
                opened.ncz,
                opened.sections_verified,
                opened.blocks_verified,
            );
            sections_verified += sv;
            blocks_verified = blocks_verified.saturating_add(bv);
            if let Some(z) = ncz_opt {
                _ncz_holders.push(z);
            }
            let mut nca_mut = Arc::try_unwrap(nca).unwrap_or_else(|_| unreachable!());
            let Some(ro) = nca_mut.find_section(FS_ROMFS) else {
                return Err(NxError(format!(
                    "add-on {:016x} has no RomFS",
                    d.title.title_id
                )));
            };
            let nca_idx = ncas.len();
            let romfs = build_romfs_tree(&mut nca_mut, nca_idx, ro)?;
            ncas.push(Arc::new(nca_mut));
            staged.push(StagedPackage {
                kind: NupPackageKind::Addon,
                title_id: d.title.title_id,
                version: d.title.version,
                flags: 0,
                program_index: 0,
                exefs: None,
                romfs: Some(romfs),
                meta: Vec::new(),
            });
        }
    }

    if let UpdateSelection::Version(want_v) = opts.update {
        if !staged
            .iter()
            .any(|p| p.kind == NupPackageKind::Update && p.version == want_v)
        {
            return Err(NxError(format!(
                "the update v{want_v} that was picked is not in the game's files"
            )));
        }
    }
    if staged.is_empty() {
        return Err(NxError(format!(
            "nothing for {base_tid:016x} in the inputs (no base, update or add-on with that application id)"
        )));
    }

    // Flatten directory trees into TOC tables (unique dir IDs per package, sorted children by bytes).
    let mut pool: Vec<u8> = Vec::new();
    let mut name_map: HashMap<Vec<u8>, (u32, u32)> = HashMap::new();
    intern_name(&mut pool, &mut name_map, b"");

    let mut dirs: Vec<FlatDir> = Vec::new();
    let mut files: Vec<FlatFile> = Vec::new();
    let mut raw_kids: Vec<u32> = Vec::new(); // bit 31 marks a file index
    let mut pkg_roots: Vec<(u32, u32, u32)> = Vec::with_capacity(staged.len());

    fn flatten_dir(
        root_name: &[u8],
        root_tree: &DirTree,
        pool: &mut Vec<u8>,
        name_map: &mut HashMap<Vec<u8>, (u32, u32)>,
        dirs: &mut Vec<FlatDir>,
        files: &mut Vec<FlatFile>,
        raw_kids: &mut Vec<u32>,
    ) -> u32 {
        let root_id = dirs.len() as u32;
        let (no, nl) = intern_name(pool, name_map, root_name);
        dirs.push(FlatDir {
            name_off: no,
            name_len: nl,
            first_kid: 0,
            kid_count: 0,
        });

        // Explicit stack avoids recursion depth limits on deeply nested RomFS trees.
        let mut stack: Vec<(u32, &DirTree)> = vec![(root_id, root_tree)];
        while let Some((dir_id, tree)) = stack.pop() {
            let mut children: Vec<(&[u8], u32)> =
                Vec::with_capacity(tree.dirs.len() + tree.files.len());
            for (dname, sub) in &tree.dirs {
                let cid = dirs.len() as u32;
                let (cno, cnl) = intern_name(pool, name_map, dname);
                dirs.push(FlatDir {
                    name_off: cno,
                    name_len: cnl,
                    first_kid: 0,
                    kid_count: 0,
                });
                children.push((dname.as_slice(), cid));
                stack.push((cid, sub));
            }
            for (fname, fsrc) in &tree.files {
                let fidx = files.len() as u32;
                let (fno, fnl) = intern_name(pool, name_map, fname);
                files.push(FlatFile {
                    name_off: fno,
                    name_len: fnl,
                    src: FileSource {
                        nca_idx: fsrc.nca_idx,
                        sec: fsrc.sec,
                        off: fsrc.off,
                        size: fsrc.size,
                    },
                    extent_offset: 0,
                    sha256: [0u8; 32],
                });
                children.push((fname.as_slice(), 0x8000_0000 | fidx));
            }
            children.sort_by(|a, b| a.0.cmp(b.0));

            let first = raw_kids.len() as u32;
            let count = children.len() as u32;
            for (_, id) in children {
                raw_kids.push(id);
            }
            dirs[dir_id as usize].first_kid = first;
            dirs[dir_id as usize].kid_count = count;
        }
        root_id
    }

    for pkg in &staged {
        let root_id = dirs.len() as u32;
        let (rno, rnl) = intern_name(&mut pool, &mut name_map, b"");
        dirs.push(FlatDir {
            name_off: rno,
            name_len: rnl,
            first_kid: 0,
            kid_count: 0,
        });

        let mut top_children: Vec<(&[u8], u32)> = Vec::new();
        let mut exefs_id = NUP_NONE;
        let mut romfs_id = NUP_NONE;
        if let Some(ex) = &pkg.exefs {
            exefs_id = flatten_dir(
                b"exefs",
                ex,
                &mut pool,
                &mut name_map,
                &mut dirs,
                &mut files,
                &mut raw_kids,
            );
            top_children.push((b"exefs", exefs_id));
        }
        if let Some(ro) = &pkg.romfs {
            romfs_id = flatten_dir(
                b"romfs",
                ro,
                &mut pool,
                &mut name_map,
                &mut dirs,
                &mut files,
                &mut raw_kids,
            );
            top_children.push((b"romfs", romfs_id));
        }
        top_children.sort_by(|a, b| a.0.cmp(b.0));
        let first = raw_kids.len() as u32;
        let count = top_children.len() as u32;
        for (_, id) in top_children {
            raw_kids.push(id);
        }
        dirs[root_id as usize].first_kid = first;
        dirs[root_id as usize].kid_count = count;
        pkg_roots.push((root_id, exefs_id, romfs_id));
    }

    let nd = dirs.len() as u64;
    let nf = files.len() as u64;
    let npk = staged.len() as u64;
    let nkids = raw_kids.len() as u64;

    let toc_err = || NxError("NUP TOC offset overflow".into());
    let o_pkg = NUP_TOC_HEADER_SIZE;
    let o_dir = npk
        .checked_mul(NUP_PACKAGE_RECORD_SIZE)
        .and_then(|v| o_pkg.checked_add(v))
        .ok_or_else(toc_err)?;
    let o_file = nd
        .checked_mul(NUP_DIR_RECORD_SIZE)
        .and_then(|v| o_dir.checked_add(v))
        .ok_or_else(toc_err)?;
    let o_kids = nf
        .checked_mul(NUP_FILE_RECORD_SIZE)
        .and_then(|v| o_file.checked_add(v))
        .ok_or_else(toc_err)?;
    let o_pool = nkids
        .checked_mul(4)
        .and_then(|v| o_kids.checked_add(v))
        .ok_or_else(toc_err)?;
    let toc_size = o_pool.checked_add(pool.len() as u64).ok_or_else(toc_err)?;
    if toc_size > MAX_WRITE_TOC_SIZE {
        return Err(NxError("NUP TOC too large".into()));
    }
    let toc_offset = NUP_SUPERBLOCK_SIZE;
    let blob_offset = toc_offset
        .checked_add(toc_size)
        .and_then(|v| v.checked_add(15))
        .map(|v| v & !15)
        .ok_or_else(toc_err)?;

    let total_bytes: u64 = files.iter().map(|f| f.src.size).sum();
    let mut done_bytes = 0u64;
    let mut reported_bytes = 0u64;
    progress(0, total_bytes);

    let mut tmp = TmpFileGuard::create(out_nup)?;
    let mut cur_pos = blob_offset;
    let mut dedup: HashMap<(u64, [u8; 32]), u64> = HashMap::new();
    let mut shared_files = 0usize;
    let mut chunk = vec![0u8; STREAM_CHUNK_SIZE];
    let end: u64;

    {
        let out_file = tmp.file_mut()?;
        out_file
            .set_len(blob_offset)
            .map_err(|e| NxError(format!("cannot reserve NUP header: {e}")))?;

        for f in &mut files {
            check_cancelled(cancel)?;
            if f.src.size == 0 {
                f.extent_offset = 0;
                f.sha256 = Sha256::digest([]).into();
                continue;
            }
            let start = cur_pos;
            out_file
                .seek(SeekFrom::Start(start))
                .map_err(|e| NxError(format!("seek failed: {e}")))?;
            let mut hasher = Sha256::new();
            let mut rem = f.src.size;
            let mut foff = f.src.off;
            while rem > 0 {
                check_cancelled(cancel)?;
                let take = rem.min(chunk.len() as u64) as usize;
                ncas[f.src.nca_idx].read(f.src.sec, foff, &mut chunk[..take])?;
                out_file
                    .write_all(&chunk[..take])
                    .map_err(|e| NxError(format!("write failed: {e}")))?;
                hasher.update(&chunk[..take]);
                foff += take as u64;
                rem -= take as u64;
                done_bytes += take as u64;
                if done_bytes - reported_bytes >= STREAM_CHUNK_SIZE as u64
                    || done_bytes == total_bytes
                {
                    reported_bytes = done_bytes;
                    progress(done_bytes, total_bytes);
                }
            }
            let sha: [u8; 32] = hasher.finalize().into();
            f.sha256 = sha;

            if let Some(&existing_off) = dedup.get(&(f.src.size, sha)) {
                f.extent_offset = existing_off;
                shared_files += 1;
                out_file
                    .set_len(start)
                    .map_err(|e| NxError(format!("truncate failed: {e}")))?;
            } else {
                f.extent_offset = start;
                dedup.insert((f.src.size, sha), start);
                let next_aligned = start
                    .checked_add(f.src.size)
                    .and_then(|v| v.checked_add(15))
                    .map(|v| v & !15)
                    .ok_or_else(|| NxError("NUP blob offset overflow".into()))?;
                if next_aligned > start + f.src.size {
                    let pad = [0u8; 16];
                    let pad_len = (next_aligned - (start + f.src.size)) as usize;
                    out_file
                        .write_all(&pad[..pad_len])
                        .map_err(|e| NxError(format!("padding write failed: {e}")))?;
                }
                cur_pos = next_aligned;
            }
        }

        // Write package meta blocks right after the last extent (matching nximport.c).
        let mut meta_places: Vec<(u64, u32)> = Vec::with_capacity(staged.len());
        let mut cur_end = cur_pos;
        for pkg in &staged {
            check_cancelled(cancel)?;
            if pkg.meta.is_empty() {
                meta_places.push((0, 0));
            } else {
                out_file
                    .seek(SeekFrom::Start(cur_end))
                    .map_err(|e| NxError(format!("seek failed: {e}")))?;
                out_file
                    .write_all(&pkg.meta)
                    .map_err(|e| NxError(format!("meta write failed: {e}")))?;
                meta_places.push((cur_end, pkg.meta.len() as u32));
                cur_end += pkg.meta.len() as u64;
            }
        }
        end = cur_end;
        out_file
            .set_len(end)
            .map_err(|e| NxError(format!("truncate failed: {e}")))?;

        // Serialize TOC.
        let mut toc = vec![0u8; toc_size as usize];
        toc[0..4].copy_from_slice(&TOC_MAGIC);
        toc[4..8].copy_from_slice(&(npk as u32).to_le_bytes());
        toc[8..16].copy_from_slice(&nd.to_le_bytes());
        toc[16..24].copy_from_slice(&nf.to_le_bytes());
        toc[24..32].copy_from_slice(&o_pool.to_le_bytes());
        toc[32..40].copy_from_slice(&(pool.len() as u64).to_le_bytes());

        for (i, pkg) in staged.iter().enumerate() {
            let p = (o_pkg as usize) + i * 64;
            let (root_id, exefs_id, romfs_id) = pkg_roots[i];
            let (meta_off, meta_size) = meta_places[i];
            toc[p..p + 8].copy_from_slice(&pkg.title_id.to_le_bytes());
            toc[p + 8..p + 12].copy_from_slice(&root_id.to_le_bytes());
            toc[p + 12..p + 16].copy_from_slice(&exefs_id.to_le_bytes());
            toc[p + 16..p + 20].copy_from_slice(&romfs_id.to_le_bytes());
            toc[p + 20..p + 24].copy_from_slice(&pkg.version.to_le_bytes());
            toc[p + 24] = pkg.kind as u8;
            toc[p + 25] = pkg.flags;
            if meta_size > 0 {
                toc[p + 32..p + 40].copy_from_slice(&meta_off.to_le_bytes());
                toc[p + 40..p + 44].copy_from_slice(&meta_size.to_le_bytes());
            }
            let _ = pkg.program_index;
        }

        for (i, d) in dirs.iter().enumerate() {
            let p = (o_dir as usize) + i * 24;
            toc[p..p + 4].copy_from_slice(&d.name_off.to_le_bytes());
            toc[p + 4..p + 8].copy_from_slice(&d.name_len.to_le_bytes());
            toc[p + 8..p + 12].copy_from_slice(&d.first_kid.to_le_bytes());
            toc[p + 12..p + 16].copy_from_slice(&d.kid_count.to_le_bytes());
        }

        for (i, f) in files.iter().enumerate() {
            let p = (o_file as usize) + i * 80;
            toc[p..p + 4].copy_from_slice(&f.name_off.to_le_bytes());
            toc[p + 4..p + 8].copy_from_slice(&f.name_len.to_le_bytes());
            toc[p + 8..p + 16].copy_from_slice(&f.src.size.to_le_bytes());
            toc[p + 16..p + 24].copy_from_slice(&f.extent_offset.to_le_bytes());
            toc[p + 24..p + 32].copy_from_slice(&f.src.size.to_le_bytes());
            toc[p + 32..p + 64].copy_from_slice(&f.sha256);
            // codec (byte 64) = 0 (Raw), flags (byte 65) = 0.
        }

        for (i, &k) in raw_kids.iter().enumerate() {
            let p = (o_kids as usize) + i * 4;
            let resolved = if (k & 0x8000_0000) != 0 {
                (nd as u32) + (k & 0x7FFF_FFFF)
            } else {
                k
            };
            toc[p..p + 4].copy_from_slice(&resolved.to_le_bytes());
        }
        toc[o_pool as usize..].copy_from_slice(&pool);

        let toc_sha: [u8; 32] = Sha256::digest(&toc).into();
        let mut uuid_hasher = Sha256::new();
        for pkg in &staged {
            uuid_hasher.update(pkg.title_id.to_le_bytes());
            uuid_hasher.update(pkg.version.to_le_bytes());
            uuid_hasher.update([pkg.kind as u8]);
        }
        let uuid_digest: [u8; 32] = uuid_hasher.finalize().into();

        let mut sb = [0u8; NUP_SUPERBLOCK_SIZE as usize];
        sb[0..4].copy_from_slice(&NUP_MAGIC);
        sb[4..6].copy_from_slice(&(NUP_SUPERBLOCK_SIZE as u16).to_le_bytes());
        sb[6..8].copy_from_slice(&1u16.to_le_bytes());
        sb[8..16].copy_from_slice(&toc_offset.to_le_bytes());
        sb[16..24].copy_from_slice(&toc_size.to_le_bytes());
        sb[24..56].copy_from_slice(&toc_sha);
        sb[56..64].copy_from_slice(&blob_offset.to_le_bytes());
        sb[64..72].copy_from_slice(&end.to_le_bytes());
        sb[72..76].copy_from_slice(&(npk as u32).to_le_bytes());
        sb[80..96].copy_from_slice(&uuid_digest[..16]);

        check_cancelled(cancel)?;
        out_file
            .seek(SeekFrom::Start(0))
            .map_err(|e| NxError(format!("seek failed: {e}")))?;
        out_file
            .write_all(&sb)
            .map_err(|e| NxError(format!("superblock write failed: {e}")))?;
        out_file
            .write_all(&toc)
            .map_err(|e| NxError(format!("TOC write failed: {e}")))?;
    }

    progress(total_bytes, total_bytes);
    tmp.commit(out_nup)?;

    Ok(ImportReport {
        output: out_nup.to_path_buf(),
        base_title_id: base_tid,
        packages_written: staged.len(),
        files_written: files.len(),
        shared_files,
        bytes_written: done_bytes,
        file_size: end,
        sections_verified,
        blocks_verified,
    })
}
