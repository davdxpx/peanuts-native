// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! AArch64 load-time text scanning and patching helpers moved from `engine/host/loader.c`.

/// Scan `sdk` text words for NVN2's `nvnDeviceGetInteger` switch (`mov w0, #231` plus `cmp`, `adrp+add`, `adr`, `ldrb`, `br`).
/// Returns `(table_addr, cases_addr, last_item)` when the table lies inside `[ro_start, ro_end)`.
pub fn nvn2_find_switch(
    words: &[u32],
    text_base: usize,
    ro_start: usize,
    ro_end: usize,
) -> Option<(usize, usize, u32)> {
    let n = words.len();
    if n < 18 {
        return None;
    }
    for p in 8..(n - 9) {
        if words[p] != 0x5280_1CE0 {
            continue; // mov w0, #231
        }
        let mut tb: Option<usize> = None;
        let mut adr: Option<usize> = None;
        let mut lim: i32 = -1;
        let mut ldrb = false;
        let mut br = false;
        for q in (p - 8)..=(p + 8) {
            let w = words[q];
            if (w & 0xFFC0_001F) == 0x7100_001F {
                lim = ((w >> 10) & 0xFFF) as i32; // cmp wN, #imm
            } else if (w & 0x9F00_0000) == 0x9000_0000
                && (words[q + 1] & 0xFFC0_0000) == 0x9100_0000
            {
                let mut pg = (((w >> 3) & 0x1F_FFFC) | ((w >> 29) & 3)) as i64;
                if (pg & 0x10_0000) != 0 {
                    pg -= 0x20_0000;
                }
                let pc = text_base.wrapping_add(q * 4);
                let page = pc & !0xFFFusize;
                let off = (pg * 4096) as isize as usize;
                let add_imm = ((words[q + 1] >> 10) & 0xFFF) as usize;
                tb = Some(page.wrapping_add(off).wrapping_add(add_imm));
            } else if (w & 0x9F00_0000) == 0x1000_0000 {
                let mut off = (((w >> 3) & 0x1F_FFFC) | ((w >> 29) & 3)) as i64;
                if (off & 0x10_0000) != 0 {
                    off -= 0x20_0000;
                }
                let pc = text_base.wrapping_add(q * 4);
                adr = Some(pc.wrapping_add(off as isize as usize));
            } else if (w & 0xFFE0_FC00) == 0x3860_6800 {
                ldrb = true; // ldrb wK, [xT, xI]
            } else if (w & 0xFFFF_FC1F) == 0xD61F_0000 {
                br = true; // br
            }
        }
        let (tb_addr, adr_addr) = match (tb, adr) {
            (Some(t), Some(a)) if lim > 1 && ldrb && br => (t, a),
            _ => continue,
        };
        if tb_addr < ro_start {
            continue;
        }
        if tb_addr
            .checked_add(lim as usize)
            .is_none_or(|end| end >= ro_end)
        {
            continue;
        }
        return Some((tb_addr, adr_addr, lim as u32));
    }
    None
}

/// Decode a constant switch case (`mov w0, #imm16; b`).
pub fn nvn2_decode_item(case_w0: u32, case_w1: u32) -> Option<i32> {
    if (case_w0 & 0xFFE0_001F) != 0x5280_0000 || (case_w1 & 0xFC00_0000) != 0x1400_0000 {
        return None;
    }
    Some(((case_w0 >> 5) & 0xFFFF) as i32)
}

/// Rewrite `RETAB` (`0xD65F0FFF`) and `RETAA` (`0xD65F0BFF`) to `RET` (`0xD65F03C0`).
pub fn pac_patch_text(words: &mut [u32]) -> usize {
    let mut cnt = 0usize;
    for w in words.iter_mut() {
        if *w == 0xD65F_0FFF || *w == 0xD65F_0BFF {
            *w = 0xD65F_03C0;
            cnt += 1;
        }
    }
    cnt
}

