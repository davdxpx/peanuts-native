// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Host-testable state tables, EGL/GL interop policies, and lookups for the Android EGL/OpenGL ES
//! forwarding layer (`crates/rt-vk-backend/src/diag/host/gl.rs`, retired from
//! `engine/gfx/vk_android/vka_gl.c`).

use core::ffi::{CStr, c_char, c_int, c_void};
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::*};
use std::sync::Mutex;

const MAX_SHARES: usize = 8;
const MAX_BINDS: usize = 32;
const MAX_FBATTS: usize = 64;
const MAX_NSYNCS: usize = 64;
const MAX_COMPRESSED_SEEN: usize = 16;
const MAX_FWD_NAMES: usize = 512;
const MAX_FWD_NAME_LEN: usize = 64;

/// Shared GL texture <-> AHardwareBuffer mapping entry (`vka_gl.c` `share_t`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PnHalGlShare {
    pub game: u32,
    pub ours: u32,
    pub ahb: *mut c_void,
    pub img: *mut c_void,
    pub w: u32,
    pub h: u32,
}

// SAFETY: opaque platform handles stored behind the process-wide `GL_STATE` mutex.
unsafe impl Send for PnHalGlShare {}

/// Recorded `glFramebufferTexture2D` attachment (`vka_gl.c` `fbatt_t`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PnHalGlFbAtt {
    pub ctx: *mut c_void,
    pub fbo: u32,
    pub att: u32,
    pub tex: u32,
    pub level: i32,
}

// SAFETY: opaque EGLContext pointer stored behind the process-wide `GL_STATE` mutex.
unsafe impl Send for PnHalGlFbAtt {}

#[derive(Clone, Copy)]
struct BindEntry {
    serial: u64,
    ahb: *mut c_void,
}

// SAFETY: opaque AHardwareBuffer pointer stored behind the process-wide `GL_STATE` mutex.
unsafe impl Send for BindEntry {}

struct SyncSlot {
    fence: AtomicU64,
    fenced: AtomicU32,
    used: AtomicU32,
}

impl SyncSlot {
    const fn new() -> Self {
        Self {
            fence: AtomicU64::new(0),
            fenced: AtomicU32::new(0),
            used: AtomicU32::new(0),
        }
    }
}

struct GlState {
    shares: Vec<PnHalGlShare>,
    binds: Vec<BindEntry>,
    fbatts: Vec<PnHalGlFbAtt>,
    compressed_seen: Vec<u32>,
    fwd_names: Vec<[u8; MAX_FWD_NAME_LEN]>,
}

impl GlState {
    const fn new() -> Self {
        Self {
            shares: Vec::new(),
            binds: Vec::new(),
            fbatts: Vec::new(),
            compressed_seen: Vec::new(),
            fwd_names: Vec::new(),
        }
    }

    fn ours_of(&self, game: u32) -> u32 {
        self.shares
            .iter()
            .find(|s| s.game == game)
            .map_or(game, |s| s.ours)
    }
}

static GL_STATE: Mutex<GlState> = Mutex::new(GlState::new());
static ANY_SHARE: AtomicI32 = AtomicI32::new(0);
static EGL_GEN: AtomicU32 = AtomicU32::new(0);
static NSYNCS: [SyncSlot; MAX_NSYNCS] = [const { SyncSlot::new() }; MAX_NSYNCS];

/// Non-zero once any NVN texture backed by a GL texture has been bound (`vka_dev.c`).
#[unsafe(no_mangle)]
pub static vka_gl_any_bind: AtomicI32 = AtomicI32::new(0);

fn lock_state() -> std::sync::MutexGuard<'static, GlState> {
    GL_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Returns `1` when `word` appears as a space-delimited token inside `list`, else `0`.
pub fn has_word(list: &str, word: &str) -> bool {
    !word.is_empty() && list.split(' ').any(|tok| tok == word)
}

/// C-ABI wrapper around [`has_word`].
///
/// # Safety
///
/// `list` and `word` must be null or valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_has_word(list: *const c_char, word: *const c_char) -> c_int {
    if list.is_null() || word.is_null() {
        return 0;
    }
    // SAFETY: valid non-null NUL-terminated strings per contract.
    let (list, word) = unsafe { (CStr::from_ptr(list), CStr::from_ptr(word)) };
    match (list.to_str(), word.to_str()) {
        (Ok(l), Ok(w)) => c_int::from(has_word(l, w)),
        _ => {
            let l = list.to_bytes();
            let w = word.to_bytes();
            c_int::from(!w.is_empty() && l.split(|&b| b == b' ').any(|tok| tok == w))
        }
    }
}

/// Current `eglTerminate` generation counter.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_egl_gen() -> u32 {
    EGL_GEN.load(Acquire)
}

/// Increments the `eglTerminate` generation counter and returns the previous value.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_egl_gen_bump() -> u32 {
    EGL_GEN.fetch_add(1, AcqRel)
}

/// Records a failing compressed texture format once (up to 16 formats); returns `1` if fresh.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_compressed_err_fresh(fmt: u32) -> c_int {
    let mut st = lock_state();
    if st.compressed_seen.contains(&fmt) || st.compressed_seen.len() >= MAX_COMPRESSED_SEEN {
        return 0;
    }
    st.compressed_seen.push(fmt);
    1
}

