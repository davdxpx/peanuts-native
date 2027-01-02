// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Pure parsers for `DM_PROBE`, `DM_PROBE_LIVE`, `DM_PROBE_WATCH`, `DM_PROBE_POLL`,
//! `DM_PROBE_DUMP`, `DM_PROBE_HEAP*`, and `DM_DRS`.

/// Layout and options for sead heap inspection (`!xN`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeapCfg {
    pub raw: bool,
    pub words: bool,
    pub lay: [i64; 5],
    pub frame_vt: i64,
    pub want: Option<String>,
}

impl Default for HeapCfg {
    fn default() -> Self {
        Self {
            raw: false,
            words: false,
            lay: [0, 0x28, 0x30, 0xb0, 0xc8],
            frame_vt: -1,
            want: None,
        }
    }
}

/// Optional memory dereference/dump attached to a probe (`@[*][xN+]<off>[+<post>]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DumpSpec {
    pub deref: bool,
    pub reg: usize,
    pub offset: u32,
    pub post: i64,
}

/// Optional register equality filter (`?xN=<hex>` or `?[xN+<off>]=<hex>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FilterSpec {
    pub reg: usize,
    pub offset: Option<i64>,
    pub value: u64,
}

/// One parsed `DM_PROBE` breakpoint entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProbeEntry {
    pub module: String,
    pub offset: u64,
    pub dump: Option<DumpSpec>,
    pub filter: Option<FilterSpec>,
    pub heap_reg: Option<usize>,
}

/// Whole parsed `DM_PROBE` specification.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProbeSpec {
    pub all_regs: bool,
    pub heap_raw: bool,
    pub heap_words: bool,
    pub x2_len: usize,
    pub frame_first: u64,
    pub frame_last: u64,
    pub entries: Vec<ProbeEntry>,
}

/// Parsed `DM_PROBE_LIVE` entry (`<hex off>[?xN=<hex>]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LiveEntry {
    pub offset: u64,
    pub filter: Option<FilterSpec>,
}

/// Parsed `DM_PROBE_WATCH` range (`<hex addr>[+<hex len>]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WatchSpec {
    pub addr: u64,
    pub len: u64,
}

/// Parsed `DM_PROBE_POLL` range (`<hex addr>[+<hex len 1..=8>][=<hex val>]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PollSpec {
    pub addr: u64,
    pub len: usize,
    pub want: Option<u64>,
}

/// Parsed `DM_PROBE_DUMP` range (`module:offset:length[:file]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemDumpSpec {
    pub module: String,
    pub offset: u64,
    pub len: u64,
    pub file: Option<String>,
}

fn parse_hex_prefix(s: &str) -> (u64, &str) {
    let s = s.trim_start();
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    let end = s
        .bytes()
        .position(|b| !b.is_ascii_hexdigit())
        .unwrap_or(s.len());
    if end == 0 {
        return (0, s);
    }
    let val = u64::from_str_radix(&s[..end], 16).unwrap_or(u64::MAX);
    (val, &s[end..])
}

fn parse_dec_prefix(s: &str) -> (u64, &str) {
    let s = s.trim_start();
    let end = s
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(s.len());
    if end == 0 {
        return (0, s);
    }
    let val = s[..end].parse::<u64>().unwrap_or(u64::MAX);
    (val, &s[end..])
}

fn parse_signed_hex_prefix(s: &str) -> (i64, &str) {
    let s = s.trim_start();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (val, tail) = parse_hex_prefix(rest);
    let signed = if neg {
        0i64.wrapping_sub(val as i64)
    } else {
        val as i64
    };
    (signed, tail)
}

fn parse_dump(s: &str) -> DumpSpec {
    let (deref, mut q) = match s.strip_prefix('*') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let mut reg = 0usize;
    if let Some(after_x) = q.strip_prefix('x') {
        let (r, tail) = parse_dec_prefix(after_x);
        reg = (r as usize) & 31;
        q = tail.strip_prefix('+').unwrap_or(tail);
    }
    let (off_raw, tail) = parse_signed_hex_prefix(q);
    let offset = (off_raw as u32) & 0x00ff_ffff;
    let post = if deref {
        tail.strip_prefix('+')
            .map(|r| parse_signed_hex_prefix(r).0)
            .unwrap_or(0)
    } else {
        0
    };
    DumpSpec {
        deref,
        reg,
        offset,
        post,
    }
}

fn parse_filter(s: &str) -> Result<FilterSpec, &'static str> {
    let (br, mut q) = match s.strip_prefix('[') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let after_x = q
        .strip_prefix('x')
        .ok_or("DM_PROBE filter format: ?xN=value or ?[xN+offset]=value")?;
    let (r, tail) = parse_dec_prefix(after_x);
    let reg = (r as usize) & 31;
    q = tail;
    let offset = if br {
        let off = match q.strip_prefix('+') {
            Some(r) => {
                let (v, t) = parse_signed_hex_prefix(r);
                q = t;
                v
            }
            None => 0,
        };
        if let Some(after_br) = q.strip_prefix(']') {
            q = after_br;
        }
        Some(off)
    } else {
        None
    };
    let rhs = q.strip_prefix('=').ok_or("DM_PROBE filter missing =")?;
    let (value, _) = parse_hex_prefix(rhs);
    Ok(FilterSpec { reg, offset, value })
}

