// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold thread backtrace, hitch-log, and host-thread stack formatting moved from `engine/host/hle_thread.c`.

use std::fmt::Write as _;

/// Format a value matching C's `%#x` (`0` stays `"0"`, non-zero gets `"0x..."`).
fn hex_alt(v: u64) -> String {
    if v == 0 {
        "0".to_owned()
    } else {
        format!("{v:#x}")
    }
}

/// Format a resolved module+offset symbol, or raw hex address.
pub struct ModInfo {
    pub name: String,
    pub base: u64,
    pub text_end: u64,
}

pub trait DumpEnv {
    fn read_mem(&self, addr: u64, out: &mut [u8]) -> bool;
    fn resolve_mod(&self, addr: u64) -> Option<ModInfo>;
    fn dl_sym(&self, addr: u64) -> Option<String>;
}

fn read_u64_pair(env: &dyn DumpEnv, addr: u64) -> Option<(u64, u64)> {
    let mut buf = [0u8; 16];
    if !env.read_mem(addr, &mut buf) {
        return None;
    }
    let a = u64::from_le_bytes([
        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
    ]);
    let b = u64::from_le_bytes([
        buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
    ]);
    Some((a, b))
}

/// Format a single `DM_HITCH_DUMP` thread line (`hitch_log`).
#[allow(clippy::too_many_arguments)]
pub fn format_hitch_line(
    env: &dyn DumpEnv,
    handle: u32,
    name: &str,
    prio: i32,
    core: i32,
    mask: u64,
    wkind: i32,
    waddr: u64,
    wkey: u64,
    sleeping: bool,
    host_work: bool,
    rs: i32,
    svc: u32,
    lr: u64,
    have_regs: bool,
    guest: bool,
    regs_x: &[u64; 10],
    pcs: &[u64],
) -> String {
    const KINDS: [&str; 5] = ["run", "mutex", "condvar", "address", "sync"];
    let kind = KINDS.get((wkind & 7) as usize).copied().unwrap_or("run");
    let mut w = String::new();
    if have_regs {
        if guest {
            let _ = write!(
                w,
                " [x0={} x1={} x2={}",
                hex_alt(regs_x[0]),
                hex_alt(regs_x[1]),
                hex_alt(regs_x[2])
            );
            for (i, &val) in regs_x[3..].iter().enumerate() {
                let _ = write!(w, " x{}={}", 19 + i, hex_alt(val));
            }
            w.push(']');
        }
        let mut g = 0usize;
        for (k, &a) in pcs.iter().enumerate() {
            if g >= 8 || w.len() >= 820 {
                break;
            }
            if let Some(m) = env.resolve_mod(a) {
                let _ = write!(w, " {}+{}", m.name, hex_alt(a.wrapping_sub(m.base)));
                g += 1;
            } else if k > 5 {
                continue;
            } else if let Some(sym) = env.dl_sym(a) {
                let _ = write!(w, " {sym}");
            } else {
                let _ = write!(w, " {}", hex_alt(a));
            }
        }
    }
    let (lr_mod, lr_off) = match env.resolve_mod(lr) {
        Some(m) => (m.name, lr.wrapping_sub(m.base)),
        None => ("?".to_owned(), lr),
    };
    format!(
        "[dm]   {} '{}' prio {prio} core {core} mask {} {kind} {}/{}{}{} state {rs} svc {} lr={lr_mod}+{} at:{w}\n",
        hex_alt(u64::from(handle)),
        name,
        hex_alt(mask),
        hex_alt(waddr),
        hex_alt(wkey),
        if sleeping { " sleeping" } else { "" },
        if host_work { " host-work" } else { "" },
        hex_alt(u64::from(svc)),
        hex_alt(lr_off),
    )
}

