// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold file-backed pool controller moved from `engine/gfx/vk_android/vka_mem.c`
//! (`DM_MEM_FILEBACK`).
//!
//! Moves eligible unplaced pools (shader code, or 64 MiB+ texture pools) to an unlinked sparse
//! file in `TMPDIR`, punches or defers unmapped extents, and restores anonymous pages on finalize.
//! The standalone C header `engine/gfx/vk_android/vka_fileback.h` remains untouched for
//! `engine/host/tests/t_android_fileback.c`.
//!
//! Lock order: caller's `g_pl` before this module's mutex. Never held across swap, mincore, or
//! punch syscalls.

use crate::bss_fileback::{PN_MEM_BSS_DISK_RESERVE, PN_MEM_BSS_PUNCH_AGE_MS, PnBssDecision};
use crate::file_pieces::{self, PnFilePiece};
use crate::prot_runs::PnMemProtRun;
use core::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

const PROT_READ: i32 = 1;
const MAXRUN: usize = 64;
#[cfg(unix)]
const VKFB_PG: u64 = 4096;
#[cfg(unix)]
const VKFB_DROP: u64 = 64 << 20;

/// Host callbacks used by the file-backed pool controller to coordinate with `vka_mem.c`'s
/// segment lock, dirty-tracker hold, and swap window without exporting internal globals.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PnFbHost {
    pub ctx: *mut c_void,
    pub lock_pl: Option<extern "C" fn(*mut c_void)>,
    pub unlock_pl: Option<extern "C" fn(*mut c_void)>,
    pub range_placed: Option<extern "C" fn(*mut c_void, u64, u64) -> bool>,
    pub fb_runs:
        Option<extern "C" fn(*mut c_void, u64, u64, *mut PnMemProtRun, *mut i32, i32) -> bool>,
    pub dirty_hold: Option<extern "C" fn(*mut c_void, u64, u64)>,
    pub dirty_unhold: Option<extern "C" fn(*mut c_void)>,
    pub swap_begin: Option<extern "C" fn(*mut c_void, u64, u64)>,
    pub prot_readonly: Option<extern "C" fn(*mut c_void, *const PnMemProtRun, i32)>,
    pub prot_apply: Option<extern "C" fn(*mut c_void, *const PnMemProtRun, i32)>,
    pub prot_restore: Option<extern "C" fn(*mut c_void, *const PnMemProtRun, i32)>,
    pub swap_end: Option<extern "C" fn(*mut c_void, bool, *const PnMemProtRun, i32)>,
    pub name_guest: Option<extern "C" fn(*mut c_void, u64, u64)>,
    pub mono_ns: Option<extern "C" fn(*mut c_void) -> u64>,
    pub trim_level: Option<extern "C" fn(*mut c_void) -> i32>,
    pub log: Option<extern "C" fn(*mut c_void, i32, *const c_char)>,
}

struct FbState {
    fd: i32,
    pm: i32,
    err: i32,
    next: u64,
    pools: u64,
    moved: u64,
    back: u64,
    cut: u64,
    fails: u64,
    back_fails: u64,
    gone: u64,
    wb0: i64,
    unaligned_logs: u32,
    skip_logs: u32,
    no_slot_logs: u32,
    grow_logs: u32,
    move_err_logs: u32,
    placed_logs: u32,
    disk_low_logged: bool,
}

impl FbState {
    const fn new() -> Self {
        Self {
            fd: -2,
            pm: -2,
            err: 0,
            next: 0,
            pools: 0,
            moved: 0,
            back: 0,
            cut: 0,
            fails: 0,
            back_fails: 0,
            gone: 0,
            wb0: 0,
            unaligned_logs: 0,
            skip_logs: 0,
            no_slot_logs: 0,
            grow_logs: 0,
            move_err_logs: 0,
            placed_logs: 0,
            disk_low_logged: false,
        }
    }
}

static FB_STATE: Mutex<FbState> = Mutex::new(FbState::new());
static FB_ACTIVE_COUNT: AtomicI32 = AtomicI32::new(0);
static FB_LAST_BYTES: AtomicU64 = AtomicU64::new(0);

unsafe fn write_cstr(text: &str, out: *mut c_char, cap: usize) {
    if out.is_null() || cap == 0 {
        return;
    }
    let mut n = text.len().min(cap - 1);
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), n);
        *out.add(n) = 0;
    }
}

fn fb_log(host: &PnFbHost, lvl: i32, msg: &str) {
    if let Some(f) = host.log {
        if let Ok(cs) = std::ffi::CString::new(msg) {
            f(host.ctx, lvl, cs.as_ptr());
        }
    }
}

fn fb_now_ns(host: &PnFbHost) -> u64 {
    match host.mono_ns {
        Some(f) => f(host.ctx),
        None => 0,
    }
}

fn fb_format_line(st: &FbState, out: &mut [u8; 400]) {
    let disk = if st.fd >= 0 { fb_disk(st.fd) } else { -1 };
    let wb = crate::stats::pn_mem_proc_write_bytes();
    unsafe {
        crate::stats::pn_mem_format_fileback_line(
            file_pieces::pn_mem_pieces_count(),
            file_pieces::pn_mem_pieces_bytes(),
            st.moved,
            st.pools,
            st.back,
            st.cut,
            disk,
            wb,
            st.wb0,
            st.fails.saturating_add(st.back_fails),
            out.as_mut_ptr().cast::<c_char>(),
            out.len(),
        );
    }
}

