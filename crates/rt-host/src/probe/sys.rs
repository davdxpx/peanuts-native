// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Android runtime, signal-handler trampolines, write watch, poll thread, devtools loop,
//! and dynamic resolution hooks migrated from `engine/host/probe.c`.
//!
//! All signal-context paths (`probe_hit`, `watch_fault`, `drs_hit`, `drs_clamp`, `drs_budget`,
//! `drs_auto`) are strictly lock-free and allocation-free using stack `StackBuf` formatters
//! and raw POSIX `libc::write`/`open`/`close`.

use super::decode::{
    BRK_PROBE, Regs, decode_atomic_or_exclusive, decode_cas, decode_store, encode_trampoline,
};
use super::drs::{
    DrsClampInput, DrsClampState, INSN_BUDGET, INSN_PARAMS, INSN_PICK, INSN_PRESET, drs_cap_from,
    scale_budget,
};
use super::parse::{
    DumpSpec, FilterSpec, PollSpec, pack_drs_range, parse_drs_spec, parse_dump_spec,
    parse_heap_cfg, parse_live_spec, parse_poll_spec, parse_probe_spec, parse_watch_spec,
};
use std::cell::UnsafeCell;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::fmt::Write as _;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::Mutex;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release, SeqCst};
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, fence,
};
use std::time::Duration;

const MAX_PROBE: usize = 64;
const SLOT_PAGE_SIZE: usize = 0x4000;
const SLOT_WORDS: usize = 8;
const FPSIMD_MAGIC: u32 = 0x4650_8001;

type ProbeFn = fn(&mut libc::ucontext_t);
type TrapHook = unsafe extern "C" fn(*mut libc::ucontext_t) -> c_int;
type FaultHook = unsafe extern "C" fn(*mut c_void, c_int, *mut c_void) -> c_int;

unsafe extern "C" {
    fn crash_set_trap_hook(hook: Option<TrapHook>);
    fn dm_fault_hook_register(hook: Option<FaultHook>);
    fn dm_backtrace(fp: u64);
    fn svc_thread_dump();
    fn dm_guest_frame() -> u64;
    fn thr_cur_handle() -> u32;
    fn now_ns() -> u64;
    static g_t0_ns: u64;
    // Strong symbols inside `librt_host.a` (`rt-vk-backend`, `rt-framegen`, `rt-horizon`).
    static vka_env_gen: AtomicU32;
    fn nxhost_env_str(key: *const c_char, out: *mut c_char, n: usize) -> c_int;
    fn nxhost_fps(out: *mut f32, n: c_int) -> c_int;
    fn nxhost_fps_limit_get() -> c_int;
    fn module_of(p: *const c_void) -> *const Module;
    static g_mod: *const Module;
    static g_nmod: c_int;
    fn plat_mem_read(addr: u64, out: *mut c_void, len: usize) -> c_int;
    fn plat_mem_region(addr: u64, start: *mut u64, size: *mut u64, prot: *mut c_int) -> c_int;
    fn plat_mem_alias(addr: *mut c_void, len: usize) -> *mut c_void;
    fn plat_icache_invalidate(p: *mut c_void, len: usize);
    fn plat_thread_self() -> usize;
    fn plat_thread_self_release(t: usize);
    fn plat_threads(list: *mut *mut usize, n: *mut c_uint) -> c_int;
    fn plat_threads_release(list: *mut usize, n: c_uint);
    fn plat_thread_suspend(t: usize) -> c_int;
    fn plat_thread_get_regs(t: usize, r: *mut PlatRegs) -> c_int;
    fn plat_thread_resume(t: usize);
}

/// Minimal ABI mirror of `engine/host/dm.h`'s `module_t` (792 bytes).
#[repr(C)]
struct Module {
    name: [c_char; 16],
    base: *mut u8,
    _pad0: [u8; 584 - 24],
    build_id: [c_char; 33],
    _pad1: [u8; 792 - (584 + 33)],
}

const _: () = {
    assert!(core::mem::size_of::<Module>() == 792);
    assert!(core::mem::offset_of!(Module, base) == 16);
    assert!(core::mem::offset_of!(Module, build_id) == 584);
};

impl Module {
    fn name(&self) -> &CStr {
        // SAFETY: loader NUL-terminates `module_t.name`.
        unsafe { CStr::from_ptr(self.name.as_ptr()) }
    }

    fn build_id(&self) -> &CStr {
        // SAFETY: loader NUL-terminates `module_t.build_id`.
        unsafe { CStr::from_ptr(self.build_id.as_ptr()) }
    }
}

fn modules() -> &'static [Module] {
    // SAFETY: `g_mod` / `g_nmod` are initialized once by `loader.c` before `probe_install`.
    unsafe {
        if g_mod.is_null() {
            return &[];
        }
        core::slice::from_raw_parts(g_mod, usize::try_from(g_nmod).unwrap_or(0))
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PlatRegs {
    x: [u64; 29],
    fp: u64,
    lr: u64,
    sp: u64,
    pc: u64,
    cpsr: u64,
}

#[repr(C)]
struct Aarch64Ctx {
    magic: u32,
    size: u32,
}

#[repr(C)]
struct FpsimdCtx {
    head: Aarch64Ctx,
    fpsr: u32,
    fpcr: u32,
    vregs: [[u8; 16]; 32],
}

/// Fixed-capacity stack buffer implementing `core::fmt::Write` (zero heap allocation, signal-safe).
struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    fn push_bytes(&mut self, bytes: &[u8]) {
        let avail = N.saturating_sub(self.len);
        let take = bytes.len().min(avail);
        self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
        self.len += take;
    }

    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    fn as_cstr_ptr(&mut self) -> Option<*const c_char> {
        if self.len >= N {
            return None;
        }
        self.buf[self.len] = 0;
        Some(self.buf.as_ptr().cast())
    }

    fn flush_stderr(&mut self) {
        if self.len != 0 {
            stderr_write(&self.buf[..self.len]);
            self.len = 0;
        }
    }
}

impl<const N: usize> core::fmt::Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.push_bytes(s.as_bytes());
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct ProbeEntryRt {
    at: u64,
    slot: *mut u32,
    hits: u32,
    seen: u32,
    name: [u8; 40],
    name_len: usize,
    dump: Option<DumpSpec>,
    filter: Option<FilterSpec>,
    heap_reg: Option<usize>,
    cb: Option<ProbeFn>,
    once: bool,
}

impl ProbeEntryRt {
    const fn empty() -> Self {
        Self {
            at: 0,
            slot: null_mut(),
            hits: 0,
            seen: 0,
            name: [0; 40],
            name_len: 0,
            dump: None,
            filter: None,
            heap_reg: None,
            cb: None,
            once: false,
        }
    }

    fn name_str(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len]).unwrap_or("?")
    }
}

struct SyncCell<T>(UnsafeCell<T>);
// SAFETY: access is synchronized by release/acquire atomics, spinlocks, or startup init.
unsafe impl<T> Sync for SyncCell<T> {}

static PROBES: [SyncCell<ProbeEntryRt>; MAX_PROBE] =
    [const { SyncCell(UnsafeCell::new(ProbeEntryRt::empty())) }; MAX_PROBE];
static N_PROBE: AtomicUsize = AtomicUsize::new(0);
static SLOTS: AtomicUsize = AtomicUsize::new(0);
static SLOTS_SEALED: AtomicBool = AtomicBool::new(false);

static FRAME_FIRST: AtomicU64 = AtomicU64::new(0);
static FRAME_LAST: AtomicU64 = AtomicU64::new(u64::MAX);
static PROBE_ALL: AtomicBool = AtomicBool::new(false);
static PROBE_X2: AtomicUsize = AtomicUsize::new(0);
static PROBE_LIMIT: AtomicU32 = AtomicU32::new(0);
static PROBE_EVERY: AtomicU32 = AtomicU32::new(0);
static DUMP_DONE: AtomicBool = AtomicBool::new(false);

// Lock-free heap configuration (written at startup strictly before `crash_set_trap_hook`).
static HEAP_RAW: AtomicBool = AtomicBool::new(false);
static HEAP_WORDS: AtomicBool = AtomicBool::new(false);
static HEAP_LAY: [AtomicI64; 5] = [
    AtomicI64::new(0),
    AtomicI64::new(0x28),
    AtomicI64::new(0x30),
    AtomicI64::new(0xb0),
    AtomicI64::new(0xc8),
];
static HEAP_FRAME_VT: AtomicI64 = AtomicI64::new(-1);
static HEAP_WANT_BUF: SyncCell<[u8; 128]> = SyncCell(UnsafeCell::new([0; 128]));
static HEAP_WANT_LEN: AtomicUsize = AtomicUsize::new(0);

