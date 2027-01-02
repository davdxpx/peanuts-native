// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold `.bss` flash file-backing, thread enumeration, and QoS nice-value mapping migrated from
//! `engine/host/plat/plat_android.c`.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

/// Page alignment required by `plat_bss_fileback` (`PN_MEM_BSS_PAGE`).
pub const BSS_PAGE: usize = 4096;
/// Linux `TMPFS_MAGIC` (`<linux/magic.h>`).
pub const TMPFS_MAGIC: i64 = 0x0102_1994;
/// Linux `RAMFS_MAGIC` (`<linux/magic.h>`).
pub const RAMFS_MAGIC: i64 = 0x8584_58f6;

/// `plat_qos_t` values from `engine/host/plat/plat.h`.
pub const PLAT_QOS_UNSPECIFIED: i32 = 0x00;
pub const PLAT_QOS_UTILITY: i32 = 0x11;
pub const PLAT_QOS_USER_INITIATED: i32 = 0x19;
pub const PLAT_QOS_USER_INTERACTIVE: i32 = 0x21;

/// Returns `true` when `[addr, addr + len)` is non-empty and page-aligned for `.bss` file-backing.
#[inline]
pub const fn bss_args_aligned(addr: usize, len: usize) -> bool {
    addr != 0 && len != 0 && ((addr | len) & (BSS_PAGE - 1)) == 0
}

/// Returns `true` when `statfs.f_type` names a RAM-backed filesystem (`tmpfs` or `ramfs`).
#[inline]
pub const fn bss_fs_is_ram(f_type: i64) -> bool {
    f_type == TMPFS_MAGIC || f_type == RAMFS_MAGIC
}

/// Extracts `MemTotal` in MiB from `/proc/meminfo` bytes, or `0` if absent/malformed.
pub fn parse_meminfo_total_mb(bytes: &[u8]) -> u64 {
    for line in bytes.split(|&b| b == b'\n') {
        let Some(rest) = line.strip_prefix(b"MemTotal:") else {
            continue;
        };
        let rest = rest.trim_ascii_start();
        let end = rest
            .iter()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(rest.len());
        if end == 0 {
            return 0;
        }
        let Ok(s) = core::str::from_utf8(&rest[..end]) else {
            return 0;
        };
        return s.parse::<u64>().map_or(0, |kb| kb / 1024);
    }
    0
}

/// Parses a numeric `/proc/self/task/<tid>` directory name, ignoring `.`, `..`, and non-digits.
pub fn parse_task_tid(name: &[u8]) -> Option<usize> {
    if name.is_empty() || !name[0].is_ascii_digit() {
        return None;
    }
    let mut val: usize = 0;
    for &b in name {
        if !b.is_ascii_digit() {
            break;
        }
        val = val.checked_mul(10)?.checked_add(usize::from(b - b'0'))?;
    }
    Some(val)
}

/// Maps `plat_qos_t` to Android thread nice priority (`DISPLAY -4`, `DEFAULT 0`, `BACKGROUND 10`).
#[inline]
pub const fn qos_to_nice(qos: i32) -> i32 {
    if qos == PLAT_QOS_USER_INTERACTIVE {
        -4
    } else if qos == PLAT_QOS_UTILITY {
        10
    } else {
        0
    }
}

