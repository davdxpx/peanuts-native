// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold formatting, SVC classification, and `[lockspin]` reporting moved from `engine/host/hle_thread.c`.

use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const WAIT_KINDS: [&str; 5] = ["", "mutex", "condvar", "address", "sync"];
const LOCKSPIN_INTERVAL_NS: u64 = 10_000_000_000;

static LOCKSPIN_NEXT: AtomicU64 = AtomicU64::new(0);
static LOCKSPIN_LAST: Mutex<[u64; 7]> = Mutex::new([0; 7]);

/// Format a value matching C's `%#x` (`0` stays `"0"`, non-zero gets `"0x..."`).
fn hex_alt(v: u64) -> String {
    if v == 0 {
        "0".to_owned()
    } else {
        format!("{v:#x}")
    }
}

/// Whether `num` is a synchronization SVC recorded in each thread's history ring.
pub fn hist_svc(num: i32) -> bool {
    matches!(
        num,
        0x09 | 0x11
            | 0x12
            | 0x17
            | 0x18
            | 0x19
            | 0x1A
            | 0x1B
            | 0x1C
            | 0x1D
            | 0x32
            | 0x34
            | 0x35
    )
}

/// Parse `DM_HITCH_DUMP=<ms>[:<s>]` into `(limit_ns, skip_ns)`.
pub fn parse_hitch_env(spec: &str) -> Option<(u64, u64)> {
    let parse_leading_i32 = |s: &str| -> i64 {
        let s = s.trim_start();
        let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
            (true, r)
        } else if let Some(r) = s.strip_prefix('+') {
            (false, r)
        } else {
            (false, s)
        };
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return 0;
        }
        let v = rest[..digits].parse::<i64>().unwrap_or(0);
        if neg { -v } else { v }
    };
    let lim_ms = parse_leading_i32(spec);
    if lim_ms <= 0 {
        return None;
    }
    let skip_s = match spec.split_once(':') {
        Some((_, tail)) => parse_leading_i32(tail).max(0) as u64,
        None => 0,
    };
    Some((
        (lim_ms as u64).saturating_mul(1_000_000),
        skip_s.saturating_mul(1_000_000_000),
    ))
}

/// Format a `[lockspin]` summary line from deltas over `dt_ns`.
pub fn format_lock_spin_line(dt_ns: u64, d: &[u64; 7]) -> String {
    format!(
        "[lockspin] {:.1} s: ArbitrateLock {} calls, {} slept; spins {}: {} ended by the unlock, {} by the owner stopping, {} timed out; {:.1} ms spinning",
        dt_ns as f64 / 1e9,
        d[0],
        d[1],
        d[2],
        d[3],
        d[4],
        d[5],
        d[6] as f64 / 1e6
    )
}

