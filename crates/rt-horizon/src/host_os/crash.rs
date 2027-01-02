// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Signal handling, crash diagnostics, ARMv8.2 PAC emulation, per-thread alternate signal stacks,
//! page-fault / pre-write hook dispatch, and the optional stall watchdog ported from
//! `engine/host/crash.c`.

#[cfg(target_os = "android")]
use super::game_log::diag_flush_repeats;
#[cfg(target_os = "android")]
use super::module::modules;
#[cfg(target_os = "android")]
use core::ffi::{CStr, c_char, c_int, c_void};
use core::fmt::{self, Write};
#[cfg(target_os = "android")]
use core::ptr::{null, null_mut};
#[cfg(target_os = "android")]
use core::sync::atomic::AtomicUsize;
#[cfg(target_os = "android")]
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::*};

pub(crate) const MAX_FAULT_HOOK: usize = 8;

/// Fixed-capacity stack formatter for async-signal-safe output (never allocates or panics).
pub(crate) struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    pub(crate) const fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    pub(crate) fn push_bytes(&mut self, bytes: &[u8]) {
        let avail = N.saturating_sub(self.len);
        let copy = bytes.len().min(avail);
        if copy != 0 {
            self.buf[self.len..self.len + copy].copy_from_slice(&bytes[..copy]);
            self.len += copy;
        }
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn as_cstr_ptr(&mut self) -> *const core::ffi::c_char {
        let nul = self.len.min(N.saturating_sub(1));
        self.buf[nul] = 0;
        self.buf.as_ptr().cast()
    }
}

impl<const N: usize> Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_bytes(s.as_bytes());
        Ok(())
    }
}

/// Parses a single `lo-hi` hex address range at the start of a `/proc/self/maps` line.
pub(crate) fn parse_maps_range(line: &[u8]) -> Option<(u64, u64)> {
    let end = line
        .iter()
        .position(|&b| b == b' ' || b == b'\t')
        .unwrap_or(line.len());
    let range = &line[..end];
    let dash = range.iter().position(|&b| b == b'-')?;
    let lo_s = core::str::from_utf8(&range[..dash]).ok()?;
    let hi_s = core::str::from_utf8(&range[dash + 1..]).ok()?;
    let lo = u64::from_str_radix(lo_s, 16).ok()?;
    let hi = u64::from_str_radix(hi_s, 16).ok()?;
    Some((lo, hi))
}

/// Tracks the previous, matching (or gap), and following lines of `/proc/self/maps` without allocating.
pub(crate) struct MapsWindow {
    prev: [u8; 384],
    prev_len: usize,
    after: bool,
    done: bool,
}

impl MapsWindow {
    pub(crate) const fn new() -> Self {
        Self {
            prev: [0u8; 384],
            prev_len: 0,
            after: false,
            done: false,
        }
    }

    /// Feeds one NUL-free line without trailing `\n` and appends output into `emit`.
    pub(crate) fn feed(&mut self, addr: u64, line: &[u8], mut emit: impl FnMut(&[u8])) -> bool {
        if self.done {
            return true;
        }
        let Some((lo, hi)) = parse_maps_range(line) else {
            return false;
        };
        if self.after {
            emit(b"[dm] fault maps:   ");
            emit(line);
            emit(b"\n");
            self.done = true;
            return true;
        }
        if hi <= addr {
            let copy = line.len().min(self.prev.len());
            self.prev[..copy].copy_from_slice(&line[..copy]);
            self.prev_len = copy;
            return false;
        }
        if self.prev_len != 0 {
            emit(b"[dm] fault maps:   ");
            emit(&self.prev[..self.prev_len]);
            emit(b"\n");
        }
        if lo > addr {
            let mut gap = StackBuf::<128>::new();
            let _ = writeln!(gap, "[dm] fault maps: > {addr:#x} is in no mapping");
            emit(gap.as_bytes());
            emit(b"[dm] fault maps:   ");
            emit(line);
            emit(b"\n");
            self.done = true;
            return true;
        }
        emit(b"[dm] fault maps: > ");
        emit(line);
        emit(b"\n");
        self.after = true;
        false
    }
}

/// Emulates a cold ARMv9 PAC instruction on cores without `FEAT_PAuth`.
///
/// Returns `true` if `insn` was emulated and the caller should resume from the updated `pc`.
pub(crate) fn pac_emulate(
    insn: u32,
    pc: &mut u64,
    lr: u64,
    get_x: impl Fn(u32) -> u64,
    set_x: impl FnOnce(u32, u64),
) -> bool {
    if insn == 0xD65F_0FFF || insn == 0xD65F_0BFF {
        // RETAB / RETAA
        *pc = lr;
        return true;
    }
    if (insn & 0xFFC0_FC00) == 0x9AC0_3000 {
        // PACGA Xd, Xn, Xm: deterministic stand-in with code in upper 32 bits.
        let rd = insn & 0x1F;
        let rn = (insn >> 5) & 0x1F;
        let rm = (insn >> 16) & 0x1F;
        let a = if rn == 31 { 0 } else { get_x(rn) };
        let b = if rm == 31 { 0 } else { get_x(rm) };
        let mut h = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 33;
        h = h.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        h ^= h >> 29;
        if rd != 31 {
            set_x(rd, (h & 0xFFFF_FFFF) << 32);
        }
        *pc = pc.wrapping_add(4);
        return true;
    }
    match insn & 0xFFFF_FC00 {
        // PACIA/IB/DA/DB, AUTIA/IB/DA/DB
        0xDAC1_0000 | 0xDAC1_0400 | 0xDAC1_0800 | 0xDAC1_0C00 | 0xDAC1_1000 | 0xDAC1_1400
        | 0xDAC1_1800 | 0xDAC1_1C00 => {
            *pc = pc.wrapping_add(4);
            true
        }
        _ => false,
    }
}

/// Decision produced by one tick of the stall watchdog state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchAction {
    None,
    DumpStall1s,
    DumpIdle { idle_s: u64, dump_num: u32 },
    Kill { idle_s: u64 },
}

