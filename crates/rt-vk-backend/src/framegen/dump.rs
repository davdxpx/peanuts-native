// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold frame generation dump orchestration and view-format aliasing helper migrated from
//! `engine/gfx/vk_android/vka_framegen.c`.

use super::host_state::pn_vkb_fg_dump_align_offset;
use crate::diag::pn_vkb_fg_dump_rgb;
use core::ffi::{CStr, c_char, c_int};
use std::ffi::CString;
use std::fmt::Write as _;

const VK_FORMAT_R16G16B16A16_SFLOAT: i32 = 97;

/// Metadata for one image captured by `DM_LSFG_DUMP`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PnVkbFgDumpImg {
    pub width: u32,
    pub height: u32,
    pub fmt: i32,
    pub name: *const c_char,
}

/// Callback that encodes an RGB8 image (`w x h`) as a PNG at `path`.
pub type PnVkbFgPngFn =
    Option<unsafe extern "C" fn(path: *const c_char, rgb: *const u8, w: c_int, h: c_int) -> c_int>;

/// Returns the aliased UNORM twin format when the window texture wraps a different image format
/// supported by `fl`, or `0` (`VK_FORMAT_UNDEFINED`) otherwise.
///
/// # Safety
///
/// When non-null, `fl` must point to a valid `PnTexFormats`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_fg_own_fmt(
    im_vk: i32,
    fl: *const rt_texture::view_formats::PnTexFormats,
    has_wf: bool,
    wf_vk: i32,
) -> i32 {
    if !has_wf || fl.is_null() {
        return 0;
    }
    let own = rt_texture::format::raw_unorm_twin(im_vk);
    let w = rt_texture::format::raw_unorm_twin(wf_vk);
    if w == own {
        return 0;
    }
    // SAFETY: caller guarantees `fl` is a valid `PnTexFormats`.
    let formats = unsafe { &*fl };
    if formats.has(im_vk as u32, w as u32) || formats.has(im_vk as u32, wf_vk as u32) {
        w
    } else {
        0
    }
}

/// Computes aligned buffer offsets for `n` dump images and writes the total byte size to `out_total`.
/// Logs and returns `false` on overflow.
///
/// # Safety
///
/// `imgs` and `offs` must cover `n` elements when `n > 0`, and `out_total` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_fg_dump_plan(
    imgs: *const PnVkbFgDumpImg,
    n: usize,
    offs: *mut u64,
    out_total: *mut u64,
) -> bool {
    if out_total.is_null() {
        return false;
    }
    if n > 0 && (imgs.is_null() || offs.is_null()) {
        return false;
    }
    let mut tot = 0u64;
    for i in 0..n {
        // SAFETY: `imgs` and `offs` cover `n` elements per contract.
        let im = unsafe { &*imgs.add(i) };
        unsafe { *offs.add(i) = tot };
        // SAFETY: `&mut tot` is valid for writes.
        if !unsafe { pn_vkb_fg_dump_align_offset(tot, im.width, im.height, im.fmt, &mut tot) } {
            rt_config::log::log(format_args!(
                "[vk] frame generation: dump buffer size overflow"
            ));
            return false;
        }
    }
    // SAFETY: `out_total` is non-null and writable per contract.
    unsafe { *out_total = tot };
    true
}

/// Formats a float like C `%.3g` (3 significant digits, scientific notation for `exp < -4` or `>= 3`).
fn fmt_g3(value: f32) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    if !value.is_finite() {
        return format!("{value}");
    }
    let abs = value.abs();
    let exp = abs.log10().floor() as i32;
    if (-4..3).contains(&exp) {
        let dec = (2 - exp).max(0) as usize;
        let raw = format!("{value:.dec$}");
        if raw.contains('.') {
            raw.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            raw
        }
    } else {
        let sign = if value.is_sign_negative() { "-" } else { "" };
        let scaled = abs / 10f32.powi(exp);
        let mant = format!("{scaled:.2}");
        let (mant, adj_exp) = if mant.starts_with("10.") {
            ("1".to_string(), exp + 1)
        } else {
            let trimmed = mant.trim_end_matches('0').trim_end_matches('.').to_string();
            (trimmed, exp)
        };
        format!("{sign}{mant}e{adj_exp:+03}")
    }
}