// Write watch state.
static WATCH_LOCK: AtomicBool = AtomicBool::new(false);
static WATCH_AT: AtomicU64 = AtomicU64::new(0);
static WATCH_LEN: AtomicU64 = AtomicU64::new(0);
static WATCH_PG: AtomicU64 = AtomicU64::new(0);
static WATCH_PSZ: AtomicU64 = AtomicU64::new(0);
static WATCH_ALIAS: AtomicUsize = AtomicUsize::new(0);
static WATCH_ARMED: AtomicBool = AtomicBool::new(false);
static WATCH_TOLD: AtomicU64 = AtomicU64::new(0);
static WATCH_SEEN_PC: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
static WATCH_SEEN_N: AtomicUsize = AtomicUsize::new(0);

// Poll thread state (only accessed from startup + `poll_run` thread, never in signal handler).
static POLL_SPEC: Mutex<Option<PollSpec>> = Mutex::new(None);

// Lock-free DRS state (safe inside `SIGTRAP` and from UI/control threads).
static DRS_MOD_BASE: AtomicUsize = AtomicUsize::new(0);
static DRS_PICK: AtomicU64 = AtomicU64::new(0);
static DRS_BUDGET: AtomicU64 = AtomicU64::new(0);
static DRS_PRESET: AtomicU64 = AtomicU64::new(0);
static DRS_PARAMS: AtomicU64 = AtomicU64::new(0);
static DRS_WANT: AtomicU32 = AtomicU32::new(0);
static DRS_HAVE_ORIG: AtomicBool = AtomicBool::new(false);
static DRS_ORIG_MIN: AtomicU32 = AtomicU32::new(0);
static DRS_ORIG_MAX: AtomicU32 = AtomicU32::new(0);
static DRS_CLAMP_ON: AtomicBool = AtomicBool::new(false);
static DRS_ENV_GEN: AtomicU32 = AtomicU32::new(0);
static DRS_CLAMP_BUSY: AtomicBool = AtomicBool::new(false);
static DRS_CLAMP: SyncCell<DrsClampState> = SyncCell(UnsafeCell::new(DrsClampState::new()));
static DRS_BUDGET_NOTED: AtomicBool = AtomicBool::new(false);
static DRS_BUDGET_LAST: AtomicI32 = AtomicI32::new(0);
static DRS_PRESET_LOGS: AtomicU32 = AtomicU32::new(0);

fn lock_unpoison<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn stderr_write(bytes: &[u8]) {
    // SAFETY: POSIX `write(2)` is async-signal-safe.
    unsafe {
        libc::write(2, bytes.as_ptr().cast(), bytes.len());
    }
}

fn log_msg(msg: &str) {
    let mut b = StackBuf::<512>::new();
    b.push_bytes(b"[dm] ");
    b.push_bytes(msg.as_bytes());
    b.push_bytes(b"\n");
    b.flush_stderr();
}

fn fatal(msg: &str) -> ! {
    let mut b = StackBuf::<512>::new();
    b.push_bytes(b"[dm] FATAL ");
    b.push_bytes(msg.as_bytes());
    b.push_bytes(b"\n");
    b.flush_stderr();
    // SAFETY: terminates process on invalid startup config.
    unsafe { libc::abort() }
}

fn cstr_utf8<'a>(ptr: *const c_char) -> &'a str {
    if ptr.is_null() {
        return "";
    }
    // SAFETY: caller provides a NUL-terminated C string.
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    core::str::from_utf8(bytes).unwrap_or("?")
}

fn env_str_ref(key: &CStr) -> Option<&'static str> {
    // SAFETY: `key` is NUL-terminated; `pn_rt_env_get` returns static/immutable env storage.
    let ptr = unsafe { rt_config::pn_rt_env_get(key.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    if bytes.is_empty() {
        return None;
    }
    core::str::from_utf8(bytes).ok()
}

fn live_env_buf<'a>(key: &CStr, buf: &'a mut [u8]) -> Option<&'a str> {
    // SAFETY: `key` is NUL-terminated and `buf` is writable.
    let ok = unsafe { nxhost_env_str(key.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    if end == 0 {
        return None;
    }
    core::str::from_utf8(&buf[..end]).ok()
}

fn page_size() -> u64 {
    // SAFETY: POSIX sysconf query.
    let ps = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if ps > 0 { ps as u64 } else { 4096 }
}

fn rd_mem(addr: u64, dst: &mut [u8]) -> bool {
    // SAFETY: kernel-assisted copy fails gracefully instead of faulting.
    unsafe { plat_mem_read(addr, dst.as_mut_ptr().cast(), dst.len()) == 0 }
}

fn rd64(addr: u64) -> Option<u64> {
    let mut buf = [0u8; 8];
    rd_mem(addr, &mut buf).then(|| u64::from_ne_bytes(buf))
}

fn elapsed_s() -> f64 {
    // SAFETY: host start time is initialized before probes install.
    unsafe { now_ns().wrapping_sub(g_t0_ns) as f64 / 1e9 }
}

fn mono_s() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: writable stack timespec; `clock_gettime` is async-signal-safe.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

fn find_module(name: &str) -> Option<&'static Module> {
    modules()
        .iter()
        .find(|m| m.name().to_bytes() == name.as_bytes())
}

fn heap_want_bytes() -> &'static [u8] {
    let len = HEAP_WANT_LEN.load(Acquire);
    if len == 0 {
        return &[];
    }
    // SAFETY: written once at startup before `crash_set_trap_hook`.
    unsafe { core::slice::from_raw_parts(HEAP_WANT_BUF.0.get().cast::<u8>(), len) }
}

fn bytes_contain(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    hay.windows(needle.len()).any(|w| w == needle)
}

fn fmt_sym_addr<const N: usize>(tag: &str, addr: u64, out: &mut StackBuf<N>) {
    // SAFETY: `module_of` handles arbitrary addresses without allocating.
    let m = unsafe { module_of(addr as *const c_void) };
    if !m.is_null() {
        let m = unsafe { &*m };
        let off = addr.wrapping_sub(m.base as u64);
        let _ = write!(out, " {tag}={}+{off:#x}", cstr_utf8(m.name.as_ptr()));
        return;
    }
    let mut di = unsafe { core::mem::zeroed::<libc::Dl_info>() };
    // SAFETY: `dladdr` checks loaded shared objects.
    if unsafe { libc::dladdr(addr as *const c_void, &mut di) } != 0 && !di.dli_sname.is_null() {
        let off = addr.wrapping_sub(di.dli_saddr as u64);
        let _ = write!(out, " {tag}={}+{off:#x}", cstr_utf8(di.dli_sname));
    } else {
        let _ = write!(out, " {tag}={addr:#x}");
    }
}

fn fmt_word<const N: usize>(v: u64, out: &mut StackBuf<N>) {
    if v > 0x10000 {
        let m = unsafe { module_of(v as *const c_void) };
        if !m.is_null() {
            let m = unsafe { &*m };
            let off = v.wrapping_sub(m.base as u64);
            let _ = write!(out, "{}+{off:x}", cstr_utf8(m.name.as_ptr()));
            return;
        }
    }
    let _ = write!(out, "{v:x}");
}

