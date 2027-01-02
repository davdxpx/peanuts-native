// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! `/proc` inspection, per-thread run-state/CPU clock, and device-model/commit queries migrated
//! from `engine/host/plat/plat_android.c`.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

/// Default Linux `vm.max_map_count` fallback when `/proc/sys/vm/max_map_count` cannot be read.
pub const DEFAULT_MAX_MAP_COUNT: i32 = 65_530;

/// Extracts field 22 (`starttime`, clock ticks after boot) from `/proc/self/stat`.
///
/// Counts fields starting after the last `)` so command names containing spaces or parentheses
/// cannot shift field indices.
pub fn parse_stat_starttime(buf: &[u8]) -> Option<u64> {
    let text = core::str::from_utf8(buf).ok()?;
    let after_comm = text.rsplit_once(')')?.1;
    let mut field = 2u32;
    for tok in after_comm.split(' ') {
        if tok.is_empty() {
            continue;
        }
        field += 1;
        if field == 22 {
            return tok.trim_end_matches(['\n', '\r']).parse::<u64>().ok();
        }
    }
    None
}

/// Computes process age in nanoseconds from `/proc/self/stat`, `_SC_CLK_TCK`, and `CLOCK_BOOTTIME`.
pub fn parse_process_age_ns(buf: &[u8], clk_tck: i64, boottime_ns: u64) -> Option<i64> {
    if clk_tck <= 0 {
        return None;
    }
    let start_ticks = parse_stat_starttime(buf)?;
    let tick_ns = 1_000_000_000u64 / (clk_tck as u64);
    let started_ns = start_ticks.checked_mul(tick_ns)?;
    Some((boottime_ns as i64).wrapping_sub(started_ns as i64))
}

/// Parses a single `/proc/self/maps` line (raw bytes, so non-UTF-8 paths never fail) and returns
/// `(start, size, prot)` if the mapping ends strictly above `addr`.
pub fn parse_maps_region_line(
    line: &[u8],
    addr: u64,
    prot_read: i32,
    prot_write: i32,
    prot_exec: i32,
) -> Option<(u64, u64, i32)> {
    let mut parts = line
        .split(|b| b.is_ascii_whitespace())
        .filter(|s| !s.is_empty());
    let range = parts.next()?;
    let perm = parts.next()?;
    let dash = range.iter().position(|&b| b == b'-')?;
    let lo_s = core::str::from_utf8(&range[..dash]).ok()?;
    let hi_s = core::str::from_utf8(&range[dash + 1..]).ok()?;
    let a = u64::from_str_radix(lo_s, 16).ok()?;
    let b = u64::from_str_radix(hi_s, 16).ok()?;
    if b <= addr {
        return None;
    }
    let mut prot = 0;
    if perm.first() == Some(&b'r') {
        prot |= prot_read;
    }
    if perm.get(1) == Some(&b'w') {
        prot |= prot_write;
    }
    if perm.get(2) == Some(&b'x') {
        prot |= prot_exec;
    }
    Some((a, b - a, prot))
}

/// Finds the first `/proc/self/maps` line ending strictly above `addr`.
///
/// Returns `(start, size, prot)` using the caller-supplied `PROT_READ` / `PROT_WRITE` /
/// `PROT_EXEC` bit values.
pub fn parse_maps_region(
    content: &[u8],
    addr: u64,
    prot_read: i32,
    prot_write: i32,
    prot_exec: i32,
) -> Option<(u64, u64, i32)> {
    for line in content.split(|&b| b == b'\n') {
        if let Some(found) = parse_maps_region_line(line, addr, prot_read, prot_write, prot_exec) {
            return Some(found);
        }
    }
    None
}

/// Counts newline bytes in a `/proc/self/maps` chunk.
pub fn count_newlines(bytes: &[u8]) -> i32 {
    let mut n = 0i32;
    for &b in bytes {
        if b == b'\n' {
            n += 1;
        }
    }
    n
}

/// Parses `/proc/sys/vm/max_map_count`, falling back to [`DEFAULT_MAX_MAP_COUNT`].
pub fn parse_max_map_count(bytes: &[u8]) -> i32 {
    let ok = core::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .filter(|&v| v > 0);
    ok.unwrap_or(DEFAULT_MAX_MAP_COUNT)
}