/// Pure state machine for `watchdog_main`, separated for deterministic host tests.
pub(crate) struct WatchState {
    pub dumps: u32,
    pub last_dump_ns: u64,
    pub dumped_for_ns: u64,
    pub armed_for_ns: u64,
    pub stage: usize,
}

impl WatchState {
    pub(crate) const fn new() -> Self {
        Self {
            dumps: 0,
            last_dump_ns: 0,
            dumped_for_ns: 0,
            armed_for_ns: 0,
            stage: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        last_ns: u64,
        now_ns: u64,
        hold: bool,
        pregame: bool,
        tick: u32,
        count: u64,
        stall_s: u32,
        dump_s: u32,
    ) -> WatchAction {
        if last_ns > now_ns || hold {
            return WatchAction::None;
        }
        let elapsed_ns = now_ns - last_ns;
        let stall_ns = u64::from(stall_s) * 1_000_000_000;
        if stall_s != 0 && elapsed_ns >= stall_ns {
            return WatchAction::Kill {
                idle_s: elapsed_ns / 1_000_000_000,
            };
        }
        if stall_s != 0
            && !pregame
            && tick > 0
            && elapsed_ns >= 1_000_000_000
            && elapsed_ns < stall_ns
            && self.dumps < 3
            && (self.dumps == 0 || self.dumped_for_ns != last_ns)
            && (self.last_dump_ns == 0
                || now_ns.saturating_sub(self.last_dump_ns) >= 10_000_000_000)
        {
            self.dumps += 1;
            self.last_dump_ns = now_ns;
            self.dumped_for_ns = last_ns;
            return WatchAction::DumpStall1s;
        }
        if dump_s != 0 && count > 0 {
            if self.armed_for_ns != last_ns {
                self.armed_for_ns = last_ns;
                self.stage = 0;
            }
            const AFTER: [u64; 3] = [0, 10, 40];
            let idle_s = elapsed_ns / 1_000_000_000;
            if self.stage < AFTER.len() && idle_s >= u64::from(dump_s) + AFTER[self.stage] {
                let dump_num = (self.stage + 1) as u32;
                self.stage += 1;
                return WatchAction::DumpIdle { idle_s, dump_num };
            }
        }
        WatchAction::None
    }
}

#[cfg(target_os = "android")]
fn fault_code_name(sig: c_int, code: c_int) -> &'static str {
    // From Android NDK <asm-generic/siginfo.h>; libc-0.2.191 omits these on Android.
    const SEGV_MAPERR: c_int = 1;
    const SEGV_ACCERR: c_int = 2;
    if sig == libc::SIGSEGV {
        match code {
            SEGV_MAPERR => "SEGV_MAPERR: nothing mapped there",
            SEGV_ACCERR => "SEGV_ACCERR: mapped, no permission",
            _ => "other",
        }
    } else {
        match code {
            libc::BUS_ADRALN => "BUS_ADRALN",
            libc::BUS_ADRERR => "BUS_ADRERR",
            libc::BUS_OBJERR => "BUS_OBJERR",
            _ => "other",
        }
    }
}

#[cfg(target_os = "android")]
type FaultHookFn = unsafe extern "C" fn(*mut c_void, c_int, *mut c_void) -> c_int;
#[cfg(target_os = "android")]
type WritePrepFn = unsafe extern "C" fn(*mut c_void, usize);
#[cfg(target_os = "android")]
type FaultExplainFn = unsafe extern "C" fn(*mut c_void);
#[cfg(target_os = "android")]
type ResReportFn = unsafe extern "C" fn(u32, *const c_char);
#[cfg(target_os = "android")]
type TrapHookFn = unsafe extern "C" fn(*mut libc::ucontext_t) -> c_int;
#[cfg(target_os = "android")]
type DumpHookFn = unsafe extern "C" fn();
#[cfg(target_os = "android")]
type ThreadLineFn = unsafe extern "C" fn(*mut c_char, usize) -> c_int;
#[cfg(target_os = "android")]
type CompileNoteFn = unsafe extern "C" fn(c_int, u64, u64);

#[cfg(target_os = "android")]
unsafe extern "C" {
    fn module_of(p: *const c_void) -> *const super::module::Module;
    fn dm_main_build_id() -> *const c_char;
    fn plat_mem_read(addr: u64, out: *mut c_void, len: usize) -> c_int;
    fn plat_uc_esr(uc: *mut libc::ucontext_t) -> u64;
    fn ftrylockfile(stream: *mut libc::FILE) -> c_int;
    fn funlockfile(stream: *mut libc::FILE);
}

#[cfg(target_os = "android")]
static WATCH_LAST_NS: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "android")]
static WATCH_COUNT: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "android")]
static WATCH_TICK: AtomicU32 = AtomicU32::new(0);
#[cfg(target_os = "android")]
static WATCH_PREGAME: AtomicI32 = AtomicI32::new(1);
#[cfg(target_os = "android")]
static WATCH_HOLD: AtomicI32 = AtomicI32::new(0);
#[cfg(target_os = "android")]
static WATCH_STAGE_IDX: AtomicI32 = AtomicI32::new(0);
#[cfg(target_os = "android")]
static WATCH_STALL_S: AtomicU32 = AtomicU32::new(0);
#[cfg(target_os = "android")]
static WATCH_DUMP_S: AtomicU32 = AtomicU32::new(0);

#[cfg(target_os = "android")]
static DUMP_HOOK: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "android")]
static THREAD_LINE: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "android")]
static WAIT_DUMP: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "android")]
static COMPILE_NOTE: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "android")]
static TRAP_HOOK: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "android")]
static RES_REPORT: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "android")]
static CRASH_OWNER: AtomicUsize = AtomicUsize::new(0);