/// Format guest register/memory/stack/backtrace dump for `thr_bt`.
#[allow(clippy::too_many_arguments)]
pub fn format_guest_bt(
    env: &dyn DumpEnv,
    handle: u32,
    wkind: i32,
    pc: u64,
    sp: u64,
    fp_start: u64,
    lr_start: u64,
    x19_28: &[u64; 10],
) -> String {
    let mut out = String::new();
    let h = hex_alt(u64::from(handle));
    if wkind == 0 {
        let _ = write!(out, "[dm]   {h} registers pc=");
        if let Some(pm) = env.resolve_mod(pc) {
            let _ = write!(out, "{}+{}", pm.name, hex_alt(pc.wrapping_sub(pm.base)));
        } else {
            let _ = write!(out, "{}", hex_alt(pc));
        }
        for (i, &val) in x19_28.iter().enumerate() {
            let _ = write!(out, " x{}={}", 19 + i, hex_alt(val));
        }
        out.push('\n');
        for (idx, &a) in x19_28[..2].iter().enumerate() {
            let mut raw = [0u8; 128];
            if a < 0x1_0000_0000 || !env.read_mem(a, &mut raw) {
                continue;
            }
            let vt = u64::from_le_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ]);
            let vs = match env.resolve_mod(vt) {
                Some(vm) => format!(
                    " (first 8 bytes = {}+{})",
                    vm.name,
                    hex_alt(vt.wrapping_sub(vm.base))
                ),
                None => String::new(),
            };
            let _ = write!(
                out,
                "[dm]   {h} x{} -> 128 bytes from {}{vs}: ",
                19 + idx,
                hex_alt(a)
            );
            let mut k = 0usize;
            while k + 4 <= raw.len() {
                let w = u32::from_le_bytes([raw[k], raw[k + 1], raw[k + 2], raw[k + 3]]);
                let _ = write!(out, "{w:08x} ");
                k += 4;
            }
            out.push('\n');
        }
        if env.resolve_mod(pc).is_some() && sp > 0x1_0000_0000 {
            let mut stk = [0u8; 1024];
            if env.read_mem(sp, &mut stk) {
                for r in (0..128).step_by(8) {
                    let _ = write!(out, "[dm]   {h} stack sp+{:#05x}:", r * 8);
                    for c in 0..8 {
                        let o = (r + c) * 8;
                        let v = u64::from_le_bytes([
                            stk[o],
                            stk[o + 1],
                            stk[o + 2],
                            stk[o + 3],
                            stk[o + 4],
                            stk[o + 5],
                            stk[o + 6],
                            stk[o + 7],
                        ]);
                        let _ = write!(out, " {v:016x}");
                    }
                    out.push('\n');
                }
            }
        }
    }

    let mut bt = format!("[dm]   {h} backtrace:");
    let mut fp = fp_start;
    let mut lr = lr_start;
    let mut nf = 0usize;
    for _ in 0..64 {
        if fp == 0 || nf >= 20 || bt.len() >= 984 {
            break;
        }
        if let Some(m) = env.resolve_mod(lr) {
            let _ = write!(bt, " {}+{}", m.name, hex_alt(lr.wrapping_sub(m.base)));
            nf += 1;
        }
        match read_u64_pair(env, fp) {
            Some((next_fp, next_lr)) if next_fp > fp => {
                fp = next_fp;
                lr = next_lr;
            }
            _ => break,
        }
    }
    bt.push('\n');
    out.push_str(&bt);
    out
}

/// Format guest stack words pointing into module text + callee-saved registers (`svc_thread_dump`).
pub fn format_guest_stack_words(
    env: &dyn DumpEnv,
    handle: u32,
    stk_bytes: &[u8],
    x19_28: &[u64; 10],
) -> String {
    let mut line = format!("[dm]   {} guest stack:", hex_alt(u64::from(handle)));
    let mut nfr = 0usize;
    let mut i = 0usize;
    while i + 8 <= stk_bytes.len() && nfr < 16 && line.len() < 1060 {
        let v = u64::from_le_bytes([
            stk_bytes[i],
            stk_bytes[i + 1],
            stk_bytes[i + 2],
            stk_bytes[i + 3],
            stk_bytes[i + 4],
            stk_bytes[i + 5],
            stk_bytes[i + 6],
            stk_bytes[i + 7],
        ]);
        if let Some(m) = env.resolve_mod(v) {
            if v.wrapping_sub(m.base) < m.text_end {
                let _ = write!(line, " [{i}]{}+{}", m.name, hex_alt(v.wrapping_sub(m.base)));
                nfr += 1;
            }
        }
        i += 8;
    }
    line.push_str(" |");
    for (idx, &val) in x19_28.iter().enumerate() {
        let _ = write!(line, " x{}={}", 19 + idx, hex_alt(val));
    }
    line.push('\n');
    line
}