#[cfg(target_arch = "aarch64")]
fn uc_pc(uc: &libc::ucontext_t) -> u64 {
    uc.uc_mcontext.pc
}
#[cfg(target_arch = "aarch64")]
fn uc_set_pc(uc: &mut libc::ucontext_t, pc: u64) {
    uc.uc_mcontext.pc = pc;
}
#[cfg(target_arch = "aarch64")]
fn uc_x(uc: &libc::ucontext_t, r: usize) -> u64 {
    match r {
        31 => uc.uc_mcontext.sp,
        29 => uc.uc_mcontext.regs[29],
        30 => uc.uc_mcontext.regs[30],
        i => uc.uc_mcontext.regs[i],
    }
}
#[cfg(target_arch = "aarch64")]
fn uc_set_x(uc: &mut libc::ucontext_t, r: usize, v: u64) {
    match r {
        31 => uc.uc_mcontext.sp = v,
        i if i < 31 => uc.uc_mcontext.regs[i] = v,
        _ => {}
    }
}
#[cfg(target_arch = "aarch64")]
fn uc_fp(uc: &libc::ucontext_t) -> u64 {
    uc.uc_mcontext.regs[29]
}
#[cfg(target_arch = "aarch64")]
fn uc_lr(uc: &libc::ucontext_t) -> u64 {
    uc.uc_mcontext.regs[30]
}
#[cfg(target_arch = "aarch64")]
fn uc_fpsimd_mut(uc: &mut libc::ucontext_t) -> *mut FpsimdCtx {
    const RESERVED_OFF: usize = 288;
    const RESERVED_LEN: usize = 4096;
    const _: () = {
        assert!(core::mem::offset_of!(libc::mcontext_t, pstate) == 272);
        assert!(core::mem::size_of::<libc::mcontext_t>() == RESERVED_OFF + RESERVED_LEN);
    };
    // SAFETY: on Linux/Android aarch64, `mcontext_t.__reserved` is private in `libc`, and the
    // kernel places the 16-byte-aligned 4096-byte extension area at byte offset 288.
    let base = unsafe { (&raw mut uc.uc_mcontext).cast::<u8>().add(RESERVED_OFF) };
    let total = RESERVED_LEN;
    let mut off = 0usize;
    for _ in 0..32 {
        if off + core::mem::size_of::<Aarch64Ctx>() > total {
            break;
        }
        // SAFETY: `off` stays inside `__reserved`.
        let head = unsafe { &*base.add(off).cast::<Aarch64Ctx>() };
        if head.magic == 0 || head.size == 0 {
            break;
        }
        if head.magic == FPSIMD_MAGIC && off + core::mem::size_of::<FpsimdCtx>() <= total {
            return unsafe { base.add(off).cast::<FpsimdCtx>() };
        }
        let step = head.size as usize;
        if step < core::mem::size_of::<Aarch64Ctx>() {
            break;
        }
        let Some(next) = off.checked_add(step).filter(|&n| n <= total) else {
            break;
        };
        off = next;
    }
    null_mut()
}
#[cfg(target_arch = "aarch64")]
fn uc_sreg_mut(uc: &mut libc::ucontext_t, n: usize) -> Option<*mut f32> {
    if n >= 32 {
        return None;
    }
    let ctx = uc_fpsimd_mut(uc);
    if ctx.is_null() {
        return None;
    }
    // SAFETY: `n < 32` and `ctx` points to a valid `FpsimdCtx`.
    Some(unsafe { (*ctx).vregs[n].as_mut_ptr().cast::<f32>() })
}
#[cfg(target_arch = "aarch64")]
fn uc_snapshot(uc: &mut libc::ucontext_t) -> Regs {
    let mut regs = Regs {
        fp: uc_fp(uc),
        lr: uc_lr(uc),
        sp: uc.uc_mcontext.sp,
        ..Default::default()
    };
    regs.x.copy_from_slice(&uc.uc_mcontext.regs[..29]);
    let fpsimd = uc_fpsimd_mut(uc);
    if !fpsimd.is_null() {
        // SAFETY: valid `FpsimdCtx`.
        regs.v.copy_from_slice(unsafe { &(*fpsimd).vregs });
    }
    regs
}

#[cfg(not(target_arch = "aarch64"))]
fn uc_pc(_uc: &libc::ucontext_t) -> u64 {
    0
}
#[cfg(not(target_arch = "aarch64"))]
fn uc_set_pc(_uc: &mut libc::ucontext_t, _pc: u64) {}
#[cfg(not(target_arch = "aarch64"))]
fn uc_x(_uc: &libc::ucontext_t, _r: usize) -> u64 {
    0
}
#[cfg(not(target_arch = "aarch64"))]
fn uc_set_x(_uc: &mut libc::ucontext_t, _r: usize, _v: u64) {}
#[cfg(not(target_arch = "aarch64"))]
fn uc_fp(_uc: &libc::ucontext_t) -> u64 {
    0
}
#[cfg(not(target_arch = "aarch64"))]
fn uc_lr(_uc: &libc::ucontext_t) -> u64 {
    0
}
#[cfg(not(target_arch = "aarch64"))]
fn uc_sreg_mut(_uc: &mut libc::ucontext_t, _n: usize) -> Option<*mut f32> {
    None
}
#[cfg(not(target_arch = "aarch64"))]
fn uc_snapshot(_uc: &mut libc::ucontext_t) -> Regs {
    Regs::default()
}

fn probe_heapname(h: u64, buf: &mut [u8; 127]) -> usize {
    let lay0 = HEAP_LAY[0].load(Relaxed);
    if lay0 <= 0 {
        return 0;
    }
    let Some(np) = rd64(h.wrapping_add(lay0 as u64)).filter(|&p| p != 0) else {
        return 0;
    };
    if !rd_mem(np, buf) {
        return 0;
    }
    buf.iter()
        .position(|&b| !(0x20..=0x7e).contains(&b))
        .unwrap_or(buf.len())
}

fn probe_heapwalk<const N: usize>(h: u64, out: &mut StackBuf<N>) {
    let mut nbuf = [0u8; 127];
    let nlen = probe_heapname(h, &mut nbuf);
    let nm = core::str::from_utf8(&nbuf[..nlen]).unwrap_or("");
    let start = rd64(h.wrapping_add(HEAP_LAY[1].load(Relaxed) as u64)).unwrap_or(0);
    let size = rd64(h.wrapping_add(HEAP_LAY[2].load(Relaxed) as u64)).unwrap_or(0);
    let vt = rd64(h).unwrap_or(0);
    let frame_vt = HEAP_FRAME_VT.load(Relaxed);
    if frame_vt > 0 && vt != 0 {
        let vm = unsafe { module_of(vt as *const c_void) };
        if !vm.is_null() {
            let vm = unsafe { &*vm };
            if vm.name() == c"main" && vt.wrapping_sub(vm.base as u64) == frame_vt as u64 {
                let hd = rd64(h.wrapping_add(0xe0)).unwrap_or(0);
                let tl = rd64(h.wrapping_add(0xe8)).unwrap_or(0);
                let _ = writeln!(
                    out,
                    "[dm]   FrameHeap {h:#x} \"{nm}\" size {size:#x} head +{:#x} tail +{:#x} free {:#x}",
                    hd.wrapping_sub(start),
                    tl.wrapping_sub(start),
                    tl.wrapping_sub(hd),
                );
                return;
            }
        }
    }
    let _ = writeln!(
        out,
        "[dm]   ExpHeap {h:#x} \"{nm}\" start {start:#x} size {size:#x}"
    );
    out.flush_stderr();
    if HEAP_RAW.load(Relaxed) {
        let _ = write!(out, "[dm]   heap words:");
        let mut k = 0u64;
        while k < 0x130 {
            let v = rd64(h.wrapping_add(k)).unwrap_or(0);
            let sep = if k % 64 != 0 { " " } else { "\n[dm]     " };
            let _ = write!(out, "{sep}+{k:x}=");
            fmt_word(v, out);
            k += 8;
        }
        out.push_bytes(b"\n");
        out.flush_stderr();
    }
    let words = HEAP_WORDS.load(Relaxed);
    for (k, label) in ["free", "used"].iter().enumerate() {
        let list = h.wrapping_add(HEAP_LAY[3 + k].load(Relaxed) as u64);
        let off = rd64(list.wrapping_add(0x14)).unwrap_or(0) as i32 as i64;
        let mut node = rd64(list.wrapping_add(8)).unwrap_or(0);
        let (mut sum, mut pads, mut count) = (0u64, 0u64, 0usize);
        let _ = write!(out, "[dm]   {label}:");
        while node != 0 && node != list && count < 4000 {
            let blk = node.wrapping_sub(off as u64);
            let bsz = rd64(blk.wrapping_add(0x18)).unwrap_or(0);
            let w2 = rd64(blk.wrapping_add(0x10)).unwrap_or(0);
            let pad = (w2 >> 16) & 0xffff;
            if words && k == 1 {
                let a = rd64(blk.wrapping_add(0x20)).unwrap_or(0);
                let b = rd64(blk.wrapping_add(0x28)).unwrap_or(0);
                let _ = write!(
                    out,
                    "\n[dm]     {:x}+{bsz:x} pad {pad:x}: ",
                    blk.wrapping_sub(start)
                );
                fmt_word(a, out);
                out.push_bytes(b" ");
                fmt_word(b, out);
            } else {
                let sep = if count % 8 != 0 { " " } else { "\n[dm]     " };
                let _ = write!(out, "{sep}{:x}+{bsz:x}", blk.wrapping_sub(start));
                if pad != 0 {
                    let _ = write!(out, "p{pad:x}");
                }
            }
            if out.len > N - 160 {
                out.flush_stderr();
            }
            sum = sum.wrapping_add(bsz);
            pads = pads.wrapping_add(pad);
            count += 1;
            match rd64(node.wrapping_add(8)) {
                Some(next) => node = next,
                None => break,
            }
        }
        let _ = writeln!(
            out,
            "\n[dm]   {label} {count} blocks {sum:#x} bytes, alignment pads {pads:#x}"
        );
        out.flush_stderr();
    }
}