pub(crate) fn parse_probe_spec(spec: &str) -> Result<ProbeSpec, &'static str> {
    let mut out = ProbeSpec {
        frame_last: u64::MAX,
        ..Default::default()
    };
    for tok in spec.split(',') {
        if tok.is_empty() {
            continue;
        }
        let Some((mod_name, rest)) = tok.split_once(':') else {
            if tok == "all" {
                out.all_regs = true;
            } else if tok == "heapraw" {
                out.heap_raw = true;
            } else if tok == "heapwords" {
                out.heap_words = true;
            } else if let Some(hex) = tok.strip_prefix("x2=") {
                let (n, _) = parse_hex_prefix(hex);
                out.x2_len = (n as usize).min(512);
            } else if let Some(fr) = tok.strip_prefix("frames=") {
                let (first, tail) = parse_dec_prefix(fr);
                out.frame_first = first;
                out.frame_last = match tail.strip_prefix('-') {
                    Some(end) => parse_dec_prefix(end).0,
                    None => first,
                };
            } else {
                return Err(
                    "DM_PROBE format: module:offset, or the option all, x2=<hex>, heapraw, heapwords, frames=<n>[-<m>]",
                );
            }
            continue;
        };
        let (offset, _) = parse_hex_prefix(rest);
        let dump = rest.find('@').map(|i| parse_dump(&rest[i + 1..]));
        let filter = match rest.find('?') {
            Some(i) => Some(parse_filter(&rest[i + 1..])?),
            None => None,
        };
        let heap_reg = rest
            .find('!')
            .and_then(|i| rest[i + 1..].strip_prefix('x'))
            .map(|r| (parse_dec_prefix(r).0 as usize) & 31);
        out.entries.push(ProbeEntry {
            module: mod_name.to_string(),
            offset,
            dump,
            filter,
            heap_reg,
        });
    }
    Ok(out)
}

pub(crate) fn parse_live_spec(spec: &str) -> Vec<LiveEntry> {
    let mut out = Vec::new();
    for tok in spec.split(',') {
        if tok.is_empty() {
            continue;
        }
        let (offset, tail) = parse_hex_prefix(tok);
        if offset == 0 {
            continue;
        }
        let filter = tail.strip_prefix("?x").and_then(|r| {
            let (reg, rest) = parse_dec_prefix(r);
            rest.strip_prefix('=').map(|rhs| FilterSpec {
                reg: (reg as usize) & 31,
                offset: None,
                value: parse_hex_prefix(rhs).0,
            })
        });
        out.push(LiveEntry { offset, filter });
    }
    out
}

pub(crate) fn parse_watch_spec(spec: &str) -> Result<WatchSpec, &'static str> {
    let (addr, tail) = parse_hex_prefix(spec);
    let len = match tail.strip_prefix('+') {
        Some(r) => parse_hex_prefix(r).0,
        None => 8,
    };
    if addr == 0 || len == 0 {
        return Err("DM_PROBE_WATCH format: <address>[+<length>] (hex)");
    }
    Ok(WatchSpec { addr, len })
}

pub(crate) fn parse_poll_spec(spec: &str) -> Result<PollSpec, &'static str> {
    let (addr, mut tail) = parse_hex_prefix(spec);
    let len = match tail.strip_prefix('+') {
        Some(r) => {
            let (l, t) = parse_hex_prefix(r);
            tail = t;
            l
        }
        None => 4,
    };
    let want = tail.strip_prefix('=').map(|r| parse_hex_prefix(r).0);
    if addr == 0 || len == 0 || len > 8 {
        return Err("DM_PROBE_POLL format: <address>[+<length up to 8>][=<value>] (hex)");
    }
    Ok(PollSpec {
        addr,
        len: len as usize,
        want,
    })
}

pub(crate) fn parse_dump_spec(spec: &str) -> Option<MemDumpSpec> {
    let mut parts = spec.split(':');
    let module = parts.next()?.to_string();
    let offset_s = parts.next()?;
    let len_s = parts.next()?;
    if module.is_empty() || offset_s.is_empty() || len_s.is_empty() {
        return None;
    }
    let file = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
    Some(MemDumpSpec {
        module,
        offset: parse_hex_prefix(offset_s).0,
        len: parse_hex_prefix(len_s).0,
        file,
    })
}

