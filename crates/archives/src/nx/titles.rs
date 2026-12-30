// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//
// The titles of a container, from the .cnmt in each meta NCA's PFS0 (nx_nca.c nx_container_titles): base, update or add-on, its version, and the
// NCA ids of its program, control and data contents for program index 0.

use super::container::{Container, Entry, Kind};
use super::keys::Keys;
use super::nca::{FS_PFS0, FS_ROMFS, Nca};
use super::read_at::{u16le, u32le, u64le};
use super::{NxError, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleKind {
    Base,
    Update,
    AddOn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub title_id: u64,
    /// the application a base, update or add-on belongs to
    pub app_id: u64,
    pub kind: TitleKind,
    pub version: u32,
    /// NCA ids as hex ("" none)
    pub program: String,
    pub control: String,
    pub data: String,
}

fn hexid(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// One content record inside a `.cnmt` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentRecord {
    pub sha256: [u8; 32],
    pub id: String,
    pub size: u64,
    pub content_type: u8,
    pub program_index: u8,
}

/// Full parsed metadata of a title inside a container (CNMT hashes, sizes, program mask, NACP labels).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleDetail {
    pub title: Title,
    pub program_sha: [u8; 32],
    pub control_sha: [u8; 32],
    pub data_sha: [u8; 32],
    pub program_size: u64,
    pub control_size: u64,
    pub data_size: u64,
    pub programs: u32,
    pub meta_entry: Option<Entry>,
    pub name: String,
    pub publisher: String,
    pub display_version: String,
    pub content_records: Vec<ContentRecord>,
}

fn read_u48le(b: &[u8]) -> u64 {
    let mut tmp = [0u8; 8];
    tmp[..6].copy_from_slice(&b[..6]);
    u64::from_le_bytes(tmp)
}