#[cfg(target_os = "android")]
static FAULT_HOOKS: [AtomicUsize; MAX_FAULT_HOOK] = [const { AtomicUsize::new(0) }; MAX_FAULT_HOOK];
#[cfg(target_os = "android")]
static N_FAULT_HOOK: AtomicI32 = AtomicI32::new(0);
#[cfg(target_os = "android")]
static WRITE_PREPS: [AtomicUsize; MAX_FAULT_HOOK] = [const { AtomicUsize::new(0) }; MAX_FAULT_HOOK];
#[cfg(target_os = "android")]
static N_WRITE_PREP: AtomicI32 = AtomicI32::new(0);
#[cfg(target_os = "android")]
static FAULT_EXPLAINS: [AtomicUsize; MAX_FAULT_HOOK] =
    [const { AtomicUsize::new(0) }; MAX_FAULT_HOOK];
#[cfg(target_os = "android")]
static N_FAULT_EXPLAIN: AtomicI32 = AtomicI32::new(0);

#[cfg(target_os = "android")]
struct StageBufs(std::cell::UnsafeCell<[[u8; 256]; 2]>);
// SAFETY: double-buffered; producer writes `1 - idx` before flipping `WATCH_STAGE_IDX`.
#[cfg(target_os = "android")]
unsafe impl Sync for StageBufs {}
#[cfg(target_os = "android")]
static WATCH_STAGE: StageBufs = {
    let mut a = [0u8; 256];
    let s = b"startup";
    let mut i = 0;
    while i < s.len() {
        a[i] = s[i];
        i += 1;
    }
    StageBufs(std::cell::UnsafeCell::new([a, a]))
};

#[cfg(target_os = "android")]
struct PrevSignals(std::cell::UnsafeCell<[libc::sigaction; 64]>);
// SAFETY: written once in `crash_install` before fault delivery, read in `on_crash`.
#[cfg(target_os = "android")]
unsafe impl Sync for PrevSignals {}
#[cfg(target_os = "android")]
static CRASH_PREV: PrevSignals = PrevSignals(std::cell::UnsafeCell::new(
    [const {
        // SAFETY: zero-initialized `sigaction` is valid before `sigaction()` fills it.
        unsafe { core::mem::zeroed() }
    }; 64],
));

#[cfg(target_os = "android")]
fn watch_now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid writable local timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec as u64)
        .wrapping_mul(1_000_000_000)
        .wrapping_add(ts.tv_nsec as u64)
}

#[cfg(target_os = "android")]
fn write_stderr_raw(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    // SAFETY: async-signal-safe write to stderr fd 2.
    unsafe {
        let _ = libc::write(2, bytes.as_ptr().cast(), bytes.len());
    }
}

#[cfg(target_os = "android")]
fn stage_bytes(idx: i32) -> &'static [u8] {
    let slot = (idx & 1) as usize;
    // SAFETY: double-buffered stage string.
    let buf = unsafe { &(*WATCH_STAGE.0.get())[slot] };
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    &buf[..end]
}

#[cfg(target_os = "android")]
fn basename_bytes(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&b| b == b'/') {
        Some(pos) => &path[pos + 1..],
        None => path,
    }
}

#[cfg(target_os = "android")]
fn register_slot(
    table: &[AtomicUsize; MAX_FAULT_HOOK],
    count: &AtomicI32,
    fp: usize,
    fatal: &[u8],
) {
    let i = count.load(Acquire);
    if i as usize >= MAX_FAULT_HOOK {
        let mut msg = StackBuf::<128>::new();
        msg.push_bytes(b"[dm] FATAL ");
        msg.push_bytes(fatal);
        msg.push_bytes(b"\n");
        write_stderr_raw(msg.as_bytes());
        // SAFETY: matches `die()` abort contract.
        unsafe { libc::abort() };
    }
    table[i as usize].store(fp, Release);
    count.store(i + 1, Release);
}

#[cfg(target_os = "android")]
fn fmt_off_into<const N: usize>(out: &mut StackBuf<N>, tag: &[u8], addr: u64) {
    let sep = if tag.is_empty() { b"" as &[u8] } else { b"=" };
    // SAFETY: `module_of` returns null or a valid `Module`.
    let m = unsafe { module_of(addr as *const c_void) };
    if !m.is_null() {
        let m = unsafe { &*m };
        out.push_bytes(b" ");
        out.push_bytes(tag);
        out.push_bytes(sep);
        out.push_bytes(m.name().to_bytes());
        let _ = write!(out, "+{:#x}", addr.wrapping_sub(m.base as u64));
        return;
    }
    let mut di: libc::Dl_info = unsafe { core::mem::zeroed() };
    if unsafe { libc::dladdr(addr as *const c_void, &mut di) } != 0 {
        if !di.dli_sname.is_null() {
            let sname = unsafe { CStr::from_ptr(di.dli_sname) }.to_bytes();
            out.push_bytes(b" ");
            out.push_bytes(tag);
            out.push_bytes(sep);
            out.push_bytes(sname);
            let _ = write!(out, "+{:#x}", addr.wrapping_sub(di.dli_saddr as u64));
            return;
        }
        if !di.dli_fname.is_null() && !di.dli_fbase.is_null() {
            let fname = unsafe { CStr::from_ptr(di.dli_fname) }.to_bytes();
            let base = basename_bytes(fname);
            out.push_bytes(b" ");
            out.push_bytes(tag);
            out.push_bytes(sep);
            let _ = write!(out, "{addr:#x} (");
            out.push_bytes(base);
            let _ = write!(out, "+{:#x})", addr.wrapping_sub(di.dli_fbase as u64));
            return;
        }
    }
    out.push_bytes(b" ");
    out.push_bytes(tag);
    out.push_bytes(sep);
    let _ = write!(out, "{addr:#x}");
}