fn probe_str<const N: usize>(p: u64, out: &mut StackBuf<N>) {
    if p < 0x1000 {
        return;
    }
    let mut buf = [0u8; 79];
    if !rd_mem(p, &mut buf) {
        return;
    }
    let n = buf
        .iter()
        .position(|&b| !(0x20..0x7f).contains(&b))
        .unwrap_or(buf.len());
    if n >= 3 && (n == buf.len() || buf[n] == 0) {
        out.push_bytes(b" \"");
        out.push_bytes(&buf[..n]);
        out.push_bytes(b"\"");
        return;
    }
    let ptr = u64::from_ne_bytes(buf[0..8].try_into().unwrap_or([0; 8]));
    let len = u64::from_ne_bytes(buf[8..16].try_into().unwrap_or([0; 8]));
    if (3..96).contains(&len) {
        let mut t = [0u8; 96];
        if rd_mem(ptr, &mut t[..len as usize])
            && t[..len as usize].iter().all(|&b| (0x20..0x7f).contains(&b))
        {
            out.push_bytes(b" S\"");
            out.push_bytes(&t[..len as usize]);
            out.push_bytes(b"\"");
        }
    }
}

fn probe_dump_once() {
    if DUMP_DONE.swap(true, AcqRel) {
        return;
    }
    let Some(spec_s) = env_str_ref(c"DM_PROBE_DUMP") else {
        return;
    };
    let Some(spec) = parse_dump_spec(spec_s) else {
        log_msg("DM_PROBE_DUMP format: module:offset:length[:file]");
        return;
    };
    let Some(m) = find_module(&spec.module) else {
        log_msg("DM_PROBE_DUMP format: module:offset:length[:file]");
        return;
    };
    let mut pbuf = StackBuf::<512>::new();
    match spec.file.as_deref() {
        Some(f) => pbuf.push_bytes(f.as_bytes()),
        None => {
            if let Some(root) = env_str_ref(c"DM_ROOT") {
                pbuf.push_bytes(root.as_bytes());
                pbuf.push_bytes(b"/run/platform/probe_dump.bin");
            } else {
                if let Some(home) = env_str_ref(c"HOME") {
                    pbuf.push_bytes(home.as_bytes());
                }
                pbuf.push_bytes(b"/dm-work/run/platform/probe_dump.bin");
            }
        }
    }
    let Some(path_ptr) = pbuf.as_cstr_ptr() else {
        return;
    };
    // SAFETY: `open`/`write`/`close` are async-signal-safe POSIX syscalls.
    let fd = unsafe {
        libc::open(
            path_ptr,
            libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
            0o644,
        )
    };
    if fd < 0 {
        return;
    }
    let mut written = 0usize;
    let total = spec.len as usize;
    let base = unsafe { m.base.add(spec.offset as usize) };
    while written < total {
        let rc = unsafe { libc::write(fd, base.add(written).cast(), total - written) };
        if rc <= 0 {
            break;
        }
        written += rc as usize;
    }
    unsafe { libc::close(fd) };
    let mut msg = StackBuf::<512>::new();
    let _ = write!(
        msg,
        "[dm] probe dump {}+{:#x} length {:#x} -> ",
        spec.module, spec.offset, spec.len
    );
    msg.push_bytes(pbuf.as_bytes());
    msg.push_bytes(b"\n");
    msg.flush_stderr();
}

unsafe extern "C" fn probe_hit(uc_ptr: *mut libc::ucontext_t) -> c_int {
    if uc_ptr.is_null() {
        return 0;
    }
    // SAFETY: provided by `crash.c` signal handler.
    let uc = unsafe { &mut *uc_ptr };
    let pc = uc_pc(uc);
    let n = N_PROBE.load(Acquire);
    for slot in &PROBES[..n.min(MAX_PROBE)] {
        // SAFETY: all fields initialized strictly before `N_PROBE` release and `BRK_PROBE` patch.
        let p = unsafe { &mut *slot.0.get() };
        if p.at != pc {
            continue;
        }
        if let Some(cb) = p.cb {
            p.hits = p.hits.wrapping_add(1);
            cb(uc);
            uc_set_pc(uc, p.slot as u64);
            if p.once {
                let ps = page_size();
                let pg = p.at & !(ps - 1);
                let orig = unsafe { *p.slot };
                let rw = libc::PROT_READ | libc::PROT_WRITE;
                let rx = libc::PROT_READ | libc::PROT_EXEC;
                if unsafe { libc::mprotect(pg as *mut c_void, ps as usize, rw) } == 0 {
                    unsafe {
                        (p.at as *mut u32).write(orig);
                        libc::mprotect(pg as *mut c_void, ps as usize, rx);
                        plat_icache_invalidate(p.at as *mut c_void, 4);
                    }
                }
                p.at = 0;
            }
            return 1;
        }
        let frame = unsafe { dm_guest_frame() };
        let f0 = FRAME_FIRST.load(Relaxed);
        let f1 = FRAME_LAST.load(Relaxed);
        let every = PROBE_EVERY.load(Relaxed);
        if every != 0 && frame >= f0 && frame <= f1 {
            p.seen = p.seen.wrapping_add(1);
            if p.seen % every != 0 {
                uc_set_pc(uc, p.slot as u64);
                return 1;
            }
        }
        let limit = PROBE_LIMIT.load(Relaxed);
        if frame < f0 || frame > f1 || (limit != 0 && p.hits >= limit) {
            uc_set_pc(uc, p.slot as u64);
            return 1;
        }
        if let Some(flt) = p.filter {
            let mut v = uc_x(uc, flt.reg);
            if let Some(off) = flt.offset {
                v = rd64(v.wrapping_add(off as u64)).unwrap_or(!flt.value);
            }
            if v != flt.value {
                uc_set_pc(uc, p.slot as u64);
                return 1;
            }
        }
        if let Some(hr) = p.heap_reg {
            let want = heap_want_bytes();
            if !want.is_empty() {
                let mut nbuf = [0u8; 127];
                let nlen = probe_heapname(uc_x(uc, hr), &mut nbuf);
                if !bytes_contain(&nbuf[..nlen], want) {
                    uc_set_pc(uc, p.slot as u64);
                    return 1;
                }
            }
        }
        probe_dump_once();
        p.hits = p.hits.wrapping_add(1);
        let hit_no = if every != 0 { p.seen } else { p.hits };
        let mut out = StackBuf::<2048>::new();
        let _ = write!(
            out,
            "[dm] PROBE {} #{hit_no} [{:.4}s] F={frame} T={:x}",
            p.name_str(),
            elapsed_s(),
            unsafe { thr_cur_handle() }
        );
        for r in 0..8 {
            let v = uc_x(uc, r);
            let _ = write!(out, " x{r}={v:#x}");
            probe_str(v, &mut out);
        }
        for r in 19..24 {
            let _ = write!(out, " x{r}={:#x}", uc_x(uc, r));
        }
        if PROBE_ALL.load(Relaxed) {
            for r in 8..19 {
                let _ = write!(out, " x{r}={:#x}", uc_x(uc, r));
            }
        }
        let x8 = uc_x(uc, 8);
        let _ = write!(out, " lr={:#x} x8={x8:#x}", uc_lr(uc));
        let mut di = unsafe { core::mem::zeroed::<libc::Dl_info>() };
        if unsafe { libc::dladdr(x8 as *const c_void, &mut di) } != 0 && !di.dli_sname.is_null() {
            let off = x8.wrapping_sub(di.dli_saddr as u64);
            let _ = write!(out, " ({}+{off:#x})", cstr_utf8(di.dli_sname));
        }
        if let Some(d) = p.dump {
            let mut at = uc_x(uc, d.reg).wrapping_add(u64::from(d.offset));
            if d.deref {
                at = rd64(at)
                    .filter(|&ptr| ptr != 0)
                    .map_or(0, |ptr| ptr.wrapping_add(d.post as u64));
            }
            let mut bytes = [0u8; 16];
            if at != 0 && rd_mem(at, &mut bytes) {
                let star = if d.deref { "*" } else { "" };
                let _ = write!(out, " [{star}x{}+{:#x}]", d.reg, d.offset);
                if d.post != 0 {
                    let _ = write!(out, "+{:#x}", d.post);
                }
                out.push_bytes(b"=");
                for b in bytes {
                    let _ = write!(out, "{b:02x}");
                }
            }
        }
        out.push_bytes(b"\n");
        let x2_len = PROBE_X2.load(Relaxed);
        if x2_len > 0 {
            let mut buf = [0u8; 512];
            if rd_mem(uc_x(uc, 2), &mut buf[..x2_len]) {
                let _ = write!(out, "[dm]   [x2]:");
                let mut k = 0usize;
                while k + 8 <= x2_len {
                    let v = u64::from_ne_bytes(buf[k..k + 8].try_into().unwrap_or([0; 8]));
                    let sep = if k % 32 != 0 { " " } else { "\n[dm]   " };
                    let _ = write!(out, "{sep}{v:x}");
                    k += 8;
                }
                out.push_bytes(b"\n");
            }
        }
        out.flush_stderr();
        if let Some(hr) = p.heap_reg {
            probe_heapwalk(uc_x(uc, hr), &mut out);
        }
        unsafe { dm_backtrace(uc_fp(uc)) };
        uc_set_pc(uc, p.slot as u64);
        return 1;
    }
    0
}

