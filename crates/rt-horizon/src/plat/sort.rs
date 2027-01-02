// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Stable merge sort over raw byte slices (`plat_sort_stable` from `plat_android.c`).

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use core::ffi::{c_int, c_void};

type CmpFn = unsafe extern "C" fn(*const c_void, *const c_void) -> c_int;

fn msort_bytes(a: &mut [u8], tmp: &mut [u8], n: usize, sz: usize, cmp: CmpFn) {
    if n < 2 {
        return;
    }
    let h = n / 2;
    let mid = h * sz;
    msort_bytes(&mut a[..mid], &mut tmp[..mid], h, sz, cmp);
    msort_bytes(&mut a[mid..], &mut tmp[mid..], n - h, sz, cmp);
    let (mut i, mut j, mut k) = (0usize, h, 0usize);
    while i < h && j < n {
        let left = &a[i * sz..(i + 1) * sz];
        let right = &a[j * sz..(j + 1) * sz];
        // SAFETY: both slices point to distinct initialized `sz`-byte elements of `a`.
        let right_less = unsafe { cmp(right.as_ptr().cast(), left.as_ptr().cast()) < 0 };
        if right_less {
            tmp[k * sz..(k + 1) * sz].copy_from_slice(right);
            j += 1;
        } else {
            // Equal keys keep their original relative order.
            tmp[k * sz..(k + 1) * sz].copy_from_slice(left);
            i += 1;
        }
        k += 1;
    }
    if i < h {
        let rem = (h - i) * sz;
        tmp[k * sz..k * sz + rem].copy_from_slice(&a[i * sz..i * sz + rem]);
    } else if j < n {
        let rem = (n - j) * sz;
        tmp[k * sz..k * sz + rem].copy_from_slice(&a[j * sz..j * sz + rem]);
    }
    a[..n * sz].copy_from_slice(&tmp[..n * sz]);
}

/// Stable merge sort of `n` elements of `size` bytes at `base`; returns `0` or `-1` on overflow.
///
/// # Safety
///
/// When `n > 0 && size > 0`, `base` must be valid for `n * size` readable and writable bytes, and
/// `cmp` must define a strict weak ordering over elements of `size` bytes.
pub unsafe fn stable_sort_bytes(base: *mut c_void, n: usize, size: usize, cmp: CmpFn) -> c_int {
    let Some(total) = n.checked_mul(size) else {
        return -1;
    };
    if n < 2 || size == 0 {
        return 0;
    }
    if base.is_null() {
        return -1;
    }
    let mut tmp = Vec::new();
    if tmp.try_reserve_exact(total).is_err() {
        return -1;
    }
    tmp.resize(total, 0u8);
    // SAFETY: valid writable range of `total` bytes per contract.
    let slice = unsafe { core::slice::from_raw_parts_mut(base.cast::<u8>(), total) };
    msort_bytes(slice, &mut tmp, n, size, cmp);
    0
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn plat_sort_stable(
    base: *mut c_void,
    n: usize,
    size: usize,
    cmp: Option<CmpFn>,
) -> c_int {
    let Some(cmp) = cmp else {
        return -1;
    };
    // SAFETY: per C contract in `plat.h`.
    unsafe { stable_sort_bytes(base, n, size, cmp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Item {
        key: i32,
        seq: i32,
    }

    unsafe extern "C" fn cmp_key(a: *const c_void, b: *const c_void) -> c_int {
        // SAFETY: test passes valid aligned `Item` pointers.
        let (x, y) = unsafe { (&*a.cast::<Item>(), &*b.cast::<Item>()) };
        x.key.cmp(&y.key) as c_int
    }

    #[test]
    fn stable_sort_preserves_equal_key_order_and_handles_edges() {
        let mut empty: [Item; 0] = [];
        unsafe {
            assert_eq!(
                stable_sort_bytes(empty.as_mut_ptr().cast(), 0, size_of::<Item>(), cmp_key),
                0
            );
            assert_eq!(
                stable_sort_bytes(core::ptr::null_mut(), usize::MAX, 4, cmp_key),
                -1
            );
        }

        let mut single = [Item { key: 5, seq: 0 }];
        unsafe {
            assert_eq!(
                stable_sort_bytes(single.as_mut_ptr().cast(), 1, size_of::<Item>(), cmp_key),
                0
            );
        }
        assert_eq!(single, [Item { key: 5, seq: 0 }]);

        let mut items = [
            Item { key: 3, seq: 0 },
            Item { key: 1, seq: 1 },
            Item { key: 2, seq: 2 },
            Item { key: 1, seq: 3 },
            Item { key: 3, seq: 4 },
            Item { key: 2, seq: 5 },
            Item { key: 1, seq: 6 },
        ];
        unsafe {
            assert_eq!(
                stable_sort_bytes(
                    items.as_mut_ptr().cast(),
                    items.len(),
                    size_of::<Item>(),
                    cmp_key
                ),
                0
            );
        }
        assert_eq!(
            items,
            [
                Item { key: 1, seq: 1 },
                Item { key: 1, seq: 3 },
                Item { key: 1, seq: 6 },
                Item { key: 2, seq: 2 },
                Item { key: 2, seq: 5 },
                Item { key: 3, seq: 0 },
                Item { key: 3, seq: 4 },
            ]
        );
    }
}