/// Parses resident-set pages (second integer field) from `/proc/self/statm`.
pub fn parse_statm_rss_pages(bytes: &[u8]) -> Option<u64> {
    let text = core::str::from_utf8(bytes).ok()?;
    let mut it = text.split_ascii_whitespace();
    let _total = it.next()?.parse::<u64>().ok()?;
    it.next()?.parse::<u64>().ok()
}

/// Converts `/proc/self/statm` text and page size into resident bytes, or `-1` if malformed.
pub fn footprint_bytes_from(bytes: &[u8], page_size: i64) -> i64 {
    if page_size <= 0 {
        return -1;
    }
    match parse_statm_rss_pages(bytes) {
        Some(rss) => (rss.wrapping_mul(page_size as u64)) as i64,
        None => -1,
    }
}

/// Maps the state letter in `/proc/self/task/<tid>/stat` to Mach `TH_STATE_*` numbering.
pub fn parse_task_run_state(buf: &[u8]) -> i32 {
    let Some(pos) = buf.iter().rposition(|&b| b == b')') else {
        return -1;
    };
    let Some(&ch) = buf.get(pos + 2) else {
        return -1;
    };
    match ch {
        b'R' => 1,
        b'T' | b't' => 2,
        b'S' => 3,
        b'D' => 4,
        b'Z' | b'X' => 5,
        _ => -1,
    }
}

/// Encodes Linux's per-thread CPU clock ID: `(~tid << 3) | CPUCLOCK_PERTHREAD | CPUCLOCK_SCHED`.
pub const fn thread_cpu_clock_id(tid: u32) -> i32 {
    ((!tid).wrapping_shl(3) | 4 | 2) as i32
}