#[cfg(target_os = "android")]
fn dump_maps_around(addr: u64) {
    // Async-signal-safe open/read/close scan over /proc/self/maps (zero heap allocation).
    let fd = unsafe {
        libc::open(
            c"/proc/self/maps".as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return;
    }
    let mut win = MapsWindow::new();
    let mut chunk = [0u8; 1024];
    let mut line = [0u8; 384];
    let mut line_len = 0usize;
    let mut discard = false;
    loop {
        let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n <= 0 {
            break;
        }
        for &b in &chunk[..n as usize] {
            if b == b'\n' {
                if !discard && line_len != 0 && win.feed(addr, &line[..line_len], write_stderr_raw)
                {
                    unsafe { libc::close(fd) };
                    return;
                }
                line_len = 0;
                discard = false;
            } else if !discard {
                if line_len < line.len() {
                    line[line_len] = b;
                    line_len += 1;
                } else {
                    discard = true;
                }
            }
        }
    }
    if !discard && line_len != 0 {
        let _ = win.feed(addr, &line[..line_len], write_stderr_raw);
    }
    unsafe { libc::close(fd) };
}

#[cfg(target_os = "android")]
fn crash_fault_where(sig: c_int, si: &libc::siginfo_t, is_write: bool) {
    if sig != libc::SIGSEGV && sig != libc::SIGBUS {
        return;
    }
    let code = fault_code_name(sig, si.si_code);
    let rw = if is_write { "write" } else { "read" };
    let nh = N_FAULT_HOOK.load(Relaxed);
    let addr_ptr = unsafe { si.si_addr() };
    let mut msg = StackBuf::<256>::new();
    let _ = writeln!(
        msg,
        "[dm] fault: code {} ({code}), {rw}, {nh} fault hooks did not claim it",
        si.si_code
    );
    write_stderr_raw(msg.as_bytes());
    dump_maps_around(addr_ptr as u64);
    let ne = N_FAULT_EXPLAIN.load(Acquire);
    for i in 0..ne {
        let fp = FAULT_EXPLAINS[i as usize].load(Acquire);
        if fp != 0 {
            // SAFETY: registered process-lifetime explain callback.
            let f: FaultExplainFn = unsafe { core::mem::transmute(fp) };
            unsafe { f(addr_ptr) };
        }
    }
}

#[cfg(target_os = "android")]
fn call_noarg(slot: &AtomicUsize) {
    let fp = slot.load(Acquire);
    if fp != 0 {
        let f: DumpHookFn = unsafe { core::mem::transmute(fp) };
        unsafe { f() };
    }
}

#[cfg(target_os = "android")]
extern "C" fn watchdog_main(_arg: *mut c_void) -> *mut c_void {
    let mut state = WatchState::new();
    loop {
        unsafe { libc::usleep(250_000) };
        let last = WATCH_LAST_NS.load(Acquire);
        let now = watch_now_ns();
        let hold = WATCH_HOLD.load(Acquire) != 0;
        if last > now {
            continue;
        }
        if hold {
            WATCH_LAST_NS.store(now, Release);
            continue;
        }
        let action = state.step(
            last,
            now,
            false,
            WATCH_PREGAME.load(Acquire) != 0,
            WATCH_TICK.load(Acquire),
            WATCH_COUNT.load(Acquire),
            WATCH_STALL_S.load(Relaxed),
            WATCH_DUMP_S.load(Relaxed),
        );
        match action {
            WatchAction::None => {}
            WatchAction::DumpStall1s => {
                unsafe { crash_dump_now(c"progress stalled for over 1 second".as_ptr()) };
            }
            WatchAction::DumpIdle { idle_s, dump_num } => {
                let mut why = StackBuf::<96>::new();
                let _ = write!(
                    why,
                    "no frame presented for {idle_s} s (dump {dump_num} of 3)"
                );
                let mut line = StackBuf::<128>::new();
                line.push_bytes(b"[dm] [RED] stall: ");
                line.push_bytes(why.as_bytes());
                line.push_bytes(b"\n");
                write_stderr_raw(line.as_bytes());
                unsafe { crash_dump_now(why.as_cstr_ptr()) };
            }
            WatchAction::Kill { idle_s } => {
                let tick = WATCH_TICK.load(Acquire);
                let mut line = StackBuf::<384>::new();
                let _ = write!(
                    line,
                    "[dm] [RED] watchdog: no progress since second {idle_s}, stuck at tick {tick} / stage "
                );
                line.push_bytes(stage_bytes(WATCH_STAGE_IDX.load(Acquire)));
                line.push_bytes(b"\n");
                write_stderr_raw(line.as_bytes());
                call_noarg(&DUMP_HOOK);
                call_noarg(&WAIT_DUMP);
                unsafe { libc::_exit(128 + libc::SIGALRM) };
            }
        }
    }
}

#[cfg(target_os = "android")]
unsafe fn crash_gate(sig: c_int) {
    let me = unsafe { libc::pthread_self() } as usize;
    match CRASH_OWNER.compare_exchange(0, me, SeqCst, SeqCst) {
        Ok(_) => {
            unsafe { libc::alarm(15) };
        }
        Err(owner) if owner == me => unsafe { libc::_exit(128 + sig) },
        Err(_) => loop {
            unsafe { libc::pause() };
        },
    }
}

#[cfg(target_os = "android")]
unsafe extern "C" fn on_crash(sig: c_int, si: *mut libc::siginfo_t, uc_raw: *mut c_void) {
    let uc = uc_raw.cast::<libc::ucontext_t>();
    if sig == libc::SIGTRAP {
        let fp = TRAP_HOOK.load(Acquire);
        if fp != 0 {
            let f: TrapHookFn = unsafe { core::mem::transmute(fp) };
            if unsafe { f(uc) } != 0 {
                return;
            }
        }
    }
    if sig == libc::SIGILL && dm_host_has_pac() == 0 {
        let mut insn = 0u32;
        let pc_val = unsafe { (*uc).uc_mcontext.pc };
        if unsafe { plat_mem_read(pc_val, (&raw mut insn).cast(), 4) } == 0 {
            let lr_val = unsafe { (*uc).uc_mcontext.regs[30] };
            let mut new_pc = pc_val;
            let mut wr: Option<(u32, u64)> = None;
            let handled = pac_emulate(
                insn,
                &mut new_pc,
                lr_val,
                |r| unsafe { (*uc).uc_mcontext.regs[r as usize] },
                |r, v| wr = Some((r, v)),
            );
            if handled {
                if let Some((r, v)) = wr {
                    unsafe { (*uc).uc_mcontext.regs[r as usize] = v };
                }
                unsafe { (*uc).uc_mcontext.pc = new_pc };
                return;
            }
        }
    }
    if sig == libc::SIGSEGV || sig == libc::SIGBUS {
        let is_write = ((unsafe { plat_uc_esr(uc) } >> 6) & 1) as c_int;
        let addr = unsafe { (*si).si_addr() };
        let nh = N_FAULT_HOOK.load(Acquire);
        for i in 0..nh {
            let fp = FAULT_HOOKS[i as usize].load(Acquire);
            if fp != 0 {
                let f: FaultHookFn = unsafe { core::mem::transmute(fp) };
                if unsafe { f(addr, is_write, uc_raw) } != 0 {
                    return;
                }
            }
        }
    }
    unsafe { crash_gate(sig) };
    let pc = unsafe { (*uc).uc_mcontext.pc };
    let lr = unsafe { (*uc).uc_mcontext.regs[30] };
    let sp = unsafe { (*uc).uc_mcontext.sp };
    let fp_reg = unsafe { (*uc).uc_mcontext.regs[29] };
    let cn = COMPILE_NOTE.load(Acquire);
    if cn != 0 {
        let f: CompileNoteFn = unsafe { core::mem::transmute(cn) };
        unsafe { f(sig, pc, lr) };
    }
    unsafe extern "C" {
        static stderr: *mut libc::FILE;
    }
    let mut locked = false;
    for i in 0..100 {
        if unsafe { ftrylockfile(stderr) } == 0 {
            locked = true;
            break;
        }
        if i < 99 {
            unsafe { libc::usleep(10_000) };
        }
    }
    if !locked {
        let mut s = StackBuf::<256>::new();
        let _ = write!(s, "[dm] CRASH sig={sig} (stderr held for 1 s, no dump)");
        fmt_off_into(&mut s, b"pc", pc);
        fmt_off_into(&mut s, b"lr", lr);
        s.push_bytes(b"\n");
        write_stderr_raw(s.as_bytes());
        unsafe { libc::_exit(128 + sig) };
    }
    unsafe { funlockfile(stderr) };
    diag_flush_repeats(1);
    let si_ref = unsafe { &*si };
    let addr = unsafe { si_ref.si_addr() } as u64;
    let mut head = StackBuf::<1536>::new();
    let _ = write!(head, "[dm] CRASH sig={sig}");
    fmt_off_into(&mut head, b"addr", addr);
    fmt_off_into(&mut head, b"pc", pc);
    fmt_off_into(&mut head, b"lr", lr);
    let _ = writeln!(head, " sp={sp:#x}");
    for i in 0..29 {
        let v = unsafe { (*uc).uc_mcontext.regs[i] };
        let end = if i % 6 == 5 { "\n" } else { " " };
        let _ = write!(head, "x{i}={v:#x}{end}");
    }
    head.push_bytes(b"\n");
    write_stderr_raw(head.as_bytes());
    let is_write = (sig == libc::SIGSEGV || sig == libc::SIGBUS)
        && ((unsafe { plat_uc_esr(uc) } >> 6) & 1) != 0;
    crash_fault_where(sig, si_ref, is_write);
    let mut tb = [0u8; 200];
    let tl_fp = THREAD_LINE.load(Acquire);
    let tl_ok = if tl_fp != 0 {
        let f: ThreadLineFn = unsafe { core::mem::transmute(tl_fp) };
        unsafe { f(tb.as_mut_ptr().cast(), tb.len()) != 0 }
    } else {
        false
    };
    let tl_bytes = if tl_ok {
        let end = tb.iter().position(|&b| b == 0).unwrap_or(tb.len());
        &tb[..end]
    } else {
        b"not a guest thread"
    };
    let mb_ptr = unsafe { dm_main_build_id() };
    let mb_bytes = if !mb_ptr.is_null() {
        let b = unsafe { CStr::from_ptr(mb_ptr) }.to_bytes();
        if b.is_empty() { b"-" } else { b }
    } else {
        b"-"
    };
    let mut tline = StackBuf::<320>::new();
    tline.push_bytes(b"[dm] crash thread: ");
    tline.push_bytes(tl_bytes);
    tline.push_bytes(b"; main build ");
    tline.push_bytes(mb_bytes);
    tline.push_bytes(b"\n");
    write_stderr_raw(tline.as_bytes());
    let mut line = StackBuf::<512>::new();
    for i in 0..29 {
        let a = unsafe { (*uc).uc_mcontext.regs[i] };
        let mut w = [0u64; 6];
        if a < 0x1_0000_0000
            || (a & 7) != 0
            || unsafe { plat_mem_read(a, w.as_mut_ptr().cast(), 48) } != 0
        {
            continue;
        }
        line.clear();
        let _ = write!(line, "[dm] *x{i}:");
        for word in w {
            fmt_off_into(&mut line, b"", word);
        }
        line.push_bytes(b"\n");
        write_stderr_raw(line.as_bytes());
    }
    dm_backtrace(fp_reg);
    let mut below = StackBuf::<1024>::new();
    let _ = write!(below, "[dm] fp={fp_reg:#x}  0x100 bytes below sp:");
    if sp != 0 && (sp & 7) == 0 {
        for i in -32i64..0 {
            let mut v = 0u64;
            let sep = if (i + 32) % 4 != 0 { " " } else { "\n[dm]   " };
            if unsafe { plat_mem_read(sp.wrapping_add((i * 8) as u64), (&raw mut v).cast(), 8) }
                != 0
            {
                let _ = write!(below, "{sep}?");
            } else {
                let _ = write!(below, "{sep}{v:x}");
            }
        }
    }
    below.push_bytes(b"\n");
    write_stderr_raw(below.as_bytes());
    let mut scan = StackBuf::<1024>::new();
    let _ = write!(scan, "[dm] stack scan sp={sp:#x}:");
    let mut found = 0usize;
    if sp != 0 && (sp & 7) == 0 {
        let mods = modules();
        for i in -32i64..512 {
            if found >= 24 {
                break;
            }
            let mut v = 0u64;
            if unsafe { plat_mem_read(sp.wrapping_add((i * 8) as u64), (&raw mut v).cast(), 8) }
                != 0
                || v < 0x1_0000_0000
                || (v & 3) != 0
            {
                continue;
            }
            let mut hit: Option<(&[u8], u64)> = None;
            for m in mods {
                let b = m.base as u64;
                if v >= b && v < b.wrapping_add(m.size as u64) {
                    hit = Some((m.name().to_bytes(), v - b));
                }
            }
            if let Some((name, off)) = hit {
                let _ = write!(scan, " [{:+}]", i * 8);
                scan.push_bytes(name);
                let _ = write!(scan, "+{off:#x}");
                found += 1;
            } else {
                let mut di: libc::Dl_info = unsafe { core::mem::zeroed() };
                if unsafe { libc::dladdr(v as *const c_void, &mut di) } != 0
                    && !di.dli_sname.is_null()
                    && !di.dli_fname.is_null()
                {
                    let fname = unsafe { CStr::from_ptr(di.dli_fname) }.to_bytes();
                    if fname.windows(6).any(|w| w == b"dmhost") {
                        let sname = unsafe { CStr::from_ptr(di.dli_sname) }.to_bytes();
                        let _ = write!(scan, " [{:+}]", i * 8);
                        scan.push_bytes(sname);
                        let _ = write!(scan, "+{:#x}", v.wrapping_sub(di.dli_saddr as u64));
                        found += 1;
                    }
                }
            }
        }
    }
    scan.push_bytes(b"\n");
    write_stderr_raw(scan.as_bytes());
    call_noarg(&DUMP_HOOK);
    let idx = sig as usize;
    if sig != libc::SIGALRM && idx < 64 {
        let prev = unsafe { (*CRASH_PREV.0.get())[idx] };
        if prev.sa_sigaction != libc::SIG_IGN {
            unsafe {
                let _ = libc::fflush(stderr);
                libc::sigaction(sig, &prev, null_mut());
            }
            if sig == libc::SIGSEGV
                || sig == libc::SIGBUS
                || sig == libc::SIGILL
                || sig == libc::SIGTRAP
            {
                return;
            }
            unsafe {
                let mut un: libc::sigset_t = core::mem::zeroed();
                libc::sigemptyset(&mut un);
                libc::sigaddset(&mut un, sig);
                libc::pthread_sigmask(libc::SIG_UNBLOCK, &un, null_mut());
                libc::raise(sig);
            }
        }
    }
    unsafe { libc::_exit(128 + sig) };
}

#[cfg(target_os = "android")]
static mut ALTSTACK_KEY: libc::pthread_key_t = 0;
#[cfg(target_os = "android")]
static ALTSTACK_ONCE: std::sync::Once = std::sync::Once::new();

#[cfg(target_os = "android")]
unsafe extern "C" fn altstack_free(p: *mut c_void) {
    let off = libc::stack_t {
        ss_sp: null_mut(),
        ss_flags: libc::SS_DISABLE,
        ss_size: 0,
    };
    unsafe {
        libc::sigaltstack(&off, null_mut());
        libc::free(p);
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_watch_progress_count() -> u64 {
    WATCH_COUNT.load(Acquire)
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn crash_watch_progress(tick: u32, stage: *const c_char) {
    let next = (1 - WATCH_STAGE_IDX.load(Acquire)) as usize;
    if !stage.is_null() && unsafe { *stage } != 0 {
        let s = unsafe { CStr::from_ptr(stage) }.to_bytes();
        let copy = s.len().min(255);
        let dst = unsafe { &mut (*WATCH_STAGE.0.get())[next & 1] };
        dst[..copy].copy_from_slice(&s[..copy]);
        dst[copy] = 0;
    }
    WATCH_TICK.store(tick, Release);
    WATCH_STAGE_IDX.store(next as i32, Release);
    WATCH_COUNT.fetch_add(1, AcqRel);
    WATCH_LAST_NS.store(watch_now_ns(), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_watch_hold(on: c_int) {
    WATCH_HOLD.store(c_int::from(on != 0), Release);
    WATCH_LAST_NS.store(watch_now_ns(), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_watch_frame() {
    if WATCH_PREGAME.load(Acquire) != 0 {
        unsafe { crash_watch_progress(0, c"present frame".as_ptr()) };
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_watch_pregame_done() {
    WATCH_PREGAME.store(0, Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_watch_pregame_again() {
    WATCH_PREGAME.store(1, Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn crash_off(tag: *const c_char, a: u64) {
    let t = if tag.is_null() {
        b"" as &[u8]
    } else {
        unsafe { CStr::from_ptr(tag) }.to_bytes()
    };
    let mut s = StackBuf::<256>::new();
    fmt_off_into(&mut s, t, a);
    write_stderr_raw(s.as_bytes());
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_backtrace(mut fp: u64) {
    let mut out = StackBuf::<2048>::new();
    out.push_bytes(b"[dm] bt:");
    for _ in 0..32 {
        if fp == 0 || (fp & 7) != 0 {
            break;
        }
        let mut w = [0u64; 2];
        if unsafe { plat_mem_read(fp, w.as_mut_ptr().cast(), 16) } != 0 {
            break;
        }
        fmt_off_into(&mut out, b"", w[1]);
        if w[0] <= fp {
            break;
        }
        fp = w[0];
    }
    out.push_bytes(b"\n");
    write_stderr_raw(out.as_bytes());
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_fault_explain_register(fn_ptr: Option<FaultExplainFn>) {
    if let Some(f) = fn_ptr {
        let i = N_FAULT_EXPLAIN.load(Acquire);
        if (i as usize) < MAX_FAULT_HOOK {
            FAULT_EXPLAINS[i as usize].store(f as usize, Release);
            N_FAULT_EXPLAIN.store(i + 1, Release);
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_fault_hook_register(fn_ptr: Option<FaultHookFn>) {
    if let Some(f) = fn_ptr {
        register_slot(
            &FAULT_HOOKS,
            &N_FAULT_HOOK,
            f as usize,
            b"too many page fault hooks",
        );
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_res_report_register(fn_ptr: Option<ResReportFn>) {
    RES_REPORT.store(fn_ptr.map_or(0, |f| f as usize), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_res_report_cb() -> Option<ResReportFn> {
    let fp = RES_REPORT.load(Acquire);
    if fp == 0 {
        None
    } else {
        Some(unsafe { core::mem::transmute::<usize, ResReportFn>(fp) })
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_guest_write_prep_register(fn_ptr: Option<WritePrepFn>) {
    if let Some(f) = fn_ptr {
        register_slot(
            &WRITE_PREPS,
            &N_WRITE_PREP,
            f as usize,
            b"too many host pre-write hooks",
        );
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_guest_write_prepare(addr: *mut c_void, len: usize) {
    let n = N_WRITE_PREP.load(Acquire);
    for i in 0..n {
        let fp = WRITE_PREPS[i as usize].load(Acquire);
        if fp != 0 {
            let f: WritePrepFn = unsafe { core::mem::transmute(fp) };
            unsafe { f(addr, len) };
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_set_trap_hook(fn_ptr: Option<TrapHookFn>) {
    TRAP_HOOK.store(fn_ptr.map_or(0, |f| f as usize), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_set_dump_hook(fn_ptr: Option<DumpHookFn>) {
    DUMP_HOOK.store(fn_ptr.map_or(0, |f| f as usize), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_set_thread_line(fn_ptr: Option<ThreadLineFn>) {
    THREAD_LINE.store(fn_ptr.map_or(0, |f| f as usize), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_set_wait_dump(fn_ptr: Option<DumpHookFn>) {
    WAIT_DUMP.store(fn_ptr.map_or(0, |f| f as usize), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_set_compile_note(fn_ptr: Option<CompileNoteFn>) {
    COMPILE_NOTE.store(fn_ptr.map_or(0, |f| f as usize), Release);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn crash_dump_now(why: *const c_char) {
    let w = if why.is_null() {
        b"?" as &[u8]
    } else {
        unsafe { CStr::from_ptr(why) }.to_bytes()
    };
    let tick = WATCH_TICK.load(Acquire);
    let mut line = StackBuf::<448>::new();
    line.push_bytes(b"[dm] state dump (");
    line.push_bytes(w);
    let _ = write!(line, "): tick {tick} / stage ");
    line.push_bytes(stage_bytes(WATCH_STAGE_IDX.load(Acquire)));
    line.push_bytes(b"\n");
    write_stderr_raw(line.as_bytes());
    call_noarg(&DUMP_HOOK);
    call_noarg(&WAIT_DUMP);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn dm_host_has_pac() -> c_int {
    static CACHED: AtomicI32 = AtomicI32::new(-1);
    let v = CACHED.load(Relaxed);
    if v >= 0 {
        return v;
    }
    // HWCAP_PACA = 1 << 30
    let has = c_int::from((unsafe { libc::getauxval(libc::AT_HWCAP) } & (1u64 << 30)) != 0);
    CACHED.store(has, Relaxed);
    has
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_thread_init() {
    ALTSTACK_ONCE.call_once(|| unsafe {
        if libc::pthread_key_create(&raw mut ALTSTACK_KEY, Some(altstack_free)) != 0 {
            write_stderr_raw(b"[dm] FATAL altstack key\n");
            libc::abort();
        }
    });
    let key = unsafe { ALTSTACK_KEY };
    if !unsafe { libc::pthread_getspecific(key) }.is_null() {
        return;
    }
    let sp = unsafe { libc::malloc(65_536) };
    if sp.is_null() {
        return;
    }
    let ss = libc::stack_t {
        ss_sp: sp,
        ss_flags: 0,
        ss_size: 65_536,
    };
    unsafe {
        libc::sigaltstack(&ss, null_mut());
        libc::pthread_setspecific(key, sp);
    }
}

#[cfg(target_os = "android")]
fn env_str(key: &CStr) -> Option<&'static CStr> {
    let p = unsafe { rt_config::pn_rt_env_get(key.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(p) })
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn crash_install() {
    crash_thread_init();
    let mut sa: libc::sigaction = unsafe { core::mem::zeroed() };
    sa.sa_sigaction = on_crash as *const () as usize;
    sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
    unsafe {
        libc::sigaction(libc::SIGALRM, &sa, null_mut());
    }
    let watch = env_str(c"DM_WATCH");
    let stall = env_str(c"DM_WATCH_STALL");
    let sdump = env_str(c"DM_STALL_DUMP");
    if let Some(w) = watch {
        if let Ok(sec) = w.to_str().unwrap_or("0").parse::<u32>() {
            unsafe { libc::alarm(sec) };
        }
    }
    let dump_s = sdump
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|&v| v > 0)
        .map_or(0, |v| v as u32);
    WATCH_DUMP_S.store(dump_s, Relaxed);
    if watch.is_some() || stall.is_some() || dump_s != 0 {
        let stall_s = if watch.is_some() || stall.is_some() {
            stall
                .and_then(|s| s.to_str().ok())
                .and_then(|s| s.parse::<i32>().ok())
                .filter(|&v| v > 0)
                .map_or(15, |v| v as u32)
        } else {
            0
        };
        WATCH_STALL_S.store(stall_s, Relaxed);
        WATCH_LAST_NS.store(watch_now_ns(), Release);
        let mut th: libc::pthread_t = 0;
        unsafe {
            if libc::pthread_create(&mut th, null(), watchdog_main, null_mut()) != 0 {
                write_stderr_raw(b"[dm] FATAL watchdog thread\n");
                libc::abort();
            }
            libc::pthread_detach(th);
        }
    }
    for sig in [
        libc::SIGSEGV,
        libc::SIGBUS,
        libc::SIGILL,
        libc::SIGTRAP,
        libc::SIGABRT,
    ] {
        unsafe {
            let prev = &mut (*CRASH_PREV.0.get())[sig as usize];
            libc::sigaction(sig, &sa, prev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_buf_truncates_cleanly_without_allocating() {
        let mut b = StackBuf::<16>::new();
        let _ = write!(b, "sig={}", 11);
        b.push_bytes(b" 0123456789abcdef");
        assert_eq!(b.as_bytes(), b"sig=11 012345678");
        b.clear();
        assert!(b.as_bytes().is_empty());
    }

    #[test]
    fn maps_window_reports_prev_match_and_gap() {
        let mut out = StackBuf::<512>::new();
        let mut w = MapsWindow::new();
        let lines = [
            &b"1000-2000 r-xp 00000000 00:00 0 a"[..],
            &b"3000-4000 rw-p 00000000 00:00 0 b"[..],
            &b"5000-6000 r--p 00000000 00:00 0 c"[..],
        ];
        for l in lines {
            if w.feed(0x3100, l, |b| out.push_bytes(b)) {
                break;
            }
        }
        let s = core::str::from_utf8(out.as_bytes()).unwrap();
        assert!(s.contains("[dm] fault maps:   1000-2000"));
        assert!(s.contains("[dm] fault maps: > 3000-4000"));
        assert!(s.contains("[dm] fault maps:   5000-6000"));

        out.clear();
        let mut gap = MapsWindow::new();
        for l in lines {
            if gap.feed(0x2500, l, |b| out.push_bytes(b)) {
                break;
            }
        }
        let g = core::str::from_utf8(out.as_bytes()).unwrap();
        assert!(g.contains("> 0x2500 is in no mapping"));
    }

    #[test]
    fn pac_emulation_handles_retab_pacga_hints_and_ignores_other_ops() {
        let mut pc = 0x1000u64;
        assert!(pac_emulate(0xD65F_0FFF, &mut pc, 0x2004, |_| 0, |_, _| {}));
        assert_eq!(pc, 0x2004);
        assert!(pac_emulate(0xD65F_0BFF, &mut pc, 0x3008, |_| 0, |_, _| {}));
        assert_eq!(pc, 0x3008);

        let mut got = None;
        let pacga = 0x9AC0_3000 | (2 << 16) | (1 << 5) | 3;
        assert!(pac_emulate(
            pacga,
            &mut pc,
            0,
            |r| if r == 1 { 0x11 } else { 0x22 },
            |r, v| got = Some((r, v)),
        ));
        assert_eq!(pc, 0x300C);
        let (rd, val) = got.unwrap();
        assert_eq!(rd, 3);
        assert_eq!(val & 0xFFFF_FFFF, 0);

        let mut regs_written = false;
        let pacga_xzr = 0x9AC0_3000 | (31 << 16) | (31 << 5) | 31;
        assert!(pac_emulate(
            pacga_xzr,
            &mut pc,
            0,
            |_| 99,
            |_, _| regs_written = true,
        ));
        assert!(!regs_written);

        assert!(pac_emulate(0xDAC1_0400, &mut pc, 0, |_| 0, |_, _| {}));
        assert_eq!(pc, 0x3014);
        assert!(!pac_emulate(0xD503_201F, &mut pc, 0, |_| 0, |_, _| {}));
        assert_eq!(pc, 0x3014);
    }

    #[test]
    fn watchdog_guards_clock_skew_caps_dumps_and_resets_idle_stages() {
        let mut ws = WatchState::new();
        assert_eq!(
            ws.step(200, 100, false, false, 1, 1, 15, 0),
            WatchAction::None
        );
        assert_eq!(
            ws.step(0, 20_000_000_000, true, false, 1, 1, 15, 0),
            WatchAction::None
        );
        let s = 1_000_000_000u64;
        assert_eq!(
            ws.step(0, 2 * s, false, false, 1, 1, 60, 0),
            WatchAction::DumpStall1s
        );
        assert_eq!(
            ws.step(0, 5 * s, false, false, 1, 1, 60, 0),
            WatchAction::None
        );
        assert_eq!(
            ws.step(1 * s, 12 * s, false, false, 1, 1, 60, 0),
            WatchAction::DumpStall1s
        );
        assert_eq!(
            ws.step(2 * s, 23 * s, false, false, 1, 1, 60, 0),
            WatchAction::DumpStall1s
        );
        assert_eq!(
            ws.step(3 * s, 34 * s, false, false, 1, 1, 60, 0),
            WatchAction::None
        );
        let mut wd = WatchState::new();
        assert_eq!(
            wd.step(0, 5 * s, false, true, 0, 1, 0, 5),
            WatchAction::DumpIdle {
                idle_s: 5,
                dump_num: 1,
            }
        );
        assert_eq!(
            wd.step(0, 10 * s, false, true, 0, 1, 0, 5),
            WatchAction::None
        );
        assert_eq!(
            wd.step(0, 15 * s, false, true, 0, 1, 0, 5),
            WatchAction::DumpIdle {
                idle_s: 15,
                dump_num: 2,
            }
        );
        assert_eq!(
            wd.step(0, 45 * s, false, true, 0, 1, 0, 5),
            WatchAction::DumpIdle {
                idle_s: 45,
                dump_num: 3,
            }
        );
        assert_eq!(
            wd.step(50 * s, 55 * s, false, true, 0, 2, 0, 5),
            WatchAction::DumpIdle {
                idle_s: 5,
                dump_num: 1,
            }
        );
        assert_eq!(
            ws.step(0, 60 * s, false, false, 1, 1, 60, 0),
            WatchAction::Kill { idle_s: 60 }
        );
    }
}