fn ensure_slots() -> *mut u32 {
    let cur = SLOTS.load(Acquire);
    if cur != 0 {
        return cur as *mut u32;
    }
    // SAFETY: anonymous RW page for probe trampoline slots.
    let ptr = unsafe {
        libc::mmap(
            null_mut(),
            SLOT_PAGE_SIZE,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    if ptr == libc::MAP_FAILED {
        fatal("probe slot mmap");
    }
    SLOTS.store(ptr as usize, Release);
    ptr.cast()
}

/// Inserts a complete probe entry strictly BEFORE publishing `N_PROBE` and patching `BRK_PROBE`.
fn probe_add(
    m: &Module,
    off: u64,
    dump: Option<DumpSpec>,
    filter: Option<FilterSpec>,
    heap_reg: Option<usize>,
    once: bool,
    cb: Option<ProbeFn>,
) -> usize {
    let k = N_PROBE.load(Relaxed);
    if k >= MAX_PROBE {
        fatal("too many probes");
    }
    let slots = ensure_slots();
    let at = (m.base as u64).wrapping_add(off);
    let w = at as *mut u32;
    // SAFETY: inside slot page (`MAX_PROBE * SLOT_WORDS * 4 <= SLOT_PAGE_SIZE`).
    let sl = unsafe { slots.add(k * SLOT_WORDS) };
    let sealed = SLOTS_SEALED.load(Acquire);
    let rwx = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
    let rx = libc::PROT_READ | libc::PROT_EXEC;
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    if sealed {
        unsafe { libc::mprotect(slots.cast(), SLOT_PAGE_SIZE, rwx) };
    }
    let orig = unsafe { w.read() };
    let encoded = encode_trampoline(orig, at.wrapping_add(4));
    unsafe {
        copy_nonoverlapping(encoded.as_ptr(), sl, encoded.len());
    }
    if sealed {
        unsafe {
            libc::mprotect(slots.cast(), SLOT_PAGE_SIZE, rx);
            plat_icache_invalidate(sl.cast(), 32);
        }
    }
    let mut name_buf = StackBuf::<40>::new();
    let _ = write!(name_buf, "{}+{off:#x}", cstr_utf8(m.name.as_ptr()));
    let mut name = [0u8; 40];
    let nlen = name_buf.len.min(name.len() - 1);
    name[..nlen].copy_from_slice(&name_buf.as_bytes()[..nlen]);
    // SAFETY: single writer during install/devtools loop, published via `N_PROBE` release store.
    unsafe {
        *PROBES[k].0.get() = ProbeEntryRt {
            at,
            slot: sl,
            hits: 0,
            seen: 0,
            name,
            name_len: nlen,
            dump,
            filter,
            heap_reg,
            cb,
            once,
        };
    }
    N_PROBE.store(k + 1, Release);
    let ps = page_size();
    let pg = at & !(ps - 1);
    let prot = if sealed { rwx } else { rw };
    if unsafe { libc::mprotect(pg as *mut c_void, ps as usize, prot) } != 0 {
        fatal("probe mprotect");
    }
    // SAFETY: `w` is writable just above.
    unsafe {
        AtomicU32::from_ptr(w).store(BRK_PROBE, Release);
        libc::mprotect(pg as *mut c_void, ps as usize, rx);
        plat_icache_invalidate(w.cast(), 4);
    }
    let mut log = StackBuf::<160>::new();
    let _ = write!(
        log,
        "[dm] probe {} (original instruction {orig:08x})\n",
        core::str::from_utf8(&name[..nlen]).unwrap_or("?")
    );
    log.flush_stderr();
    k
}

fn watch_val() -> u64 {
    let at = WATCH_AT.load(Relaxed);
    let len = WATCH_LEN.load(Relaxed).min(8) as usize;
    let mut buf = [0u8; 8];
    if at != 0 && len > 0 {
        // SAFETY: watched address lives inside a mapped host page.
        unsafe { copy_nonoverlapping(at as *const u8, buf.as_mut_ptr(), len) };
    }
    u64::from_ne_bytes(buf)
}

unsafe extern "C" fn watch_fault(addr: *mut c_void, is_write: c_int, ucv: *mut c_void) -> c_int {
    let a = addr as u64;
    let wpg = WATCH_PG.load(Relaxed);
    let wpsz = WATCH_PSZ.load(Relaxed);
    if is_write == 0 || a < wpg || a >= wpg.wrapping_add(wpsz) || ucv.is_null() {
        return 0;
    }
    let uc = unsafe { &mut *ucv.cast::<libc::ucontext_t>() };
    let pc = uc_pc(uc);
    let insn = unsafe { (pc as *const u32).read() };
    let wat = WATCH_AT.load(Relaxed);
    let wlen = WATCH_LEN.load(Relaxed);
    let walias = WATCH_ALIAS.load(Acquire) as *mut u8;
    let regs = uc_snapshot(uc);

    if let Some(st) = decode_store(insn, &regs) {
        let hit = st.ea < wat.wrapping_add(wlen) && st.ea.wrapping_add(st.len as u64) > wat;
        let old = if hit { watch_val() } else { 0 };
        if walias.is_null() {
            while WATCH_LOCK.swap(true, Acquire) {}
            unsafe {
                libc::mprotect(
                    wpg as *mut c_void,
                    wpsz as usize,
                    libc::PROT_READ | libc::PROT_WRITE,
                );
            }
        }
        for i in 0..st.len {
            let b = st.ea.wrapping_add(i as u64);
            if !walias.is_null() && b >= wpg && b < wpg.wrapping_add(wpsz) {
                unsafe { walias.add((b - wpg) as usize).write(st.data[i]) };
            } else {
                unsafe { (b as *mut u8).write_volatile(st.data[i]) };
            }
        }
        if walias.is_null() {
            if WATCH_ARMED.load(Acquire) {
                unsafe { libc::mprotect(wpg as *mut c_void, wpsz as usize, libc::PROT_READ) };
            }
            WATCH_LOCK.store(false, Release);
        }
        if let Some((reg, val)) = st.wb {
            uc_set_x(uc, reg, val);
        }
        uc_set_pc(uc, pc.wrapping_add(4));
        if hit {
            let mut out = StackBuf::<512>::new();
            let _ = write!(
                out,
                "[dm] WATCH {wat:#x} [{:.4}s] T={:x} store of {} bytes at {:#x}: {old:#x} -> {:#x}",
                elapsed_s(),
                unsafe { thr_cur_handle() },
                st.len,
                st.ea,
                watch_val(),
            );
            fmt_sym_addr("pc", pc, &mut out);
            fmt_sym_addr("lr", uc_lr(uc), &mut out);
            out.push_bytes(b"\n");
            out.flush_stderr();
            unsafe { dm_backtrace(uc_fp(uc)) };
        }
        return 1;
    }

    if let Some(cas) = decode_cas(insn) {
        let ca = uc_x(uc, cas.rn);
        let mask = if cas.sz == 8 {
            u64::MAX
        } else {
            (1u64 << (8 * cas.sz)) - 1
        };
        let cmp = if cas.rs == 31 { 0 } else { uc_x(uc, cas.rs) } & mask;
        let nv = if cas.rt == 31 { 0 } else { uc_x(uc, cas.rt) } & mask;
        let mut old_buf = [0u8; 8];
        while WATCH_LOCK.swap(true, Acquire) {}
        unsafe {
            libc::mprotect(
                wpg as *mut c_void,
                wpsz as usize,
                libc::PROT_READ | libc::PROT_WRITE,
            );
            copy_nonoverlapping(ca as *const u8, old_buf.as_mut_ptr(), cas.sz);
        }
        let old = u64::from_ne_bytes(old_buf);
        let hit = old == cmp && ca < wat.wrapping_add(wlen) && ca.wrapping_add(cas.sz as u64) > wat;
        if old == cmp {
            fence(SeqCst);
            let nv_buf = nv.to_ne_bytes();
            unsafe { copy_nonoverlapping(nv_buf.as_ptr(), ca as *mut u8, cas.sz) };
            fence(SeqCst);
        }
        if WATCH_ARMED.load(Acquire) {
            unsafe { libc::mprotect(wpg as *mut c_void, wpsz as usize, libc::PROT_READ) };
        }
        WATCH_LOCK.store(false, Release);
        if cas.rs != 31 {
            uc_set_x(uc, cas.rs, old);
        }
        uc_set_pc(uc, pc.wrapping_add(4));
        if hit {
            let mut out = StackBuf::<512>::new();
            let _ = write!(
                out,
                "[dm] WATCH {wat:#x} compare-and-swap at {ca:#x}: {old:#x} -> {nv:#x}"
            );
            fmt_sym_addr("pc", pc, &mut out);
            fmt_sym_addr("lr", uc_lr(uc), &mut out);
            out.push_bytes(b"\n");
            out.flush_stderr();
            unsafe { dm_backtrace(uc_fp(uc)) };
        }
        return 1;
    }

    if let Some(info) = decode_atomic_or_exclusive(insn) {
        let base = uc_x(uc, info.rn);
        if base < wat.wrapping_add(wlen) && base.wrapping_add(info.sz as u64) > wat {
            let kind = if info.is_exclusive {
                "exclusive"
            } else {
                "atomic"
            };
            let mut out = StackBuf::<512>::new();
            let _ = write!(
                out,
                "[dm] WATCH {wat:#x} [{:.4}s] T={:x} {kind} store of {} bytes at {base:#x} (instruction {insn:08x}, not emulated), value before {:#x}",
                elapsed_s(),
                unsafe { thr_cur_handle() },
                info.sz,
                watch_val(),
            );
            fmt_sym_addr("pc", pc, &mut out);
            fmt_sym_addr("lr", uc_lr(uc), &mut out);
            out.push_bytes(b"\n");
            out.flush_stderr();
            unsafe { dm_backtrace(uc_fp(uc)) };
        }
    }

    let n = WATCH_SEEN_N.load(Relaxed);
    let mut found = false;
    for slot in &WATCH_SEEN_PC[..n.min(16)] {
        if slot.load(Relaxed) == pc {
            found = true;
            break;
        }
    }
    if !found && n < 16 {
        let idx = WATCH_SEEN_N.fetch_add(1, Relaxed) & 15;
        WATCH_SEEN_PC[idx].store(pc, Relaxed);
        let mut out = StackBuf::<256>::new();
        let _ = write!(
            out,
            "[dm] WATCH: instruction {insn:08x} not emulated, page unprotected for it:"
        );
        fmt_sym_addr("pc", pc, &mut out);
        out.push_bytes(b"\n");
        out.flush_stderr();
    }
    while WATCH_LOCK.swap(true, Acquire) {}
    unsafe {
        libc::mprotect(
            wpg as *mut c_void,
            wpsz as usize,
            libc::PROT_READ | libc::PROT_WRITE,
        );
    }
    WATCH_ARMED.store(false, Release);
    WATCH_LOCK.store(false, Release);
    1
}

fn watch_arm_loop() {
    loop {
        if !WATCH_ARMED.load(Acquire) {
            let wpg = WATCH_PG.load(Relaxed);
            let wpsz = WATCH_PSZ.load(Relaxed);
            let (mut ra, mut rs, mut prot) = (0u64, 0u64, 0 as c_int);
            if unsafe { plat_mem_region(wpg, &mut ra, &mut rs, &mut prot) } == 0
                && ra <= wpg
                && (prot & libc::PROT_WRITE) != 0
            {
                if WATCH_ALIAS.load(Acquire) == 0 {
                    let alias = unsafe { plat_mem_alias(wpg as *mut c_void, wpsz as usize) };
                    WATCH_ALIAS.store(alias as usize, Release);
                    let wat = WATCH_AT.load(Relaxed);
                    if WATCH_TOLD.swap(wat, Relaxed) != wat {
                        let note = if alias.is_null() {
                            " (no alias mapping: each store goes through with the page opened for it)"
                        } else {
                            ""
                        };
                        let mut b = StackBuf::<256>::new();
                        let _ = write!(
                            b,
                            "[dm] WATCH {wat:#x} armed, value {:#x}{note}\n",
                            watch_val()
                        );
                        b.flush_stderr();
                    }
                }
                while WATCH_LOCK.swap(true, Acquire) {}
                WATCH_ARMED.store(true, Release);
                unsafe { libc::mprotect(wpg as *mut c_void, wpsz as usize, libc::PROT_READ) };
                WATCH_LOCK.store(false, Release);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn poll_snap() {
    const MT: usize = 256;
    const NF: usize = 8;
    let mut ths: *mut usize = null_mut();
    let mut nth: c_uint = 0;
    let self_t = unsafe { plat_thread_self() };
    if unsafe { plat_threads(&mut ths, &mut nth) } != 0 {
        unsafe { plat_thread_self_release(self_t) };
        return;
    }
    let mut keep = [0usize; MT];
    let mut ns = 0usize;
    let slice = unsafe { core::slice::from_raw_parts(ths, nth as usize) };
    for &t in slice {
        if ns >= MT {
            break;
        }
        if t != self_t && unsafe { plat_thread_suspend(t) } == 0 {
            keep[ns] = t;
            ns += 1;
        }
    }
    let mut fr = [[0u64; NF + 2]; MT];
    for i in 0..ns {
        let mut st = PlatRegs {
            x: [0; 29],
            fp: 0,
            lr: 0,
            sp: 0,
            pc: 0,
            cpsr: 0,
        };
        if unsafe { plat_thread_get_regs(keep[i], &mut st) } != 0 {
            continue;
        }
        fr[i][0] = st.pc;
        fr[i][1] = st.lr;
        let mut fp = st.fp;
        for slot in &mut fr[i][2..] {
            let mut w = [0u8; 16];
            if fp <= 0x1_0000_0000 || !rd_mem(fp, &mut w) {
                break;
            }
            fp = u64::from_ne_bytes(w[0..8].try_into().unwrap_or([0; 8]));
            *slot = u64::from_ne_bytes(w[8..16].try_into().unwrap_or([0; 8]));
        }
    }
    for &t in &keep[..ns] {
        unsafe { plat_thread_resume(t) };
    }
    unsafe {
        plat_threads_release(ths, nth);
        plat_thread_self_release(self_t);
    }
    let mut out = StackBuf::<1024>::new();
    for (i, frames) in fr[..ns].iter().enumerate() {
        let is_guest = frames
            .iter()
            .any(|&a| a != 0 && unsafe { !module_of(a as *const c_void).is_null() });
        if !is_guest {
            continue;
        }
        let _ = write!(out, "[dm] POLL thread {i}:");
        fmt_sym_addr("pc", frames[0], &mut out);
        fmt_sym_addr("lr", frames[1], &mut out);
        for &ret in &frames[2..] {
            if ret != 0 {
                fmt_sym_addr("<", ret, &mut out);
            }
        }
        out.push_bytes(b"\n");
        out.flush_stderr();
    }
}

fn poll_run() {
    let Some(spec) = *lock_unpoison(&POLL_SPEC) else {
        return;
    };
    let mut buf = [0u8; 8];
    while !rd_mem(spec.addr, &mut buf[..spec.len]) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut old = u64::from_ne_bytes(buf);
    let mut b = StackBuf::<160>::new();
    let _ = write!(
        b,
        "[dm] POLL {:#x} + {} armed, value {old:#x}\n",
        spec.addr, spec.len
    );
    b.flush_stderr();
    let mut hits = 0usize;
    loop {
        buf = [0u8; 8];
        if !rd_mem(spec.addr, &mut buf[..spec.len]) {
            continue;
        }
        let v = u64::from_ne_bytes(buf);
        if v == old {
            continue;
        }
        let hit = spec.want.is_none_or(|w| v == w);
        if hit && hits < 8 {
            poll_snap();
        }
        let mut msg = StackBuf::<160>::new();
        let _ = write!(
            msg,
            "[dm] POLL {:#x} [{:.4}s] {old:#x} -> {v:#x}\n",
            spec.addr,
            elapsed_s()
        );
        msg.flush_stderr();
        old = v;
        if hit {
            if hits < 2 {
                unsafe { svc_thread_dump() };
            }
            hits += 1;
        }
    }
}

fn watch_start() {
    let mut wb = [0u8; 128];
    let Some(spec_s) = live_env_buf(c"DM_PROBE_WATCH", &mut wb) else {
        return;
    };
    let spec = match parse_watch_spec(spec_s) {
        Ok(s) => s,
        Err(e) => fatal(e),
    };
    let old_at = WATCH_AT.load(Relaxed);
    if old_at != 0 {
        if spec.addr == old_at {
            return;
        }
        let wpg = WATCH_PG.load(Relaxed);
        let wpsz = WATCH_PSZ.load(Relaxed);
        WATCH_ARMED.store(true, Release);
        unsafe {
            libc::mprotect(
                wpg as *mut c_void,
                wpsz as usize,
                libc::PROT_READ | libc::PROT_WRITE,
            );
        }
        WATCH_LEN.store(spec.len, Relaxed);
        WATCH_PG.store(spec.addr & !(wpsz - 1), Relaxed);
        WATCH_ALIAS.store(0, Release);
        WATCH_AT.store(spec.addr, Release);
        WATCH_ARMED.store(false, Release);
        let mut msg = StackBuf::<160>::new();
        let _ = write!(
            msg,
            "[dm] write watch moved to {:#x} + {:#x}\n",
            spec.addr, spec.len
        );
        msg.flush_stderr();
        return;
    }
    let ps = page_size();
    let pg = spec.addr & !(ps - 1);
    if spec.addr.wrapping_add(spec.len) > pg.wrapping_add(ps) {
        fatal("DM_PROBE_WATCH: the watched bytes must lie in one host page");
    }
    WATCH_AT.store(spec.addr, Release);
    WATCH_LEN.store(spec.len, Release);
    WATCH_PSZ.store(ps, Release);
    WATCH_PG.store(pg, Release);
    unsafe { dm_fault_hook_register(Some(watch_fault)) };
    let _ = std::thread::Builder::new()
        .name("pn-watch".to_string())
        .spawn(watch_arm_loop);
    let mut msg = StackBuf::<160>::new();
    let _ = write!(
        msg,
        "[dm] write watch on {:#x} + {:#x} (host page {pg:#x})\n",
        spec.addr, spec.len
    );
    msg.flush_stderr();
}

fn watch_install() {
    if let Some(spec_s) = env_str_ref(c"DM_PROBE_POLL") {
        let spec = match parse_poll_spec(spec_s) {
            Ok(s) => s,
            Err(e) => fatal(e),
        };
        *lock_unpoison(&POLL_SPEC) = Some(spec);
        let _ = std::thread::Builder::new()
            .name("pn-poll".to_string())
            .spawn(poll_run);
    }
    watch_start();
}

fn devtools_on() -> bool {
    env_str_ref(c"DM_DEVTOOLS")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .is_some_and(|v| v > 0)
}

fn probe_live() {
    watch_start();
    let mut lb = [0u8; 512];
    let (Some(m), Some(spec_s)) = (find_module("main"), live_env_buf(c"DM_PROBE_LIVE", &mut lb))
    else {
        return;
    };
    if PROBE_LIMIT.load(Relaxed) == 0 {
        PROBE_LIMIT.store(6, Relaxed);
    }
    for entry in parse_live_spec(spec_s) {
        let at = (m.base as u64).wrapping_add(entry.offset);
        let n = N_PROBE.load(Acquire);
        let already = PROBES[..n.min(MAX_PROBE)]
            .iter()
            .any(|s| unsafe { (*s.0.get()).at == at });
        if !already && n < MAX_PROBE {
            probe_add(m, entry.offset, None, entry.filter, None, false, None);
            let note = if entry.filter.is_some() {
                " (with a register filter)"
            } else {
                ""
            };
            let mut msg = StackBuf::<160>::new();
            let _ = write!(
                msg,
                "[dm] probe: main+{:#x} added while running{note}\n",
                entry.offset
            );
            msg.flush_stderr();
        }
    }
}

fn devtools_start() {
    if !devtools_on() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("pn-devtools".to_string())
        .spawn(|| {
            let mut last_gen = 0u32;
            loop {
                std::thread::sleep(Duration::from_millis(200));
                let g = unsafe { vka_env_gen.load(Relaxed) };
                if g != last_gen {
                    last_gen = g;
                    probe_live();
                }
            }
        });
    log_msg(
        "dev tools on (DM_DEVTOOLS): DM_PROBE_LIVE and DM_PROBE_WATCH are read again at each live control change",
    );
}

fn drs_apply() {
    let p = DRS_PARAMS.load(Acquire);
    if p == 0 {
        return;
    }
    let (Some(pmin), Some(pmax)) = (rd64(p.wrapping_add(0x5c8)), rd64(p.wrapping_add(0x5d0)))
    else {
        return;
    };
    if pmin == 0 || pmax == 0 {
        return;
    }
    let fmin = pmin.wrapping_add(0x64) as *mut f32;
    let fmax = pmax.wrapping_add(0x64) as *mut f32;
    let (orig0, orig1) = if DRS_HAVE_ORIG.load(Acquire) {
        (
            f32::from_bits(DRS_ORIG_MIN.load(Relaxed)),
            f32::from_bits(DRS_ORIG_MAX.load(Relaxed)),
        )
    } else {
        let o = unsafe { [fmin.read(), fmax.read()] };
        DRS_ORIG_MIN.store(o[0].to_bits(), Relaxed);
        DRS_ORIG_MAX.store(o[1].to_bits(), Relaxed);
        DRS_HAVE_ORIG.store(true, Release);
        (o[0], o[1])
    };
    let w = DRS_WANT.load(Acquire);
    let mut msg = StackBuf::<160>::new();
    if w == 0 {
        unsafe {
            fmin.write(orig0);
            fmax.write(orig1);
        }
        let _ = write!(
            msg,
            "[dm] dynamic resolution: the game's own range (rates {orig0:.3}-{orig1:.3})\n"
        );
        msg.flush_stderr();
        return;
    }
    let lo = (w >> 16) as f32;
    let hi = (w & 0xffff) as f32;
    let rmin = 100.0 / hi;
    let rmax = 100.0 / lo;
    unsafe {
        fmin.write(rmin);
        fmax.write(rmax);
    }
    let _ = write!(
        msg,
        "[dm] dynamic resolution: {}-{} % of the upscaler's target (rates {rmin:.3}-{rmax:.3})\n",
        w >> 16,
        w & 0xffff
    );
    msg.flush_stderr();
}

fn drs_cap() -> i32 {
    let limit = unsafe { nxhost_fps_limit_get() };
    drs_cap_from(
        limit,
        env_str_ref(c"DM_FPS_LIMIT"),
        env_str_ref(c"DM_FPS_TARGET"),
    )
}

fn drs_hit(uc: &mut libc::ucontext_t) {
    if DRS_PARAMS.load(Acquire) == 0 {
        DRS_PARAMS.store(uc_x(uc, 10), Release);
        drs_apply();
    }
}

fn drs_clamp(uc: &mut libc::ucontext_t) {
    let g = unsafe { vka_env_gen.load(Relaxed) };
    if g != DRS_ENV_GEN.load(Relaxed) {
        DRS_ENV_GEN.store(g, Relaxed);
        let mut db = [0u8; 32];
        if let Some(s) = live_env_buf(c"DM_DRS", &mut db) {
            let w = parse_drs_spec(s);
            if w != DRS_WANT.load(Relaxed) {
                DRS_WANT.store(w, Release);
            }
        }
    }
    let w = DRS_WANT.load(Acquire);
    let (lo, hi) = if w != 0 {
        (100.0 / (w & 0xffff) as f32, 100.0 / (w >> 16) as f32)
    } else if DRS_HAVE_ORIG.load(Acquire) {
        (
            f32::from_bits(DRS_ORIG_MIN.load(Relaxed)),
            f32::from_bits(DRS_ORIG_MAX.load(Relaxed)),
        )
    } else {
        return;
    };
    let (Some(s8), Some(s9)) = (uc_sreg_mut(uc, 8), uc_sreg_mut(uc, 9)) else {
        return;
    };
    let pick = unsafe { s8.read() };
    let cur = unsafe { s9.read() };
    let mut v = [0.0f32; 1];
    let fps = (unsafe { nxhost_fps(v.as_mut_ptr(), 1) } != 0).then_some(v[0]);
    let cap = drs_cap();
    let now = mono_s();
    let (out, should_log, wait_s) = if DRS_CLAMP_BUSY
        .compare_exchange(false, true, Acquire, Relaxed)
        .is_ok()
    {
        // SAFETY: exclusive access guarded by `DRS_CLAMP_BUSY`.
        let st = unsafe { &mut *DRS_CLAMP.0.get() };
        let (out, should_log) = st.step(DrsClampInput {
            pick,
            cur,
            lo,
            hi,
            now,
            measured_fps: fps,
            cap,
        });
        let wait_s = st.wait_s;
        DRS_CLAMP_BUSY.store(false, Release);
        (out, should_log, wait_s)
    } else {
        // Re-entered: never block inside SIGTRAP; clamp directly.
        (pick.clamp(lo, hi), false, 1.0)
    };
    unsafe { s8.write(out) };
    if should_log {
        let shown_fps = fps.unwrap_or(0.0);
        let mut msg = StackBuf::<256>::new();
        let _ = write!(
            msg,
            "[dm] dynamic resolution: rate {out:.3} at {now:.2} s (controller picked {pick:.3}, in use {cur:.3}, range {lo:.3}-{hi:.3}, step-up wait {wait_s:.0} s, {shown_fps:.1} fps)\n"
        );
        msg.flush_stderr();
    }
}

fn drs_budget(uc: &mut libc::ucontext_t) {
    let Some(s1) = uc_sreg_mut(uc, 1) else {
        return;
    };
    let cur = unsafe { s1.read() };
    if !DRS_BUDGET_NOTED.swap(true, AcqRel) {
        let mut msg = StackBuf::<128>::new();
        let _ = write!(
            msg,
            "[dm] dynamic resolution: the game's GPU budget {cur:.1} % of its frame\n"
        );
        msg.flush_stderr();
    }
    let cap = drs_cap();
    let scaled = scale_budget(cur, cap);
    unsafe { s1.write(scaled) };
    if DRS_BUDGET_LAST.swap(cap, Relaxed) != cap {
        let mut msg = StackBuf::<128>::new();
        let _ = write!(
            msg,
            "[dm] dynamic resolution: aimed at {cap} fps (budget {scaled:.1} % of a 60 fps frame)\n"
        );
        msg.flush_stderr();
    }
}

fn drs_auto(uc: &mut libc::ucontext_t) {
    if DRS_WANT.load(Acquire) == 0 {
        return;
    }
    let ptr = uc_x(uc, 20).wrapping_add(0x29) as *mut u8;
    // SAFETY: valid preset object at `x20 + 0x29`.
    if unsafe { ptr.read() } == 0 {
        unsafe { ptr.write(1) };
        if DRS_PRESET_LOGS.fetch_add(1, Relaxed) < 20 {
            let fixed = unsafe { ptr.add(3).cast::<f32>().read_unaligned() };
            let mut msg = StackBuf::<160>::new();
            let _ = write!(
                msg,
                "[dm] dynamic resolution: preset {:#x} made automatic (its fixed rate {fixed:.3})\n",
                uc_x(uc, 20)
            );
            msg.flush_stderr();
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn nxhost_drs_set(min_pct: c_int, max_pct: c_int) {
    let packed = pack_drs_range(min_pct, max_pct);
    DRS_WANT.store(packed, Release);
    drs_apply();
    let base = DRS_MOD_BASE.load(Acquire);
    if base != 0 && !DRS_CLAMP_ON.swap(true, AcqRel) {
        let Some(m) = find_module("main") else {
            return;
        };
        let pick = DRS_PICK.load(Relaxed);
        let budget = DRS_BUDGET.load(Relaxed);
        let preset = DRS_PRESET.load(Relaxed);
        if unsafe { (base as *const u8).add(pick as usize).cast::<u32>().read() } == INSN_PICK {
            probe_add(m, pick, None, None, None, false, Some(drs_clamp));
            log_msg("dynamic resolution: the controller's own picks clamped into the range too");
        } else {
            let mut msg = StackBuf::<256>::new();
            let _ = write!(
                msg,
                "[dm] [RED] dynamic resolution: main+{pick:#x} (drs_ctl) is not ldr x9, [x19, #0xf0], the controller's meeting point: its own picks stay\n"
            );
            msg.flush_stderr();
        }
        if unsafe {
            (base as *const u8)
                .add(budget as usize)
                .cast::<u32>()
                .read()
        } == INSN_BUDGET
        {
            probe_add(m, budget, None, None, None, false, Some(drs_budget));
        } else {
            let mut msg = StackBuf::<256>::new();
            let _ = write!(
                msg,
                "[dm] [RED] dynamic resolution: main+{budget:#x} (drs_ctl) is not ldr s2, [x19, #0xe8], the budget load: it aims at the game's own frame rate\n"
            );
            msg.flush_stderr();
        }
        if unsafe {
            (base as *const u8)
                .add(preset as usize)
                .cast::<u32>()
                .read()
        } == INSN_PRESET
        {
            probe_add(m, preset, None, None, None, false, Some(drs_auto));
        } else {
            let mut msg = StackBuf::<256>::new();
            let _ = write!(
                msg,
                "[dm] [RED] dynamic resolution: main+{preset:#x} (drs_ctl) is not ldrb w8, [x20, #0x29], the preset's automatic flag: fixed-rate areas stay fixed\n"
            );
            msg.flush_stderr();
        }
    }
}

fn drs_install() {
    let Some(m) = find_module("main") else {
        return;
    };
    let Some([params, pick, budget, preset]) =
        rt_config::drs_ctl_for_build(m.build_id().to_bytes())
    else {
        return;
    };
    if unsafe { m.base.add(params as usize).cast::<u32>().read() } != INSN_PARAMS {
        let mut msg = StackBuf::<256>::new();
        let _ = write!(
            msg,
            "[dm] [RED] dynamic resolution: main+{params:#x} (drs_ctl) is not ldr x8, [x10, #0x5d0]: the game keeps its own range\n"
        );
        msg.flush_stderr();
        return;
    }
    probe_add(m, params, None, None, None, true, Some(drs_hit));
    DRS_PICK.store(pick, Relaxed);
    DRS_BUDGET.store(budget, Relaxed);
    DRS_PRESET.store(preset, Relaxed);
    DRS_MOD_BASE.store(m.base as usize, Release);
    let (lo, hi) = env_str_ref(c"DM_DRS").map_or((0, 0), |s| {
        let p = parse_drs_spec(s);
        ((p >> 16) as i32, (p & 0xffff) as i32)
    });
    nxhost_drs_set(lo, hi);
}

#[unsafe(no_mangle)]
pub extern "C" fn probe_install() {
    unsafe { crash_set_trap_hook(Some(probe_hit)) };
    drs_install();
    if let Some(s) = env_str_ref(c"DM_PROBE_EVERY") {
        PROBE_EVERY.store(s.trim().parse::<u32>().unwrap_or(0), Relaxed);
    }
    if let Some(s) = env_str_ref(c"DM_PROBE_LIMIT") {
        PROBE_LIMIT.store(s.trim().parse::<u32>().unwrap_or(0), Relaxed);
    }
    if let Some(spec_s) = env_str_ref(c"DM_PROBE") {
        let spec = match parse_probe_spec(spec_s) {
            Ok(s) => s,
            Err(e) => fatal(e),
        };
        PROBE_ALL.store(spec.all_regs, Relaxed);
        PROBE_X2.store(spec.x2_len, Relaxed);
        FRAME_FIRST.store(spec.frame_first, Relaxed);
        FRAME_LAST.store(spec.frame_last, Relaxed);
        HEAP_RAW.store(spec.heap_raw, Relaxed);
        HEAP_WORDS.store(spec.heap_words, Relaxed);
        let need_heap = spec.entries.iter().any(|e| e.heap_reg.is_some());
        if need_heap {
            let parsed = parse_heap_cfg(
                env_str_ref(c"DM_PROBE_HEAP"),
                env_str_ref(c"DM_PROBE_HEAPFRAME"),
                env_str_ref(c"DM_PROBE_HEAPNAME"),
            );
            for (slot, val) in HEAP_LAY.iter().zip(parsed.lay) {
                slot.store(val, Relaxed);
            }
            HEAP_FRAME_VT.store(parsed.frame_vt, Relaxed);
            if let Some(want) = parsed.want {
                let bytes = want.as_bytes();
                let take = bytes.len().min(128);
                // SAFETY: written once before `crash_set_trap_hook` and `probe_add`.
                unsafe {
                    core::slice::from_raw_parts_mut(HEAP_WANT_BUF.0.get().cast::<u8>(), take)
                        .copy_from_slice(&bytes[..take]);
                }
                HEAP_WANT_LEN.store(take, Release);
            }
        }
        for entry in spec.entries {
            let Some(m) = find_module(&entry.module) else {
                let mut msg = StackBuf::<160>::new();
                let _ = write!(msg, "DM_PROBE: no such module {}", entry.module);
                fatal(core::str::from_utf8(msg.as_bytes()).unwrap_or("DM_PROBE: no such module"));
            };
            probe_add(
                m,
                entry.offset,
                entry.dump,
                entry.filter,
                entry.heap_reg,
                false,
                None,
            );
        }
    }
    if devtools_on() {
        ensure_slots();
    }
    let slots = SLOTS.load(Acquire);
    if slots != 0 && !SLOTS_SEALED.swap(true, AcqRel) {
        unsafe {
            libc::mprotect(
                slots as *mut c_void,
                SLOT_PAGE_SIZE,
                libc::PROT_READ | libc::PROT_EXEC,
            );
            plat_icache_invalidate(slots as *mut c_void, SLOT_PAGE_SIZE);
        }
    }
    watch_install();
    devtools_start();
}