/// Returns `1` if any GL texture is currently shared with NVN.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_any_share() -> c_int {
    ANY_SHARE.load(Acquire)
}

/// Maps a game GL texture name to the shared texture name (or returns `game` when unshared).
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_ours_of(game: u32) -> u32 {
    if game == 0 || ANY_SHARE.load(Acquire) == 0 {
        return game;
    }
    lock_state().ours_of(game)
}

/// Finds a shared texture record by game texture name; writes `*out` and returns `1` if found.
///
/// # Safety
///
/// `out` must be null or writable for one `PnHalGlShare`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_share_find(game: u32, out: *mut PnHalGlShare) -> c_int {
    let st = lock_state();
    let Some(found) = st.shares.iter().find(|s| s.game == game).copied() else {
        return 0;
    };
    if !out.is_null() {
        // SAFETY: writable non-null pointer per contract.
        unsafe { *out = found };
    }
    1
}

/// Returns `1` if the shared texture table still has a free slot.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_share_can_add() -> c_int {
    c_int::from(lock_state().shares.len() < MAX_SHARES)
}

/// Inserts a shared texture entry; returns `1` on success or `0` if full/null.
///
/// # Safety
///
/// `entry` must be null or readable for one `PnHalGlShare`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_share_add(entry: *const PnHalGlShare) -> c_int {
    if entry.is_null() {
        return 0;
    }
    let mut st = lock_state();
    // SAFETY: valid non-null pointer per contract.
    let entry = unsafe { *entry };
    if st.shares.len() >= MAX_SHARES || st.shares.iter().any(|s| s.game == entry.game) {
        return 0;
    }
    st.shares.push(entry);
    ANY_SHARE.store(1, Release);
    1
}

/// Removes the shared entry and any FBO attachments for `game`, writing the entry to `*out`.
///
/// # Safety
///
/// `out` must be null or writable for one `PnHalGlShare`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_share_take(game: u32, out: *mut PnHalGlShare) -> c_int {
    let mut st = lock_state();
    st.fbatts.retain(|a| a.tex != game);
    let Some(idx) = st.shares.iter().position(|s| s.game == game) else {
        return 0;
    };
    let removed = st.shares.swap_remove(idx);
    if st.shares.is_empty() {
        ANY_SHARE.store(0, Release);
    }
    if !out.is_null() {
        // SAFETY: writable non-null pointer per contract.
        unsafe { *out = removed };
    }
    1
}

/// Binds an NVN texture serial to the AHardwareBuffer backing `game`.
///
/// Returns `1` when bound, `0` if `game` is not shared, or `-1` if the bind table is full.
/// `acquire` is invoked while the table lock is held so the buffer cannot be freed concurrently.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_bind_add(
    serial: u64,
    game: u32,
    acquire: Option<unsafe extern "C" fn(*mut c_void)>,
) -> c_int {
    let mut st = lock_state();
    let Some(ahb) = st.shares.iter().find(|s| s.game == game).map(|s| s.ahb) else {
        return 0;
    };
    if st.binds.len() >= MAX_BINDS {
        return -1;
    }
    if let Some(acq) = acquire {
        // SAFETY: platform acquire callback operates on `ahb` under the table lock.
        unsafe { acq(ahb) };
    }
    st.binds.push(BindEntry { serial, ahb });
    vka_gl_any_bind.store(1, Release);
    1
}

/// Looks up the AHardwareBuffer bound to `serial`, calling `acquire` under the table lock.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_bind_get(
    serial: u64,
    acquire: Option<unsafe extern "C" fn(*mut c_void)>,
) -> *mut c_void {
    let st = lock_state();
    let Some(ahb) = st.binds.iter().find(|b| b.serial == serial).map(|b| b.ahb) else {
        return core::ptr::null_mut();
    };
    if let Some(acq) = acquire {
        // SAFETY: platform acquire callback operates on `ahb` under the table lock.
        unsafe { acq(ahb) };
    }
    ahb
}

/// Releases all bind entries for `serial`, calling `release` outside the table lock.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_bind_release(
    serial: u64,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
) {
    if vka_gl_any_bind.load(Acquire) == 0 {
        return;
    }
    let released: Vec<*mut c_void> = {
        let mut st = lock_state();
        let mut out = Vec::new();
        let mut i = 0;
        while i < st.binds.len() {
            if st.binds[i].serial == serial {
                out.push(st.binds.swap_remove(i).ahb);
            } else {
                i += 1;
            }
        }
        out
    };
    if let Some(rel) = release {
        for ahb in released {
            // SAFETY: ownership transferred out of the table; lock is not held.
            unsafe { rel(ahb) };
        }
    }
}

/// Records or clears a `glFramebufferTexture2D` attachment and returns `ours_of(tex)`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_fba_set(
    ctx: *mut c_void,
    fbo: u32,
    att: u32,
    tex: u32,
    level: i32,
) -> u32 {
    let mut st = lock_state();
    let pos = st
        .fbatts
        .iter()
        .position(|a| a.ctx == ctx && a.fbo == fbo && a.att == att);
    if tex != 0 {
        let rec = PnHalGlFbAtt {
            ctx,
            fbo,
            att,
            tex,
            level,
        };
        if let Some(idx) = pos {
            st.fbatts[idx] = rec;
        } else if st.fbatts.len() < MAX_FBATTS {
            st.fbatts.push(rec);
        }
    } else if let Some(idx) = pos {
        st.fbatts.swap_remove(idx);
    }
    st.ours_of(tex)
}