fn cstr_or_empty(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: caller guarantees valid NUL-terminated C strings.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

/// Converts each staged dump image to RGB8, writes its PNG via `write_png`, and logs the summary line.
///
/// # Safety
///
/// `dir` must be a valid NUL-terminated path (or null), `imgs` and `offs` must cover `n` elements
/// when `n > 0`, and `map` must be valid for all planned image spans.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_fg_dump_write_all(
    dir: *const c_char,
    count: u64,
    ng: usize,
    ext_w: u32,
    ext_h: u32,
    flow: c_int,
    imgs: *const PnVkbFgDumpImg,
    offs: *const u64,
    n: usize,
    map: *const u8,
    write_png: PnVkbFgPngFn,
) {
    let dir_s = cstr_or_empty(dir);
    let mut line = format!(
        "frame generation: dump of game frame {count} ({ng} generated, {ext_w}x{ext_h}, flow {flow}%):"
    );
    if n > 0 && !imgs.is_null() && !offs.is_null() && !map.is_null() {
        for i in 0..n {
            // SAFETY: `imgs` and `offs` cover `n` elements per contract.
            let im = unsafe { &*imgs.add(i) };
            let off = unsafe { *offs.add(i) };
            let Some(px) = (im.width as usize).checked_mul(im.height as usize) else {
                break;
            };
            let Some(rgb_len) = px.checked_mul(3) else {
                break;
            };
            let Ok(off_usize) = usize::try_from(off) else {
                break;
            };
            let mut rgb = vec![0u8; rgb_len];
            let mut mx = [0.0f32; 3];
            // SAFETY: caller guarantees `map` covers each planned image at `off`.
            unsafe {
                pn_vkb_fg_dump_rgb(
                    map.add(off_usize),
                    px,
                    im.fmt,
                    rgb.as_mut_ptr(),
                    mx.as_mut_ptr(),
                );
            }
            let name = cstr_or_empty(im.name);
            let path = CString::new(format!("{dir_s}/lsfg-{count}-{name}.png")).ok();
            let ok = match (write_png, path) {
                (Some(f), Some(p)) => {
                    // SAFETY: `p` is NUL-terminated and `rgb` holds `w * h * 3` bytes.
                    unsafe {
                        f(
                            p.as_ptr(),
                            rgb.as_ptr(),
                            im.width as c_int,
                            im.height as c_int,
                        ) != 0
                    }
                }
                _ => false,
            };
            let suffix = if ok { "" } else { " (not written)" };
            let _ = write!(line, " {name} {}x{}{suffix}", im.width, im.height);
            if im.fmt == VK_FORMAT_R16G16B16A16_SFLOAT {
                let _ = write!(
                    line,
                    " [max {} {} {}]",
                    fmt_g3(mx[0]),
                    fmt_g3(mx[1]),
                    fmt_g3(mx[2])
                );
            }
        }
    }
    rt_config::log::log(format_args!("[vk] {line}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rt_texture::view_formats::PnTexFormats;
    use std::cell::RefCell;

    const RGBA8_UNORM: i32 = 37;
    const RGBA8_SRGB: i32 = 43;
    const A2B10G10R10_UNORM: i32 = 64;

    #[test]
    fn own_fmt_returns_twin_only_when_aliased_and_present() {
        let mut fl = PnTexFormats {
            alt: A2B10G10R10_UNORM as u32,
            ..Default::default()
        };
        unsafe {
            assert_eq!(pn_vkb_fg_own_fmt(RGBA8_UNORM, &fl, false, 0), 0);
            assert_eq!(
                pn_vkb_fg_own_fmt(RGBA8_UNORM, core::ptr::null(), true, A2B10G10R10_UNORM),
                0
            );
            assert_eq!(pn_vkb_fg_own_fmt(RGBA8_UNORM, &fl, true, RGBA8_SRGB), 0);
            assert_eq!(
                pn_vkb_fg_own_fmt(RGBA8_UNORM, &fl, true, A2B10G10R10_UNORM),
                A2B10G10R10_UNORM
            );
            fl.alt = 0;
            assert_eq!(
                pn_vkb_fg_own_fmt(RGBA8_UNORM, &fl, true, A2B10G10R10_UNORM),
                0
            );
        }
    }

    #[test]
    fn dump_plan_aligns_offsets_and_rejects_overflow() {
        let imgs = [
            PnVkbFgDumpImg {
                width: 17,
                height: 1,
                fmt: 9,
                name: c"r8".as_ptr(),
            },
            PnVkbFgDumpImg {
                width: 4,
                height: 4,
                fmt: RGBA8_UNORM,
                name: c"gen0".as_ptr(),
            },
        ];
        let mut offs = [0u64; 2];
        let mut tot = 0u64;
        unsafe {
            assert!(pn_vkb_fg_dump_plan(
                imgs.as_ptr(),
                imgs.len(),
                offs.as_mut_ptr(),
                &mut tot
            ));
        }
        assert_eq!(offs, [0, 256]);
        assert_eq!(tot, 512);

        let bad = [PnVkbFgDumpImg {
            width: u32::MAX,
            height: u32::MAX,
            fmt: VK_FORMAT_R16G16B16A16_SFLOAT,
            name: c"boom".as_ptr(),
        }];
        let mut bad_off = [0u64; 1];
        unsafe {
            assert!(!pn_vkb_fg_dump_plan(
                bad.as_ptr(),
                1,
                bad_off.as_mut_ptr(),
                &mut tot
            ));
        }
    }

    #[test]
    fn fmt_g3_matches_c_three_sig_digits() {
        assert_eq!(fmt_g3(0.0), "0");
        assert_eq!(fmt_g3(1.5), "1.5");
        assert_eq!(fmt_g3(12.34), "12.3");
        assert_eq!(fmt_g3(123.4), "123");
        assert_eq!(fmt_g3(1234.0), "1.23e+03");
        assert_eq!(fmt_g3(0.000123), "0.000123");
        assert_eq!(fmt_g3(0.0000123), "1.23e-05");
        assert_eq!(fmt_g3(-9.999), "-10");
    }

    #[test]
    fn dump_write_all_passes_expected_paths_and_rgb() {
        type Captured = (String, c_int, c_int, Vec<u8>);
        thread_local! {
            static SEEN: RefCell<Vec<Captured>> = const { RefCell::new(Vec::new()) };
        }
        unsafe extern "C" fn capture(
            path: *const c_char,
            rgb: *const u8,
            w: c_int,
            h: c_int,
        ) -> c_int {
            let p = unsafe { CStr::from_ptr(path) }
                .to_string_lossy()
                .into_owned();
            let bytes = unsafe { std::slice::from_raw_parts(rgb, (w * h * 3) as usize) }.to_vec();
            SEEN.with(|s| s.borrow_mut().push((p, w, h, bytes)));
            1
        }
        let imgs = [PnVkbFgDumpImg {
            width: 2,
            height: 1,
            fmt: RGBA8_UNORM,
            name: c"gen0".as_ptr(),
        }];
        let src = [10u8, 20, 30, 255, 40, 50, 60, 255];
        let offs = [0u64];
        SEEN.with(|s| s.borrow_mut().clear());
        unsafe {
            pn_vkb_fg_dump_write_all(
                c"/tmp/ctl".as_ptr(),
                7,
                1,
                2,
                1,
                50,
                imgs.as_ptr(),
                offs.as_ptr(),
                1,
                src.as_ptr(),
                Some(capture),
            );
        }
        SEEN.with(|s| {
            let seen = s.borrow();
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].0, "/tmp/ctl/lsfg-7-gen0.png");
            assert_eq!((seen[0].1, seen[0].2), (2, 1));
            assert_eq!(seen[0].3, vec![10, 20, 30, 40, 50, 60]);
        });
    }
}