/// Switch `FiberImplByHorizon::Initialize` (`pacia x16, x9; pacia x17, x9`) and
/// `DispatchFiberContext` (`pacga x2, x30, x2; ...; autiasp`) from APIAKey to APIBKey.
pub fn fiber_pac_apply(words: &mut [u32]) -> Option<(usize, usize)> {
    let n = words.len();
    if n <= 0x90 {
        return None;
    }
    for i in 0..(n - 0x90) {
        if words[i] != 0xDAC1_0130 || words[i + 4] != 0xDAC1_0131 {
            continue;
        }
        let end = n.min(i + 0x100);
        for j in (i + 0x40)..end {
            if words[j - 3] == 0x9AC2_33C2 && words[j] == 0xD503_23BF {
                words[i] = 0xDAC1_0530; // pacib x16, x9
                words[i + 4] = 0xDAC1_0531; // pacib x17, x9
                words[j] = 0xD503_23FF; // autibsp
                return Some((i * 4, j * 4));
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSpec {
    Original,
    Size(u32, u32),
    Invalid,
}

/// Parse `DM_WINDOW_SIZE` (`<w>x<h>` or `original`).
pub fn window_parse_size(spec: Option<&str>) -> WindowSpec {
    let s = match spec {
        None | Some("") | Some("original") => return WindowSpec::Original,
        Some(s) => s,
    };
    let (w_s, h_s) = match s.split_once('x') {
        Some(pair) => pair,
        None => return WindowSpec::Invalid,
    };
    if w_s.is_empty()
        || h_s.is_empty()
        || !w_s.bytes().all(|b| b.is_ascii_digit())
        || !h_s.bytes().all(|b| b.is_ascii_digit())
    {
        return WindowSpec::Invalid;
    }
    let w = match w_s.parse::<u32>() {
        Ok(v) if v > 0 => v,
        _ => return WindowSpec::Invalid,
    };
    let h = match h_s.parse::<u32>() {
        Ok(v) if v > 0 => v,
        _ => return WindowSpec::Invalid,
    };
    WindowSpec::Size(w, h)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowPatchResult {
    Patched { old_w: u32, old_h: u32 },
    OutOfRange(usize), // 1 = width fn, 2 = height fn
    BadShape { idx: usize, w0: u32, w1: u32 },
}

impl WindowPatchResult {
    /// Format the diagnostic log line for a rejected window-size patch.
    pub fn error_message(self, wfn: u64, hfn: u64) -> Option<String> {
        match self {
            Self::Patched { .. } => None,
            Self::OutOfRange(idx) => {
                let off = if idx == 1 { wfn } else { hfn };
                Some(format!(
                    "[RED] window_fn: main+{off:#x} is outside main's text; the window stays the pack's"
                ))
            }
            Self::BadShape { idx, w0, w1 } => {
                let off = if idx == 1 { wfn } else { hfn };
                Some(format!(
                    "[RED] window_fn: main+{off:#x} is {w0:08x} {w1:08x}, not movz w0,#imm; ret: the window stays the pack's"
                ))
            }
        }
    }
}

/// Verify and patch both `movz w0, #imm; ret` window-size functions atomically (checks both before writing).
pub fn window_patch_pair(
    words: &mut [u32],
    text_end: u64,
    wfn: u64,
    hfn: u64,
    w: u32,
    h: u32,
) -> WindowPatchResult {
    let fns = [wfn, hfn];
    let mut old = [0u32; 2];
    for (idx, &off) in fns.iter().enumerate() {
        if (off & 3) != 0 || off.checked_add(8).is_none_or(|e| e > text_end) {
            return WindowPatchResult::OutOfRange(idx + 1);
        }
        let wi = (off / 4) as usize;
        if wi + 1 >= words.len() {
            return WindowPatchResult::OutOfRange(idx + 1);
        }
        let w0 = words[wi];
        let w1 = words[wi + 1];
        if (w0 & 0xFFE0_001F) != 0x5280_0000 || w1 != 0xD65F_03C0 {
            return WindowPatchResult::BadShape {
                idx: idx + 1,
                w0,
                w1,
            };
        }
        old[idx] = (w0 >> 5) & 0xFFFF;
    }
    words[(wfn / 4) as usize] = 0x5280_0000 | (w << 5);
    words[(hfn / 4) as usize] = 0x5280_0000 | (h << 5);
    WindowPatchResult::Patched {
        old_w: old[0],
        old_h: old[1],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pac_patch_rewrites_retaa_and_retab_only() {
        let mut words = [0xD65F_0FFF, 0xD65F_0BFF, 0xD65F_03C0, 0xD503_201F];
        assert_eq!(pac_patch_text(&mut words), 2);
        assert_eq!(words, [0xD65F_03C0, 0xD65F_03C0, 0xD65F_03C0, 0xD503_201F]);
    }

    #[test]
    fn fiber_pac_switches_keys_when_both_signatures_match() {
        let mut words = vec![0xD503_201Fu32; 0x100];
        words[0x10] = 0xDAC1_0130;
        words[0x14] = 0xDAC1_0131;
        words[0x60 - 3] = 0x9AC2_33C2;
        words[0x60] = 0xD503_23BF;
        assert_eq!(fiber_pac_apply(&mut words), Some((0x40, 0x180)));
        assert_eq!(words[0x10], 0xDAC1_0530);
        assert_eq!(words[0x14], 0xDAC1_0531);
        assert_eq!(words[0x60], 0xD503_23FF);
        // Second call finds nothing left to patch.
        assert_eq!(fiber_pac_apply(&mut words), None);
    }

    #[test]
    fn window_size_parser_and_patcher() {
        assert_eq!(window_parse_size(None), WindowSpec::Original);
        assert_eq!(window_parse_size(Some("")), WindowSpec::Original);
        assert_eq!(window_parse_size(Some("original")), WindowSpec::Original);
        assert_eq!(
            window_parse_size(Some("1920x1080")),
            WindowSpec::Size(1920, 1080)
        );
        assert_eq!(window_parse_size(Some("0x1080")), WindowSpec::Invalid);
        assert_eq!(window_parse_size(Some("1920x1080x")), WindowSpec::Invalid);
        assert_eq!(window_parse_size(Some("bad")), WindowSpec::Invalid);

        let mut words = [0x5281_6800, 0xD65F_03C0, 0x5280_CA80, 0xD65F_03C0]; // 2880, 1620
        assert_eq!(
            window_patch_pair(&mut words, 16, 0, 8, 1920, 1080),
            WindowPatchResult::Patched {
                old_w: 2880,
                old_h: 1620
            }
        );
        assert_eq!(words[0], 0x5280_F000);
        assert_eq!(words[2], 0x5280_8700);
        // Bad second function leaves first untouched.
        let mut bad = [0x5281_6800, 0xD65F_03C0, 0x5280_CA80, 0xD503_201F];
        assert_eq!(
            window_patch_pair(&mut bad, 16, 0, 8, 1280, 720),
            WindowPatchResult::BadShape {
                idx: 2,
                w0: 0x5280_CA80,
                w1: 0xD503_201F
            }
        );
        assert_eq!(bad[0], 0x5281_6800);
        assert_eq!(
            window_patch_pair(&mut bad, 12, 0, 8, 1280, 720),
            WindowPatchResult::OutOfRange(2)
        );
    }

    #[test]
    fn nvn2_switch_scan_and_decode() {
        let mut words = vec![0xD503_201Fu32; 32];
        let text_base = 0x1_0000usize;
        let ro_start = 0x1_1000usize;
        let ro_end = 0x1_2000usize;
        // At p=12: mov w0, #231
        words[8] = 0xB000_0001; // adrp x1, +0x1000 -> page 0x1_1000
        words[9] = 0x9100_8021; // add x1, x1, #0x20 -> 0x1_1020
        words[10] = 0x7100_141F; // cmp w0, #5
        words[11] = 0x1000_0402; // adr x2, +0x80 (pc = 0x1_002c -> 0x1_00ac)
        words[12] = 0x5280_1CE0; // mov w0, #231
        words[13] = 0x3860_6820; // ldrb w0, [x1, x0]
        words[14] = 0xD61F_0040; // br x2
        assert_eq!(
            nvn2_find_switch(&words, text_base, ro_start, ro_end),
            Some((0x1_1020, 0x1_00AC, 5))
        );
        // Table outside ro range is rejected.
        assert_eq!(
            nvn2_find_switch(&words, text_base, 0x2_0000, 0x3_0000),
            None
        );
        // Decode constant case: mov w0, #39; b +0x10
        assert_eq!(nvn2_decode_item(0x5280_04E0, 0x1400_0004), Some(39));
        assert_eq!(nvn2_decode_item(0x5280_04E0, 0xD65F_03C0), None);
    }
}
