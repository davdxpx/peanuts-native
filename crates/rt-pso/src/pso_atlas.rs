// SPDX-License-Identifier: GPL-3.0-only
//! Pure-Rust pipeline helpers for first-frame square atlas detection and docked render scaling.
//!
//! - [`is_first_square_draw`]: tracks the first frame a power-of-two square offscreen colour
//!   texture is rendered into, keyed by texture serial, so pipeline warmup or atlas-init paths
//!   can distinguish first-frame fills without modifying C texture structs.
//! - [`scale_docked_150`]: 1.5x docked render-size scaling rounded up to even dimensions.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, OnceLock};

fn atlas_table() -> &'static Mutex<HashMap<u64, u64>> {
    static TABLE: OnceLock<Mutex<HashMap<u64, u64>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Returns `true` when `(w, h)` is a power-of-two square offscreen texture and `frame` is the
/// first frame `serial` has been rendered to (every pass in that same first frame returns `true`).
pub fn is_first_square_draw(serial: u64, frame: u64, w: u32, h: u32) -> bool {
    if serial == 0 || w == 0 || w != h || (w & (w - 1)) != 0 {
        return false;
    }
    let tag = frame.saturating_add(1);
    let mut map = atlas_table().lock().unwrap_or_else(|e| e.into_inner());
    if map.len() > 8192 {
        map.clear();
    }
    let entry = *map.entry(serial).or_insert(tag);
    entry == tag
}

/// Docked-mode 1.5x render size scaling.
/// Returns `Some((nw, nh))` rounded up to even dimensions when `opmode == 1` and `1..=4096`.
pub fn scale_docked_150(w: u32, h: u32, opmode: i32) -> Option<(u32, u32)> {
    if opmode != 1 || w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let nw = (w * 3 / 2 + 1) & !1u32;
    let nh = (h * 3 / 2 + 1) & !1u32;
    Some((nw, nh))
}

/// C ABI wrapper for [`is_first_square_draw`].
#[unsafe(no_mangle)]
pub extern "C" fn pn_pso_is_first_square_draw(serial: u64, frame: u64, w: u32, h: u32) -> bool {
    catch_unwind(AssertUnwindSafe(|| is_first_square_draw(serial, frame, w, h))).unwrap_or(false)
}

/// C ABI wrapper for [`scale_docked_150`]. Writes scaled even dimensions into `*out_w` and `*out_h`.
///
/// # Safety
/// `out_w` and `out_h` are null or valid writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_pso_scale_docked_150(
    w: u32,
    h: u32,
    opmode: i32,
    out_w: *mut u32,
    out_h: *mut u32,
) -> bool {
    let Some((nw, nh)) = scale_docked_150(w, h, opmode) else {
        return false;
    };
    // SAFETY: caller guarantees null or valid writable pointers.
    if let Some(p) = unsafe { out_w.as_mut() } {
        *p = nw;
    }
    if let Some(p) = unsafe { out_h.as_mut() } {
        *p = nh;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_first_frame_square_pow2_atlas_across_passes() {
        assert!(!is_first_square_draw(901, 0, 1280, 720));
        assert!(!is_first_square_draw(901, 0, 300, 300));
        assert!(is_first_square_draw(901, 0, 1024, 1024));
        assert!(is_first_square_draw(901, 0, 1024, 1024));
        assert!(!is_first_square_draw(901, 1, 1024, 1024));
        assert!(is_first_square_draw(902, 5, 512, 512));
    }

    #[test]
    fn docked_150_scales_to_even_dimensions() {
        assert_eq!(scale_docked_150(1024, 600, 1), Some((1536, 900)));
        assert_eq!(scale_docked_150(1024, 600, 0), None);
        assert_eq!(scale_docked_150(0, 600, 1), None);
        assert_eq!(scale_docked_150(5000, 600, 1), None);
    }

    #[test]
    fn ffi_wrappers_match_rust_helpers() {
        assert!(pn_pso_is_first_square_draw(903, 2, 256, 256));
        assert!(!pn_pso_is_first_square_draw(903, 3, 256, 256));

        let mut nw = 0u32;
        let mut nh = 0u32;
        unsafe {
            assert!(pn_pso_scale_docked_150(1024, 600, 1, &mut nw, &mut nh));
            assert_eq!((nw, nh), (1536, 900));
            assert!(!pn_pso_scale_docked_150(1024, 600, 0, &mut nw, &mut nh));
        }
    }
}