/// Drops all recorded FBO attachments belonging to `ctx`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_fba_forget_ctx(ctx: *mut c_void) {
    lock_state().fbatts.retain(|a| a.ctx != ctx);
}

/// Drops all recorded FBO attachments belonging to `(ctx, fbs[0..n])`.
///
/// # Safety
///
/// `fbs` must be null or readable for `n` elements when `n > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_fba_forget_fbs(ctx: *mut c_void, fbs: *const u32, n: c_int) {
    if fbs.is_null() || n <= 0 {
        return;
    }
    // SAFETY: valid slice per contract.
    let ids = unsafe { core::slice::from_raw_parts(fbs, n as usize) };
    lock_state()
        .fbatts
        .retain(|a| !(a.ctx == ctx && ids.contains(&a.fbo)));
}

/// Copies up to `cap` recorded FBO attachments referencing `tex` into `out`; returns count copied.
///
/// # Safety
///
/// `out` must be null or writable for `cap` elements when `cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_fba_collect_tex(
    tex: u32,
    out: *mut PnHalGlFbAtt,
    cap: c_int,
) -> c_int {
    if out.is_null() || cap <= 0 {
        return 0;
    }
    let st = lock_state();
    let mut n = 0usize;
    let limit = cap as usize;
    for rec in &st.fbatts {
        if rec.tex == tex && n < limit {
            // SAFETY: within `cap` writable elements per contract.
            unsafe { out.add(n).write(*rec) };
            n += 1;
        }
    }
    n as c_int
}

/// Allocates a stable NVN-to-GL sync handle slot; returns `0` when all 64 slots are in use.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_nsync_alloc(fence: u64, fenced: u32) -> u64 {
    for slot in &NSYNCS {
        // Reserve with state 2 (initializing) so readers never observe stale fence data.
        if slot.used.compare_exchange(0, 2, AcqRel, Acquire).is_ok() {
            slot.fence.store(fence, Release);
            slot.fenced.store(fenced, Release);
            slot.used.store(1, Release);
            return (slot as *const SyncSlot) as u64;
        }
    }
    0
}

fn nsync_slot(p: *const c_void) -> Option<&'static SyncSlot> {
    let base = NSYNCS.as_ptr() as usize;
    let end = base + core::mem::size_of_val(&NSYNCS);
    let addr = p as usize;
    if addr < base || addr >= end {
        return None;
    }
    let stride = core::mem::size_of::<SyncSlot>();
    if (addr - base) % stride != 0 {
        return None;
    }
    Some(&NSYNCS[(addr - base) / stride])
}

/// Checks whether `p` is a handle from the NVN-to-GL sync pool; writes `out_fence` / `out_used`.
///
/// # Safety
///
/// `out_fence` and `out_used` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_nsync_lookup(
    p: *const c_void,
    out_fence: *mut u64,
    out_used: *mut c_int,
) -> c_int {
    let Some(slot) = nsync_slot(p) else {
        return 0;
    };
    let used = slot.used.load(Acquire) == 1;
    if !out_used.is_null() {
        // SAFETY: writable pointer per contract.
        unsafe { *out_used = c_int::from(used) };
    }
    if !out_fence.is_null() && used {
        // SAFETY: writable pointer per contract.
        unsafe { *out_fence = slot.fence.load(Acquire) };
    }
    1
}

/// Frees `p` if it belongs to the NVN-to-GL sync pool; returns `1` if handled, else `0`.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_nsync_free(p: *const c_void) -> c_int {
    let Some(slot) = nsync_slot(p) else {
        return 0;
    };
    let _ = slot.used.compare_exchange(1, 0, AcqRel, Acquire);
    1
}

/// Looks up a previously registered forwarded GL name (`0..512`, `-1` missing, `-2` too long).
///
/// # Safety
///
/// `name` must be null or a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_fwd_find(name: *const c_char) -> c_int {
    if name.is_null() {
        return -1;
    }
    // SAFETY: valid NUL-terminated C string per contract.
    let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
    if bytes.len() >= MAX_FWD_NAME_LEN {
        return -2;
    }
    let st = lock_state();
    for (i, stored) in st.fwd_names.iter().enumerate() {
        if &stored[..bytes.len()] == bytes && stored[bytes.len()] == 0 {
            return i as c_int;
        }
    }
    -1
}

/// Registers a forwarded GL name and returns its stub index (`0..512`), or `-1` if full/invalid.
///
/// # Safety
///
/// `name` must be null or a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hal_gl_fwd_add(name: *const c_char) -> c_int {
    if name.is_null() {
        return -1;
    }
    // SAFETY: valid NUL-terminated C string per contract.
    let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
    if bytes.len() >= MAX_FWD_NAME_LEN {
        return -1;
    }
    let mut st = lock_state();
    for (i, stored) in st.fwd_names.iter().enumerate() {
        if &stored[..bytes.len()] == bytes && stored[bytes.len()] == 0 {
            return i as c_int;
        }
    }
    if st.fwd_names.len() >= MAX_FWD_NAMES {
        return -1;
    }
    let mut buf = [0u8; MAX_FWD_NAME_LEN];
    buf[..bytes.len()].copy_from_slice(bytes);
    let idx = st.fwd_names.len();
    st.fwd_names.push(buf);
    idx as c_int
}