/// Joins manufacturer and model with one space when both are non-empty.
pub fn format_device_model(manufacturer: &str, model: &str) -> String {
    if !manufacturer.is_empty() && !model.is_empty() {
        format!("{manufacturer} {model}")
    } else if !manufacturer.is_empty() {
        manufacturer.to_owned()
    } else {
        model.to_owned()
    }
}

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use core::ffi::{CStr, c_char, c_int};
    use core::sync::atomic::{AtomicI32, Ordering::*};

    unsafe extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    }

    fn read_small_file(path: &CStr, buf: &mut [u8]) -> Option<usize> {
        if buf.len() < 2 {
            return None;
        }
        // SAFETY: static NUL-terminated procfs path and writable stack buffer.
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len() - 1) };
        unsafe { libc::close(fd) };
        if n <= 0 {
            return None;
        }
        let len = n as usize;
        buf[len] = 0;
        Some(len)
    }

    fn write_cstr(out: *mut c_char, cap: usize, s: &str) {
        if out.is_null() || cap == 0 {
            return;
        }
        let mut keep = s.len().min(cap - 1);
        while keep > 0 && !s.is_char_boundary(keep) {
            keep -= 1;
        }
        let bytes = s.as_bytes();
        // SAFETY: caller provides writable buffer of `cap` bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), out, keep);
            out.add(keep).write(0);
        }
    }

    fn format_task_stat_path(tid: u32, buf: &mut [u8; 64]) -> usize {
        let prefix = b"/proc/self/task/";
        let suffix = b"/stat\0";
        let mut digits = [0u8; 16];
        let mut dpos = digits.len();
        let mut v = tid;
        if v == 0 {
            dpos -= 1;
            digits[dpos] = b'0';
        } else {
            while v > 0 {
                dpos -= 1;
                digits[dpos] = b'0' + (v % 10) as u8;
                v /= 10;
            }
        }
        let num = &digits[dpos..];
        let total = prefix.len() + num.len() + suffix.len();
        buf[..prefix.len()].copy_from_slice(prefix);
        buf[prefix.len()..prefix.len() + num.len()].copy_from_slice(num);
        buf[prefix.len() + num.len()..total].copy_from_slice(suffix);
        total
    }

    fn prop_get(name: &CStr) -> String {
        let mut buf = [0 as c_char; libc::PROP_VALUE_MAX as usize];
        // SAFETY: valid NUL-terminated property name and buffer of `PROP_VALUE_MAX` bytes.
        unsafe { __system_property_get(name.as_ptr(), buf.as_mut_ptr()) };
        // SAFETY: `__system_property_get` NUL-terminates `buf`.
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    fn clock_ns(clk: libc::clockid_t) -> u64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: valid `timespec` pointer.
        unsafe { libc::clock_gettime(clk, &mut ts) };
        (ts.tv_sec as u64)
            .wrapping_mul(1_000_000_000)
            .wrapping_add(ts.tv_nsec as u64)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn plat_process_age_ns() -> i64 {
        let mut buf = [0u8; 1024];
        let Some(len) = read_small_file(c"/proc/self/stat", &mut buf) else {
            return -1;
        };
        // SAFETY: standard POSIX sysconf query.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        parse_process_age_ns(&buf[..len], hz, clock_ns(libc::CLOCK_BOOTTIME)).unwrap_or(-1)
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn plat_mem_region(
        addr: u64,
        start: *mut u64,
        size: *mut u64,
        prot: *mut c_int,
    ) -> c_int {
        use std::io::{BufRead, BufReader};
        let Ok(file) = std::fs::File::open("/proc/self/maps") else {
            return -1;
        };
        let mut reader = BufReader::new(file);
        let mut line = Vec::with_capacity(256);
        let mut found = None;
        loop {
            line.clear();
            let Ok(n) = reader.read_until(b'\n', &mut line) else {
                return -1;
            };
            if n == 0 {
                break;
            }
            if let Some(hit) = parse_maps_region_line(
                &line,
                addr,
                libc::PROT_READ,
                libc::PROT_WRITE,
                libc::PROT_EXEC,
            ) {
                found = Some(hit);
                break;
            }
        }
        let Some((s, sz, p)) = found else {
            return -1;
        };
        // SAFETY: per C contract in `plat.h`.
        unsafe {
            if !start.is_null() {
                *start = s;
            }
            if !size.is_null() {
                *size = sz;
            }
            if !prot.is_null() {
                *prot = p;
            }
        }
        0
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn plat_maps_count(max: *mut c_int) -> c_int {
        static MAX_MAPS: AtomicI32 = AtomicI32::new(0);
        if !max.is_null() {
            let mut m = MAX_MAPS.load(Relaxed);
            if m == 0 {
                let mut b = [0u8; 32];
                m = match read_small_file(c"/proc/sys/vm/max_map_count", &mut b) {
                    Some(len) => parse_max_map_count(&b[..len]),
                    None => DEFAULT_MAX_MAP_COUNT,
                };
                MAX_MAPS.store(m, Relaxed);
            }
            // SAFETY: checked non-null.
            unsafe { *max = m };
        }
        // Zero allocation: at `vm.max_map_count`, malloc may need a new mapping itself.
        let fd = unsafe {
            libc::open(
                c"/proc/self/maps".as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return -1;
        }
        let mut buf = [0u8; 16_384];
        let mut total = 0i32;
        loop {
            let k = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if k < 0 {
                unsafe { libc::close(fd) };
                return -1;
            }
            if k == 0 {
                break;
            }
            total += count_newlines(&buf[..k as usize]);
        }
        unsafe { libc::close(fd) };
        total
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn plat_footprint_bytes() -> i64 {
        let mut buf = [0u8; 128];
        let Some(len) = read_small_file(c"/proc/self/statm", &mut buf) else {
            return -1;
        };
        // SAFETY: standard POSIX page size query.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as i64;
        footprint_bytes_from(&buf[..len], page)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn plat_thread_run_state(t: usize) -> c_int {
        let mut path = [0u8; 64];
        let len_path = format_task_stat_path(t as u32, &mut path);
        let mut buf = [0u8; 512];
        // SAFETY: `format_task_stat_path` writes a NUL-terminated ASCII path with no interior NUL.
        let p = unsafe { CStr::from_bytes_with_nul_unchecked(&path[..len_path]) };
        let Some(len) = read_small_file(p, &mut buf) else {
            return -1;
        };
        parse_task_run_state(&buf[..len])
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn plat_thread_cpu_us(t: usize) -> i64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let clk = thread_cpu_clock_id(t as u32) as libc::clockid_t;
        // SAFETY: valid `timespec` pointer.
        if unsafe { libc::clock_gettime(clk, &mut ts) } != 0 {
            return -1;
        }
        (ts.tv_sec as i64) * 1_000_000 + (ts.tv_nsec as i64) / 1_000
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn plat_device_model(out: *mut c_char, n: usize) {
        let maker = prop_get(c"ro.product.manufacturer");
        let model = prop_get(c"ro.product.model");
        write_cstr(out, n, &format_device_model(&maker, &model));
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn plat_build_commit(out: *mut c_char, n: usize) {
        // SAFETY: static NUL-terminated env var name.
        let p = unsafe { rt_config::env_store::pn_rt_env_get(c"DM_BUILD_COMMIT".as_ptr()) };
        if p.is_null() {
            return;
        }
        // SAFETY: `pn_rt_env_get` returns null or a valid NUL-terminated C string.
        let s = unsafe { CStr::from_ptr(p) };
        if s.to_bytes().is_empty() {
            return;
        }
        write_cstr(out, n, &s.to_string_lossy());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_starttime_and_process_age_handle_spaces_and_parens() {
        let sample =
            b"1234 (my (game) worker) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 500 999\n";
        assert_eq!(parse_stat_starttime(sample), Some(500));
        assert_eq!(
            parse_process_age_ns(sample, 100, 12_000_000_000),
            Some(7_000_000_000)
        );
        assert_eq!(parse_process_age_ns(sample, 0, 12_000_000_000), None);
        assert_eq!(parse_stat_starttime(b"1234 broken"), None);
    }

    #[test]
    fn maps_region_newlines_and_max_map_count() {
        let maps = b"\
1000-2000 ---p 00000000 00:00 0\n\
2000-5000 r-xp 00000000 00:00 0 /lib/\xff.so\n\
5000-9000 rw-p 00000000 00:00 0\n";
        assert_eq!(
            parse_maps_region(maps, 0x1500, 1, 2, 4),
            Some((0x1000, 0x1000, 0))
        );
        assert_eq!(
            parse_maps_region(maps, 0x2000, 1, 2, 4),
            Some((0x2000, 0x3000, 5))
        );
        assert_eq!(
            parse_maps_region(maps, 0x6000, 1, 2, 4),
            Some((0x5000, 0x4000, 3))
        );
        assert_eq!(parse_maps_region(maps, 0x9000, 1, 2, 4), None);
        assert_eq!(count_newlines(maps), 3);

        assert_eq!(parse_max_map_count(b"262144\n"), 262_144);
        assert_eq!(parse_max_map_count(b"0\n"), DEFAULT_MAX_MAP_COUNT);
        assert_eq!(parse_max_map_count(b"invalid"), DEFAULT_MAX_MAP_COUNT);
    }

    #[test]
    fn statm_run_state_clock_id_and_device_model() {
        assert_eq!(parse_statm_rss_pages(b"1000 250 100 0 0 0 0\n"), Some(250));
        assert_eq!(footprint_bytes_from(b"1000 250 100\n", 4096), 1_024_000);
        assert_eq!(footprint_bytes_from(b"bad", 4096), -1);
        assert_eq!(footprint_bytes_from(b"100 50", 0), -1);

        assert_eq!(parse_task_run_state(b"42 (vk (q)) R 1"), 1);
        assert_eq!(parse_task_run_state(b"42 (t) T 1"), 2);
        assert_eq!(parse_task_run_state(b"42 (t) t 1"), 2);
        assert_eq!(parse_task_run_state(b"42 (t) S 1"), 3);
        assert_eq!(parse_task_run_state(b"42 (t) D 1"), 4);
        assert_eq!(parse_task_run_state(b"42 (t) Z 1"), 5);
        assert_eq!(parse_task_run_state(b"42 (t) X 1"), 5);
        assert_eq!(parse_task_run_state(b"42 (t) ? 1"), -1);
        assert_eq!(parse_task_run_state(b"broken"), -1);

        assert_eq!(thread_cpu_clock_id(1), (((!1u32) << 3) | 6) as i32);
        assert_eq!(format_device_model("AYN", "Thor"), "AYN Thor");
        assert_eq!(format_device_model("", "Thor"), "Thor");
        assert_eq!(format_device_model("AYN", ""), "AYN");
        assert_eq!(format_device_model("", ""), "");
    }
}