/// Maps a thread nice priority back to `plat_qos_t`.
#[inline]
pub const fn nice_to_qos(nice: i32) -> i32 {
    if nice < 0 {
        PLAT_QOS_USER_INTERACTIVE
    } else if nice > 0 {
        PLAT_QOS_UTILITY
    } else {
        PLAT_QOS_USER_INITIATED
    }
}

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use core::ffi::{CStr, c_int, c_void};
    use core::ptr::null_mut;

    const MREMAP_MAYMOVE: c_int = 1;
    const MREMAP_FIXED: c_int = 2;

    unsafe extern "C" {
        fn pn_mem_bss_should_fileback(
            size_bytes: u64,
            mem_total_mb: u64,
            free_disk_bytes: u64,
            dirty_est_bytes: u64,
        ) -> bool;
        fn mremap(
            old_address: *mut c_void,
            old_size: usize,
            new_size: usize,
            flags: c_int,
            ...
        ) -> *mut c_void;
    }

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn read_memtotal_mb() -> u64 {
        let Ok(bytes) = std::fs::read("/proc/meminfo") else {
            return 0;
        };
        parse_meminfo_total_mb(&bytes)
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn plat_bss_fileback_impl(addr: *mut c_void, len: usize) -> c_int {
        if !bss_args_aligned(addr.addr(), len) {
            return 0;
        }
        // SAFETY: static NUL-terminated env var name.
        let dir_ptr = unsafe { rt_config::env_store::pn_rt_env_get(c"TMPDIR".as_ptr()) };
        if dir_ptr.is_null() {
            return 0;
        }
        // SAFETY: `pn_rt_env_get` returns null or a valid NUL-terminated string.
        let dir = unsafe { CStr::from_ptr(dir_ptr) };
        let dir_bytes = dir.to_bytes();
        if dir_bytes.is_empty() {
            return 0;
        }
        // SAFETY: valid C string and initialized `statfs` / `statvfs` structs.
        let free_bytes = unsafe {
            let mut sfs = core::mem::MaybeUninit::<libc::statfs>::zeroed();
            if libc::statfs(dir.as_ptr(), sfs.as_mut_ptr()) != 0 {
                return 0;
            }
            if bss_fs_is_ram(sfs.assume_init().f_type as i64) {
                return 0;
            }
            let mut sv = core::mem::MaybeUninit::<libc::statvfs>::zeroed();
            if libc::statvfs(dir.as_ptr(), sv.as_mut_ptr()) != 0 {
                0
            } else {
                let sv = sv.assume_init();
                (sv.f_bavail as u64).saturating_mul(sv.f_frsize as u64)
            }
        };
        let ram_mb = read_memtotal_mb();
        // SAFETY: pure policy query in `rt-memory`.
        if !unsafe { pn_mem_bss_should_fileback(len as u64, ram_mb, free_bytes, 0) } {
            return 0;
        }
        // SAFETY: standard POSIX/Linux tmpfile creation.
        let mut fd = unsafe {
            libc::open(
                dir.as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            let suffix = b"/pn_bss_XXXXXX\0";
            let mut tmpl = [0u8; 512];
            let total = dir_bytes.len() + suffix.len();
            if total > tmpl.len() {
                return 0;
            }
            tmpl[..dir_bytes.len()].copy_from_slice(dir_bytes);
            tmpl[dir_bytes.len()..total].copy_from_slice(suffix);
            // SAFETY: NUL-terminated mutable template buffer.
            fd = unsafe { libc::mkostemp(tmpl.as_mut_ptr().cast(), libc::O_CLOEXEC) };
            if fd < 0 {
                return 0;
            }
            // SAFETY: valid NUL-terminated path just created.
            unsafe { libc::unlink(tmpl.as_ptr().cast()) };
        }
        // SAFETY: valid open file descriptor.
        unsafe {
            if libc::fallocate(fd, 0, 0, len as libc::off_t) != 0 {
                libc::close(fd);
                return 0;
            }
            let tmp = libc::mmap(
                null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            );
            if tmp == libc::MAP_FAILED {
                libc::close(fd);
                return 0;
            }
            let moved = mremap(tmp, len, len, MREMAP_MAYMOVE | MREMAP_FIXED, addr);
            if moved == libc::MAP_FAILED {
                let e = errno();
                if libc::msync(addr, len, libc::MS_ASYNC) != 0 && errno() == libc::ENOMEM {
                    let rec = libc::mmap(
                        addr,
                        len,
                        libc::PROT_READ | libc::PROT_WRITE,
                        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED,
                        -1,
                        0,
                    );
                    if rec != addr {
                        let e2 = errno();
                        libc::munmap(tmp, len);
                        libc::close(fd);
                        rt_config::log::log(format_args!(
                            "module .bss file-backing: mremap failed (errno {e}) and anonymous recovery failed (errno {e2})"
                        ));
                        std::process::abort();
                    }
                }
                libc::munmap(tmp, len);
                libc::close(fd);
                rt_config::log::log(format_args!(
                    "module .bss file-backing: mremap failed (errno {e}); kept anonymous mapping"
                ));
                return 0;
            }
            libc::close(fd);
        }
        rt_config::log::log(format_args!(
            "module .bss file-backing: {} MiB backed by unlinked flash file in {}",
            len >> 20,
            dir.to_string_lossy()
        ));
        1
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn plat_threads(list: *mut *mut usize, n: *mut u32) -> c_int {
        // SAFETY: POSIX directory enumeration over `/proc/self/task` with C-heap output buffer.
        unsafe {
            let d = libc::opendir(c"/proc/self/task".as_ptr());
            if d.is_null() {
                return -1;
            }
            let mut cap: usize = 64;
            let mut k: usize = 0;
            let mut l = libc::malloc(cap * size_of::<usize>()).cast::<usize>();
            while !l.is_null() {
                let e = libc::readdir(d);
                if e.is_null() {
                    break;
                }
                let name = CStr::from_ptr((*e).d_name.as_ptr()).to_bytes();
                let Some(tid) = parse_task_tid(name) else {
                    continue;
                };
                if k == cap {
                    let Some(next_cap) = cap.checked_mul(2) else {
                        libc::free(l.cast());
                        l = null_mut();
                        break;
                    };
                    let m = libc::realloc(l.cast(), next_cap * size_of::<usize>()).cast::<usize>();
                    if m.is_null() {
                        libc::free(l.cast());
                        l = null_mut();
                        break;
                    }
                    cap = next_cap;
                    l = m;
                }
                l.add(k).write(tid);
                k += 1;
            }
            libc::closedir(d);
            if l.is_null() {
                return -1;
            }
            if !list.is_null() {
                *list = l;
            } else {
                libc::free(l.cast());
            }
            if !n.is_null() {
                *n = k as u32;
            }
            0
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn plat_threads_release(list: *mut usize, _n: u32) {
        // SAFETY: `list` was allocated by `plat_threads` with `libc::malloc`.
        unsafe { libc::free(list.cast()) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn plat_qos_set_self(q: c_int) -> c_int {
        // SAFETY: `gettid` + `setpriority` on current thread.
        unsafe {
            let tid = libc::gettid() as libc::id_t;
            if libc::setpriority(libc::PRIO_PROCESS, tid, qos_to_nice(q)) != 0 {
                -1
            } else {
                0
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn plat_qos_of(t: libc::pthread_t) -> c_int {
        // SAFETY: clear `errno` via `std::io::Error`? Bionic exposes `__errno` via `libc::__errno`.
        unsafe {
            *libc::__errno() = 0;
            let tid = libc::pthread_gettid_np(t) as libc::id_t;
            let nice = libc::getpriority(libc::PRIO_PROCESS, tid);
            if *libc::__errno() != 0 {
                PLAT_QOS_UNSPECIFIED
            } else {
                nice_to_qos(nice)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bss_alignment_and_ram_fs_detection() {
        assert!(!bss_args_aligned(0, 4096));
        assert!(!bss_args_aligned(4096, 0));
        assert!(!bss_args_aligned(4097, 4096));
        assert!(!bss_args_aligned(4096, 4095));
        assert!(bss_args_aligned(4096, 8192));

        assert!(bss_fs_is_ram(TMPFS_MAGIC));
        assert!(bss_fs_is_ram(RAMFS_MAGIC));
        assert!(!bss_fs_is_ram(0xef53)); // ext4
    }

    #[test]
    fn meminfo_total_mb_and_task_tid_parsing() {
        let info = b"MemTotal:        16384000 kB\nMemFree:         8000000 kB\n";
        assert_eq!(parse_meminfo_total_mb(info), 16_000);
        assert_eq!(parse_meminfo_total_mb(b"MemFree: 1024 kB\n"), 0);
        assert_eq!(parse_meminfo_total_mb(b"MemTotal: invalid\n"), 0);

        assert_eq!(parse_task_tid(b"."), None);
        assert_eq!(parse_task_tid(b".."), None);
        assert_eq!(parse_task_tid(b"task1"), None);
        assert_eq!(parse_task_tid(b"0"), Some(0));
        assert_eq!(parse_task_tid(b"12345"), Some(12_345));
        assert_eq!(parse_task_tid(b"999999999999999999999999"), None);
    }

    #[test]
    fn qos_nice_round_trip() {
        assert_eq!(qos_to_nice(PLAT_QOS_USER_INTERACTIVE), -4);
        assert_eq!(qos_to_nice(PLAT_QOS_UTILITY), 10);
        assert_eq!(qos_to_nice(PLAT_QOS_USER_INITIATED), 0);
        assert_eq!(qos_to_nice(PLAT_QOS_UNSPECIFIED), 0);

        assert_eq!(nice_to_qos(-4), PLAT_QOS_USER_INTERACTIVE);
        assert_eq!(nice_to_qos(-20), PLAT_QOS_USER_INTERACTIVE);
        assert_eq!(nice_to_qos(0), PLAT_QOS_USER_INITIATED);
        assert_eq!(nice_to_qos(10), PLAT_QOS_UTILITY);
    }
}