/// Number of forwarded GL names currently registered.
#[unsafe(no_mangle)]
pub extern "C" fn pn_hal_gl_fwd_count() -> c_int {
    lock_state().fwd_names.len() as c_int
}

/// Sentinel handle returned by `nvn_gl_sync_from_gl` when `EGL_KHR_fence_sync` is absent and the
/// layer falls back to `glFinish`.
pub const GL_SYNC_DONE: u64 = 1;
/// `EGL_CONDITION_SATISFIED_KHR`.
pub const GL_EGL_CONDITION_SATISFIED_KHR: i32 = 0x30F6;
/// `EGL_FOREVER_KHR`.
pub const GL_EGL_FOREVER_KHR: u64 = u64::MAX;
/// `GL_RGBA8`.
pub const GL_INTERNAL_RGBA8: i32 = 0x8058;
/// `GL_RENDERBUFFER`.
pub const GL_TARGET_RENDERBUFFER: u32 = 0x8D41;
/// `GL_ALREADY_SIGNALED`.
pub const GL_SYNC_ALREADY_SIGNALED: u32 = 0x911A;
/// `GL_TIMEOUT_EXPIRED`.
pub const GL_SYNC_TIMEOUT_EXPIRED: u32 = 0x911B;
/// `GL_CONDITION_SATISFIED`.
pub const GL_SYNC_CONDITION_SATISFIED: u32 = 0x911C;
/// `NVN_TEXTURE_TARGET_2D`.
pub const GL_NVN_TEXTURE_TARGET_2D: i32 = 0x1;
/// `NVN_FORMAT_RGBA8`.
pub const GL_NVN_FORMAT_RGBA8: i32 = 0x25;
/// `AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM`.
pub const GL_AHB_FORMAT_R8G8B8A8_UNORM: u32 = 1;
/// `AHARDWAREBUFFER_USAGE_CPU_READ_RARELY` (forces linear allocation across Qualcomm/Turnip).
pub const GL_AHB_USAGE_CPU_READ_RARELY: u64 = 2;
/// `AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE`.
pub const GL_AHB_USAGE_GPU_SAMPLED_IMAGE: u64 = 1 << 8;
/// `AHARDWAREBUFFER_USAGE_GPU_COLOR_OUTPUT` (`AHARDWAREBUFFER_USAGE_GPU_FRAMEBUFFER`).
pub const GL_AHB_USAGE_GPU_COLOR_OUTPUT: u64 = 1 << 9;

/// Decoded EGL extension flags recorded by `eglInitialize`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlEglCaps {
    /// `EGL_KHR_surfaceless_context` (logged only; `eglMakeCurrent` still uses a 1x1 pbuffer).
    pub surfaceless: bool,
    /// `EGL_KHR_fence_sync` for GL-to-NVN fences.
    pub fence_sync: bool,
    /// All three extensions needed to wrap an `AHardwareBuffer` as an `EGLImageKHR`.
    pub native_buffer: bool,
}

/// Decodes EGL capability flags from `eglQueryString(dpy, EGL_EXTENSIONS)`.
pub fn decode_egl_caps(ext_list: &str) -> GlEglCaps {
    GlEglCaps {
        surfaceless: has_word(ext_list, "EGL_KHR_surfaceless_context"),
        fence_sync: has_word(ext_list, "EGL_KHR_fence_sync"),
        native_buffer: has_word(ext_list, "EGL_ANDROID_get_native_client_buffer")
            && has_word(ext_list, "EGL_ANDROID_image_native_buffer")
            && has_word(ext_list, "EGL_KHR_image_base"),
    }
}

/// Per-thread 1x1 pbuffer cache used when a game calls `eglMakeCurrent` with no surface.
///
/// Qualcomm's OpenGL ES accepts surfaceless contexts but faults reading default framebuffer state
/// without one (for example `glGetIntegerv(GL_RED_BITS)` reading address `0x38` on Adreno 740).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlPbufferCache {
    pub surface: usize,
    pub config_id: i32,
    pub generation: u32,
}

impl Default for GlPbufferCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GlPbufferCache {
    pub const fn new() -> Self {
        Self {
            surface: 0,
            config_id: -1,
            generation: 0,
        }
    }

    /// Returns `true` when `eglMakeCurrent` should bind the thread's 1x1 pbuffer.
    pub const fn needs_pbuffer(ctx_non_null: bool, draw_is_none: bool, read_is_none: bool) -> bool {
        ctx_non_null && draw_is_none && read_is_none
    }

    /// Invalidates the cached surface if `eglTerminate` advanced the generation counter.
    pub fn invalidate_if_stale(&mut self, current_gen: u32) -> bool {
        if self.surface != 0 && self.generation != current_gen {
            self.surface = 0;
            self.config_id = -1;
            return true;
        }
        false
    }

    /// Returns `true` when a new 1x1 pbuffer must be created for `config_id`.
    pub const fn needs_create(&self, config_id: i32) -> bool {
        self.surface == 0 || self.config_id != config_id
    }