fn line_to_str(buf: &[u8; 400]) -> String {
    CStr::from_bytes_until_nul(buf)
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_default()
}

// ---------- Low-level POSIX backing-file operations ----------

#[cfg(unix)]
mod sys {
    use super::*;
    use std::ffi::CString;

    const FALLOC_FL_KEEP_SIZE: i32 = 0x01;
    const FALLOC_FL_PUNCH_HOLE: i32 = 0x02;
    const O_TMPFILE: i32 = 0o20_000_000 | libc::O_DIRECTORY;
    const SEEK_DATA: i32 = 3;
    const SEEK_HOLE: i32 = 4;

    pub fn open_backing(dir: &str) -> Result<i32, i32> {
        let dir_c = CString::new(dir).map_err(|_| libc::ENOENT)?;
        // SAFETY: valid NUL-terminated path.
        let fd = unsafe {
            libc::open(
                dir_c.as_ptr(),
                O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd >= 0 {
            return Ok(fd);
        }
        let mut template = format!("{dir}/dm_fileback_XXXXXX").into_bytes();
        template.push(0);
        let fd2 =
            unsafe { libc::mkostemp(template.as_mut_ptr().cast::<c_char>(), libc::O_CLOEXEC) };
        if fd2 < 0 {
            return Err(std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::ENOENT));
        }
        unsafe { libc::unlink(template.as_ptr().cast::<c_char>()) };
        Ok(fd2)
    }

    pub fn open_pagemap() -> i32 {
        unsafe {
            libc::open(
                c"/proc/self/pagemap".as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC,
            )
        }
    }

    pub fn alloc_extent(fd: i32, next: &mut u64, n: u64) -> Result<u64, i32> {
        let off = *next;
        let aligned = (n + VKFB_PG - 1) & !(VKFB_PG - 1);
        let end = off.checked_add(aligned).ok_or(libc::EFBIG)?;
        #[cfg(target_os = "linux")]
        let rc = unsafe { libc::fallocate(fd, 0, off as libc::off_t, (end - off) as libc::off_t) };
        #[cfg(not(target_os = "linux"))]
        let rc = unsafe { libc::ftruncate(fd, end as libc::off_t) };
        if rc != 0 {
            let err = std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO);
            unsafe {
                let _ = libc::ftruncate(fd, off as libc::off_t);
            }
            return Err(err);
        }
        *next = end;
        Ok(off)
    }

    pub fn punch(fd: i32, off: u64, n: u64) {
        if fd < 0 || n == 0 {
            return;
        }
        #[cfg(target_os = "linux")]
        unsafe {
            let _ = libc::fallocate(
                fd,
                FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE,
                off as libc::off_t,
                n as libc::off_t,
            );
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (fd, off, n);
        }
    }

    pub fn free_bytes(dir: &str) -> u64 {
        let Ok(cs) = CString::new(dir) else {
            return 0;
        };
        let mut sv = core::mem::MaybeUninit::<libc::statvfs>::uninit();
        let rc = unsafe { libc::statvfs(cs.as_ptr(), sv.as_mut_ptr()) };
        if rc != 0 {
            return 0;
        }
        let sv = unsafe { sv.assume_init() };
        #[allow(clippy::unnecessary_cast)]
        let avail = sv.f_bavail as u64;
        #[allow(clippy::unnecessary_cast)]
        let frsize = sv.f_frsize as u64;
        avail.saturating_mul(frsize)
    }

    pub fn disk_bytes(fd: i32) -> i64 {
        let mut st = core::mem::MaybeUninit::<libc::stat>::uninit();
        let rc = unsafe { libc::fstat(fd, st.as_mut_ptr()) };
        if rc != 0 {
            return -1;
        }
        let st = unsafe { st.assume_init() };
        #[allow(clippy::unnecessary_cast)]
        let blocks = st.st_blocks as i64;
        blocks.saturating_mul(512)
    }

    pub fn sync_write(fd: i32, off: u64, len: u64) {
        #[cfg(target_os = "linux")]
        unsafe {
            let _ = libc::sync_file_range(
                fd,
                off as libc::off64_t,
                len as libc::off64_t,
                libc::SYNC_FILE_RANGE_WRITE,
            );
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (fd, off, len);
        }
    }

    fn zero_page(ptr: *const u8) -> bool {
        let words = ptr.cast::<u64>();
        let mut acc = 0u64;
        for i in 0..(VKFB_PG as usize / 8) {
            acc |= unsafe { words.add(i).read_unaligned() };
        }
        acc == 0
    }

    fn touched_pages(pm: i32, a: u64, k: usize, out: &mut [u8]) {
        let mut e = [0u64; 512];
        let mut i = 0usize;
        while i < k {
            let m = (k - i).min(512);
            let want = (m * 8) as isize;
            let got = if pm >= 0 {
                unsafe {
                    libc::pread(
                        pm,
                        e.as_mut_ptr().cast::<c_void>(),
                        m * 8,
                        (((a / VKFB_PG) as usize + i) * 8) as libc::off_t,
                    )
                }
            } else {
                -1
            };
            for j in 0..m {
                out[i + j] = u8::from(got != want || (e[j] >> 62) != 0);
            }
            i += m;
        }
    }

