// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Pure cross-platform policy for GPU-to-CPU event gates (`vka_dev.c`): word predicate,
//! idle-clock gating (`L1173`), host-stall pause (`L1188`), ban list, and drain accounting (`L1248`).

/// Maximum simultaneously pending gates in the ring.
#[cfg_attr(not(any(target_os = "android", feature = "c-host")), allow(dead_code))]
pub const NGATE: usize = 64;
/// Maximum distinct guest event words that can be banned after timing out.
pub const NGBAN: usize = 32;

/// Evaluates whether a gate's guest event word satisfies its wait condition.
///
/// `mode == 0` checks equality; non-zero checks modular `>=` (within half the 32-bit range).
#[inline]
pub const fn gate_pred(cur: u32, mode: u32, target: u32) -> bool {
    if mode == 0 {
        cur == target
    } else {
        cur.wrapping_sub(target) < 0x8000_0000
    }
}

/// Parses `DM_VK_GATE_CPU_MS` bytes into nanoseconds (`2.0 ms` when unset or empty; `0` disables).
pub fn parse_gate_cpu_ns(val: Option<&[u8]>) -> u64 {
    let ms = match val {
        Some(bytes) if !bytes.is_empty() => core::str::from_utf8(bytes)
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(0.0),
        _ => 2.0,
    };
    if ms > 0.0 { (ms * 1e6) as u64 } else { 0 }
}

/// Decision produced when polling the oldest pending gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatePollAction {
    /// Keep waiting; do not advance the queue.
    Hold,
    /// Guest event word satisfied (`why = 0`).
    OpenWord,
    /// A CPU thread waited on this gate's submission past `DM_VK_GATE_CPU_MS` (`why = 1`).
    OpenCpu,
    /// GPU finished prior work and the gate timed out while idle (`why = 2`, ban word).
    OpenTime,
}

/// Timing and wait metadata for one pending gate slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GateTiming {
    pub mode: u32,
    pub target: u32,
    pub fence: u64,
    pub t0: u64,
    pub park_ns: u64,
    /// Highest timeline value handed to the queue before this gate was queued.
    pub pre: u64,
    /// Timestamp when the GPU first finished `pre` (`0` while prior work is still running).
    pub t_idle: u64,
    /// Timestamp when a CPU wait on `>= fence` was first observed (`0` otherwise).
    pub t_cpu: u64,
}

/// Evaluates the oldest pending gate against current word, GPU completion, CPU wait, and host-stall
/// state. Updates `slot.t_idle` and `slot.t_cpu` in place.
///
/// Rules:
/// - `t_idle` starts only once `done >= slot.pre` so prior GPU work cannot trigger a false ban.
/// - While `host_hold > 0` (long host work on the present path), `t_idle` is reset to `now` so
///   the gate's timeout does not advance or ban the event.
pub fn evaluate_gate(
    slot: &mut GateTiming,
    cur_word: u32,
    now: u64,
    done: u64,
    cpu_wait_fence: u64,
    cpu_ns: u64,
    host_hold: i32,
) -> GatePollAction {
    if gate_pred(cur_word, slot.mode, slot.target) {
        return GatePollAction::OpenWord;
    }
    if slot.t_idle == 0 && done >= slot.pre {
        slot.t_idle = now;
    }
    if cpu_ns != 0 && slot.t_idle != 0 && cpu_wait_fence >= slot.fence {
        if slot.t_cpu == 0 {
            slot.t_cpu = now;
        } else if now.saturating_sub(slot.t_cpu) >= cpu_ns {
            return GatePollAction::OpenCpu;
        }
    } else {
        slot.t_cpu = 0;
    }
    if host_hold > 0 {
        if slot.t_idle != 0 {
            slot.t_idle = now;
        }
        return GatePollAction::Hold;
    }
    if slot.park_ns != 0 && slot.t_idle != 0 && now.saturating_sub(slot.t_idle) > slot.park_ns {
        return GatePollAction::OpenTime;
    }
    GatePollAction::Hold
}

/// Inserts `word_addr` into the bounded ban list if absent. Returns `true` if newly inserted.
pub fn ban_list_insert(bans: &mut Vec<usize>, word_addr: usize) -> bool {
    if bans.contains(&word_addr) || bans.len() >= NGBAN {
        return false;
    }
    bans.push(word_addr);
    true
}