    /// Records a newly created pbuffer and returns any previous surface handle to destroy.
    pub fn record_created(
        &mut self,
        config_id: i32,
        generation: u32,
        surface: usize,
    ) -> Option<usize> {
        let old = (self.surface != 0).then_some(self.surface);
        self.surface = surface;
        self.config_id = config_id;
        self.generation = generation;
        old
    }

    /// Returns the cached surface handle when it matches `config_id`.
    pub const fn surface_for(&self, config_id: i32) -> Option<usize> {
        if self.surface != 0 && self.config_id == config_id {
            Some(self.surface)
        } else {
            None
        }
    }
}

/// Platform-independent description of the `AHardwareBuffer` allocated for a shared GL texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlAhbShareDesc {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub format: u32,
    pub usage: u64,
}

/// Builds the linear `R8G8B8A8_UNORM` `AHardwareBuffer` description for GL/NVN interop.
///
/// `CPU_READ_RARELY` keeps the buffer linear so Qualcomm's GL and Vulkan drivers agree on its
/// layout without compression metadata.
pub const fn share_ahb_desc(width: u32, height: u32) -> GlAhbShareDesc {
    GlAhbShareDesc {
        width,
        height,
        layers: 1,
        format: GL_AHB_FORMAT_R8G8B8A8_UNORM,
        usage: GL_AHB_USAGE_GPU_SAMPLED_IMAGE
            | GL_AHB_USAGE_GPU_COLOR_OUTPUT
            | GL_AHB_USAGE_CPU_READ_RARELY,
    }
}

/// Validation failure returned by [`validate_shared_gl_tex`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlTexDescError {
    Not2dWithStorage,
    UnsupportedFormat,
}

/// Validated NVN description fields produced from a shared GL texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlTexDescSpec {
    pub target: i32,
    pub format: i32,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub levels: u32,
    pub samples: i32,
    pub stride: u32,
    pub warn_multi_level: bool,
}

/// Validates a queried GL texture before allocating a shared `AHardwareBuffer`.
pub const fn validate_shared_gl_tex(
    gl_err: u32,
    width: i32,
    height: i32,
    internal_format: i32,
    levels: i32,
) -> Result<GlTexDescSpec, GlTexDescError> {
    if gl_err != 0 || width <= 0 || height <= 0 {
        return Err(GlTexDescError::Not2dWithStorage);
    }
    if internal_format != GL_INTERNAL_RGBA8 {
        return Err(GlTexDescError::UnsupportedFormat);
    }
    Ok(GlTexDescSpec {
        target: GL_NVN_TEXTURE_TARGET_2D,
        format: GL_NVN_FORMAT_RGBA8,
        width: width as u32,
        height: height as u32,
        depth: 1,
        levels: 1,
        samples: 0,
        stride: 0,
        warn_multi_level: levels > 1,
    })
}

/// Maps non-blocking and timed NVN fence waits to `glClientWaitSync` return codes.
pub const fn classify_client_wait(already_signaled: bool, waited_signaled: bool) -> u32 {
    if already_signaled {
        GL_SYNC_ALREADY_SIGNALED
    } else if waited_signaled {
        GL_SYNC_CONDITION_SATISFIED
    } else {
        GL_SYNC_TIMEOUT_EXPIRED
    }
}

/// Normalizes an NVN timeout value for `eglClientWaitSyncKHR`.
pub const fn sync_wait_timeout(timeout_ns: u64) -> u64 {
    if timeout_ns == u64::MAX {
        GL_EGL_FOREVER_KHR
    } else {
        timeout_ns
    }
}

/// Returns `true` when `eglClientWaitSyncKHR` reported that the fence signalled.
pub const fn egl_sync_wait_ok(result: i32) -> bool {
    result == GL_EGL_CONDITION_SATISFIED_KHR
}

/// Thread-local pending GL error kept when an internal probe consumes a driver error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlPendErr(pub u32);

impl GlPendErr {
    /// Stores `err` only if no earlier error is already pending.
    pub fn record(&mut self, err: u32) {
        if err != 0 && self.0 == 0 {
            self.0 = err;
        }
    }

    /// Returns and clears the pending error (`0` if none).
    pub fn take(&mut self) -> u32 {
        core::mem::take(&mut self.0)
    }
}

/// Remaps a texture name for `glCopyImageSubData*` while leaving renderbuffer names unchanged.
pub const fn copy_image_target_name(target: u32, name: u32, remapped: u32) -> u32 {
    if target == GL_TARGET_RENDERBUFFER {
        name
    } else {
        remapped
    }
}

/// Decision produced by the `eglGetProcAddress` / `fwd_of` dispatcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlProcAction {
    /// Return null (not a `gl*` entry point, or absent on the driver).
    Null,
    /// Return the wrapped `swhle` entry point.
    Wrapped,
    /// Return the previously allocated forwarding stub at `idx`.
    ExistingStub(i32),
    /// Reject a name too long for the forwarding registry.
    NameTooLong,
    /// Reject a wrapped wide-argument name that the system driver does not expose.
    MissingWideWrapped,
    /// Reject a refused wide-argument name (>10 integer args without a dedicated wrapper).
    RefusedWide,
    /// Query `sym(name)` and install a new forwarding stub.
    LookupAndForward,
}