    fn raw_mmap(a: usize, n: usize, flags: i32, fd: i32, off: u64) -> *mut u8 {
        let r = unsafe {
            libc::syscall(
                libc::SYS_mmap,
                a,
                n,
                libc::PROT_READ | libc::PROT_WRITE,
                flags,
                fd,
                off as i64,
            )
        };
        if r == -1 {
            libc::MAP_FAILED.cast::<u8>()
        } else {
            core::ptr::with_exposed_provenance_mut::<u8>(r as usize)
        }
    }

    #[cfg(target_os = "linux")]
    fn raw_mremap_to(from: *mut u8, n: usize, to: usize) -> *mut u8 {
        let r = unsafe {
            libc::syscall(
                libc::SYS_mremap,
                from as usize,
                n,
                n,
                libc::MREMAP_MAYMOVE | libc::MREMAP_FIXED,
                to,
            )
        };
        if r == -1 {
            libc::MAP_FAILED.cast::<u8>()
        } else {
            core::ptr::with_exposed_provenance_mut::<u8>(r as usize)
        }
    }

    fn is_mapped(lo: u64, n: usize) -> bool {
        let a = (lo as usize) & !((VKFB_PG as usize) - 1);
        let rc = unsafe { libc::msync(a as *mut c_void, n + ((lo as usize) - a), libc::MS_ASYNC) };
        rc == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOMEM)
    }

    fn move_mapping(t: *mut u8, lo: u64, n: usize) -> (i32, i32) {
        #[cfg(target_os = "linux")]
        let res = raw_mremap_to(t, n, lo as usize);
        #[cfg(not(target_os = "linux"))]
        let res = libc::MAP_FAILED.cast::<u8>();
        if res != libc::MAP_FAILED.cast::<u8>() {
            return (0, 0);
        }
        let err = std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::EIO);
        let mut lost = 0i32;
        if !is_mapped(lo, n) {
            lost = 1;
            let q = raw_mmap(
                lo as usize,
                n,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED,
                -1,
                0,
            );
            if q != core::ptr::with_exposed_provenance_mut::<u8>(lo as usize) {
                let err2 = std::io::Error::last_os_error()
                    .raw_os_error()
                    .unwrap_or(libc::EIO);
                unsafe {
                    libc::syscall(libc::SYS_munmap, t as usize, n);
                }
                return (-err2, -1);
            }
            unsafe {
                core::ptr::copy_nonoverlapping(t, q, n);
            }
        }
        unsafe {
            libc::syscall(libc::SYS_munmap, t as usize, n);
        }
        (-err, lost)
    }

    fn drop_copied(fd: i32, off: u64, t: *mut u8, a: u64, b: u64) {
        if b <= a {
            return;
        }
        #[cfg(target_os = "linux")]
        unsafe {
            let _ = libc::sync_file_range(
                fd,
                (off + a) as libc::off64_t,
                (b - a) as libc::off64_t,
                libc::SYNC_FILE_RANGE_WAIT_BEFORE
                    | libc::SYNC_FILE_RANGE_WRITE
                    | libc::SYNC_FILE_RANGE_WAIT_AFTER,
            );
            let _ = libc::madvise(
                t.add(a as usize).cast::<c_void>(),
                (b - a) as usize,
                libc::MADV_DONTNEED,
            );
            let _ = libc::posix_fadvise(
                fd,
                (off + a) as libc::off_t,
                (b - a) as libc::off_t,
                libc::POSIX_FADV_DONTNEED,
            );
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (fd, off, t, a, b);
        }
    }

    pub fn to_file(
        fd: i32,
        off: u64,
        lo: u64,
        n: usize,
        runs: &[PnMemProtRun],
        pm: i32,
    ) -> (i32, u64, i32) {
        let t = raw_mmap(0, n, libc::MAP_SHARED, fd, off);
        if t == libc::MAP_FAILED.cast::<u8>() {
            let err = std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO);
            return (-err, 0, 0);
        }
        let mut tb = [0u8; 512];
        let mut from = 0u64;
        let mut at = 0u64;
        let mut held = 0u64;
        let mut copied = 0u64;
        let hi_lim = lo + n as u64;
        for r in runs {
            if r.prot < 0 || (r.prot & PROT_READ) == 0 {
                continue;
            }
            let mut a = r.lo.max(lo);
            let e = r.hi.min(hi_lim);
            if a < e && a - lo < from {
                drop_copied(fd, off, t, from, at);
                from = a - lo;
                at = from;
                held = 0;
            }
            while a < e {
                let k = (((e - a) / VKFB_PG) as usize).min(512);
                if k == 0 {
                    break;
                }
                touched_pages(pm, a, k, &mut tb);
                for (j, &touched) in tb.iter().enumerate().take(k) {
                    let s = core::ptr::with_exposed_provenance::<u8>(
                        (a + (j as u64) * VKFB_PG) as usize,
                    );
                    if touched != 0 && !zero_page(s) {
                        let dst_off = ((a - lo) + (j as u64) * VKFB_PG) as usize;
                        unsafe {
                            core::ptr::copy_nonoverlapping(s, t.add(dst_off), VKFB_PG as usize);
                        }
                        copied += VKFB_PG;
                        held += VKFB_PG;
                    }
                }
                a += (k as u64) * VKFB_PG;
                at = a - lo;
                if held >= VKFB_DROP {
                    drop_copied(fd, off, t, from, at);
                    from = at;
                    held = 0;
                }
            }
        }
        if held != 0 {
            drop_copied(fd, off, t, from, at);
        }
        let (rc, lost) = move_mapping(t, lo, n);
        (rc, copied, lost)
    }

    pub fn to_anon(fd: i32, off: u64, lo: u64, n: usize, runs: &[PnMemProtRun]) -> (i32, u64, i32) {
        let t = raw_mmap(0, n, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
        if t == libc::MAP_FAILED.cast::<u8>() {
            let err = std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO);
            return (-err, 0, 0);
        }
        let mut copied = 0u64;
        let end = off + n as u64;
        let mut o = off;
        while o < end {
            let d = unsafe { libc::lseek(fd, o as libc::off_t, SEEK_DATA) };
            if d < 0 || (d as u64) >= end {
                break;
            }
            let h = unsafe { libc::lseek(fd, d, SEEK_HOLE) };
            let he = if h < 0 || (h as u64) > end {
                end
            } else {
                h as u64
            };
            let mut p = (d as u64) & !(VKFB_PG - 1);
            while p < he {
                let a = lo + (p - off);
                let rd = runs.iter().any(|r| {
                    r.prot >= 0 && (r.prot & PROT_READ) != 0 && a >= r.lo && a + VKFB_PG <= r.hi
                });
                let src = core::ptr::with_exposed_provenance::<u8>(a as usize);
                if rd && !zero_page(src) {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            src,
                            t.add((p - off) as usize),
                            VKFB_PG as usize,
                        );
                    }
                    copied += VKFB_PG;
                }
                p += VKFB_PG;
            }
            o = he;
        }
        let (rc, lost) = move_mapping(t, lo, n);
        (rc, copied, lost)
    }
}