/// Returns the number of gates added and not yet opened.
#[inline]
pub fn drain_remaining(gate_in: u64, gate_out: u64) -> i32 {
    gate_in.saturating_sub(gate_out) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_pred_and_cpu_ms_parsing() {
        assert!(gate_pred(5, 0, 5));
        assert!(!gate_pred(6, 0, 5));
        assert!(gate_pred(5, 1, 5));
        assert!(gate_pred(6, 1, 5));
        assert!(!gate_pred(4, 1, 5));
        assert!(gate_pred(0, 1, u32::MAX));

        assert_eq!(parse_gate_cpu_ns(None), 2_000_000);
        assert_eq!(parse_gate_cpu_ns(Some(b"")), 2_000_000);
        assert_eq!(parse_gate_cpu_ns(Some(b"0")), 0);
        assert_eq!(parse_gate_cpu_ns(Some(b"-1")), 0);
        assert_eq!(parse_gate_cpu_ns(Some(b"3.5")), 3_500_000);
        assert_eq!(parse_gate_cpu_ns(Some(b"bad")), 0);
    }

    #[test]
    fn timeout_clock_waits_for_prior_gpu_work() {
        let mut s = GateTiming {
            mode: 0,
            target: 1,
            fence: 10,
            t0: 100,
            park_ns: 200,
            pre: 9,
            t_idle: 0,
            t_cpu: 0,
        };
        // Prior submission 9 still running: even past park_ns from t0, clock does not start.
        assert_eq!(
            evaluate_gate(&mut s, 0, 500, 8, 0, 2_000_000, 0),
            GatePollAction::Hold
        );
        assert_eq!(s.t_idle, 0);

        // Once GPU reaches pre (9), t_idle starts at now=600.
        assert_eq!(
            evaluate_gate(&mut s, 0, 600, 9, 0, 2_000_000, 0),
            GatePollAction::Hold
        );
        assert_eq!(s.t_idle, 600);

        // Exactly at park_ns (800 - 600 == 200) still holds; strictly past (801) opens by time.
        assert_eq!(
            evaluate_gate(&mut s, 0, 800, 9, 0, 2_000_000, 0),
            GatePollAction::Hold
        );
        assert_eq!(
            evaluate_gate(&mut s, 0, 801, 9, 0, 2_000_000, 0),
            GatePollAction::OpenTime
        );
    }

    #[test]
    fn host_stall_pauses_gate_timeout_and_resets_idle_clock() {
        let mut s = GateTiming {
            mode: 0,
            target: 1,
            fence: 10,
            t0: 0,
            park_ns: 200,
            pre: 5,
            t_idle: 100,
            t_cpu: 0,
        };
        // Host stall (e.g. framegen rebuild) holds the gate and resets t_idle to now=500.
        assert_eq!(
            evaluate_gate(&mut s, 0, 500, 5, 0, 2_000_000, 1),
            GatePollAction::Hold
        );
        assert_eq!(s.t_idle, 500);

        // After host stall ends, full park_ns runs again from 500.
        assert_eq!(
            evaluate_gate(&mut s, 0, 700, 5, 0, 2_000_000, 0),
            GatePollAction::Hold
        );
        assert_eq!(
            evaluate_gate(&mut s, 0, 701, 5, 0, 2_000_000, 0),
            GatePollAction::OpenTime
        );
    }

    #[test]
    fn cpu_wait_ban_list_and_drain_accounting() {
        let mut s = GateTiming {
            mode: 0,
            target: 42,
            fence: 12,
            t0: 0,
            park_ns: 1_000,
            pre: 10,
            t_idle: 10,
            t_cpu: 0,
        };
        assert_eq!(
            evaluate_gate(&mut s, 0, 50, 10, 12, 100, 0),
            GatePollAction::Hold
        );
        assert_eq!(s.t_cpu, 50);
        assert_eq!(
            evaluate_gate(&mut s, 0, 149, 10, 12, 100, 0),
            GatePollAction::Hold
        );
        assert_eq!(
            evaluate_gate(&mut s, 0, 150, 10, 12, 100, 0),
            GatePollAction::OpenCpu
        );
        assert_eq!(
            evaluate_gate(&mut s, 42, 151, 10, 12, 100, 0),
            GatePollAction::OpenWord
        );

        let mut bans = Vec::new();
        for i in 0..NGBAN {
            assert!(ban_list_insert(&mut bans, i + 1));
        }
        assert!(!ban_list_insert(&mut bans, 1));
        assert!(!ban_list_insert(&mut bans, 999));
        assert_eq!(bans.len(), NGBAN);

        assert_eq!(drain_remaining(5, 2), 3);
        assert_eq!(drain_remaining(5, 5), 0);
        assert_eq!(drain_remaining(2, 5), 0);
    }
}