pub(crate) fn parse_heap_cfg(
    heap: Option<&str>,
    frame_vt: Option<&str>,
    want: Option<&str>,
) -> HeapCfg {
    let mut cfg = HeapCfg::default();
    if let Some(s) = heap {
        let mut iter = s.split(',').map(|p| parse_hex_prefix(p).0 as i64);
        let mut parsed = [0i64; 5];
        let mut count = 0usize;
        for slot in &mut parsed {
            if let Some(v) = iter.next() {
                *slot = v;
                count += 1;
            }
        }
        if count == 5 {
            cfg.lay = parsed;
        }
    }
    if let Some(s) = frame_vt {
        cfg.frame_vt = parse_signed_hex_prefix(s).0;
    }
    cfg.want = want.filter(|s| !s.is_empty()).map(str::to_string);
    cfg
}

/// Packs `(min_pct, max_pct)` into `g_drs_want` (`(lo << 16) | hi`, or `0` for game's own range).
pub(crate) fn pack_drs_range(min_pct: i32, max_pct: i32) -> u32 {
    let mut lo = if min_pct < 10 { 0 } else { min_pct };
    let hi = max_pct.min(100);
    if lo > hi {
        lo = hi;
    }
    if lo > 0 {
        ((lo as u32) << 16) | (hi as u32)
    } else {
        0
    }
}

/// Parses `DM_DRS=<min %>,<max %>` using C's `sscanf("%d,%d")` clamping rules (`drs_clamp`).
pub(crate) fn parse_drs_spec(spec: &str) -> u32 {
    let mut it = spec.split(',');
    let a = it
        .next()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0);
    let b = it
        .next()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0);
    if a < 10 || b < a {
        return 0;
    }
    let hi = b.min(100);
    ((a as u32) << 16) | (hi as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_probe_options_and_entries() {
        let spec = parse_probe_spec(
            "all,heapraw,heapwords,x2=400,frames=10-20,main:4290c0@*x0+48+8?[x1+10]=deadbeef!x2",
        )
        .unwrap();
        assert!(spec.all_regs && spec.heap_raw && spec.heap_words);
        assert_eq!(spec.x2_len, 512);
        assert_eq!((spec.frame_first, spec.frame_last), (10, 20));
        assert_eq!(spec.entries.len(), 1);
        let e = &spec.entries[0];
        assert_eq!(e.module, "main");
        assert_eq!(e.offset, 0x4290c0);
        assert_eq!(
            e.dump,
            Some(DumpSpec {
                deref: true,
                reg: 0,
                offset: 0x48,
                post: 8
            })
        );
        assert_eq!(
            e.filter,
            Some(FilterSpec {
                reg: 1,
                offset: Some(0x10),
                value: 0xdead_beef
            })
        );
        assert_eq!(e.heap_reg, Some(2));
        assert!(parse_probe_spec("bogus").is_err());
        assert!(parse_probe_spec("main:10?bad").is_err());
    }

    #[test]
    fn parses_live_watch_poll_dump_heap_and_drs() {
        let live = parse_live_spec("1234,5678?x3=abc,0");
        assert_eq!(live.len(), 2);
        assert_eq!(live[0].offset, 0x1234);
        assert_eq!(live[0].filter, None);
        assert_eq!(live[1].offset, 0x5678);
        assert_eq!(
            live[1].filter,
            Some(FilterSpec {
                reg: 3,
                offset: None,
                value: 0xabc
            })
        );

        assert_eq!(
            parse_watch_spec("70001000").unwrap(),
            WatchSpec {
                addr: 0x7000_1000,
                len: 8
            }
        );
        assert_eq!(
            parse_watch_spec("70001000+10").unwrap(),
            WatchSpec {
                addr: 0x7000_1000,
                len: 0x10
            }
        );
        assert!(parse_watch_spec("0").is_err());

        assert_eq!(
            parse_poll_spec("70001000+8=3f").unwrap(),
            PollSpec {
                addr: 0x7000_1000,
                len: 8,
                want: Some(0x3f)
            }
        );
        assert!(parse_poll_spec("70001000+9").is_err());

        assert_eq!(
            parse_dump_spec("main:100:200:/tmp/a.bin"),
            Some(MemDumpSpec {
                module: "main".to_string(),
                offset: 0x100,
                len: 0x200,
                file: Some("/tmp/a.bin".to_string())
            })
        );
        assert_eq!(parse_dump_spec("main:100"), None);

        let hc = parse_heap_cfg(Some("28,38,40,e0,f8"), Some("1234"), Some("Res"));
        assert_eq!(hc.lay, [0x28, 0x38, 0x40, 0xe0, 0xf8]);
        assert_eq!(hc.frame_vt, 0x1234);
        assert_eq!(hc.want.as_deref(), Some("Res"));

        assert_eq!(pack_drs_range(9, 100), 0);
        assert_eq!(pack_drs_range(40, 120), (40 << 16) | 100);
        assert_eq!(pack_drs_range(80, 50), (50 << 16) | 50);
        assert_eq!(parse_drs_spec("40,100"), (40 << 16) | 100);
        assert_eq!(parse_drs_spec("80,50"), 0);
    }
}