#[cfg(unix)]
use sys::{
    alloc_extent as fb_alloc, disk_bytes as fb_disk, free_bytes as fb_free_bytes,
    open_backing as fb_open, open_pagemap as fb_open_pm, punch as fb_punch,
    sync_write as fb_sync_write, to_anon as fb_to_anon, to_file as fb_to_file,
};

#[cfg(not(unix))]
fn fb_disk(_fd: i32) -> i64 {
    -1
}
#[cfg(not(unix))]
fn fb_punch(_fd: i32, _off: u64, _n: u64) {}

fn fb_punch_or_defer(host: &PnFbHost, fd: i32, off: u64, len: u64) {
    if fd < 0 || len == 0 {
        return;
    }
    let now_ms = fb_now_ns(host) / 1_000_000;
    if !crate::ffi::pn_mem_bss_record_unmap(off, len, now_ms) {
        fb_punch(fd, off, len);
    }
}

fn fb_take(
    host: &PnFbHost,
    st: &mut FbState,
    lo: u64,
    hi: u64,
    back: bool,
) -> (i32, PnFilePiece, i32) {
    let mut piece = PnFilePiece {
        lo: 0,
        hi: 0,
        off: 0,
    };
    let mut end = 0usize;
    let r = unsafe {
        file_pieces::pn_mem_pieces_take(lo as usize, hi as usize, back, &mut piece, &mut end)
    };
    if r <= 0 {
        return (r, piece, -1);
    }
    if end > piece.hi {
        fb_log(
            host,
            2,
            &format!(
                "file-backed pools: split allocation failed, tail {:#x}-{:#x} remains mapped but untracked",
                piece.hi, end
            ),
        );
    }
    if !back {
        st.cut = st.cut.wrapping_add((piece.hi - piece.lo) as u64);
    }
    (1, piece, st.fd)
}

// ---------- Public C ABI ----------

/// Drains aged unmapped file-backed extents (or all extents under critical OS trim).
///
/// # Safety
/// `host` must be null or point to a valid [`PnFbHost`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_fb_sweep_aged_holes(host: *const PnFbHost) {
    if host.is_null() {
        return;
    }
    let h = unsafe { &*host };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let fd = match FB_STATE.lock() {
            Ok(st) => st.fd,
            Err(_) => return,
        };
        if fd < 0 {
            return;
        }
        let now_ms = fb_now_ns(h) / 1_000_000;
        let trim = match h.trim_level {
            Some(f) => f(h.ctx),
            None => 0,
        };
        let sweep_ms = if trim >= 15 {
            now_ms.saturating_add(PN_MEM_BSS_PUNCH_AGE_MS)
        } else {
            now_ms
        };
        let mut ranges = [crate::bss_fileback::PnPunchRange { off: 0, len: 0 }; 64];
        loop {
            let n = unsafe {
                crate::ffi::pn_mem_bss_drain_aged(sweep_ms, ranges.as_mut_ptr(), ranges.len())
            };
            if n == 0 {
                break;
            }
            for r in &ranges[..n] {
                fb_punch(fd, r.off, r.len);
            }
        }
    }));
}

