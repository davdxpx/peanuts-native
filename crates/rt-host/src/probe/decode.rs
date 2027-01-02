// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! AArch64 instruction decoding and trampoline encoding migrated from `engine/host/probe.c`.

/// `brk #0xf000` inserted at probed guest addresses.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const BRK_PROBE: u32 = 0xD43E_0000;

/// Portable snapshot of AArch64 guest registers used by [`decode_store`] and tests.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Regs {
    pub x: [u64; 29],
    pub fp: u64,
    pub lr: u64,
    pub sp: u64,
    pub v: [[u8; 16]; 32],
}

impl Regs {
    #[inline]
    pub(crate) fn xn(&self, r: usize) -> u64 {
        match r {
            31 => self.sp,
            29 => self.fp,
            30 => self.lr,
            _ => self.x[r],
        }
    }

    #[inline]
    pub(crate) fn xt(&self, r: usize) -> u64 {
        match r {
            31 => 0,
            29 => self.fp,
            30 => self.lr,
            _ => self.x[r],
        }
    }
}

/// Decoded store operation carried out by the write-watch handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DecodedStore {
    pub ea: u64,
    pub len: usize,
    pub data: [u8; 64],
    pub wb: Option<(usize, u64)>,
}

/// Decoded `CAS`/`CASA`/`CASL`/`CASAL` instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CasInsn {
    pub sz: usize,
    pub rs: usize,
    pub rn: usize,
    pub rt: usize,
}

/// Exclusive or atomic store summary for reporting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AtomicStoreInfo {
    pub is_exclusive: bool,
    pub rn: usize,
    pub sz: usize,
}

/// Encodes the 5-word trampoline slot (`orig`, `ldr x16, #8`, `br x16`, `resume_pc`).
pub(crate) fn encode_trampoline(orig_insn: u32, resume_pc: u64) -> [u32; 5] {
    [
        orig_insn,
        0x5800_0050, // ldr x16, #8
        0xD61F_0200, // br x16
        resume_pc as u32,
        (resume_pc >> 32) as u32,
    ]
}

/// Decodes AArch64 `DC ZVA`, `STP`/`STNP`, `STR`/`STUR` (GP & SIMD, imm/pre/post/register).
pub(crate) fn decode_store(insn: u32, regs: &Regs) -> Option<DecodedStore> {
    let rt = (insn & 31) as usize;
    let rn = ((insn >> 5) & 31) as usize;
    let v = (insn >> 26) & 1 != 0;
    let mut data = [0u8; 64];

    // DC ZVA: zero the 64-byte cache block.
    if (insn & 0xffff_ffe0) == 0xd50b_7420 {
        return Some(DecodedStore {
            ea: regs.xt(rt) & !63u64,
            len: 64,
            data,
            wb: None,
        });
    }

    // STP / STNP: opc 101 V 0 type L imm7.
    if (insn & 0x3a00_0000) == 0x2800_0000 {
        if insn & (1 << 22) != 0 {
            return None; // LDP
        }
        let opc = insn >> 30;
        let kind = (insn >> 23) & 3;
        let sz = if v {
            4usize << opc
        } else if opc & 2 != 0 {
            8
        } else {
            4
        };
        if (!v && opc == 1) || opc == 3 {
            return None; // STGP / LDPSW, reserved
        }
        let imm = (((insn << 10) as i32) >> 25) as i64 * (sz as i64);
        let base = regs.xn(rn);
        let ea = if kind == 1 {
            base
        } else {
            base.wrapping_add(imm as u64)
        };
        let r2 = ((insn >> 10) & 31) as usize;
        if v {
            data[..sz].copy_from_slice(&regs.v[rt][..sz]);
            data[sz..2 * sz].copy_from_slice(&regs.v[r2][..sz]);
        } else {
            let a = regs.xt(rt).to_le_bytes();
            let b = regs.xt(r2).to_le_bytes();
            data[..sz].copy_from_slice(&a[..sz]);
            data[sz..2 * sz].copy_from_slice(&b[..sz]);
        }
        let wb = (kind == 1 || kind == 3).then_some((rn, base.wrapping_add(imm as u64)));
        return Some(DecodedStore {
            ea,
            len: 2 * sz,
            data,
            wb,
        });
    }

    // STR (unsigned offset) / STUR / STR pre / post / STR (register).
    let is_unsigned = (insn & 0x3b00_0000) == 0x3900_0000;
    let is_imm9 = (insn & 0x3b20_0000) == 0x3800_0000;
    let is_reg = (insn & 0x3b20_0c00) == 0x3820_0800;
    if is_unsigned || is_imm9 || is_reg {
        let size = insn >> 30;
        let opc = (insn >> 22) & 3;
        let sz = if v {
            if opc == 0 {
                1usize << size
            } else if opc == 2 && size == 0 {
                16
            } else {
                return None;
            }
        } else if opc == 0 {
            1usize << size
        } else {
            return None;
        };
        let base = regs.xn(rn);
        let mut wb = None;
        let ea = if is_unsigned {
            base.wrapping_add((((insn >> 10) & 0xfff) as u64) * (sz as u64))
        } else if insn & (1 << 21) == 0 {
            let imm = (((insn << 11) as i32) >> 23) as i64;
            let k = (insn >> 10) & 3;
            if k == 2 {
                return None; // STTR
            }
            if k == 1 || k == 3 {
                wb = Some((rn, base.wrapping_add(imm as u64)));
            }
            if k == 1 {
                base
            } else {
                base.wrapping_add(imm as u64)
            }
        } else {
            let rm = ((insn >> 16) & 31) as usize;
            let opt = (insn >> 13) & 7;
            let shift = (insn >> 12) & 1 != 0;
            let mut x = regs.xt(rm);
            match opt {
                2 => x = u64::from(x as u32),
                6 => x = (x as i32) as i64 as u64,
                3 | 7 => {}
                _ => return None,
            }
            let off = if shift { x << sz.trailing_zeros() } else { x };
            base.wrapping_add(off)
        };
        if v {
            data[..sz].copy_from_slice(&regs.v[rt][..sz]);
        } else {
            let a = regs.xt(rt).to_le_bytes();
            data[..sz].copy_from_slice(&a[..sz]);
        }
        return Some(DecodedStore {
            ea,
            len: sz,
            data,
            wb,
        });
    }

    None
}