/// Format a host thread backtrace (up to 12 frames, stripping PAC bits on non-module addresses).
pub fn format_host_bt(
    env: &dyn DumpEnv,
    tid: u32,
    tname: &str,
    pc_start: u64,
    fp_start: u64,
) -> String {
    let mut line = format!("[dm] host thread {}:{tname}", hex_alt(u64::from(tid)));
    let mut fp = fp_start;
    let mut pc = pc_start;
    for _ in 0..12 {
        if line.len() >= 1120 {
            break;
        }
        let m = env.resolve_mod(pc);
        if m.is_none() && (pc >> 39) != 0 {
            pc &= (1u64 << 39) - 1;
        }
        if let Some(m) = m {
            let _ = write!(line, " {}+{}", m.name, hex_alt(pc.wrapping_sub(m.base)));
        } else if let Some(sym) = env.dl_sym(pc) {
            let _ = write!(line, " {sym}");
        } else {
            let _ = write!(line, " {}", hex_alt(pc));
        }
        if fp == 0 {
            break;
        }
        match read_u64_pair(env, fp) {
            Some((next_fp, next_pc)) if next_fp > fp => {
                fp = next_fp;
                pc = next_pc;
            }
            _ => break,
        }
    }
    line.push('\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeEnv {
        mem: Vec<(u64, Vec<u8>)>,
    }

    impl DumpEnv for FakeEnv {
        fn read_mem(&self, addr: u64, out: &mut [u8]) -> bool {
            for (base, data) in &self.mem {
                if addr >= *base && addr + out.len() as u64 <= *base + data.len() as u64 {
                    let off = (addr - *base) as usize;
                    out.copy_from_slice(&data[off..off + out.len()]);
                    return true;
                }
            }
            false
        }

        fn resolve_mod(&self, addr: u64) -> Option<ModInfo> {
            if (0x2000_0000..0x2001_0000).contains(&addr) {
                Some(ModInfo {
                    name: "main".to_owned(),
                    base: 0x2000_0000,
                    text_end: 0x8000,
                })
            } else {
                None
            }
        }

        fn dl_sym(&self, addr: u64) -> Option<String> {
            if addr == 0x4000_1234 {
                Some("libc.so+0x1234".to_owned())
            } else {
                None
            }
        }
    }

    #[test]
    fn formats_hitch_line_and_host_bt() {
        let mut frame1 = [0u8; 16];
        frame1[0..8].copy_from_slice(&0x5000_0020u64.to_le_bytes());
        frame1[8..16].copy_from_slice(&0x2000_0040u64.to_le_bytes());
        let env = FakeEnv {
            mem: vec![(0x5000_0000, frame1.to_vec())],
        };
        let regs = [1, 2, 3, 19, 20, 21, 22, 23, 24, 25];
        let pcs = [0x2000_0100, 0x4000_1234];
        let line = format_hitch_line(
            &env,
            0x1001,
            "main",
            44,
            0,
            1,
            0,
            0,
            0,
            false,
            true,
            1,
            0x1a,
            0x2000_0020,
            true,
            true,
            &regs,
            &pcs,
        );
        assert!(line.contains("0x1001 'main' prio 44 core 0 mask 0x1 run 0/0 host-work"));
        assert!(line.contains("[x0=0x1 x1=0x2 x2=0x3 x19=0x13"));
        assert!(line.contains("main+0x100 libc.so+0x1234"));

        let hbt = format_host_bt(
            &env,
            0x77,
            " 'vk-replay'",
            0x0000_8000_4000_1234,
            0x5000_0000,
        );
        assert_eq!(
            hbt,
            "[dm] host thread 0x77: 'vk-replay' libc.so+0x1234 main+0x40\n"
        );
    }

    #[test]
    fn formats_guest_bt_and_stack_words() {
        let mut frame1 = [0u8; 16];
        frame1[0..8].copy_from_slice(&0x5000_0020u64.to_le_bytes());
        frame1[8..16].copy_from_slice(&0x2000_0200u64.to_le_bytes());
        let env = FakeEnv {
            mem: vec![(0x5000_0000, frame1.to_vec())],
        };
        let x = [0u64; 10];
        let bt = format_guest_bt(
            &env,
            0x1002,
            0,
            0x2000_0100,
            0,
            0x5000_0000,
            0x2000_0080,
            &x,
        );
        assert!(bt.contains("[dm]   0x1002 registers pc=main+0x100 x19=0"));
        assert!(bt.contains("[dm]   0x1002 backtrace: main+0x80 main+0x200\n"));

        let mut stk = [0u8; 24];
        stk[0..8].copy_from_slice(&0x2000_0100u64.to_le_bytes()); // in text
        stk[8..16].copy_from_slice(&0x2000_9000u64.to_le_bytes()); // past text_end
        stk[16..24].copy_from_slice(&0x2000_0300u64.to_le_bytes()); // in text
        let sw = format_guest_stack_words(&env, 0x1002, &stk, &x);
        assert!(sw.contains("guest stack: [0]main+0x100 [16]main+0x300 | x19=0"));
    }
}