/// Formats the cumulative file-backed totals line into `out[..cap]`. Returns `false` when no
/// pool has been moved or failed.
///
/// # Safety
/// `out` must be null or writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_fb_stats_line(out: *mut c_char, cap: usize) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(st) = FB_STATE.lock() else {
            return false;
        };
        if st.pools == 0 && st.fails == 0 {
            return false;
        }
        let mut buf = [0u8; 400];
        fb_format_line(&st, &mut buf);
        unsafe { write_cstr(&line_to_str(&buf), out, cap) };
        true
    }))
    .unwrap_or(false)
}

/// Non-blocking snapshot of file-backed pool bytes for the texture cache RAM rule.
#[unsafe(no_mangle)]
pub extern "C" fn pn_mem_fb_active_bytes() -> u64 {
    if let Ok(_guard) = FB_STATE.try_lock() {
        FB_LAST_BYTES.store(file_pieces::pn_mem_pieces_bytes(), Ordering::Relaxed);
    }
    FB_LAST_BYTES.load(Ordering::Relaxed)
}

/// Moves an eligible unplaced pool `[mem, mem + size)` into the unlinked backing file.
///
/// # Safety
/// `host` must be null or valid; `dir` must be null or a NUL-terminated directory path.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_fb_pool_move(
    host: *const PnFbHost,
    mem: u64,
    size: u64,
    kind: i32,
    cfg_kinds: i32,
    dir: *const c_char,
) {
    if host.is_null() || size == 0 || (cfg_kinds & kind) == 0 {
        return;
    }
    if kind == 2 && size < (64u64 << 20) {
        return;
    }
    let h = unsafe { &*host };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        #[cfg(not(unix))]
        {
            let _ = (h, mem, size, kind, dir);
        }
        #[cfg(unix)]
        {
            let what = if kind == 1 { "shader code" } else { "texture" };
            if ((mem | size) & (VKFB_PG - 1)) != 0 {
                if let Ok(mut st) = FB_STATE.lock() {
                    if st.unaligned_logs < 4 {
                        st.unaligned_logs += 1;
                        fb_log(
                            h,
                            1,
                            &format!(
                                "file-backed pools: pool {mem:#x}+{size:#x} is not page aligned: stays anonymous"
                            ),
                        );
                    }
                }
                return;
            }
            let dir_str = if dir.is_null() {
                ""
            } else {
                unsafe { CStr::from_ptr(dir) }.to_str().unwrap_or("")
            };
            let free_b = fb_free_bytes(dir_str);
            let reserve_b = PN_MEM_BSS_DISK_RESERVE;
            let bd = crate::ffi::pn_mem_bss_eval(
                size,
                crate::stats::pn_mem_total_mb_cached(),
                free_b,
                0,
            );
            if bd == PnBssDecision::LowDisk
                || bd == PnBssDecision::DiskUnknown
                || free_b == 0
                || size > u64::MAX - reserve_b
                || free_b < size + reserve_b
            {
                if let Ok(mut st) = FB_STATE.lock() {
                    if !st.disk_low_logged {
                        st.disk_low_logged = true;
                        fb_log(
                            h,
                            2,
                            &format!(
                                "file-backed pools: insufficient or unknown flash headroom ({}, {free_b} free) for {size:#x} bytes: stays anonymous",
                                bd as i32
                            ),
                        );
                    }
                }
                return;
            }
            let lo = mem;
            let hi = mem.saturating_add(size);
            let t0 = fb_now_ns(h);
            if let Some(f) = h.lock_pl {
                f(h.ctx);
            }
            let placed = match h.range_placed {
                Some(f) => f(h.ctx, lo, hi),
                None => false,
            };
            let (fb_fd, fb_pm, off_res, over, no_slot, open_log) = {
                let Ok(mut st) = FB_STATE.lock() else {
                    if let Some(f) = h.unlock_pl {
                        f(h.ctx);
                    }
                    return;
                };
                let mut open_msg: Option<(i32, String)> = None;
                if st.fd == -2 {
                    match fb_open(dir_str) {
                        Ok(fd) => {
                            st.fd = fd;
                            st.pm = fb_open_pm();
                            st.wb0 = crate::stats::pn_mem_proc_write_bytes();
                            let pm_note = if st.pm < 0 {
                                "; /proc/self/pagemap not readable: every readable page of a pool is looked at (zero pages still skipped)"
                            } else {
                                ""
                            };
                            open_msg = Some((
                                1,
                                format!(
                                    "file-backed pools: unlinked file in {dir_str} (descriptor {fd}){pm_note}"
                                ),
                            ));
                        }
                        Err(e) => {
                            st.fd = -1;
                            st.err = e;
                            st.wb0 = crate::stats::pn_mem_proc_write_bytes();
                            let shown = if dir_str.is_empty() {
                                "(unset)"
                            } else {
                                dir_str
                            };
                            open_msg = Some((
                                2,
                                format!(
                                    "file-backed pools: no unlinked file in TMPDIR {shown} ({}): pools stay anonymous memory",
                                    std::io::Error::from_raw_os_error(e)
                                ),
                            ));
                        }
                    }
                }
                let over = file_pieces::pn_mem_pieces_overlap(lo as usize, hi as usize);
                let want = st.fd >= 0 && !placed && !over;
                let no_slot = want && !file_pieces::pn_mem_pieces_reserve();
                let off_res = if want && !no_slot {
                    match fb_alloc(st.fd, &mut st.next, size) {
                        Ok(off) => Ok(off),
                        Err(e) => {
                            st.fails = st.fails.wrapping_add(1);
                            file_pieces::pn_mem_pieces_unreserve();
                            Err(e)
                        }
                    }
                } else {
                    Err(-1)
                };
                (st.fd, st.pm, off_res, over, no_slot, open_msg)
            };
            if let Some((lvl, msg)) = open_log {
                fb_log(h, lvl, &msg);
            }
            let off = match off_res {
                Ok(o) => o,
                Err(e) => {
                    if let Some(f) = h.unlock_pl {
                        f(h.ctx);
                    }
                    if let Ok(mut st) = FB_STATE.lock() {
                        if fb_fd >= 0 && (placed || over) {
                            if st.skip_logs < 8 {
                                st.skip_logs += 1;
                                let why = if placed {
                                    "is placed memory already"
                                } else {
                                    "may overlap a file-backed piece"
                                };
                                fb_log(
                                    h,
                                    1,
                                    &format!(
                                        "file-backed pools: pool {lo:#x}+{size:#x} ({what}) {why}: stays as it is"
                                    ),
                                );
                            }
                        } else if no_slot {
                            if st.no_slot_logs < 8 {
                                st.no_slot_logs += 1;
                                fb_log(
                                    h,
                                    2,
                                    "file-backed pools: no room in the table: pool stays anonymous",
                                );
                            }
                        } else if fb_fd >= 0 && e > 0 && st.grow_logs < 8 {
                            st.grow_logs += 1;
                            fb_log(
                                h,
                                2,
                                &format!(
                                    "file-backed pools: pool {lo:#x}+{size:#x} ({what}): the file did not grow ({}): stays anonymous memory",
                                    std::io::Error::from_raw_os_error(e)
                                ),
                            );
                        }
                    }
                    return;
                }
            };
            if let Some(f) = h.dirty_hold {
                f(h.ctx, lo, size);
            }
            let mut pr = [PnMemProtRun::default(); MAXRUN];
            let mut npr = 0i32;
            let known = match h.fb_runs {
                Some(f) => f(h.ctx, lo, hi, pr.as_mut_ptr(), &mut npr, MAXRUN as i32),
                None => false,
            };
            let mut r = -libc::EFAULT;
            let mut copied = 0u64;
            let mut lost = 0i32;
            if known {
                if let Some(f) = h.swap_begin {
                    f(h.ctx, lo, hi);
                }
                if let Some(f) = h.prot_readonly {
                    f(h.ctx, pr.as_ptr(), npr);
                }
                let nrun = npr.clamp(0, MAXRUN as i32) as usize;
                let res = fb_to_file(fb_fd, off, lo, size as usize, &pr[..nrun], fb_pm);
                r = res.0;
                copied = res.1;
                lost = res.2;
                if lost > 0 {
                    if let Some(f) = h.name_guest {
                        f(h.ctx, lo, size);
                    }
                }
                if r == 0 || lost > 0 {
                    if let Some(f) = h.prot_apply {
                        f(h.ctx, pr.as_ptr(), npr);
                    }
                } else if lost == 0 {
                    if let Some(f) = h.prot_restore {
                        f(h.ctx, pr.as_ptr(), npr);
                    }
                }
                if let Some(f) = h.swap_end {
                    f(h.ctx, known && lost == 0, pr.as_ptr(), npr);
                }
            }
            if let Some(f) = h.dirty_unhold {
                f(h.ctx);
            }
            if let Some(f) = h.unlock_pl {
                f(h.ctx);
            }
            let mut line_buf = [0u8; 400];
            let mut nlog = false;
            let mut err_log = false;
            if let Ok(mut st) = FB_STATE.lock() {
                file_pieces::pn_mem_pieces_unreserve();
                if r == 0 {
                    file_pieces::pn_mem_pieces_insert(lo as usize, hi as usize, off);
                    st.pools = st.pools.wrapping_add(1);
                    st.moved = st.moved.wrapping_add(copied);
                    FB_ACTIVE_COUNT.store(file_pieces::pn_mem_pieces_count(), Ordering::Relaxed);
                    nlog = st.pools <= 8 || (st.pools & 63) == 0;
                } else {
                    st.fails = st.fails.wrapping_add(1);
                    err_log = st.move_err_logs < 8;
                    if err_log {
                        st.move_err_logs += 1;
                    }
                }
                fb_format_line(&st, &mut line_buf);
            }
            if r != 0 && lost >= 0 {
                fb_punch(fb_fd, off, size);
            }
            let line = line_to_str(&line_buf);
            if r != 0 && err_log {
                let why = if known {
                    std::io::Error::from_raw_os_error(-r).to_string()
                } else {
                    "its protections were not read or a page of it is not mapped".to_string()
                };
                let note = if lost > 0 {
                    " (the range was taken down by the failed mremap and mapped again from the copy)"
                } else if lost < 0 {
                    " (recovery mmap failed; file extent retained)"
                } else {
                    ""
                };
                let state = if lost < 0 {
                    "range unmapped"
                } else {
                    "it stays anonymous memory with its bytes"
                };
                fb_log(
                    h,
                    2,
                    &format!(
                        "file-backed pools: pool {lo:#x}+{size:#x} ({what}) not moved: {why}{note}; {state}. {line}"
                    ),
                );
            } else if r == 0 && nlog {
                let dt_ms = fb_now_ns(h).wrapping_sub(t0) as f64 / 1e6;
                fb_log(
                    h,
                    1,
                    &format!(
                        "file-backed pools: pool {lo:#x}+{:.1} MiB ({what}): {:.1} MiB of data moved to the file ({dt_ms:.1} ms); {line}",
                        size as f64 / 1_048_576.0,
                        copied as f64 / 1_048_576.0
                    ),
                );
            }
            if r == 0 {
                fb_sync_write(fb_fd, off, size);
            }
        }
    }));
}