/// Decodes AArch64 `CAS`/`CASA`/`CASL`/`CASAL` (all sizes).
pub(crate) fn decode_cas(insn: u32) -> Option<CasInsn> {
    if (insn & 0x3fa0_7c00) != 0x08a0_7c00 {
        return None;
    }
    Some(CasInsn {
        sz: 1usize << (insn >> 30),
        rs: ((insn >> 16) & 31) as usize,
        rn: ((insn >> 5) & 31) as usize,
        rt: (insn & 31) as usize,
    })
}

/// Recognizes exclusive (`STXR`/`STLXR`/`STLR`/`STXP`/`CAS`) and atomic (`SWP`/`LD<op>`) stores.
pub(crate) fn decode_atomic_or_exclusive(insn: u32) -> Option<AtomicStoreInfo> {
    let is_exclusive = (insn & 0x3f00_0000) == 0x0800_0000;
    let is_atomic = (insn & 0x3f20_0c00) == 0x3820_0000;
    if !is_exclusive && !is_atomic {
        return None;
    }
    let mut sz = 1usize << (insn >> 30);
    if (insn & 0xbfa0_0000) == 0x8820_0000 {
        sz *= 2; // STXP / STLXP: register pair
    }
    Some(AtomicStoreInfo {
        is_exclusive,
        rn: ((insn >> 5) & 31) as usize,
        sz,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_trampoline_slot() {
        let slot = encode_trampoline(0xf942_e948, 0x0000_0070_1234_5678);
        assert_eq!(
            slot,
            [
                0xf942_e948,
                0x5800_0050,
                0xD61F_0200,
                0x1234_5678,
                0x0000_0070
            ]
        );
    }

    #[test]
    fn decodes_dc_zva_stp_str_and_rejects_ldp() {
        let mut regs = Regs {
            sp: 0x1000,
            ..Default::default()
        };
        regs.x[0] = 0x2035;
        regs.x[1] = 0x1122_3344_5566_7788;
        regs.x[2] = 0x99aa_bbcc_ddee_ff00;

        // DC ZVA x0
        let zva = decode_store(0xd50b_7420, &regs).unwrap();
        assert_eq!((zva.ea, zva.len), (0x2000, 64));
        assert!(zva.data.iter().all(|&b| b == 0));

        // STP x1, x2, [sp, #-16]! (pre-index, opc=10, V=0, type=11, L=0, imm7=-2)
        let stp_pre = 0xa9bf_0be1;
        let st = decode_store(stp_pre, &regs).unwrap();
        assert_eq!((st.ea, st.len), (0x0ff0, 16));
        assert_eq!(st.wb, Some((31, 0x0ff0)));
        assert_eq!(&st.data[..8], &regs.x[1].to_le_bytes());
        assert_eq!(&st.data[8..16], &regs.x[2].to_le_bytes());

        // LDP must return None.
        assert!(decode_store(stp_pre | (1 << 22), &regs).is_none());

        // STR x1, [x0, #0x10] (unsigned offset, size=3, V=0, opc=0, imm12=2)
        let str_u = 0xf900_0801;
        let st = decode_store(str_u, &regs).unwrap();
        assert_eq!((st.ea, st.len, st.wb), (0x2045, 8, None));
        assert_eq!(&st.data[..8], &regs.x[1].to_le_bytes());

        // STR w2, [x0, x1, lsl #2] (register offset, size=2, opt=011, S=1)
        regs.x[1] = 3;
        let str_reg = 0xb821_7802;
        let st = decode_store(str_reg, &regs).unwrap();
        assert_eq!((st.ea, st.len), (0x2035 + 12, 4));
        assert_eq!(&st.data[..4], &(regs.x[2] as u32).to_le_bytes());

        // CAS x1, x2, [x0]
        let cas = decode_cas(0xc8a1_7c02).unwrap();
        assert_eq!(
            cas,
            CasInsn {
                sz: 8,
                rs: 1,
                rn: 0,
                rt: 2
            }
        );
        assert!(decode_cas(str_u).is_none());

        // STXP w3, w1, w2, [x0]
        let ex = decode_atomic_or_exclusive(0x8823_0801).unwrap();
        assert!(ex.is_exclusive);
        assert_eq!((ex.rn, ex.sz), (0, 8));
    }
}