/// Check the 10-second `[lockspin]` interval using a lock-free fast path.
/// Only one thread emits a line per interval.
pub fn lock_spin_report_due(now_ns: u64, counts: &[u64; 7]) -> Option<String> {
    let next = LOCKSPIN_NEXT.load(Ordering::Relaxed);
    if next == 0 {
        let _ = LOCKSPIN_NEXT.compare_exchange(
            0,
            now_ns.saturating_add(LOCKSPIN_INTERVAL_NS),
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
        return None;
    }
    if now_ns < next {
        return None;
    }
    let target = now_ns.saturating_add(LOCKSPIN_INTERVAL_NS);
    if LOCKSPIN_NEXT
        .compare_exchange(next, target, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return None;
    }
    let mut last = match LOCKSPIN_LAST.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut d = [0u64; 7];
    for i in 0..7 {
        d[i] = counts[i].wrapping_sub(last[i]);
        last[i] = counts[i];
    }
    let dt_ns = now_ns.wrapping_sub(next).wrapping_add(LOCKSPIN_INTERVAL_NS);
    Some(format_lock_spin_line(dt_ns, &d))
}

/// Format `dm_thread_describe` output for a live thread.
pub fn format_thread_describe(name: &str, prio: i32, core: i32, mask: u64) -> String {
    format!("'{name}' (priority {prio}, core {core}, mask {})", hex_alt(mask))
}

/// Format `dm_guest_wait_take`'s `what` attribution string.
pub fn format_guest_wait_what(
    kind: i32,
    max_ns: u64,
    by_handle: u32,
    by_name: &str,
    has_by: bool,
    raw_by: u32,
) -> String {
    if max_ns < 20_000_000 {
        return String::new();
    }
    let k = if (0..=4).contains(&kind) {
        WAIT_KINDS[kind as usize]
    } else {
        WAIT_KINDS[0]
    };
    if has_by {
        format!("{k}, ended by {} '{by_name}'", hex_alt(u64::from(by_handle)))
    } else if raw_by != 0 {
        format!("{k}, ended by an exited thread")
    } else {
        format!("{k}, ended by a host thread or its timeout")
    }
}

/// Format `svc_thread_crashed`'s single-line summary.
#[allow(clippy::too_many_arguments)]
pub fn format_crashed(
    handle: u32,
    name: &str,
    last_svc: i32,
    mod_name: Option<&str>,
    mod_off: u64,
    last_lr: u64,
    svcs: &[u8],
    nsvcs: u32,
) -> String {
    let mut s = match mod_name {
        Some(m) => format!(
            "thread {} '{name}', last svc {} from {m}+{}, last svcs",
            hex_alt(u64::from(handle)),
            hex_alt(last_svc as u32 as u64),
            hex_alt(mod_off)
        ),
        None => format!(
            "thread {} '{name}', last svc {} from {}, last svcs",
            hex_alt(u64::from(handle)),
            hex_alt(last_svc as u32 as u64),
            hex_alt(last_lr)
        ),
    };
    if nsvcs == 0 || svcs.is_empty() {
        s.push_str(" none");
        return s;
    }
    let start = nsvcs.saturating_sub(8);
    for i in start..nsvcs {
        let v = svcs[(i & 7) as usize];
        let _ = write!(s, " {}", hex_alt(u64::from(v)));
    }
    s
}

/// Format the lifetime phrase of a thread in `svc_thread_dump`.
pub fn format_life(
    exited: bool,
    born_ns: u64,
    born_tick: u32,
    exit_ns: u64,
    exit_tick: u32,
    now_ns: u64,
) -> String {
    if exited {
        let age_s = now_ns.wrapping_sub(exit_ns) as f64 / 1e9;
        format!(" created at tick {born_tick}, exited at tick {exit_tick} ({age_s:.1} s ago)")
    } else if born_ns == 0 {
        " present since process start".to_owned()
    } else {
        let age_s = now_ns.wrapping_sub(born_ns) as f64 / 1e9;
        format!(" created at tick {born_tick} ({age_s:.1} s ago)")
    }
}

/// Format `raw` bytes as space-separated 32-bit little-endian lowercase hex words.
pub fn format_hex_words(raw: &[u8]) -> String {
    let mut s = String::with_capacity((raw.len() / 4) * 9);
    let mut i = 0usize;
    while i + 4 <= raw.len() {
        let word = u32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
        let _ = write!(s, "{word:08x} ");
        i += 4;
    }
    s
}

/// Format the `wait:` prefix line of `svc_thread_dump`.
pub fn format_dump_wait_head(wait_ns: u64, timeout_ns: i64) -> String {
    let wait_s = wait_ns as f64 / 1e9;
    if timeout_ns < 0 {
        format!("waiting {wait_s:.3} s, timeout none")
    } else {
        format!("waiting {wait_s:.3} s, timeout {:.3} ms", timeout_ns as f64 / 1e6)
    }
}

/// Format the `sched:` flags base line of `svc_thread_dump`.
#[allow(clippy::too_many_arguments)]
pub fn format_dump_sched_flags(
    runnable: bool,
    sleeping: bool,
    native_wait: i32,
    pause_req: bool,
    world: bool,
    paused: bool,
    host_work: bool,
    cancel_no_wait: bool,
) -> String {
    let mut s = String::from(if runnable { "runnable" } else { "not runnable" });
    if sleeping {
        s.push_str(", sleeping");
    }
    if native_wait != 0 {
        let _ = write!(s, ", in a native wait (depth {native_wait})");
    }
    if pause_req {
        let who = if world {
            "a stop of all threads"
        } else {
            "the game"
        };
        let state = if paused {
            "stopped"
        } else {
            "not stopped yet"
        };
        let _ = write!(s, ", pause asked for by {who} ({state})");
    }
    if host_work {
        s.push_str(", in host GPU work");
    }
    if cancel_no_wait {
        s.push_str(", a cancel is pending");
    }
    s
}

/// Format one history entry for `svc_thread_dump`.
#[allow(clippy::too_many_arguments)]
pub fn format_dump_hist_item(
    age_ns: u64,
    svc: u16,
    a0: u64,
    a1: u64,
    res: u32,
    dur_ns: u64,
    by: u32,
    nmade: u16,
) -> String {
    let mut s = format!(
        " | -{:.3}s {}({}, {}) = {}",
        age_ns as f64 / 1e9,
        hex_alt(u64::from(svc)),
        hex_alt(a0),
        hex_alt(a1),
        hex_alt(u64::from(res))
    );
    if dur_ns != 0 {
        let _ = write!(
            s,
            " blocked {:.3} ms ended by {}",
            dur_ns as f64 / 1e6,
            hex_alt(u64::from(by))
        );
    }
    if matches!(svc, 0x11 | 0x1B | 0x1C | 0x1D | 0x35) || nmade != 0 {
        let _ = write!(s, " made {nmade}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hist_svc_matches_exact_sync_set() {
        for s in [
            0x09, 0x11, 0x12, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x32, 0x34, 0x35,
        ] {
            assert!(hist_svc(s), "missing {s:#x}");
        }
        for s in [0x08, 0x0A, 0x0B, 0x0C, 0x0D, 0x16, 0x1E, 0x45] {
            assert!(!hist_svc(s), "unexpected {s:#x}");
        }
    }

    #[test]
    fn parses_hitch_dump_env() {
        assert_eq!(parse_hitch_env("0"), None);
        assert_eq!(parse_hitch_env("-5"), None);
        assert_eq!(parse_hitch_env("250"), Some((250_000_000, 0)));
        assert_eq!(parse_hitch_env("100:12"), Some((100_000_000, 12_000_000_000)));
        assert_eq!(parse_hitch_env("50:bad"), Some((50_000_000, 0)));
    }

    #[test]
    fn formats_lockspin_describe_wait_and_crashed() {
        let ls = format_lock_spin_line(10_000_000_000, &[10, 2, 4, 3, 1, 0, 1_500_000]);
        assert_eq!(
            ls,
            "[lockspin] 10.0 s: ArbitrateLock 10 calls, 2 slept; spins 4: 3 ended by the unlock, 1 by the owner stopping, 0 timed out; 1.5 ms spinning"
        );
        assert_eq!(
            format_thread_describe("job", 44, 1, 0x2),
            "'job' (priority 44, core 1, mask 0x2)"
        );
        assert_eq!(format_guest_wait_what(1, 10_000, 0, "", false, 0), "");
        assert_eq!(
            format_guest_wait_what(2, 25_000_000, 0x1002, "w", true, 0x1002),
            "condvar, ended by 0x1002 'w'"
        );
        assert_eq!(
            format_guest_wait_what(3, 25_000_000, 0, "", false, 0x1099),
            "address, ended by an exited thread"
        );
        assert_eq!(
            format_guest_wait_what(4, 25_000_000, 0, "", false, 0),
            "sync, ended by a host thread or its timeout"
        );
        let ring = [0x1a, 0x1b, 0x1c, 0x1d, 0x11, 0x12, 0x17, 0x18];
        assert_eq!(
            format_crashed(0x1001, "main", 0x1c, Some("main"), 0x20, 0, &ring, 10),
            "thread 0x1001 'main', last svc 0x1c from main+0x20, last svcs 0x1c 0x1d 0x11 0x12 0x17 0x18 0x1a 0x1b"
        );
        assert_eq!(
            format_crashed(0x1001, "main", 0, None, 0, 0x1234, &ring, 0),
            "thread 0x1001 'main', last svc 0 from 0x1234, last svcs none"
        );
    }

    #[test]
    fn formats_life_hex_wait_sched_and_hist() {
        assert_eq!(
            format_life(false, 0, 0, 0, 0, 100),
            " present since process start"
        );
        assert_eq!(
            format_life(false, 1_000_000_000, 5, 0, 0, 3_500_000_000),
            " created at tick 5 (2.5 s ago)"
        );
        assert_eq!(
            format_life(true, 0, 1, 2_000_000_000, 9, 4_000_000_000),
            " created at tick 1, exited at tick 9 (2.0 s ago)"
        );
        assert_eq!(
            format_hex_words(&[0x78, 0x56, 0x34, 0x12, 1, 0, 0, 0]),
            "12345678 00000001 "
        );
        assert_eq!(
            format_dump_wait_head(1_500_000_000, -1),
            "waiting 1.500 s, timeout none"
        );
        assert_eq!(
            format_dump_wait_head(500_000_000, 2_500_000),
            "waiting 0.500 s, timeout 2.500 ms"
        );
        assert_eq!(
            format_dump_sched_flags(false, true, 2, true, true, false, true, true),
            "not runnable, sleeping, in a native wait (depth 2), pause asked for by a stop of all threads (not stopped yet), in host GPU work, a cancel is pending"
        );
        assert_eq!(
            format_dump_hist_item(1_250_000_000, 0x1d, 0x100, 1, 0, 0, 0, 2),
            " | -1.250s 0x1d(0x100, 0x1) = 0 made 2"
        );
        assert_eq!(
            format_dump_hist_item(500_000_000, 0x1a, 0x200, 0, 0xEA01, 4_000_000, 0x1002, 0),
            " | -0.500s 0x1a(0x200, 0) = 0xea01 blocked 4.000 ms ended by 0x1002"
        );
    }
}
