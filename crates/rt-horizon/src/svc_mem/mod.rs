// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Horizon memory SVC rules, bitmaps, mapping/region tables, and query helpers
//! retired from `engine/host/hle_svc.c`.
//!
//! Host syscalls (`mmap`, `mprotect`, `getpagesize`, `process_vm_readv`, `abort`),
//! `g_map_lock`, logging, and weak graphics hooks stay in `hle_svc.c` as a thin
//! wrapper so host tests that intercept libc memory calls keep exercising the
//! production dispatcher directly.

mod bitmap;
mod info;
mod layout;
mod regions;
mod tables;
mod views;

pub use bitmap::*;
pub use info::*;
pub use layout::*;
pub use regions::*;
pub use tables::*;
pub use views::*;

/// Check `[addr, addr + size)` against `[base, base + capacity)` without forming
/// either end address. A zero-length range may start exactly at `base + capacity`.
#[inline]
pub(crate) fn range_contains(base: u64, capacity: u64, addr: u64, size: u64) -> bool {
    addr >= base && size <= capacity && addr - base <= capacity - size
}