/// Drops file-backed pieces replaced by a placement over `[lo, hi)` and queues their file ranges
/// for hole punching. Caller holds `g_pl`.
///
/// # Safety
/// `host` must be null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_fb_placed(host: *const PnFbHost, lo: u64, hi: u64) {
    if host.is_null() || FB_ACTIVE_COUNT.load(Ordering::Relaxed) == 0 {
        return;
    }
    let h = unsafe { &*host };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut k = 0u32;
        loop {
            let (taken, piece, fd) = match FB_STATE.lock() {
                Ok(mut st) => {
                    let res = fb_take(h, &mut st, lo, hi, false);
                    FB_ACTIVE_COUNT.store(file_pieces::pn_mem_pieces_count(), Ordering::Relaxed);
                    res
                }
                Err(_) => break,
            };
            if taken <= 0 {
                break;
            }
            k += 1;
            fb_punch_or_defer(h, fd, piece.off, (piece.hi - piece.lo) as u64);
        }
        if k > 0 {
            let show = match FB_STATE.lock() {
                Ok(mut st) => {
                    if st.placed_logs < 8 {
                        st.placed_logs += 1;
                        true
                    } else {
                        false
                    }
                }
                Err(_) => false,
            };
            if show {
                let sfx = if k == 1 { "" } else { "s" };
                fb_log(
                    h,
                    1,
                    &format!(
                        "file-backed pools: placement {lo:#x}-{hi:#x} took {k} file-backed piece{sfx} (queued for hole-punch)"
                    ),
                );
            }
        }
    }));
}