fn cstr_utf8(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

/// Extracts `(name, publisher, display_version)` from a `control.nacp` buffer (0x3000..=0x4000 bytes).
/// Handles both standard uncompressed entries (16 languages) and firmware 20.0.0+ raw-deflated
/// title entries (`nacp[0x3215] == 1`, inflated bounded to `0x6000` bytes).
/// Prefers American English (index 0), falling back to the first non-empty language slot.
pub fn parse_nacp_strings(nacp: &[u8]) -> (String, String, String) {
    let mut version = String::new();
    if nacp.len() >= 0x3070 {
        let slice = &nacp[0x3060..0x3070];
        let mut k = 0;
        while k < 16 && (0x20..0x7F).contains(&slice[k]) {
            k += 1;
        }
        if k > 0 && (k == 16 || slice[k] == 0) {
            version = String::from_utf8_lossy(&slice[..k]).into_owned();
        }
    }

    let inflated: Vec<u8>;
    let (titles_buf, max_langs): (&[u8], usize) = if nacp.len() >= 0x3216 && nacp[0x3215] == 1 {
        let cl = u16le(nacp, 0) as usize;
        if cl == 0 || cl > 0x3000 - 2 {
            return (String::new(), String::new(), version);
        }
        let Ok(raw) =
            miniz_oxide::inflate::decompress_to_vec_with_limit(&nacp[2..2 + cl], 0x6000)
        else {
            return (String::new(), String::new(), version);
        };
        if raw.len() < 0x300 {
            return (String::new(), String::new(), version);
        }
        inflated = raw;
        (&inflated, 32)
    } else {
        (nacp, 16)
    };

    let mut name = String::new();
    let mut publisher = String::new();
    let langs = (titles_buf.len() / 0x300).min(max_langs);
    for i in 0..langs {
        let base = i * 0x300;
        let n = cstr_utf8(&titles_buf[base..base + 0x200]);
        let p = cstr_utf8(&titles_buf[base + 0x200..base + 0x300]);
        if name.is_empty() && !n.is_empty() {
            name = n;
        }
        if publisher.is_empty() && !p.is_empty() {
            publisher = p;
        }
        if i == 0 && !name.is_empty() && !publisher.is_empty() {
            break;
        }
    }
    (name, publisher, version)
}

/// Parses a `.cnmt` payload selecting records for `program_index` (add-ons ignore `program_index`).
pub fn parse_cnmt_for_program(b: &[u8], program_index: u8) -> Option<TitleDetail> {
    if b.len() < 0x20 {
        return None;
    }
    let kind = match b[0xC] {
        0x80 => TitleKind::Base,
        0x81 => TitleKind::Update,
        0x82 => TitleKind::AddOn,
        _ => return None,
    };
    let (title_id, version, ext, cc) = (
        u64le(b, 0),
        u32le(b, 8),
        u16le(b, 0xE) as usize,
        u16le(b, 0x10) as usize,
    );
    let app_id = if kind == TitleKind::Base {
        title_id
    } else if ext >= 8 && b.len() >= 0x28 {
        u64le(b, 0x20)
    } else {
        0
    };
    let mut t = Title {
        title_id,
        app_id,
        kind,
        version,
        program: String::new(),
        control: String::new(),
        data: String::new(),
    };
    let mut program_sha = [0u8; 32];
    let mut control_sha = [0u8; 32];
    let mut data_sha = [0u8; 32];
    let mut program_size = 0u64;
    let mut control_size = 0u64;
    let mut data_size = 0u64;
    let mut programs = 0u32;
    let mut content_records = Vec::new();
    for k in 0..cc {
        let Some(ro) = (0x20usize)
            .checked_add(ext)
            .and_then(|v| v.checked_add(0x38usize.checked_mul(k)?))
        else {
            break;
        };
        if ro + 0x38 > b.len() {
            break;
        }
        let r = &b[ro..ro + 0x38];
        let mut sha256 = [0u8; 32];
        sha256.copy_from_slice(&r[0..0x20]);
        let id = hexid(&r[0x20..0x30]);
        let size = read_u48le(&r[0x30..0x36]);
        let content_type = r[0x36];
        let idx = r[0x37];
        if content_type == 1 && idx < 32 {
            programs |= 1u32 << idx;
        }
        content_records.push(ContentRecord {
            sha256,
            id: id.clone(),
            size,
            content_type,
            program_index: idx,
        });
        if kind != TitleKind::AddOn && idx != program_index {
            continue;
        }
        match content_type {
            1 if t.program.is_empty() => {
                t.program = id;
                program_sha = sha256;
                program_size = size;
            }
            3 if t.control.is_empty() => {
                t.control = id;
                control_sha = sha256;
                control_size = size;
            }
            2 if t.data.is_empty() => {
                t.data = id;
                data_sha = sha256;
                data_size = size;
            }
            _ => {}
        }
    }
    Some(TitleDetail {
        title: t,
        program_sha,
        control_sha,
        data_sha,
        program_size,
        control_size,
        data_size,
        programs,
        meta_entry: None,
        name: String::new(),
        publisher: String::new(),
        display_version: String::new(),
        content_records,
    })
}

/// Reads a title's control NCA (`control.nacp` and icon bytes if present) without failing when absent.
pub fn open_control_nca(c: &Container, detail: &TitleDetail, keys: &Keys) -> Option<Nca> {
    if detail.title.control.is_empty() {
        return None;
    }
    let name = format!("{}.nca", detail.title.control);
    let entry = c.find(&name)?;
    let nca = Nca::open(c, entry, keys).ok()?;
    nca.key_ok().then_some(nca)
}

fn load_control_labels(c: &Container, detail: &mut TitleDetail, keys: &Keys) {
    let Some(mut ctl) = open_control_nca(c, detail, keys) else {
        return;
    };
    let Some(sec) = ctl.find_section(FS_ROMFS) else {
        return;
    };
    if ctl.prepare(sec).is_err() {
        return;
    }
    let Ok(files) = super::direct::romfs_files(&ctl, sec) else {
        return;
    };
    let Some((_, off, size)) = files
        .iter()
        .find(|(p, _, _)| p.eq_ignore_ascii_case("control.nacp"))
    else {
        return;
    };
    if !(0x3000..=0x4000).contains(size) {
        return;
    }
    let mut nacp = vec![0u8; *size as usize];
    if ctl.read(sec, *off, &mut nacp).is_err() {
        return;
    }
    let (name, publisher, version) = parse_nacp_strings(&nacp);
    detail.name = name;
    detail.publisher = publisher;
    detail.display_version = version;
}

/// Lists all titles in `c` with full CNMT hashes, sizes, program bitmasks, and NACP labels for `program_index`.
pub fn titles_detailed(c: &Container, keys: &Keys, program_index: u8) -> Result<Vec<TitleDetail>> {
    let mut out = Vec::new();
    for e in &c.entries {
        let is_cnmt_nca = e.name.len() > 9
            && e.name.as_bytes()[e.name.len() - 9..].eq_ignore_ascii_case(b".cnmt.nca");
        if !(is_cnmt_nca || c.kind == Kind::BareNca) {
            continue;
        }
        let m = match Nca::open(c, e, keys) {
            Ok(m) => m,
            Err(_) if c.kind == Kind::BareNca => continue,
            Err(err) => return Err(err),
        };
        if m.content_type != 1 {
            continue;
        }
        let Some(s) = m.find_section(FS_PFS0) else {
            return Err(NxError(format!(
                "{}: the meta NCA {} has no PFS0 section",
                c.path, e.name
            )));
        };
        let files = m.pfs0_files(s).map_err(|err| {
            if m.key_ok() {
                err
            } else {
                NxError(format!("{}: {}: {}", c.leaf(), e.name, m.key_why))
            }
        })?;
        let Some((_, off, size)) = files
            .iter()
            .find(|f| f.0.len() > 5 && f.0.ends_with(".cnmt"))
        else {
            return Err(NxError(format!("{}: no .cnmt in {}", c.path, e.name)));
        };
        if *size < 0x20 || *size > 1 << 20 {
            return Err(NxError(format!("{}: no .cnmt in {}", c.path, e.name)));
        }
        let mut b = vec![0u8; *size as usize];
        m.read(s, *off, &mut b)?;
        if let Some(mut d) = parse_cnmt_for_program(&b, program_index) {
            d.meta_entry = Some(e.clone());
            load_control_labels(c, &mut d, keys);
            out.push(d);
        }
    }
    if out.is_empty() {
        return Err(NxError(format!(
            "{}: no title metadata (.cnmt.nca) found",
            c.path
        )));
    }
    Ok(out)
}

/// The titles of a .cnmt's bytes; None for a system or delta meta, which is no title of the library
pub fn parse_cnmt(b: &[u8]) -> Option<Title> {
    parse_cnmt_for_program(b, 0).map(|d| d.title)
}

/// The titles of every meta NCA of the container (a bare NCA is its own meta)
pub fn titles(c: &Container, keys: &Keys) -> Result<Vec<Title>> {
    let mut out = Vec::new();
    for e in &c.entries {
        if !(e.name.ends_with(".cnmt.nca") || c.kind == Kind::BareNca) {
            continue;
        }
        let m = match Nca::open(c, e, keys) {
            Ok(m) => m,
            Err(_) if c.kind == Kind::BareNca => continue,
            Err(err) => return Err(err),
        };
        if m.content_type != 1 {
            continue;
        }
        let Some(s) = m.find_section(FS_PFS0) else {
            return Err(NxError(format!(
                "{}: the meta NCA {} has no PFS0 section",
                c.path, e.name
            )));
        };
        let files = m.pfs0_files(s).map_err(|err| {
            if m.key_ok() {
                err
            } else {
                NxError(format!("{}: {}: {}", c.leaf(), e.name, m.key_why))
            }
        })?;
        let Some((_, off, size)) = files
            .iter()
            .find(|f| f.0.len() > 5 && f.0.ends_with(".cnmt"))
        else {
            return Err(NxError(format!("{}: no .cnmt in {}", c.path, e.name)));
        };
        if *size < 0x20 || *size > 1 << 20 {
            return Err(NxError(format!("{}: no .cnmt in {}", c.path, e.name)));
        }
        let mut b = vec![0u8; *size as usize];
        m.read(s, *off, &mut b)?;
        if let Some(t) = parse_cnmt(&b) {
            out.push(t);
        }
    }
    if out.is_empty() {
        return Err(NxError(format!(
            "{}: no title metadata (.cnmt.nca) found",
            c.path
        )));
    }
    Ok(out)
}

/// A .cnmt of a test dump: type, title id, version, the application id (update, add-on) and records (type, program index, NCA id)
#[cfg(test)]
pub(crate) fn cnmt(
    kind: u8,
    title_id: u64,
    version: u32,
    app_id: u64,
    records: &[(u8, u8, [u8; 16])],
) -> Vec<u8> {
    let mut b = vec![0u8; 0x20];
    b[0..8].copy_from_slice(&title_id.to_le_bytes());
    b[8..12].copy_from_slice(&version.to_le_bytes());
    b[0xC] = kind;
    b[0xE..0x10].copy_from_slice(&8u16.to_le_bytes());
    b[0x10..0x12].copy_from_slice(&(records.len() as u16).to_le_bytes());
    b.extend(app_id.to_le_bytes());
    for (t, idx, id) in records {
        let mut r = vec![0u8; 0x38];
        r[0x20..0x30].copy_from_slice(id);
        r[0x36] = *t;
        r[0x37] = *idx;
        b.extend(r);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::super::testdump::{self, Sec};
    use super::*;
    use std::sync::Arc;

    #[test]
    fn cnmt_records() {
        let t = parse_cnmt(&cnmt(
            0x81,
            0x0100_AAAA_0000_B800,
            131072,
            0x0100_AAAA_0000_B000,
            &[
                (1, 1, [9; 16]),
                (1, 0, [1; 16]),
                (3, 0, [3; 16]),
                (1, 0, [7; 16]),
            ],
        ))
        .unwrap();
        assert_eq!(
            (t.kind, t.version, t.app_id),
            (TitleKind::Update, 131072, 0x0100_AAAA_0000_B000)
        );
        assert_eq!(
            t.program,
            "01".repeat(16),
            "program index 0's first program record"
        );
        assert_eq!(t.control, "03".repeat(16));
        assert_eq!(t.data, "");
        assert!(
            parse_cnmt(&cnmt(0x01, 1, 0, 0, &[])).is_none(),
            "a system title"
        );
        let a = parse_cnmt(&cnmt(
            0x82,
            0x0100_AAAA_0000_C001,
            0,
            0x0100_AAAA_0000_B000,
            &[(2, 5, [4; 16])],
        ))
        .unwrap();
        assert_eq!(
            (a.kind, a.data.as_str()),
            (TitleKind::AddOn, "04".repeat(16).as_str()),
            "an add-on's records whatever their index"
        );
    }

    #[test]
    fn titles_of_an_nsp() {
        let meta = super::super::container::pfs0(
            &[(
                "Application.cnmt",
                &cnmt(0x80, 0x0100_AAAA_0000_B000, 0, 0, &[(1, 0, [0xAA; 16])]),
            )],
            false,
        );
        let m = testdump::nca(
            1,
            0x0100_AAAA_0000_B000,
            [0; 16],
            &[Sec {
                fs_type: FS_PFS0,
                crypt_type: 3,
                data_off: 0,
                bytes: meta,
            }],
        );
        let c = Container::from_reader(
            "g.nsp".into(),
            Arc::new(testdump::nsp(&[(
                "0123456789abcdef0123456789abcdef.cnmt.nca",
                &m,
            )])),
            &testdump::keys(),
        )
        .unwrap();
        let ts = titles(&c, &testdump::keys()).unwrap();
        assert_eq!(ts.len(), 1);
        assert_eq!(
            (ts[0].kind, ts[0].title_id, ts[0].program.as_str()),
            (
                TitleKind::Base,
                0x0100_AAAA_0000_B000,
                "aa".repeat(16).as_str()
            )
        );
        let empty = Container::from_reader(
            "e.nsp".into(),
            Arc::new(testdump::nsp(&[("x.nca", b"x")])),
            &testdump::keys(),
        )
        .unwrap();
        assert_eq!(
            titles(&empty, &testdump::keys()).err().unwrap().0,
            "e.nsp: no title metadata (.cnmt.nca) found"
        );
    }
}