/// Classifies an `eglGetProcAddress(name)` lookup without touching the system GL driver.
pub const fn classify_gl_proc(
    is_gl: bool,
    has_wrapped_fn: bool,
    is_wide_wrapped: bool,
    is_wide_refused: bool,
    existing_idx: i32,
    system_has_sym: bool,
) -> GlProcAction {
    if has_wrapped_fn {
        if is_wide_wrapped && !system_has_sym {
            return GlProcAction::Null;
        }
        return GlProcAction::Wrapped;
    }
    if !is_gl {
        return GlProcAction::Null;
    }
    if existing_idx == -2 {
        return GlProcAction::NameTooLong;
    }
    if existing_idx >= 0 {
        return GlProcAction::ExistingStub(existing_idx);
    }
    if is_wide_wrapped {
        return GlProcAction::MissingWideWrapped;
    }
    if is_wide_refused {
        return GlProcAction::RefusedWide;
    }
    GlProcAction::LookupAndForward
}

/// Splits recorded FBO attachments into those belonging to `current_ctx` and those in other
/// contexts (which cannot be rebound while `current_ctx` is current).
pub fn partition_fbo_attachments_for_ctx(
    atts: &[PnHalGlFbAtt],
    current_ctx: *mut c_void,
) -> (Vec<PnHalGlFbAtt>, usize) {
    let mut moved = Vec::new();
    let mut foreign = 0usize;
    for att in atts {
        if att.ctx == current_ctx {
            moved.push(*att);
        } else {
            foreign += 1;
        }
    }
    (moved, foreign)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::AtomicUsize;

    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static ACQ_CALLS: AtomicUsize = AtomicUsize::new(0);
    static REL_CALLS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn fake_acq(_p: *mut c_void) {
        ACQ_CALLS.fetch_add(1, Relaxed);
    }

    unsafe extern "C" fn fake_rel(_p: *mut c_void) {
        REL_CALLS.fetch_add(1, Relaxed);
    }

    fn reset_all() {
        let mut st = lock_state();
        st.shares.clear();
        st.binds.clear();
        st.fbatts.clear();
        st.compressed_seen.clear();
        st.fwd_names.clear();
        ANY_SHARE.store(0, Release);
        vka_gl_any_bind.store(0, Release);
        EGL_GEN.store(0, Release);
        for slot in &NSYNCS {
            slot.used.store(0, Release);
        }
        ACQ_CALLS.store(0, Relaxed);
        REL_CALLS.store(0, Relaxed);
    }

    #[test]
    fn has_word_and_egl_gen_and_compressed_dedup() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_all();
        assert!(has_word(
            "EGL_KHR_fence_sync EGL_KHR_image_base",
            "EGL_KHR_fence_sync"
        ));
        assert!(!has_word("EGL_KHR_fence_sync_extra", "EGL_KHR_fence_sync"));
        assert!(!has_word("EGL_KHR_fence_sync", ""));
        // SAFETY: static NUL-terminated C strings.
        unsafe {
            assert_eq!(pn_hal_gl_has_word(c"a bb ccc".as_ptr(), c"bb".as_ptr()), 1);
            assert_eq!(pn_hal_gl_has_word(c"a bbb ccc".as_ptr(), c"bb".as_ptr()), 0);
            assert_eq!(pn_hal_gl_has_word(core::ptr::null(), c"bb".as_ptr()), 0);
        }
        assert_eq!(pn_hal_gl_egl_gen(), 0);
        assert_eq!(pn_hal_gl_egl_gen_bump(), 0);
        assert_eq!(pn_hal_gl_egl_gen(), 1);
        for fmt in 0..(MAX_COMPRESSED_SEEN as u32) {
            assert_eq!(pn_hal_gl_compressed_err_fresh(0x83f0 + fmt), 1);
            assert_eq!(pn_hal_gl_compressed_err_fresh(0x83f0 + fmt), 0);
        }
        assert_eq!(pn_hal_gl_compressed_err_fresh(0x9999), 0);
    }

    #[test]
    fn shares_binds_and_fbatts_lifecycle() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_all();
        let ahb = 0x1234usize as *mut c_void;
        let ctx1 = 0x100usize as *mut c_void;
        let ctx2 = 0x200usize as *mut c_void;
        let entry = PnHalGlShare {
            game: 7,
            ours: 77,
            ahb,
            img: 0x5678usize as *mut c_void,
            w: 1280,
            h: 720,
        };
        assert_eq!(pn_hal_gl_ours_of(7), 7);
        assert_eq!(pn_hal_gl_share_can_add(), 1);
        // SAFETY: valid local structs.
        unsafe {
            assert_eq!(pn_hal_gl_share_add(&entry), 1);
            assert_eq!(pn_hal_gl_share_add(&entry), 0);
            assert_eq!(pn_hal_gl_any_share(), 1);
            assert_eq!(pn_hal_gl_ours_of(7), 77);
            assert_eq!(pn_hal_gl_fba_set(ctx1, 1, 0x8ce0, 7, 0), 77);
            assert_eq!(pn_hal_gl_fba_set(ctx2, 2, 0x8ce0, 7, 1), 77);
            assert_eq!(pn_hal_gl_fba_set(ctx1, 3, 0x8ce0, 9, 0), 9);

            let mut atts = [PnHalGlFbAtt {
                ctx: core::ptr::null_mut(),
                fbo: 0,
                att: 0,
                tex: 0,
                level: 0,
            }; 4];
            assert_eq!(pn_hal_gl_fba_collect_tex(7, atts.as_mut_ptr(), 4), 2);
            let fbs = [2u32];
            pn_hal_gl_fba_forget_fbs(ctx2, fbs.as_ptr(), 1);
            assert_eq!(pn_hal_gl_fba_collect_tex(7, atts.as_mut_ptr(), 4), 1);
            pn_hal_gl_fba_forget_ctx(ctx1);
            assert_eq!(pn_hal_gl_fba_collect_tex(7, atts.as_mut_ptr(), 4), 0);

            assert_eq!(pn_hal_gl_bind_add(42, 7, Some(fake_acq)), 1);
            assert_eq!(vka_gl_any_bind.load(Acquire), 1);
            assert_eq!(pn_hal_gl_bind_get(42, Some(fake_acq)), ahb);
            assert_eq!(ACQ_CALLS.load(Relaxed), 2);
            pn_hal_gl_bind_release(42, Some(fake_rel));
            assert_eq!(REL_CALLS.load(Relaxed), 1);
            assert!(pn_hal_gl_bind_get(42, Some(fake_acq)).is_null());

            let mut taken = entry;
            taken.ours = 0;
            assert_eq!(pn_hal_gl_share_take(7, &mut taken), 1);
            assert_eq!(pn_hal_gl_any_share(), 0);
            assert_eq!(taken.ours, 77);
            assert_eq!(pn_hal_gl_ours_of(7), 7);
        }
    }

    #[test]
    fn nsync_pool_and_fwd_name_registry() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_all();
        let mut handles = [0u64; MAX_NSYNCS];
        for h in &mut handles {
            *h = pn_hal_gl_nsync_alloc(1234, 1);
            assert_ne!(*h, 0);
        }
        assert_eq!(pn_hal_gl_nsync_alloc(9999, 1), 0);
        let foreign = 0xdead_beefusize as *const c_void;
        let mut fence = 0u64;
        let mut used = 0;
        // SAFETY: valid output pointers.
        unsafe {
            assert_eq!(pn_hal_gl_nsync_lookup(foreign, &mut fence, &mut used), 0);
            assert_eq!(
                pn_hal_gl_nsync_lookup(handles[0] as *const c_void, &mut fence, &mut used),
                1
            );
            assert_eq!((fence, used), (1234, 1));
            assert_eq!(pn_hal_gl_nsync_free(foreign), 0);
            assert_eq!(pn_hal_gl_nsync_free(handles[0] as *const c_void), 1);
            assert_eq!(
                pn_hal_gl_nsync_lookup(handles[0] as *const c_void, &mut fence, &mut used),
                1
            );
            assert_eq!(used, 0);
            assert_ne!(pn_hal_gl_nsync_alloc(555, 0), 0);

            let too_long = [b'a'; MAX_FWD_NAME_LEN + 1];
            let mut too_long_c = too_long.to_vec();
            too_long_c.push(0);
            assert_eq!(pn_hal_gl_fwd_find(too_long_c.as_ptr().cast()), -2);
            assert_eq!(pn_hal_gl_fwd_add(too_long_c.as_ptr().cast()), -1);
            let i0 = pn_hal_gl_fwd_add(c"glGetStringi".as_ptr());
            let i1 = pn_hal_gl_fwd_add(c"glDrawElementsInstanced".as_ptr());
            assert_eq!((i0, i1), (0, 1));
            assert_eq!(pn_hal_gl_fwd_find(c"glGetStringi".as_ptr()), 0);
            assert_eq!(pn_hal_gl_fwd_add(c"glGetStringi".as_ptr()), 0);
            assert_eq!(pn_hal_gl_fwd_find(c"glMissing".as_ptr()), -1);
            assert_eq!(pn_hal_gl_fwd_count(), 2);
        }
    }

    #[test]
    fn egl_caps_and_pbuffer_cache_lifecycle() {
        let caps = decode_egl_caps(
            "EGL_KHR_surfaceless_context EGL_KHR_fence_sync EGL_ANDROID_get_native_client_buffer EGL_ANDROID_image_native_buffer EGL_KHR_image_base",
        );
        assert!(caps.surfaceless);
        assert!(caps.fence_sync);
        assert!(caps.native_buffer);

        let missing_img =
            decode_egl_caps("EGL_KHR_surfaceless_context EGL_ANDROID_image_native_buffer");
        assert!(missing_img.surfaceless);
        assert!(!missing_img.fence_sync);
        assert!(!missing_img.native_buffer);

        assert!(GlPbufferCache::needs_pbuffer(true, true, true));
        assert!(!GlPbufferCache::needs_pbuffer(false, true, true));
        assert!(!GlPbufferCache::needs_pbuffer(true, false, true));
        assert!(!GlPbufferCache::needs_pbuffer(true, true, false));

        let mut cache = GlPbufferCache::new();
        assert!(cache.needs_create(7));
        assert_eq!(cache.surface_for(7), None);
        assert_eq!(cache.record_created(7, 1, 0x1001), None);
        assert!(!cache.needs_create(7));
        assert_eq!(cache.surface_for(7), Some(0x1001));
        assert!(cache.needs_create(9));
        assert_eq!(cache.record_created(9, 1, 0x2002), Some(0x1001));
        assert_eq!(cache.surface_for(9), Some(0x2002));
        assert!(!cache.invalidate_if_stale(1));
        assert!(cache.invalidate_if_stale(2));
        assert_eq!(cache.surface_for(9), None);
        assert!(cache.needs_create(9));
    }

    #[test]
    fn share_ahb_is_linear_and_tex_validation_matches_nvn() {
        let desc = share_ahb_desc(1280, 720);
        assert_eq!(desc.width, 1280);
        assert_eq!(desc.height, 720);
        assert_eq!(desc.layers, 1);
        assert_eq!(desc.format, GL_AHB_FORMAT_R8G8B8A8_UNORM);
        assert_ne!(desc.usage & GL_AHB_USAGE_CPU_READ_RARELY, 0);
        assert_ne!(desc.usage & GL_AHB_USAGE_GPU_SAMPLED_IMAGE, 0);
        assert_ne!(desc.usage & GL_AHB_USAGE_GPU_COLOR_OUTPUT, 0);

        let ok = validate_shared_gl_tex(0, 640, 360, GL_INTERNAL_RGBA8, 3).unwrap();
        assert_eq!(ok.target, GL_NVN_TEXTURE_TARGET_2D);
        assert_eq!(ok.format, GL_NVN_FORMAT_RGBA8);
        assert_eq!((ok.width, ok.height, ok.depth, ok.levels), (640, 360, 1, 1));
        assert_eq!((ok.samples, ok.stride), (0, 0));
        assert!(ok.warn_multi_level);

        assert_eq!(
            validate_shared_gl_tex(0x501, 640, 360, GL_INTERNAL_RGBA8, 1),
            Err(GlTexDescError::Not2dWithStorage)
        );
        assert_eq!(
            validate_shared_gl_tex(0, 0, 360, GL_INTERNAL_RGBA8, 1),
            Err(GlTexDescError::Not2dWithStorage)
        );
        assert_eq!(
            validate_shared_gl_tex(0, 640, 360, 0x8051, 1),
            Err(GlTexDescError::UnsupportedFormat)
        );
    }

    #[test]
    fn sync_mapping_pending_error_proc_dispatch_and_fbo_partition() {
        assert_eq!(classify_client_wait(true, false), GL_SYNC_ALREADY_SIGNALED);
        assert_eq!(
            classify_client_wait(false, true),
            GL_SYNC_CONDITION_SATISFIED
        );
        assert_eq!(classify_client_wait(false, false), GL_SYNC_TIMEOUT_EXPIRED);
        assert_eq!(sync_wait_timeout(u64::MAX), GL_EGL_FOREVER_KHR);
        assert_eq!(sync_wait_timeout(42), 42);
        assert!(egl_sync_wait_ok(GL_EGL_CONDITION_SATISFIED_KHR));
        assert!(!egl_sync_wait_ok(0));

        let mut pend = GlPendErr::default();
        pend.record(0);
        assert_eq!(pend.take(), 0);
        pend.record(0x0500);
        pend.record(0x0502);
        assert_eq!(pend.take(), 0x0500);
        assert_eq!(pend.take(), 0);

        assert_eq!(copy_image_target_name(GL_TARGET_RENDERBUFFER, 5, 99), 5);
        assert_eq!(copy_image_target_name(0x0DE1, 5, 99), 99);

        assert_eq!(
            classify_gl_proc(true, true, true, false, -1, false),
            GlProcAction::Null
        );
        assert_eq!(
            classify_gl_proc(true, true, true, false, -1, true),
            GlProcAction::Wrapped
        );
        assert_eq!(
            classify_gl_proc(true, false, true, false, -1, false),
            GlProcAction::MissingWideWrapped
        );
        assert_eq!(
            classify_gl_proc(true, false, false, true, -1, true),
            GlProcAction::RefusedWide
        );
        assert_eq!(
            classify_gl_proc(true, false, false, false, -2, true),
            GlProcAction::NameTooLong
        );
        assert_eq!(
            classify_gl_proc(true, false, false, false, 12, true),
            GlProcAction::ExistingStub(12)
        );
        assert_eq!(
            classify_gl_proc(true, false, false, false, -1, true),
            GlProcAction::LookupAndForward
        );
        assert_eq!(
            classify_gl_proc(false, false, false, false, -1, true),
            GlProcAction::Null
        );

        let ctx1 = 0x10usize as *mut c_void;
        let ctx2 = 0x20usize as *mut c_void;
        let atts = [
            PnHalGlFbAtt {
                ctx: ctx1,
                fbo: 1,
                att: 0x8CE0,
                tex: 7,
                level: 0,
            },
            PnHalGlFbAtt {
                ctx: ctx2,
                fbo: 2,
                att: 0x8CE0,
                tex: 7,
                level: 0,
            },
        ];
        let (moved, foreign) = partition_fbo_attachments_for_ctx(&atts, ctx1);
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].fbo, 1);
        assert_eq!(foreign, 1);
    }
}