/// Handles finalize (`back = true`: restore anonymous pages) or release (`back = false`: drop)
/// for file-backed pieces overlapping `[lo, hi)`.
///
/// # Safety
/// `host` must be null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_mem_fb_gone(host: *const PnFbHost, lo: u64, hi: u64, back: bool) {
    if host.is_null() || FB_ACTIVE_COUNT.load(Ordering::Relaxed) == 0 || hi <= lo {
        return;
    }
    let h = unsafe { &*host };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let t0 = fb_now_ns(h);
        let mut rb = 0u64;
        let mut k = 0u32;
        let mut failed = 0u32;
        let mut lostn = 0i32;
        let mut unmapped = 0u32;
        if back {
            if let Some(f) = h.lock_pl {
                f(h.ctx);
            }
        }
        let mut cursor = lo;
        while cursor < hi {
            let (taken, piece, fd) = match FB_STATE.lock() {
                Ok(mut st) => {
                    let res = fb_take(h, &mut st, cursor, hi, back);
                    if res.0 < 0 {
                        st.back_fails = st.back_fails.wrapping_add(1);
                    }
                    FB_ACTIVE_COUNT.store(file_pieces::pn_mem_pieces_count(), Ordering::Relaxed);
                    res
                }
                Err(_) => break,
            };
            if taken < 0 {
                fb_log(
                    h,
                    2,
                    &format!(
                        "file-backed pools: no slot to restore {cursor:#x}-{hi:#x}, remaining pieces stay file-backed"
                    ),
                );
                break;
            }
            if taken == 0 {
                break;
            }
            k += 1;
            let a = piece.lo as u64;
            let e = piece.hi as u64;
            cursor = e;
            if !back {
                fb_punch_or_defer(h, fd, piece.off, e - a);
                continue;
            }
            #[cfg(not(unix))]
            let (r, c, l) = (-1i32, 0u64, 0i32);
            #[cfg(unix)]
            let (r, c, l) = {
                let mut pr = [PnMemProtRun::default(); MAXRUN];
                let mut npr = 0i32;
                let known = match h.fb_runs {
                    Some(f) => f(h.ctx, a, e, pr.as_mut_ptr(), &mut npr, MAXRUN as i32),
                    None => false,
                };
                if known {
                    if let Some(f) = h.swap_begin {
                        f(h.ctx, a, e);
                    }
                    if let Some(f) = h.prot_readonly {
                        f(h.ctx, pr.as_ptr(), npr);
                    }
                    let nrun = npr.clamp(0, MAXRUN as i32) as usize;
                    let res = fb_to_anon(fd, piece.off, a, (e - a) as usize, &pr[..nrun]);
                    if res.0 == 0 || res.2 > 0 {
                        if let Some(f) = h.name_guest {
                            f(h.ctx, a, e - a);
                        }
                        if let Some(f) = h.prot_apply {
                            f(h.ctx, pr.as_ptr(), npr);
                        }
                    } else if res.2 == 0 {
                        if let Some(f) = h.prot_restore {
                            f(h.ctx, pr.as_ptr(), npr);
                        }
                    }
                    if let Some(f) = h.swap_end {
                        f(h.ctx, res.0 == 0 && res.2 == 0, pr.as_ptr(), npr);
                    }
                    res
                } else {
                    (-libc::EFAULT, 0, 0)
                }
            };
            let mut punch = false;
            if let Ok(_st) = FB_STATE.lock() {
                file_pieces::pn_mem_pieces_unreserve();
                if l < 0 {
                    unmapped += 1;
                    fb_log(
                        h,
                        2,
                        &format!(
                            "file-backed pools: guest range {a:#x}-{e:#x} unmapped after failed recovery ({}), file extent retained at {:#x}",
                            std::io::Error::from_raw_os_error(-r),
                            piece.off
                        ),
                    );
                } else if r == 0 || l > 0 {
                    punch = true;
                    rb = rb.wrapping_add(c);
                    lostn = lostn.wrapping_add(l);
                } else {
                    failed += 1;
                    file_pieces::pn_mem_pieces_insert(a as usize, e as usize, piece.off);
                }
                FB_ACTIVE_COUNT.store(file_pieces::pn_mem_pieces_count(), Ordering::Relaxed);
            }
            if punch {
                fb_punch_or_defer(h, fd, piece.off, e - a);
            }
        }
        if back {
            if let Some(f) = h.unlock_pl {
                f(h.ctx);
            }
        }
        if k == 0 {
            return;
        }
        let mut buf = [0u8; 400];
        let ng = match FB_STATE.lock() {
            Ok(mut st) => {
                st.back = st.back.wrapping_add(rb);
                st.back_fails = st.back_fails.wrapping_add(u64::from(failed + unmapped));
                st.gone = st.gone.wrapping_add(1);
                fb_format_line(&st, &mut buf);
                st.gone
            }
            Err(_) => return,
        };
        let line = line_to_str(&buf);
        if failed != 0 {
            fb_log(
                h,
                2,
                &format!(
                    "file-backed pools: {lo:#x}-{hi:#x}: {failed} of {k} pieces did not go back to anonymous memory (a mapping or the protections failed): they stay file-backed with their bytes. {line}"
                ),
            );
        } else if ng <= 8 || (ng & 63) == 0 || lostn != 0 {
            let what = if back {
                "finalized, back to anonymous memory"
            } else {
                "released (dropped)"
            };
            let sfx = if k == 1 { "" } else { "s" };
            let note = if lostn != 0 {
                " (a failed mremap took a range down: mapped again from the copy)"
            } else {
                ""
            };
            let dt_ms = fb_now_ns(h).wrapping_sub(t0) as f64 / 1e6;
            fb_log(
                h,
                1,
                &format!(
                    "file-backed pools: {lo:#x}-{hi:#x} {what}: {k} piece{sfx}, {:.1} MiB read back ({dt_ms:.1} ms){note}; {line}",
                    rb as f64 / 1_048_576.0
                ),
            );
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fb_state_starts_closed_and_formats_only_after_activity() {
        let st = FbState::new();
        assert_eq!(st.fd, -2);
        assert_eq!(st.pools, 0);
        assert_eq!(st.fails, 0);
    }

    #[cfg(unix)]
    #[test]
    fn posix_file_roundtrip_skips_zero_pages_and_preserves_data() {
        let dir = std::env::temp_dir();
        let fd = fb_open(dir.to_str().unwrap()).unwrap();
        let mut next = 0u64;
        let off = fb_alloc(fd, &mut next, 4 * VKFB_PG).unwrap();
        assert_eq!(off, 0);
        assert_eq!(next, 4 * VKFB_PG);

        let p = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                (4 * VKFB_PG) as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(p, libc::MAP_FAILED);
        let base = p as usize as u64;
        unsafe {
            *(p as *mut u64) = 0x1122_3344_5566_7788;
            *((p as *mut u8).add(2 * VKFB_PG as usize) as *mut u64) = 0xCAFE_BABE_DEAD_BEEF;
        }
        let runs = [PnMemProtRun {
            lo: base,
            hi: base + 4 * VKFB_PG,
            prot: PROT_READ | libc::PROT_WRITE,
        }];
        let pm = fb_open_pm();
        let (rc, copied, lost) = fb_to_file(fd, off, base, (4 * VKFB_PG) as usize, &runs, pm);
        assert_eq!(rc, 0);
        assert_eq!(lost, 0);
        assert_eq!(copied, 2 * VKFB_PG);
        assert_eq!(unsafe { *(p as *const u64) }, 0x1122_3344_5566_7788);
        assert_eq!(
            unsafe { *((p as *const u8).add(VKFB_PG as usize) as *const u64) },
            0
        );

        let (rc2, back, lost2) = fb_to_anon(fd, off, base, (4 * VKFB_PG) as usize, &runs);
        assert_eq!(rc2, 0);
        assert_eq!(lost2, 0);
        assert_eq!(back, 2 * VKFB_PG);
        assert_eq!(unsafe { *(p as *const u64) }, 0x1122_3344_5566_7788);
        assert_eq!(
            unsafe { *((p as *const u8).add(2 * VKFB_PG as usize) as *const u64) },
            0xCAFE_BABE_DEAD_BEEF
        );

        fb_punch(fd, off, 4 * VKFB_PG);
        unsafe {
            if pm >= 0 {
                libc::close(pm);
            }
            libc::close(fd);
            libc::munmap(p, (4 * VKFB_PG) as usize);
        }
    }
}
