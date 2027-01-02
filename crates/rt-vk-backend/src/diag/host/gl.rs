// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! EGL and OpenGL ES forwarding on Android AArch64, and the GL side of NVN's GL interop
//! (`crates/rt-nvn/src/host/textures.rs`, `crates/rt-nvn/src/host/syncs.rs`), retired from
//! `engine/gfx/vk_android/vka_gl.c`.
//!
//! Pure state tables, EGL attribute rewriting, and interop policies live in
//! `rt-gpu-hal::{glattr, gl_state}`. This module contains only the Android AArch64 ABI entry
//! stubs (`dm_bigstack_enter`), FPCR bracketing, `dlopen`/`dlsym` forwarding, `AHardwareBuffer`
//! allocation, and the `swhle` import table (`pn_gl_swhle`).

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
mod imp {
    use core::arch::{asm, global_asm};
    use core::cell::{Cell, RefCell};
    use core::ffi::{CStr, c_char, c_int, c_ulong, c_void};
    use core::ptr::{null, null_mut};
    use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering::*};
    use rt_gpu_hal::gl_state::{
        GL_SYNC_DONE, GlPbufferCache, GlPendErr, GlProcAction, PnHalGlFbAtt, PnHalGlShare,
        classify_client_wait, classify_gl_proc, copy_image_target_name, decode_egl_caps,
        egl_sync_wait_ok, partition_fbo_attachments_for_ctx, pn_hal_gl_any_share,
        pn_hal_gl_bind_add, pn_hal_gl_bind_get, pn_hal_gl_bind_release,
        pn_hal_gl_compressed_err_fresh, pn_hal_gl_egl_gen, pn_hal_gl_egl_gen_bump,
        pn_hal_gl_fba_collect_tex, pn_hal_gl_fba_forget_ctx, pn_hal_gl_fba_forget_fbs,
        pn_hal_gl_fba_set, pn_hal_gl_fwd_add, pn_hal_gl_fwd_find, pn_hal_gl_nsync_alloc,
        pn_hal_gl_nsync_free, pn_hal_gl_nsync_lookup, pn_hal_gl_ours_of, pn_hal_gl_share_add,
        pn_hal_gl_share_can_add, pn_hal_gl_share_find, pn_hal_gl_share_take, share_ahb_desc,
        sync_wait_timeout, validate_shared_gl_tex,
    };
    use rt_gpu_hal::glattr::{
        pn_hal_glattr_api, pn_hal_glattr_config_attrs, pn_hal_glattr_context_attrs,
        pn_hal_glattr_wide_is_refused, pn_hal_glattr_wide_is_wrapped,
    };
    use rt_ir::objects::PnNvnTexDesc;
    use std::sync::{Mutex, OnceLock};

    const EGL_FALSE: u32 = 0;
    const EGL_TRUE: i32 = 1;
    const EGL_NOT_INITIALIZED: i32 = 0x3001;
    const EGL_CONFIG_ID: i32 = 0x3028;
    const EGL_NONE: i32 = 0x3038;
    const EGL_VENDOR: i32 = 0x3053;
    const EGL_EXTENSIONS: i32 = 0x3055;
    const EGL_HEIGHT: i32 = 0x3056;
    const EGL_WIDTH: i32 = 0x3057;
    const EGL_IMAGE_PRESERVED_KHR: i32 = 0x30D2;
    const EGL_SYNC_FENCE_KHR: u32 = 0x30F9;
    const EGL_NATIVE_BUFFER_ANDROID: u32 = 0x3140;

    const GL_NO_ERROR: u32 = 0;
    const GL_TEXTURE_2D: u32 = 0x0DE1;
    const GL_TEXTURE_WIDTH: u32 = 0x1000;
    const GL_TEXTURE_HEIGHT: u32 = 0x1001;
    const GL_TEXTURE_INTERNAL_FORMAT: u32 = 0x1003;
    const GL_RENDERER: u32 = 0x1F01;
    const GL_VERSION: u32 = 0x1F02;
    const GL_LINEAR: i32 = 0x2601;
    const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
    const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
    const GL_TEXTURE_WRAP_S: u32 = 0x2802;
    const GL_TEXTURE_WRAP_T: u32 = 0x2803;
    const GL_TEXTURE_BINDING_2D: u32 = 0x8069;
    const GL_CLAMP_TO_EDGE: i32 = 0x812F;
    const GL_TEXTURE_IMMUTABLE_LEVELS: u32 = 0x82DF;
    const GL_DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
    const GL_READ_FRAMEBUFFER: u32 = 0x8CA8;
    const GL_DRAW_FRAMEBUFFER: u32 = 0x8CA9;
    const GL_READ_FRAMEBUFFER_BINDING: u32 = 0x8CAA;
    const GL_FRAMEBUFFER: u32 = 0x8D40;
    const GL_WAIT_FAILED: u32 = 0x911D;

    const GL_WAIT_SYNC_TIMEOUT_NS: u64 = 5_000_000_000;
    const NFWD: usize = 512;

    type EglProc = *mut c_void;
    type EglDisplay = *mut c_void;
    type EglConfig = *mut c_void;
    type EglContext = *mut c_void;
    type EglSurface = *mut c_void;
    type EglImage = *mut c_void;
    type EglSync = *mut c_void;
    type GlSync = *mut c_void;
    type GlEnum = u32;
    type GlBitfield = u32;
    type GlUint = u32;
    type GlInt = i32;
    type GlSizei = i32;
    type GlFloat = f32;
    type GlChar = c_char;
    type GlSizeiPtr = isize;
    type GlIntPtr = isize;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct HleEntry {
        name: *const c_char,
        function: *const c_void,
    }

    // SAFETY: entries contain static string literals and immutable code addresses.
    unsafe impl Sync for HleEntry {}

    #[repr(C)]
    struct AHardwareBufferDesc {
        width: u32,
        height: u32,
        layers: u32,
        format: u32,
        usage: u64,
        stride: u32,
        rfu0: u32,
        rfu1: u64,
    }

    const _: () = assert!(core::mem::size_of::<AHardwareBufferDesc>() == 40);

    unsafe extern "C" {
        fn AHardwareBuffer_allocate(
            desc: *const AHardwareBufferDesc,
            out: *mut *mut c_void,
        ) -> c_int;
        fn AHardwareBuffer_acquire(buf: *mut c_void);
        fn AHardwareBuffer_release(buf: *mut c_void);
        fn plat_table(name: *const c_char, size: *mut c_ulong) -> *const c_void;
        fn gpb_wait_acq(fence: u64, timeout_ns: u64) -> c_int;
        fn vka_fp_guest() -> c_int;
        fn vka_gl_ahb_on() -> c_int;
        static vka_gl_fwd_stubs: u8;
    }

    macro_rules! glog {
        ($($arg:tt)*) => {
            rt_config::log::log(format_args!("[gl] {}", format_args!($($arg)*)))
        };
    }

    macro_rules! gred {
        ($($arg:tt)*) => {{
            static ONCE: AtomicBool = AtomicBool::new(false);
            if !ONCE.swap(true, AcqRel) {
                rt_config::log::log(format_args!("[RED] [gl] {}", format_args!($($arg)*)));
            }
        }};
    }

    // ---------- Floating-point environment (matches vka_fpenv.h) ----------
    #[inline]
    fn fpcr_get() -> u64 {
        let v: u64;
        // SAFETY: reading FPCR has no memory side effects.
        unsafe { asm!("mrs {v}, fpcr", v = out(reg) v, options(nomem, nostack, preserves_flags)) };
        v
    }

    #[inline]
    fn fpcr_set(v: u64) {
        // SAFETY: writing FPCR updates only this thread's floating-point control register.
        unsafe { asm!("msr fpcr, {v}", v = in(reg) v, options(nomem, nostack, preserves_flags)) };
    }

    #[inline]
    fn fp_enter() -> u64 {
        // SAFETY: plain config flag query.
        let guest = unsafe { vka_fp_guest() } != 0;
        let was = fpcr_get();
        if !guest && was != 0 {
            fpcr_set(0);
        }
        was
    }

    #[inline]
    fn fp_leave(was: u64) {
        if fpcr_get() != was {
            fpcr_set(was);
        }
    }

    struct FpGuard(u64);
    impl FpGuard {
        #[inline]
        fn enter() -> Self {
            Self(fp_enter())
        }
    }
    impl Drop for FpGuard {
        #[inline]
        fn drop(&mut self) {
            fp_leave(self.0);
        }
    }

    // ---------- System EGL / OpenGL ES library loading ----------
    struct LibHandles {
        egl: usize,
        gles: usize,
        egl_get_proc: usize,
    }

    static LIBS: OnceLock<LibHandles> = OnceLock::new();

    fn libs() -> &'static LibHandles {
        LIBS.get_or_init(|| {
            let flags = libc::RTLD_NOW | libc::RTLD_LOCAL;
            // SAFETY: static NUL-terminated library names.
            let egl = unsafe { libc::dlopen(c"libEGL.so".as_ptr(), flags) };
            // SAFETY: static NUL-terminated library name (`libGLESv3.so` aliases `libGLESv2.so`).
            let gles = unsafe { libc::dlopen(c"libGLESv2.so".as_ptr(), flags) };
            if egl.is_null() || gles.is_null() {
                // SAFETY: `dlerror` returns null or a C string describing the loader error.
                let err = unsafe {
                    let p = libc::dlerror();
                    if p.is_null() {
                        "?"
                    } else {
                        CStr::from_ptr(p).to_str().unwrap_or("?")
                    }
                };
                rt_config::log::log(format_args!(
                    "[RED] [gl] the system's EGL / OpenGL ES libraries did not open ({err}): the game's GL calls do nothing"
                ));
            }
            let egl_get_proc = if egl.is_null() {
                0
            } else {
                // SAFETY: valid handle returned by `dlopen`.
                unsafe { libc::dlsym(egl, c"eglGetProcAddress".as_ptr()) as usize }
            };
            LibHandles {
                egl: egl as usize,
                gles: gles as usize,
                egl_get_proc,
            }
        })
    }

    fn sym_cstr(name: &CStr) -> *mut c_void {
        let h = libs();
        if h.egl != 0 {
            // SAFETY: valid dlopen handle and NUL-terminated symbol name.
            let f = unsafe { libc::dlsym(h.egl as *mut c_void, name.as_ptr()) };
            if !f.is_null() {
                return f;
            }
        }
        if h.gles != 0 {
            // SAFETY: valid dlopen handle and NUL-terminated symbol name.
            let f = unsafe { libc::dlsym(h.gles as *mut c_void, name.as_ptr()) };
            if !f.is_null() {
                return f;
            }
        }
        if h.egl_get_proc != 0 {
            // SAFETY: `eglGetProcAddress` has signature `extern "C" fn(*const c_char) -> *mut c_void`.
            let gpa: unsafe extern "C" fn(*const c_char) -> *mut c_void =
                unsafe { core::mem::transmute(h.egl_get_proc) };
            // SAFETY: valid NUL-terminated symbol name.
            return unsafe { gpa(name.as_ptr()) };
        }
        null_mut()
    }

    fn sym_ptr(name: *const c_char) -> *mut c_void {
        if name.is_null() {
            return null_mut();
        }
        // SAFETY: caller provides a valid NUL-terminated C string.
        sym_cstr(unsafe { CStr::from_ptr(name) })
    }

    fn cached_sym(slot: &AtomicPtr<c_void>, name: &CStr) -> *mut c_void {
        let p = slot.load(Acquire);
        if !p.is_null() {
            return p;
        }
        let resolved = sym_cstr(name);
        if !resolved.is_null() {
            slot.store(resolved, Release);
        }
        resolved
    }

    // ---------- Shared process-wide state ----------
    struct GlHostState {
        asked: u32,
        wrapped: u32,
        plain: u32,
        missing: u32,
    }

    impl GlHostState {
        const fn new() -> Self {
            Self {
                asked: 0,
                wrapped: 0,
                plain: 0,
                missing: 0,
            }
        }
    }

    static GL_MU: Mutex<GlHostState> = Mutex::new(GlHostState::new());
    static G_DPY: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
    static G_FENCE_SYNC: AtomicBool = AtomicBool::new(false);
    static G_NATIVE_BUFFER: AtomicBool = AtomicBool::new(false);

    thread_local! {
        static PEND_ERR: Cell<GlPendErr> = const { Cell::new(GlPendErr(0)) };
        static PBUFFER: RefCell<GlPbufferCache> = const { RefCell::new(GlPbufferCache::new()) };
    }

    fn lock_gl() -> std::sync::MutexGuard<'static, GlHostState> {
        GL_MU.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn record_pend_err(err: u32) {
        PEND_ERR.with(|c| {
            let mut st = c.get();
            st.record(err);
            c.set(st);
        });
    }

    fn take_pend_err() -> u32 {
        PEND_ERR.with(|c| {
            let mut st = c.get();
            let err = st.take();
            c.set(st);
            err
        })
    }

    fn egl_get_error_raw() -> i32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglGetError");
        if p.is_null() {
            return EGL_NOT_INITIALIZED;
        }
        // SAFETY: resolved `eglGetError` pointer.
        let f: unsafe extern "C" fn() -> i32 = unsafe { core::mem::transmute(p) };
        unsafe { f() }
    }

    unsafe extern "C" fn ahb_acq(p: *mut c_void) {
        // SAFETY: opaque AHardwareBuffer pointer from `share_make`.
        unsafe { AHardwareBuffer_acquire(p) };
    }

    unsafe extern "C" fn ahb_rel(p: *mut c_void) {
        // SAFETY: opaque AHardwareBuffer pointer from `share_make`.
        unsafe { AHardwareBuffer_release(p) };
    }

    fn cstr_lossy(p: *const c_char) -> String {
        if p.is_null() {
            return "?".to_owned();
        }
        // SAFETY: pointer returned by EGL/GL query functions.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    // ---------- Big-stack AArch64 entry stubs ----------
    macro_rules! glstub {
        ($stub:ident, $target:ident) => {
            global_asm!(
                ".text",
                ".p2align 2",
                concat!(".globl ", stringify!($stub)),
                concat!(".hidden ", stringify!($stub)),
                concat!(stringify!($stub), ":"),
                "    adrp x16, {target}",
                "    add x16, x16, :lo12:{target}",
                "    b dm_bigstack_enter",
                target = sym $target,
            );
            unsafe extern "C" {
                static $stub: u8;
            }
        };
    }

    macro_rules! widestub {
        ($stub:ident, $target:ident) => {
            global_asm!(
                ".text",
                ".p2align 2",
                concat!(".globl ", stringify!($stub)),
                concat!(".hidden ", stringify!($stub)),
                concat!(stringify!($stub), ":"),
                "    sub sp, sp, #32",
                "    stp x29, x30, [sp, #16]",
                "    add x29, sp, #16",
                "    add x9, sp, #32",
                "    stp x9, xzr, [sp]",
                "    adrp x16, {target}",
                "    add x16, x16, :lo12:{target}",
                "    bl dm_bigstack_enter",
                "    ldp x29, x30, [sp, #16]",
                "    add sp, sp, #32",
                "    ret",
                target = sym $target,
            );
            unsafe extern "C" {
                static $stub: u8;
            }
        };
    }

    macro_rules! hook_stub {
        ($stub:ident, $target:ident) => {
            glstub!($stub, $target);
        };
    }

    macro_rules! fwd {
        ($name:ident, $stub:ident, $ret:ty, $default:expr, ($($arg:ident: $ty:ty),* $(,)?)) => {
            #[allow(non_snake_case, clippy::too_many_arguments)]
            unsafe extern "C" fn $name($($arg: $ty),*) -> $ret {
                static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
                const NAME: &CStr = match CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()) {
                    Ok(s) => s,
                    Err(_) => panic!("invalid GL symbol name"),
                };
                let p = cached_sym(&CACHED, NAME);
                if p.is_null() {
                    gred!("{}: not in the system's OpenGL ES", stringify!($name));
                    return $default;
                }
                let _fp = FpGuard::enter();
                // SAFETY: resolved OpenGL ES symbol matching its Khronos C prototype.
                let f: unsafe extern "C" fn($($ty),*) -> $ret = unsafe { core::mem::transmute(p) };
                unsafe { f($($arg),*) }
            }
            glstub!($stub, $name);
        };
    }

    macro_rules! fwdv {
        ($name:ident, $stub:ident, ($($arg:ident: $ty:ty),* $(,)?)) => {
            #[allow(non_snake_case, clippy::too_many_arguments)]
            unsafe extern "C" fn $name($($arg: $ty),*) {
                static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
                const NAME: &CStr = match CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()) {
                    Ok(s) => s,
                    Err(_) => panic!("invalid GL symbol name"),
                };
                let p = cached_sym(&CACHED, NAME);
                if p.is_null() {
                    gred!("{}: not in the system's OpenGL ES", stringify!($name));
                    return;
                }
                let _fp = FpGuard::enter();
                // SAFETY: resolved OpenGL ES symbol matching its Khronos C prototype.
                let f: unsafe extern "C" fn($($ty),*) = unsafe { core::mem::transmute(p) };
                unsafe { f($($arg),*) };
            }
            glstub!($stub, $name);
        };
    }

    macro_rules! wide_texsub3d {
        ($name:ident, $stub:ident, $last_ty:ty) => {
            #[allow(non_snake_case, clippy::too_many_arguments)]
            unsafe extern "C" fn $name(
                t: GlEnum,
                l: GlInt,
                x: GlInt,
                y: GlInt,
                z: GlInt,
                w: GlSizei,
                h: GlSizei,
                d: GlSizei,
                sa: *const u64,
            ) {
                static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
                const NAME: &CStr =
                    match CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()) {
                        Ok(s) => s,
                        Err(_) => panic!("invalid GL symbol name"),
                    };
                let p = cached_sym(&CACHED, NAME);
                if p.is_null() {
                    gred!("{}: not in the system's OpenGL ES", stringify!($name));
                    return;
                }
                // SAFETY: `WIDESTUB` passes the caller's stack-passed argument slots.
                let (format, last, data) = unsafe {
                    (
                        sa.add(0).read() as GlEnum,
                        sa.add(1).read() as $last_ty,
                        sa.add(2).read() as usize as *const c_void,
                    )
                };
                let _fp = FpGuard::enter();
                let f: unsafe extern "C" fn(
                    GlEnum,
                    GlInt,
                    GlInt,
                    GlInt,
                    GlInt,
                    GlSizei,
                    GlSizei,
                    GlSizei,
                    GlEnum,
                    $last_ty,
                    *const c_void,
                ) = unsafe { core::mem::transmute(p) };
                unsafe { f(t, l, x, y, z, w, h, d, format, last, data) };
            }
            widestub!($stub, $name);
        };
    }

    macro_rules! wide_copyimage {
        ($name:ident, $stub:ident) => {
            #[allow(non_snake_case, clippy::too_many_arguments)]
            unsafe extern "C" fn $name(
                sn: GlUint,
                st: GlEnum,
                sl: GlInt,
                sx: GlInt,
                sy: GlInt,
                sz: GlInt,
                dn: GlUint,
                dt: GlEnum,
                sa: *const u64,
            ) {
                static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
                const NAME: &CStr =
                    match CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()) {
                        Ok(s) => s,
                        Err(_) => panic!("invalid GL symbol name"),
                    };
                let p = cached_sym(&CACHED, NAME);
                if p.is_null() {
                    gred!("{}: not in the system's OpenGL ES", stringify!($name));
                    return;
                }
                let src = copy_image_target_name(st, sn, pn_hal_gl_ours_of(sn));
                let dst = copy_image_target_name(dt, dn, pn_hal_gl_ours_of(dn));
                // SAFETY: `WIDESTUB` passes the caller's stack-passed argument slots.
                let (dl, dx, dy, dz, sw, sh, sd) = unsafe {
                    (
                        sa.add(0).read() as GlInt,
                        sa.add(1).read() as GlInt,
                        sa.add(2).read() as GlInt,
                        sa.add(3).read() as GlInt,
                        sa.add(4).read() as GlSizei,
                        sa.add(5).read() as GlSizei,
                        sa.add(6).read() as GlSizei,
                    )
                };
                let _fp = FpGuard::enter();
                let f: CopyImageSubDataFn = unsafe { core::mem::transmute(p) };
                unsafe { f(src, st, sl, sx, sy, sz, dst, dt, dl, dx, dy, dz, sw, sh, sd) };
            }
            widestub!($stub, $name);
        };
    }

    type CopyImageSubDataFn = unsafe extern "C" fn(
        GlUint,
        GlEnum,
        GlInt,
        GlInt,
        GlInt,
        GlInt,
        GlUint,
        GlEnum,
        GlInt,
        GlInt,
        GlInt,
        GlInt,
        GlSizei,
        GlSizei,
        GlSizei,
    );
    type CreateImageFn =
        unsafe extern "C" fn(EglDisplay, EglContext, GlEnum, *mut c_void, *const i32) -> EglImage;

    // ---------- Shared GL/EGL dispatch table ----------
    struct GlFns {
        get_integerv: Option<unsafe extern "C" fn(GlEnum, *mut GlInt)>,
        bind_texture: Option<unsafe extern "C" fn(GlEnum, GlUint)>,
        get_tex_level_iv: Option<unsafe extern "C" fn(GlEnum, GlInt, GlEnum, *mut GlInt)>,
        get_tex_param_iv: Option<unsafe extern "C" fn(GlEnum, GlEnum, *mut GlInt)>,
        tex_param_i: Option<unsafe extern "C" fn(GlEnum, GlEnum, GlInt)>,
        gen_textures: Option<unsafe extern "C" fn(GlSizei, *mut GlUint)>,
        delete_textures: Option<unsafe extern "C" fn(GlSizei, *const GlUint)>,
        copy_image_sub_data: Option<CopyImageSubDataFn>,
        bind_framebuffer: Option<unsafe extern "C" fn(GlEnum, GlUint)>,
        framebuffer_tex_2d: Option<unsafe extern "C" fn(GlEnum, GlEnum, GlEnum, GlUint, GlInt)>,
        get_error: Option<unsafe extern "C" fn() -> GlEnum>,
        flush: Option<unsafe extern "C" fn()>,
        finish: Option<unsafe extern "C" fn()>,
        image_tex_storage: Option<unsafe extern "C" fn(GlEnum, EglImage, *const GlInt)>,
        image_texture_2d: Option<unsafe extern "C" fn(GlEnum, EglImage)>,
        native_client_buffer: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
        create_image: Option<CreateImageFn>,
        destroy_image: Option<unsafe extern "C" fn(EglDisplay, EglImage) -> u32>,
        create_sync: Option<unsafe extern "C" fn(EglDisplay, GlEnum, *const i32) -> EglSync>,
        client_wait_sync: Option<unsafe extern "C" fn(EglDisplay, EglSync, i32, u64) -> i32>,
        destroy_sync: Option<unsafe extern "C" fn(EglDisplay, EglSync) -> u32>,
        current_context: Option<unsafe extern "C" fn() -> EglContext>,
    }

    static G: OnceLock<GlFns> = OnceLock::new();

    macro_rules! load_opt {
        ($name:literal) => {{
            let p = sym_cstr($name);
            if p.is_null() {
                None
            } else {
                // SAFETY: resolved EGL/GL entry point matching the field's prototype.
                Some(unsafe { core::mem::transmute(p) })
            }
        }};
    }

    fn gl_fns() -> &'static GlFns {
        G.get_or_init(|| GlFns {
            get_integerv: load_opt!(c"glGetIntegerv"),
            bind_texture: load_opt!(c"glBindTexture"),
            get_tex_level_iv: load_opt!(c"glGetTexLevelParameteriv"),
            get_tex_param_iv: load_opt!(c"glGetTexParameteriv"),
            tex_param_i: load_opt!(c"glTexParameteri"),
            gen_textures: load_opt!(c"glGenTextures"),
            delete_textures: load_opt!(c"glDeleteTextures"),
            copy_image_sub_data: load_opt!(c"glCopyImageSubData"),
            bind_framebuffer: load_opt!(c"glBindFramebuffer"),
            framebuffer_tex_2d: load_opt!(c"glFramebufferTexture2D"),
            get_error: load_opt!(c"glGetError"),
            flush: load_opt!(c"glFlush"),
            finish: load_opt!(c"glFinish"),
            image_tex_storage: load_opt!(c"glEGLImageTargetTexStorageEXT"),
            image_texture_2d: load_opt!(c"glEGLImageTargetTexture2DOES"),
            native_client_buffer: load_opt!(c"eglGetNativeClientBufferANDROID"),
            create_image: load_opt!(c"eglCreateImageKHR"),
            destroy_image: load_opt!(c"eglDestroyImageKHR"),
            create_sync: load_opt!(c"eglCreateSyncKHR"),
            client_wait_sync: load_opt!(c"eglClientWaitSyncKHR"),
            destroy_sync: load_opt!(c"eglDestroySyncKHR"),
            current_context: load_opt!(c"eglGetCurrentContext"),
        })
    }

    // ---------- EGL hooks ----------
    unsafe extern "C" fn eglGetDisplay(_native: *mut c_void) -> EglDisplay {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglGetDisplay");
        if p.is_null() {
            return null_mut();
        }
        let f: unsafe extern "C" fn(*mut c_void) -> EglDisplay = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        let dpy = unsafe { f(null_mut()) };
        G_DPY.store(dpy, Release);
        dpy
    }
    hook_stub!(h_eglGetDisplay_bs, eglGetDisplay);

    unsafe extern "C" fn eglInitialize(d: EglDisplay, major: *mut i32, minor: *mut i32) -> u32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        static CACHED_QS: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglInitialize");
        if p.is_null() {
            return EGL_FALSE;
        }
        let f: unsafe extern "C" fn(EglDisplay, *mut i32, *mut i32) -> u32 =
            unsafe { core::mem::transmute(p) };
        let (mut ma, mut mi) = (0i32, 0i32);
        let ok = {
            let _fp = FpGuard::enter();
            let ok = unsafe { f(d, &mut ma, &mut mi) };
            if ok != 0 {
                let qp = cached_sym(&CACHED_QS, c"eglQueryString");
                let ext = if qp.is_null() {
                    String::new()
                } else {
                    let qs: unsafe extern "C" fn(EglDisplay, i32) -> *const c_char =
                        unsafe { core::mem::transmute(qp) };
                    cstr_lossy(unsafe { qs(d, EGL_EXTENSIONS) })
                };
                let caps = decode_egl_caps(&ext);
                G_FENCE_SYNC.store(caps.fence_sync, Release);
                G_NATIVE_BUFFER.store(caps.native_buffer, Release);
                let vendor = if qp.is_null() {
                    "?".to_owned()
                } else {
                    let qs: unsafe extern "C" fn(EglDisplay, i32) -> *const c_char =
                        unsafe { core::mem::transmute(qp) };
                    cstr_lossy(unsafe { qs(d, EGL_VENDOR) })
                };
                glog!(
                    "EGL {ma}.{mi} of the system ({vendor}): the game's OpenGL is forwarded to OpenGL ES; surfaceless contexts {}, fence syncs {}, AHardwareBuffer images {}",
                    u8::from(caps.surfaceless),
                    u8::from(caps.fence_sync),
                    u8::from(caps.native_buffer)
                );
            }
            ok
        };
        if !major.is_null() {
            unsafe { major.write(ma) };
        }
        if !minor.is_null() {
            unsafe { minor.write(mi) };
        }
        ok
    }
    hook_stub!(h_eglInitialize_bs, eglInitialize);

    unsafe extern "C" fn eglTerminate(d: EglDisplay) -> u32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglTerminate");
        if p.is_null() {
            return EGL_FALSE;
        }
        let f: unsafe extern "C" fn(EglDisplay) -> u32 = unsafe { core::mem::transmute(p) };
        let ok = {
            let _fp = FpGuard::enter();
            unsafe { f(d) }
        };
        if ok != 0 {
            pn_hal_gl_egl_gen_bump();
        }
        ok
    }
    hook_stub!(h_eglTerminate_bs, eglTerminate);

    unsafe extern "C" fn eglReleaseThread() -> u32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglReleaseThread");
        if p.is_null() {
            return EGL_FALSE;
        }
        let f: unsafe extern "C" fn() -> u32 = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f() }
    }
    hook_stub!(h_eglReleaseThread_bs, eglReleaseThread);

    unsafe extern "C" fn eglGetError() -> i32 {
        egl_get_error_raw()
    }
    hook_stub!(h_eglGetError_bs, eglGetError);

    unsafe extern "C" fn eglBindAPI(api: u32) -> u32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglBindAPI");
        if p.is_null() {
            return EGL_FALSE;
        }
        let f: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f(pn_hal_glattr_api(api)) }
    }
    hook_stub!(h_eglBindAPI_bs, eglBindAPI);

    unsafe extern "C" fn eglChooseConfig(
        d: EglDisplay,
        attr: *const i32,
        cfg: *mut EglConfig,
        n: i32,
        num: *mut i32,
    ) -> u32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglChooseConfig");
        if p.is_null() {
            return EGL_FALSE;
        }
        let mut buf = [0i32; 64];
        let k = unsafe { pn_hal_glattr_config_attrs(attr, buf.as_mut_ptr(), 64) };
        let f: unsafe extern "C" fn(EglDisplay, *const i32, *mut EglConfig, i32, *mut i32) -> u32 =
            unsafe { core::mem::transmute(p) };
        let ok = {
            let _fp = FpGuard::enter();
            unsafe { f(d, buf.as_ptr(), cfg, n, num) }
        };
        if ok == 0 || (!num.is_null() && unsafe { num.read() } == 0) {
            gred!(
                "eglChooseConfig: the system has no configuration for the game's attributes ({k} of them)"
            );
        }
        ok
    }
    hook_stub!(h_eglChooseConfig_bs, eglChooseConfig);

    unsafe extern "C" fn eglCreateContext(
        d: EglDisplay,
        cfg: EglConfig,
        share: EglContext,
        attr: *const i32,
    ) -> EglContext {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglCreateContext");
        if p.is_null() {
            return null_mut();
        }
        let mut buf = [0i32; 64];
        unsafe { pn_hal_glattr_context_attrs(attr, buf.as_mut_ptr(), 64) };
        let f: unsafe extern "C" fn(EglDisplay, EglConfig, EglContext, *const i32) -> EglContext =
            unsafe { core::mem::transmute(p) };
        let ctx = {
            let _fp = FpGuard::enter();
            unsafe { f(d, cfg, share, buf.as_ptr()) }
        };
        if ctx.is_null() {
            gred!("eglCreateContext failed ({:#x})", egl_get_error_raw());
        }
        ctx
    }
    hook_stub!(h_eglCreateContext_bs, eglCreateContext);

    unsafe extern "C" fn eglDestroyContext(d: EglDisplay, c: EglContext) -> u32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"eglDestroyContext");
        if p.is_null() {
            return EGL_FALSE;
        }
        let f: unsafe extern "C" fn(EglDisplay, EglContext) -> u32 =
            unsafe { core::mem::transmute(p) };
        let ok = {
            let _fp = FpGuard::enter();
            unsafe { f(d, c) }
        };
        if ok != 0 {
            pn_hal_gl_fba_forget_ctx(c);
        }
        ok
    }
    hook_stub!(h_eglDestroyContext_bs, eglDestroyContext);

    unsafe extern "C" fn eglMakeCurrent(
        d: EglDisplay,
        mut dr: EglSurface,
        mut rd: EglSurface,
        c: EglContext,
    ) -> u32 {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        static TOLD: AtomicBool = AtomicBool::new(false);
        let p = cached_sym(&CACHED, c"eglMakeCurrent");
        if p.is_null() {
            return EGL_FALSE;
        }
        let f: unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> u32 =
            unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        if GlPbufferCache::needs_pbuffer(!c.is_null(), dr.is_null(), rd.is_null()) {
            PBUFFER.with(|cell| {
                let mut cache = cell.borrow_mut();
                cache.invalidate_if_stale(pn_hal_gl_egl_gen());
                let qc_p = sym_cstr(c"eglQueryContext");
                let choose_p = sym_cstr(c"eglChooseConfig");
                let mk_p = sym_cstr(c"eglCreatePbufferSurface");
                let mut id = -1i32;
                let mut n = 0i32;
                let mut cfg: EglConfig = null_mut();
                if !qc_p.is_null() && !choose_p.is_null() && !mk_p.is_null() {
                    let qc: unsafe extern "C" fn(EglDisplay, EglContext, i32, *mut i32) -> u32 =
                        unsafe { core::mem::transmute(qc_p) };
                    let choose: unsafe extern "C" fn(
                        EglDisplay, *const i32, *mut EglConfig, i32, *mut i32,
                    ) -> u32 = unsafe { core::mem::transmute(choose_p) };
                    let mk: unsafe extern "C" fn(EglDisplay, EglConfig, *const i32) -> EglSurface =
                        unsafe { core::mem::transmute(mk_p) };
                    if unsafe { qc(d, c, EGL_CONFIG_ID, &mut id) } != 0 && cache.needs_create(id) {
                        let q = [EGL_CONFIG_ID, id, EGL_NONE];
                        let one = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];
                        let generation = pn_hal_gl_egl_gen();
                        let s = if unsafe { choose(d, q.as_ptr(), &mut cfg, 1, &mut n) } != 0
                            && n != 0
                        {
                            unsafe { mk(d, cfg, one.as_ptr()) }
                        } else {
                            null_mut()
                        };
                        if !s.is_null() {
                            if let Some(old) = cache.record_created(id, generation, s as usize) {
                                let ds_p = sym_cstr(c"eglDestroySurface");
                                if !ds_p.is_null() {
                                    let ds: unsafe extern "C" fn(EglDisplay, EglSurface) -> u32 =
                                        unsafe { core::mem::transmute(ds_p) };
                                    unsafe { ds(d, old as EglSurface) };
                                }
                            }
                        } else {
                            gred!(
                                "no 1x1 pbuffer for configuration {id} ({:#x}): the context is made current without a surface",
                                egl_get_error_raw()
                            );
                        }
                    }
                }
                if let Some(pb) = cache.surface_for(id) {
                    dr = pb as EglSurface;
                    rd = pb as EglSurface;
                }
            });
        }
        let ok = unsafe { f(d, dr, rd, c) };
        if ok != 0 && !c.is_null() {
            let gs_p = sym_cstr(c"glGetString");
            if !gs_p.is_null() && !TOLD.swap(true, AcqRel) {
                let gs: unsafe extern "C" fn(GlEnum) -> *const c_char =
                    unsafe { core::mem::transmute(gs_p) };
                glog!(
                    "context current: {}, {} (a 1x1 pbuffer stands for the game's missing surface)",
                    cstr_lossy(unsafe { gs(GL_VERSION) }),
                    cstr_lossy(unsafe { gs(GL_RENDERER) })
                );
            }
        }
        ok
    }
    hook_stub!(h_eglMakeCurrent_bs, eglMakeCurrent);

    // ---------- Shared image and NVN interop ----------
    fn share_free(s: &PnHalGlShare) {
        let g = gl_fns();
        if s.ours != 0 {
            if let Some(f) = g.delete_textures {
                unsafe { f(1, &s.ours) };
            }
        }
        if !s.img.is_null() {
            if let Some(f) = g.destroy_image {
                unsafe { f(G_DPY.load(Acquire), s.img) };
            }
        }
        if !s.ahb.is_null() {
            unsafe { AHardwareBuffer_release(s.ahb) };
        }
    }

    fn share_make(game: GlUint, w: u32, h: u32) -> Option<PnHalGlShare> {
        if pn_hal_gl_share_can_add() == 0 {
            gred!("too many GL textures shared with NVN at once: not shared");
            return None;
        }
        let g = gl_fns();
        let (Some(native_client_buf), Some(create_image)) =
            (g.native_client_buffer, g.create_image)
        else {
            gred!(
                "the system's EGL cannot make an image of an AHardwareBuffer: GL texture {game} is not shared with NVN (its NVN texture stays empty)"
            );
            return None;
        };
        if !G_NATIVE_BUFFER.load(Acquire)
            || (g.image_tex_storage.is_none() && g.image_texture_2d.is_none())
        {
            gred!(
                "the system's EGL cannot make an image of an AHardwareBuffer: GL texture {game} is not shared with NVN (its NVN texture stays empty)"
            );
            return None;
        }
        let desc = share_ahb_desc(w, h);
        let ad = AHardwareBufferDesc {
            width: desc.width,
            height: desc.height,
            layers: desc.layers,
            format: desc.format,
            usage: desc.usage,
            stride: 0,
            rfu0: 0,
            rfu1: 0,
        };
        let mut s = PnHalGlShare {
            game,
            ours: 0,
            ahb: null_mut(),
            img: null_mut(),
            w,
            h,
        };
        let e = unsafe { AHardwareBuffer_allocate(&ad, &mut s.ahb) };
        if e != 0 || s.ahb.is_null() {
            gred!(
                "AHardwareBuffer_allocate {w}x{h} RGBA8: {e}: GL texture {game} is not shared with NVN"
            );
            return None;
        }
        let dpy = G_DPY.load(Acquire);
        let ia = [EGL_IMAGE_PRESERVED_KHR, EGL_TRUE, EGL_NONE];
        let cbuf = unsafe { native_client_buf(s.ahb) };
        s.img = unsafe {
            create_image(
                dpy,
                null_mut(),
                EGL_NATIVE_BUFFER_ANDROID,
                cbuf,
                ia.as_ptr(),
            )
        };
        if s.img.is_null() {
            gred!(
                "eglCreateImageKHR of an AHardwareBuffer failed ({:#x}): GL texture {game} is not shared with NVN",
                egl_get_error_raw()
            );
            unsafe { AHardwareBuffer_release(s.ahb) };
            return None;
        }
        let (mut was, mut minf, mut magf, mut ws, mut wt) = (
            0i32,
            GL_LINEAR,
            GL_LINEAR,
            GL_CLAMP_TO_EDGE,
            GL_CLAMP_TO_EDGE,
        );
        if let Some(f) = g.get_integerv {
            unsafe { f(GL_TEXTURE_BINDING_2D, &mut was) };
        }
        if let Some(f) = g.bind_texture {
            unsafe { f(GL_TEXTURE_2D, game) };
        }
        if let Some(f) = g.get_tex_param_iv {
            unsafe {
                f(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, &mut minf);
                f(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, &mut magf);
                f(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, &mut ws);
                f(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, &mut wt);
            }
        }
        if let Some(f) = g.gen_textures {
            unsafe { f(1, &mut s.ours) };
        }
        if let Some(f) = g.bind_texture {
            unsafe { f(GL_TEXTURE_2D, s.ours) };
        }
        if let Some(f) = g.image_tex_storage {
            unsafe { f(GL_TEXTURE_2D, s.img, null()) };
        } else if let Some(f) = g.image_texture_2d {
            unsafe { f(GL_TEXTURE_2D, s.img) };
        }
        if let Some(f) = g.tex_param_i {
            unsafe {
                f(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, minf);
                f(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, magf);
                f(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, ws);
                f(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, wt);
            }
        }
        if let Some(f) = g.bind_texture {
            unsafe { f(GL_TEXTURE_2D, was as GlUint) };
        }
        let err = g.get_error.map_or(GL_NO_ERROR, |f| unsafe { f() });
        if err != GL_NO_ERROR {
            gred!(
                "the GL texture over the AHardwareBuffer: GL error {err:#x}: GL texture {game} is not shared with NVN"
            );
            share_free(&s);
            return None;
        }
        if let Some(f) = g.copy_image_sub_data {
            unsafe {
                f(
                    game,
                    GL_TEXTURE_2D,
                    0,
                    0,
                    0,
                    0,
                    s.ours,
                    GL_TEXTURE_2D,
                    0,
                    0,
                    0,
                    0,
                    w as GlSizei,
                    h as GlSizei,
                    1,
                );
            }
        }
        let ctx = g.current_context.map_or(null_mut(), |f| unsafe { f() });
        let (mut dfb, mut rfb) = (0i32, 0i32);
        if let Some(f) = g.get_integerv {
            unsafe {
                f(GL_DRAW_FRAMEBUFFER_BINDING, &mut dfb);
                f(GL_READ_FRAMEBUFFER_BINDING, &mut rfb);
            }
        }
        let mut atts = [PnHalGlFbAtt {
            ctx: null_mut(),
            fbo: 0,
            att: 0,
            tex: 0,
            level: 0,
        }; 64];
        let na = unsafe { pn_hal_gl_fba_collect_tex(game, atts.as_mut_ptr(), 64) }.max(0) as usize;
        let (to_move, foreign) = partition_fbo_attachments_for_ctx(&atts[..na], ctx);
        if foreign > 0 {
            gred!(
                "GL texture {game} is attached to a framebuffer of another context: that framebuffer keeps drawing into the unshared texture"
            );
        }
        let moved = to_move.len();
        for att in &to_move {
            if let Some(f) = g.bind_framebuffer {
                unsafe { f(GL_FRAMEBUFFER, att.fbo) };
            }
            if let Some(f) = g.framebuffer_tex_2d {
                unsafe { f(GL_FRAMEBUFFER, att.att, GL_TEXTURE_2D, s.ours, att.level) };
            }
        }
        if let Some(f) = g.bind_framebuffer {
            unsafe {
                f(GL_DRAW_FRAMEBUFFER, dfb as GlUint);
                f(GL_READ_FRAMEBUFFER, rfb as GlUint);
            }
        }
        let err = g.get_error.map_or(GL_NO_ERROR, |f| unsafe { f() });
        if err != GL_NO_ERROR {
            gred!(
                "sharing GL texture {game}: GL error {err:#x} after the copy and {moved} framebuffer attachments"
            );
        }
        if unsafe { pn_hal_gl_share_add(&s) } == 0 {
            share_free(&s);
            return None;
        }
        glog!(
            "GL texture {game} ({w}x{h} RGBA8) shared with NVN through an AHardwareBuffer: GL draws into texture {} over it ({moved} framebuffer attachments moved)",
            s.ours
        );
        Some(s)
    }

    unsafe extern "C" fn tex_desc_impl(name: u32, d: *mut PnNvnTexDesc) -> c_int {
        let g = gl_fns();
        let ctx_ok = g.current_context.is_some_and(|f| unsafe { !f().is_null() });
        if !ctx_ok || g.get_tex_level_iv.is_none() || d.is_null() {
            gred!(
                "TextureBuilderSetGLTextureName({name}) with no GL context current on the thread: not shared"
            );
            return 0;
        }
        let _fp = FpGuard::enter();
        let _guard = lock_gl();
        let mut s = PnHalGlShare {
            game: 0,
            ours: 0,
            ahb: null_mut(),
            img: null_mut(),
            w: 0,
            h: 0,
        };
        let mut found = unsafe { pn_hal_gl_share_find(name, &mut s) } != 0;
        if !found {
            if let Some(get_err) = g.get_error {
                for _ in 0..8 {
                    let pre = unsafe { get_err() };
                    if pre == GL_NO_ERROR {
                        break;
                    }
                    record_pend_err(pre);
                }
            }
            let (mut was, mut w, mut h, mut fmt, mut lv) = (0i32, 0i32, 0i32, 0i32, 1i32);
            if let Some(f) = g.get_integerv {
                unsafe { f(GL_TEXTURE_BINDING_2D, &mut was) };
            }
            if let Some(f) = g.bind_texture {
                unsafe { f(GL_TEXTURE_2D, name) };
            }
            if let Some(f) = g.get_tex_level_iv {
                unsafe {
                    f(GL_TEXTURE_2D, 0, GL_TEXTURE_WIDTH, &mut w);
                    f(GL_TEXTURE_2D, 0, GL_TEXTURE_HEIGHT, &mut h);
                    f(GL_TEXTURE_2D, 0, GL_TEXTURE_INTERNAL_FORMAT, &mut fmt);
                }
            }
            if let Some(f) = g.get_tex_param_iv {
                unsafe { f(GL_TEXTURE_2D, GL_TEXTURE_IMMUTABLE_LEVELS, &mut lv) };
            }
            if let Some(f) = g.bind_texture {
                unsafe { f(GL_TEXTURE_2D, was as GlUint) };
            }
            let err = g.get_error.map_or(GL_NO_ERROR, |f| unsafe { f() });
            match validate_shared_gl_tex(err, w, h, fmt, lv) {
                Ok(spec) => {
                    if spec.warn_multi_level {
                        gred!("GL texture {name} has {lv} levels: only level 0 is shared with NVN");
                    }
                    if let Some(made) = share_make(name, spec.width, spec.height) {
                        s = made;
                        found = true;
                    }
                }
                Err(rt_gpu_hal::gl_state::GlTexDescError::Not2dWithStorage) => {
                    gred!(
                        "TextureBuilderSetGLTextureName({name}): not a 2D texture with storage (GL error {err:#x}, {w}x{h}): not shared"
                    );
                }
                Err(rt_gpu_hal::gl_state::GlTexDescError::UnsupportedFormat) => {
                    gred!(
                        "TextureBuilderSetGLTextureName({name}): internal format {fmt:#x}: only GL_RGBA8 is shared"
                    );
                }
            }
        }
        if found {
            // SAFETY: checked non-null at function entry.
            let desc = unsafe { &mut *d };
            desc.target = rt_gpu_hal::gl_state::GL_NVN_TEXTURE_TARGET_2D;
            desc.format = rt_gpu_hal::gl_state::GL_NVN_FORMAT_RGBA8;
            desc.width = s.w;
            desc.height = s.h;
            desc.depth = 1;
            desc.levels = 1;
            desc.samples = 0;
            desc.stride = 0;
        }
        c_int::from(found)
    }
    glstub!(tex_desc_bs, tex_desc_impl);

    unsafe extern "C" fn sync_from_gl_impl(_glsync: *const c_void) -> u64 {
        let g = gl_fns();
        let _fp = FpGuard::enter();
        let s = if G_FENCE_SYNC.load(Acquire) {
            if let Some(create_sync) = g.create_sync {
                unsafe { create_sync(G_DPY.load(Acquire), EGL_SYNC_FENCE_KHR, null()) }
            } else {
                null_mut()
            }
        } else {
            null_mut()
        };
        if !s.is_null() {
            if let Some(flush) = g.flush {
                unsafe { flush() };
            }
            s as u64
        } else {
            gred!(
                "no EGL fence sync ({:#x}): GL finishes on the CPU at every SyncInitializeFromFencedGLSync",
                egl_get_error_raw()
            );
            if let Some(finish) = g.finish {
                unsafe { finish() };
            }
            GL_SYNC_DONE
        }
    }
    glstub!(sync_from_gl_bs, sync_from_gl_impl);

    unsafe extern "C" fn sync_wait_impl(h: u64, timeout_ns: u64) -> c_int {
        if h == GL_SYNC_DONE {
            return 1;
        }
        let Some(client_wait) = gl_fns().client_wait_sync else {
            return 0;
        };
        if h == 0 {
            return 0;
        }
        let r = {
            let _fp = FpGuard::enter();
            unsafe {
                client_wait(
                    G_DPY.load(Acquire),
                    h as EglSync,
                    0,
                    sync_wait_timeout(timeout_ns),
                )
            }
        };
        if r == EGL_FALSE as i32 {
            gred!("eglClientWaitSyncKHR failed ({:#x})", egl_get_error_raw());
        }
        c_int::from(egl_sync_wait_ok(r))
    }
    glstub!(sync_wait_bs, sync_wait_impl);

    unsafe extern "C" fn sync_free_impl(h: u64) {
        if h == 0 || h == GL_SYNC_DONE {
            return;
        }
        if let Some(destroy_sync) = gl_fns().destroy_sync {
            let _fp = FpGuard::enter();
            unsafe { destroy_sync(G_DPY.load(Acquire), h as EglSync) };
        }
    }
    glstub!(sync_free_bs, sync_free_impl);

    // ---------- Exported NVN <-> GL interop entry points ----------
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nvn_gl_tex_desc(name: u32, d: *mut PnNvnTexDesc) -> c_int {
        // SAFETY: `tex_desc_bs` enters `tex_desc_impl` on the thread's big host stack.
        let f: unsafe extern "C" fn(u32, *mut PnNvnTexDesc) -> c_int =
            unsafe { core::mem::transmute(&raw const tex_desc_bs) };
        unsafe { f(name, d) }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nvn_gl_sync_from_gl(glsync: *const c_void) -> u64 {
        // SAFETY: `sync_from_gl_bs` enters `sync_from_gl_impl` on the big host stack.
        let f: unsafe extern "C" fn(*const c_void) -> u64 =
            unsafe { core::mem::transmute(&raw const sync_from_gl_bs) };
        unsafe { f(glsync) }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn nvn_gl_sync_wait(h: u64, timeout_ns: u64) -> c_int {
        // SAFETY: `sync_wait_bs` enters `sync_wait_impl` on the big host stack.
        let f: unsafe extern "C" fn(u64, u64) -> c_int =
            unsafe { core::mem::transmute(&raw const sync_wait_bs) };
        unsafe { f(h, timeout_ns) }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn nvn_gl_sync_free(h: u64) {
        // SAFETY: `sync_free_bs` enters `sync_free_impl` on the big host stack.
        let f: unsafe extern "C" fn(u64) = unsafe { core::mem::transmute(&raw const sync_free_bs) };
        unsafe { f(h) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn nvn_gl_tex_bind(serial: u64, name: u32) {
        let r = pn_hal_gl_bind_add(serial, name, Some(ahb_acq));
        if r < 0 {
            gred!("too many NVN textures of GL textures: serial {serial} stays empty");
        }
        if r > 0 && unsafe { vka_gl_ahb_on() } == 0 {
            gred!(
                "the Vulkan driver cannot import AHardwareBuffers (VK_ANDROID_external_memory_android_hardware_buffer): NVN shows nothing of GL texture {name}"
            );
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn nvn_gl_tex_release(serial: u64) {
        pn_hal_gl_bind_release(serial, Some(ahb_rel));
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vka_gl_ahb(serial: u64) -> *mut c_void {
        pn_hal_gl_bind_get(serial, Some(ahb_acq))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn nvn_gl_sync_to_gl(fence: u64, fenced: u32) -> u64 {
        let h = pn_hal_gl_nsync_alloc(fence, fenced);
        if h == 0 {
            gred!(
                "SyncCreateGLSync: 64 of its GL syncs are alive (the game deletes none?): no more"
            );
        }
        h
    }

    #[inline]
    fn ns_wait(fence: u64, timeout_ns: u64) -> bool {
        // SAFETY: plain backend fence wait.
        unsafe { gpb_wait_acq(fence, timeout_ns) != 0 }
    }

    // ---------- Custom GL hooks ----------
    unsafe extern "C" fn glGetError() -> GlEnum {
        let pend = take_pend_err();
        if pend != 0 {
            return pend;
        }
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glGetError");
        if p.is_null() {
            return GL_NO_ERROR;
        }
        let f: unsafe extern "C" fn() -> GlEnum = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f() }
    }
    hook_stub!(h_glGetError_bs, glGetError);

    unsafe extern "C" fn glBindTexture(target: GlEnum, name: GlUint) {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glBindTexture");
        if p.is_null() {
            return;
        }
        let f: unsafe extern "C" fn(GlEnum, GlUint) = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f(target, pn_hal_gl_ours_of(name)) };
    }
    hook_stub!(h_glBindTexture_bs, glBindTexture);

    unsafe extern "C" fn glFramebufferTexture2D(
        target: GlEnum,
        att: GlEnum,
        textarget: GlEnum,
        tex: GlUint,
        level: GlInt,
    ) {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glFramebufferTexture2D");
        if p.is_null() {
            return;
        }
        let g = gl_fns();
        let f: unsafe extern "C" fn(GlEnum, GlEnum, GlEnum, GlUint, GlInt) =
            unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        let mut fbo = 0i32;
        if let Some(get_i) = g.get_integerv {
            let binding = if target == GL_READ_FRAMEBUFFER {
                GL_READ_FRAMEBUFFER_BINDING
            } else {
                GL_DRAW_FRAMEBUFFER_BINDING
            };
            unsafe { get_i(binding, &mut fbo) };
        }
        let ctx = g.current_context.map_or(null_mut(), |cf| unsafe { cf() });
        let remapped = pn_hal_gl_fba_set(ctx, fbo as u32, att, tex, level);
        unsafe { f(target, att, textarget, remapped, level) };
    }
    hook_stub!(h_glFramebufferTexture2D_bs, glFramebufferTexture2D);

    unsafe extern "C" fn glDeleteFramebuffers(n: GlSizei, fbs: *const GlUint) {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glDeleteFramebuffers");
        if p.is_null() {
            return;
        }
        let ctx = gl_fns()
            .current_context
            .map_or(null_mut(), |cf| unsafe { cf() });
        unsafe { pn_hal_gl_fba_forget_fbs(ctx, fbs, n) };
        let f: unsafe extern "C" fn(GlSizei, *const GlUint) = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f(n, fbs) };
    }
    hook_stub!(h_glDeleteFramebuffers_bs, glDeleteFramebuffers);

    unsafe extern "C" fn glDeleteTextures(n: GlSizei, names: *const GlUint) {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glDeleteTextures");
        if p.is_null() {
            return;
        }
        let f: unsafe extern "C" fn(GlSizei, *const GlUint) = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        if pn_hal_gl_any_share() != 0 && !names.is_null() && n > 0 {
            let _ = gl_fns();
            for k in 0..(n as usize) {
                let tex = unsafe { names.add(k).read() };
                let mut s = PnHalGlShare {
                    game: 0,
                    ours: 0,
                    ahb: null_mut(),
                    img: null_mut(),
                    w: 0,
                    h: 0,
                };
                if unsafe { pn_hal_gl_share_take(tex, &mut s) } != 0 {
                    glog!("GL texture {tex} deleted: its shared image goes");
                    share_free(&s);
                }
            }
        }
        unsafe { f(n, names) };
    }
    hook_stub!(h_glDeleteTextures_bs, glDeleteTextures);

    unsafe extern "C" fn glWaitSync(s: GlSync, flags: GlBitfield, timeout: u64) {
        let mut fence = 0u64;
        if unsafe { pn_hal_gl_nsync_lookup(s, &mut fence, null_mut()) } != 0 {
            if !ns_wait(fence, GL_WAIT_SYNC_TIMEOUT_NS) {
                gred!("glWaitSync on an NVN fence: not reached in 5 s, GL goes on");
            }
            return;
        }
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glWaitSync");
        if p.is_null() {
            return;
        }
        let f: unsafe extern "C" fn(GlSync, GlBitfield, u64) = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f(s, flags, timeout) };
    }
    hook_stub!(h_glWaitSync_bs, glWaitSync);

    unsafe extern "C" fn glClientWaitSync(s: GlSync, flags: GlBitfield, timeout: u64) -> GlEnum {
        let mut fence = 0u64;
        if unsafe { pn_hal_gl_nsync_lookup(s, &mut fence, null_mut()) } != 0 {
            let already = ns_wait(fence, 0);
            let waited = !already && ns_wait(fence, timeout);
            return classify_client_wait(already, waited);
        }
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glClientWaitSync");
        if p.is_null() {
            return GL_WAIT_FAILED;
        }
        let f: unsafe extern "C" fn(GlSync, GlBitfield, u64) -> GlEnum =
            unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f(s, flags, timeout) }
    }
    hook_stub!(h_glClientWaitSync_bs, glClientWaitSync);

    unsafe extern "C" fn glDeleteSync(s: GlSync) {
        if pn_hal_gl_nsync_free(s) != 0 {
            return;
        }
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glDeleteSync");
        if p.is_null() {
            return;
        }
        let f: unsafe extern "C" fn(GlSync) = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        unsafe { f(s) };
    }
    hook_stub!(h_glDeleteSync_bs, glDeleteSync);

    unsafe extern "C" fn glIsSync(s: GlSync) -> u32 {
        let mut used = 0i32;
        if unsafe { pn_hal_gl_nsync_lookup(s, null_mut(), &mut used) } != 0 {
            return u32::from(used != 0);
        }
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glIsSync");
        if p.is_null() {
            return 0;
        }
        let f: unsafe extern "C" fn(GlSync) -> u8 = unsafe { core::mem::transmute(p) };
        let _fp = FpGuard::enter();
        u32::from(unsafe { f(s) } != 0)
    }
    hook_stub!(h_glIsSync_bs, glIsSync);

    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn glCompressedTexImage2D(
        target: GlEnum,
        level: GlInt,
        fmt: GlEnum,
        w: GlSizei,
        h: GlSizei,
        border: GlInt,
        size: GlSizei,
        data: *const c_void,
    ) {
        static CACHED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
        let p = cached_sym(&CACHED, c"glCompressedTexImage2D");
        if p.is_null() {
            return;
        }
        let g = gl_fns();
        let f: unsafe extern "C" fn(
            GlEnum,
            GlInt,
            GlEnum,
            GlSizei,
            GlSizei,
            GlInt,
            GlSizei,
            *const c_void,
        ) = unsafe { core::mem::transmute(p) };
        let err = {
            let _fp = FpGuard::enter();
            unsafe { f(target, level, fmt, w, h, border, size, data) };
            g.get_error.map_or(GL_NO_ERROR, |gf| unsafe { gf() })
        };
        if err != GL_NO_ERROR {
            if pn_hal_gl_compressed_err_fresh(fmt) != 0 {
                rt_config::log::log(format_args!(
                    "[RED] [gl] glCompressedTexImage2D format {fmt:#x} {w}x{h}: GL error {err:#x} (the system's OpenGL ES may not have the format)"
                ));
            }
            record_pend_err(err);
        }
    }
    hook_stub!(h_glCompressedTexImage2D_bs, glCompressedTexImage2D);

    // ---------- Wide-argument GL hooks ----------
    wide_texsub3d!(glTexSubImage3D, h_glTexSubImage3D_ws, GlEnum);
    wide_texsub3d!(glTexSubImage3DOES, h_glTexSubImage3DOES_ws, GlEnum);
    wide_texsub3d!(
        glCompressedTexSubImage3D,
        h_glCompressedTexSubImage3D_ws,
        GlSizei
    );
    wide_texsub3d!(
        glCompressedTexSubImage3DOES,
        h_glCompressedTexSubImage3DOES_ws,
        GlSizei
    );
    wide_copyimage!(glCopyImageSubData, h_glCopyImageSubData_ws);
    wide_copyimage!(glCopyImageSubDataEXT, h_glCopyImageSubDataEXT_ws);
    wide_copyimage!(glCopyImageSubDataOES, h_glCopyImageSubDataOES_ws);

    // ---------- Plain forwarded GL hooks (9 returning, 72 void) ----------
    fwdv!(glActiveTexture, h_glActiveTexture_bs, (t: GlEnum));
    fwdv!(glAttachShader, h_glAttachShader_bs, (p: GlUint, s: GlUint));
    fwdv!(glBindAttribLocation, h_glBindAttribLocation_bs, (p: GlUint, i: GlUint, n: *const GlChar));
    fwdv!(glBindBuffer, h_glBindBuffer_bs, (t: GlEnum, b: GlUint));
    fwdv!(glBindFramebuffer, h_glBindFramebuffer_bs, (t: GlEnum, f: GlUint));
    fwdv!(glBindRenderbuffer, h_glBindRenderbuffer_bs, (t: GlEnum, r: GlUint));
    fwdv!(glBlendEquation, h_glBlendEquation_bs, (m: GlEnum));
    fwdv!(glBlendEquationSeparate, h_glBlendEquationSeparate_bs, (a: GlEnum, b: GlEnum));
    fwdv!(glBlendFunc, h_glBlendFunc_bs, (s: GlEnum, d: GlEnum));
    fwdv!(glBlendFuncSeparate, h_glBlendFuncSeparate_bs, (a: GlEnum, b: GlEnum, c: GlEnum, d: GlEnum));
    fwdv!(glBufferData, h_glBufferData_bs, (t: GlEnum, n: GlSizeiPtr, p: *const c_void, u: GlEnum));
    fwdv!(glBufferSubData, h_glBufferSubData_bs, (t: GlEnum, o: GlIntPtr, n: GlSizeiPtr, p: *const c_void));
    fwd!(glCheckFramebufferStatus, h_glCheckFramebufferStatus_bs, GlEnum, 0, (t: GlEnum));
    fwdv!(glClear, h_glClear_bs, (m: GlBitfield));
    fwdv!(glClearColor, h_glClearColor_bs, (r: GlFloat, g: GlFloat, b: GlFloat, a: GlFloat));
    fwdv!(glColorMask, h_glColorMask_bs, (r: u32, g: u32, b: u32, a: u32));
    fwdv!(glCompileShader, h_glCompileShader_bs, (s: GlUint));
    fwd!(glCreateProgram, h_glCreateProgram_bs, GlUint, 0, ());
    fwd!(glCreateShader, h_glCreateShader_bs, GlUint, 0, (t: GlEnum));
    fwdv!(glDeleteBuffers, h_glDeleteBuffers_bs, (n: GlSizei, b: *const GlUint));
    fwdv!(glDeleteProgram, h_glDeleteProgram_bs, (p: GlUint));
    fwdv!(glDeleteRenderbuffers, h_glDeleteRenderbuffers_bs, (n: GlSizei, r: *const GlUint));
    fwdv!(glDeleteShader, h_glDeleteShader_bs, (s: GlUint));
    fwdv!(glDepthFunc, h_glDepthFunc_bs, (f: GlEnum));
    fwdv!(glDepthMask, h_glDepthMask_bs, (f: u32));
    fwdv!(glDisable, h_glDisable_bs, (c: GlEnum));
    fwdv!(glDisableVertexAttribArray, h_glDisableVertexAttribArray_bs, (i: GlUint));
    fwdv!(glDrawArrays, h_glDrawArrays_bs, (m: GlEnum, f: GlInt, n: GlSizei));
    fwdv!(glDrawElements, h_glDrawElements_bs, (m: GlEnum, n: GlSizei, t: GlEnum, i: *const c_void));
    fwdv!(glEnable, h_glEnable_bs, (c: GlEnum));
    fwdv!(glEnableVertexAttribArray, h_glEnableVertexAttribArray_bs, (i: GlUint));
    fwd!(glFenceSync, h_glFenceSync_bs, GlSync, null_mut(), (c: GlEnum, f: GlBitfield));
    fwdv!(glFinish, h_glFinish_bs, ());
    fwdv!(glFlush, h_glFlush_bs, ());
    fwdv!(glFramebufferRenderbuffer, h_glFramebufferRenderbuffer_bs, (t: GlEnum, a: GlEnum, rt: GlEnum, r: GlUint));
    fwdv!(glGenBuffers, h_glGenBuffers_bs, (n: GlSizei, b: *mut GlUint));
    fwdv!(glGenFramebuffers, h_glGenFramebuffers_bs, (n: GlSizei, f: *mut GlUint));
    fwdv!(glGenRenderbuffers, h_glGenRenderbuffers_bs, (n: GlSizei, r: *mut GlUint));
    fwdv!(glGenTextures, h_glGenTextures_bs, (n: GlSizei, t: *mut GlUint));
    fwdv!(glGenerateMipmap, h_glGenerateMipmap_bs, (t: GlEnum));
    fwdv!(glGetActiveUniform, h_glGetActiveUniform_bs, (p: GlUint, i: GlUint, n: GlSizei, len: *mut GlSizei, sz: *mut GlInt, ty: *mut GlEnum, name: *mut GlChar));
    fwdv!(glGetFloatv, h_glGetFloatv_bs, (p: GlEnum, v: *mut GlFloat));
    fwdv!(glGetFramebufferAttachmentParameteriv, h_glGetFramebufferAttachmentParameteriv_bs, (t: GlEnum, a: GlEnum, p: GlEnum, v: *mut GlInt));
    fwdv!(glGetIntegerv, h_glGetIntegerv_bs, (p: GlEnum, v: *mut GlInt));
    fwdv!(glGetProgramInfoLog, h_glGetProgramInfoLog_bs, (p: GlUint, n: GlSizei, len: *mut GlSizei, log: *mut GlChar));
    fwdv!(glGetProgramiv, h_glGetProgramiv_bs, (p: GlUint, q: GlEnum, v: *mut GlInt));
    fwdv!(glGetRenderbufferParameteriv, h_glGetRenderbufferParameteriv_bs, (t: GlEnum, p: GlEnum, v: *mut GlInt));
    fwdv!(glGetShaderInfoLog, h_glGetShaderInfoLog_bs, (s: GlUint, n: GlSizei, len: *mut GlSizei, log: *mut GlChar));
    fwdv!(glGetShaderiv, h_glGetShaderiv_bs, (s: GlUint, q: GlEnum, v: *mut GlInt));
    fwd!(glGetString, h_glGetString_bs, *const u8, null(), (n: GlEnum));
    fwdv!(glGetTexParameteriv, h_glGetTexParameteriv_bs, (t: GlEnum, p: GlEnum, v: *mut GlInt));
    fwd!(glGetUniformLocation, h_glGetUniformLocation_bs, GlInt, 0, (p: GlUint, n: *const GlChar));
    fwd!(glIsFramebuffer, h_glIsFramebuffer_bs, u8, 0u8, (f: GlUint));
    fwd!(glIsProgram, h_glIsProgram_bs, u8, 0u8, (p: GlUint));
    fwd!(glIsRenderbuffer, h_glIsRenderbuffer_bs, u8, 0u8, (r: GlUint));
    fwdv!(glLinkProgram, h_glLinkProgram_bs, (p: GlUint));
    fwdv!(glPixelStorei, h_glPixelStorei_bs, (p: GlEnum, v: GlInt));
    fwdv!(glReadPixels, h_glReadPixels_bs, (x: GlInt, y: GlInt, w: GlSizei, h: GlSizei, f: GlEnum, t: GlEnum, p: *mut c_void));
    fwdv!(glReleaseShaderCompiler, h_glReleaseShaderCompiler_bs, ());
    fwdv!(glRenderbufferStorage, h_glRenderbufferStorage_bs, (t: GlEnum, f: GlEnum, w: GlSizei, h: GlSizei));
    fwdv!(glScissor, h_glScissor_bs, (x: GlInt, y: GlInt, w: GlSizei, h: GlSizei));
    fwdv!(glShaderSource, h_glShaderSource_bs, (s: GlUint, n: GlSizei, src: *const *const GlChar, len: *const GlInt));
    fwdv!(glStencilFunc, h_glStencilFunc_bs, (f: GlEnum, r: GlInt, m: GlUint));
    fwdv!(glStencilMask, h_glStencilMask_bs, (m: GlUint));
    fwdv!(glStencilOp, h_glStencilOp_bs, (a: GlEnum, b: GlEnum, c: GlEnum));
    fwdv!(glTexImage2D, h_glTexImage2D_bs, (t: GlEnum, l: GlInt, ifmt: GlInt, w: GlSizei, h: GlSizei, b: GlInt, f: GlEnum, ty: GlEnum, p: *const c_void));
    fwdv!(glTexParameteri, h_glTexParameteri_bs, (t: GlEnum, p: GlEnum, v: GlInt));
    fwdv!(glTexStorage2D, h_glTexStorage2D_bs, (t: GlEnum, l: GlSizei, f: GlEnum, w: GlSizei, h: GlSizei));
    fwdv!(glTexSubImage2D, h_glTexSubImage2D_bs, (t: GlEnum, l: GlInt, x: GlInt, y: GlInt, w: GlSizei, h: GlSizei, f: GlEnum, ty: GlEnum, p: *const c_void));
    fwdv!(glUniform1f, h_glUniform1f_bs, (l: GlInt, a: GlFloat));
    fwdv!(glUniform1fv, h_glUniform1fv_bs, (l: GlInt, n: GlSizei, v: *const GlFloat));
    fwdv!(glUniform1i, h_glUniform1i_bs, (l: GlInt, a: GlInt));
    fwdv!(glUniform1iv, h_glUniform1iv_bs, (l: GlInt, n: GlSizei, v: *const GlInt));
    fwdv!(glUniform2f, h_glUniform2f_bs, (l: GlInt, a: GlFloat, b: GlFloat));
    fwdv!(glUniform2fv, h_glUniform2fv_bs, (l: GlInt, n: GlSizei, v: *const GlFloat));
    fwdv!(glUniform3fv, h_glUniform3fv_bs, (l: GlInt, n: GlSizei, v: *const GlFloat));
    fwdv!(glUniform4fv, h_glUniform4fv_bs, (l: GlInt, n: GlSizei, v: *const GlFloat));
    fwdv!(glUniformMatrix4fv, h_glUniformMatrix4fv_bs, (l: GlInt, n: GlSizei, tr: u32, v: *const GlFloat));
    fwdv!(glUseProgram, h_glUseProgram_bs, (p: GlUint));
    fwdv!(glVertexAttribPointer, h_glVertexAttribPointer_bs, (i: GlUint, sz: GlInt, t: GlEnum, norm: u32, st: GlSizei, p: *const c_void));
    fwdv!(glViewport, h_glViewport_bs, (x: GlInt, y: GlInt, w: GlSizei, h: GlSizei));

    // ---------- Generic forwarding stubs for any other GL name ----------
    #[allow(non_upper_case_globals)]
    static vka_gl_fwd: [AtomicPtr<c_void>; NFWD] = [const { AtomicPtr::new(null_mut()) }; NFWD];
    #[allow(non_upper_case_globals)]
    static vka_gl_fwd_fp: AtomicI32 = AtomicI32::new(0);

    global_asm!(
        ".text",
        ".p2align 2",
        ".hidden vka_gl_fwd_entry",
        "vka_gl_fwd_entry:",
        "    adrp x16, {fwd}",
        "    add x16, x16, :lo12:{fwd}",
        "    ldr x16, [x16, x9, lsl #3]",
        "    sub sp, sp, #48",
        "    stp x29, x30, [sp, #32]",
        "    add x29, sp, #32",
        "    str x19, [sp, #16]",
        "    ldp x9, x10, [sp, #48]",
        "    stp x9, x10, [sp, #0]",
        "    mrs x19, fpcr",
        "    adrp x9, {fwd_fp}",
        "    add x9, x9, :lo12:{fwd_fp}",
        "    ldr w9, [x9]",
        "    cbz w9, 1f",
        "    cbz x19, 1f",
        "    msr fpcr, xzr",
        "1:  bl dm_bigstack_enter",
        "    mrs x9, fpcr",
        "    cmp x9, x19",
        "    b.eq 2f",
        "    msr fpcr, x19",
        "2:  ldr x19, [sp, #16]",
        "    ldp x29, x30, [sp, #32]",
        "    add sp, sp, #48",
        "    ret",
        ".p2align 3",
        ".globl vka_gl_fwd_stubs",
        ".hidden vka_gl_fwd_stubs",
        "vka_gl_fwd_stubs:",
        ".set vka_gl_fwd_k, 0",
        ".rept 512",
        "    mov x9, #vka_gl_fwd_k",
        "    b vka_gl_fwd_entry",
        ".set vka_gl_fwd_k, vka_gl_fwd_k + 1",
        ".endr",
        fwd = sym vka_gl_fwd,
        fwd_fp = sym vka_gl_fwd_fp,
    );

    fn stub_at(idx: i32) -> *mut c_void {
        // SAFETY: `vka_gl_fwd_stubs` holds 512 8-byte stubs and `0 <= idx < NFWD`.
        unsafe {
            (&raw const vka_gl_fwd_stubs)
                .add(8 * idx as usize)
                .cast_mut()
                .cast()
        }
    }

    fn fwd_of(name: *const c_char) -> *mut c_void {
        let existing_idx = unsafe { pn_hal_gl_fwd_find(name) };
        let is_wide_wrapped = unsafe { pn_hal_glattr_wide_is_wrapped(name) } != 0;
        let is_wide_refused = unsafe { pn_hal_glattr_wide_is_refused(name) } != 0;
        if existing_idx == -1 {
            vka_gl_fwd_fp.store(i32::from(unsafe { vka_fp_guest() } == 0), Release);
        }
        match classify_gl_proc(
            true,
            false,
            is_wide_wrapped,
            is_wide_refused,
            existing_idx,
            false,
        ) {
            GlProcAction::NameTooLong => {
                rt_config::log::log(format_args!(
                    "[RED] [gl] eglGetProcAddress({}): name too long to forward: a null pointer",
                    cstr_lossy(name)
                ));
                null_mut()
            }
            GlProcAction::ExistingStub(idx) => stub_at(idx),
            GlProcAction::MissingWideWrapped => null_mut(),
            GlProcAction::RefusedWide => {
                rt_config::log::log(format_args!(
                    "[RED] [gl] eglGetProcAddress({}): more than ten integer arguments, which the plain forward cannot carry: a null pointer",
                    cstr_lossy(name)
                ));
                null_mut()
            }
            GlProcAction::LookupAndForward => {
                let f = sym_ptr(name);
                if f.is_null() {
                    return null_mut();
                }
                let idx = unsafe { pn_hal_gl_fwd_add(name) };
                if idx < 0 || (idx as usize) >= NFWD {
                    gred!(
                        "more than {NFWD} GL names forwarded as they are: {} gets a null pointer",
                        cstr_lossy(name)
                    );
                    return null_mut();
                }
                vka_gl_fwd[idx as usize].store(f, Release);
                stub_at(idx)
            }
            GlProcAction::Null | GlProcAction::Wrapped => null_mut(),
        }
    }

    unsafe extern "C" fn eglGetProcAddress(name: *const c_char) -> EglProc {
        static SWHLE: OnceLock<(usize, usize)> = OnceLock::new();
        let (sec_addr, sec_len) = *SWHLE.get_or_init(|| {
            let mut sz: c_ulong = 0;
            let p = unsafe { plat_table(c"swhle".as_ptr(), &mut sz) }.cast::<HleEntry>();
            (p as usize, sz as usize / core::mem::size_of::<HleEntry>())
        });
        let is_gl = if name.is_null() {
            false
        } else {
            let b = unsafe { CStr::from_ptr(name) }.to_bytes();
            b.len() >= 2 && b[0] == b'g' && b[1] == b'l'
        };
        let mut fn_ptr: EglProc = null_mut();
        if is_gl && sec_addr != 0 {
            let needle = unsafe { CStr::from_ptr(name) }.to_bytes();
            let entries =
                unsafe { core::slice::from_raw_parts(sec_addr as *const HleEntry, sec_len) };
            for ent in entries {
                if !ent.name.is_null() && unsafe { CStr::from_ptr(ent.name) }.to_bytes() == needle {
                    fn_ptr = ent.function.cast_mut();
                    break;
                }
            }
        }
        let mut st = lock_gl();
        st.asked += 1;
        if !fn_ptr.is_null() && unsafe { pn_hal_glattr_wide_is_wrapped(name) } != 0 {
            let _fp = FpGuard::enter();
            if sym_ptr(name).is_null() {
                fn_ptr = null_mut();
            }
        }
        if !fn_ptr.is_null() {
            st.wrapped += 1;
        } else if is_gl {
            let _fp = FpGuard::enter();
            fn_ptr = fwd_of(name);
            if !fn_ptr.is_null() {
                st.plain += 1;
            } else {
                st.missing += 1;
            }
        }
        if st.asked % 128 == 0 {
            glog!(
                "eglGetProcAddress: {} names asked: {} wrapped, {} forwarded as they are, {} the system's OpenGL ES lacks (null)",
                st.asked,
                st.wrapped,
                st.plain,
                st.missing
            );
        }
        fn_ptr
    }
    hook_stub!(h_eglGetProcAddress_bs, eglGetProcAddress);

    // ---------- swhle import table (109 entries, forced via -Wl,-u,pn_gl_swhle) ----------
    macro_rules! gl_swhle {
        ($($name:literal => $stub:ident),+ $(,)?) => {
            #[used]
            #[unsafe(no_mangle)]
            #[unsafe(link_section = "swhle")]
            #[allow(non_upper_case_globals)]
            static pn_gl_swhle: [HleEntry; [$(stringify!($stub)),+].len()] = [
                $(HleEntry {
                    name: concat!($name, "\0").as_ptr().cast(),
                    function: unsafe { (&raw const $stub).cast() },
                },)+
            ];
        };
    }

    gl_swhle! {
        "eglGetDisplay" => h_eglGetDisplay_bs,
        "eglInitialize" => h_eglInitialize_bs,
        "eglTerminate" => h_eglTerminate_bs,
        "eglReleaseThread" => h_eglReleaseThread_bs,
        "eglGetError" => h_eglGetError_bs,
        "eglBindAPI" => h_eglBindAPI_bs,
        "eglChooseConfig" => h_eglChooseConfig_bs,
        "eglCreateContext" => h_eglCreateContext_bs,
        "eglDestroyContext" => h_eglDestroyContext_bs,
        "eglMakeCurrent" => h_eglMakeCurrent_bs,
        "eglGetProcAddress" => h_eglGetProcAddress_bs,
        "glGetError" => h_glGetError_bs,
        "glBindTexture" => h_glBindTexture_bs,
        "glFramebufferTexture2D" => h_glFramebufferTexture2D_bs,
        "glDeleteFramebuffers" => h_glDeleteFramebuffers_bs,
        "glDeleteTextures" => h_glDeleteTextures_bs,
        "glWaitSync" => h_glWaitSync_bs,
        "glClientWaitSync" => h_glClientWaitSync_bs,
        "glDeleteSync" => h_glDeleteSync_bs,
        "glIsSync" => h_glIsSync_bs,
        "glCompressedTexImage2D" => h_glCompressedTexImage2D_bs,
        "glTexSubImage3D" => h_glTexSubImage3D_ws,
        "glTexSubImage3DOES" => h_glTexSubImage3DOES_ws,
        "glCompressedTexSubImage3D" => h_glCompressedTexSubImage3D_ws,
        "glCompressedTexSubImage3DOES" => h_glCompressedTexSubImage3DOES_ws,
        "glCopyImageSubData" => h_glCopyImageSubData_ws,
        "glCopyImageSubDataEXT" => h_glCopyImageSubDataEXT_ws,
        "glCopyImageSubDataOES" => h_glCopyImageSubDataOES_ws,
        "glActiveTexture" => h_glActiveTexture_bs,
        "glAttachShader" => h_glAttachShader_bs,
        "glBindAttribLocation" => h_glBindAttribLocation_bs,
        "glBindBuffer" => h_glBindBuffer_bs,
        "glBindFramebuffer" => h_glBindFramebuffer_bs,
        "glBindRenderbuffer" => h_glBindRenderbuffer_bs,
        "glBlendEquation" => h_glBlendEquation_bs,
        "glBlendEquationSeparate" => h_glBlendEquationSeparate_bs,
        "glBlendFunc" => h_glBlendFunc_bs,
        "glBlendFuncSeparate" => h_glBlendFuncSeparate_bs,
        "glBufferData" => h_glBufferData_bs,
        "glBufferSubData" => h_glBufferSubData_bs,
        "glCheckFramebufferStatus" => h_glCheckFramebufferStatus_bs,
        "glClear" => h_glClear_bs,
        "glClearColor" => h_glClearColor_bs,
        "glColorMask" => h_glColorMask_bs,
        "glCompileShader" => h_glCompileShader_bs,
        "glCreateProgram" => h_glCreateProgram_bs,
        "glCreateShader" => h_glCreateShader_bs,
        "glDeleteBuffers" => h_glDeleteBuffers_bs,
        "glDeleteProgram" => h_glDeleteProgram_bs,
        "glDeleteRenderbuffers" => h_glDeleteRenderbuffers_bs,
        "glDeleteShader" => h_glDeleteShader_bs,
        "glDepthFunc" => h_glDepthFunc_bs,
        "glDepthMask" => h_glDepthMask_bs,
        "glDisable" => h_glDisable_bs,
        "glDisableVertexAttribArray" => h_glDisableVertexAttribArray_bs,
        "glDrawArrays" => h_glDrawArrays_bs,
        "glDrawElements" => h_glDrawElements_bs,
        "glEnable" => h_glEnable_bs,
        "glEnableVertexAttribArray" => h_glEnableVertexAttribArray_bs,
        "glFenceSync" => h_glFenceSync_bs,
        "glFinish" => h_glFinish_bs,
        "glFlush" => h_glFlush_bs,
        "glFramebufferRenderbuffer" => h_glFramebufferRenderbuffer_bs,
        "glGenBuffers" => h_glGenBuffers_bs,
        "glGenFramebuffers" => h_glGenFramebuffers_bs,
        "glGenRenderbuffers" => h_glGenRenderbuffers_bs,
        "glGenTextures" => h_glGenTextures_bs,
        "glGenerateMipmap" => h_glGenerateMipmap_bs,
        "glGetActiveUniform" => h_glGetActiveUniform_bs,
        "glGetFloatv" => h_glGetFloatv_bs,
        "glGetFramebufferAttachmentParameteriv" => h_glGetFramebufferAttachmentParameteriv_bs,
        "glGetIntegerv" => h_glGetIntegerv_bs,
        "glGetProgramInfoLog" => h_glGetProgramInfoLog_bs,
        "glGetProgramiv" => h_glGetProgramiv_bs,
        "glGetRenderbufferParameteriv" => h_glGetRenderbufferParameteriv_bs,
        "glGetShaderInfoLog" => h_glGetShaderInfoLog_bs,
        "glGetShaderiv" => h_glGetShaderiv_bs,
        "glGetString" => h_glGetString_bs,
        "glGetTexParameteriv" => h_glGetTexParameteriv_bs,
        "glGetUniformLocation" => h_glGetUniformLocation_bs,
        "glIsFramebuffer" => h_glIsFramebuffer_bs,
        "glIsProgram" => h_glIsProgram_bs,
        "glIsRenderbuffer" => h_glIsRenderbuffer_bs,
        "glLinkProgram" => h_glLinkProgram_bs,
        "glPixelStorei" => h_glPixelStorei_bs,
        "glReadPixels" => h_glReadPixels_bs,
        "glReleaseShaderCompiler" => h_glReleaseShaderCompiler_bs,
        "glRenderbufferStorage" => h_glRenderbufferStorage_bs,
        "glScissor" => h_glScissor_bs,
        "glShaderSource" => h_glShaderSource_bs,
        "glStencilFunc" => h_glStencilFunc_bs,
        "glStencilMask" => h_glStencilMask_bs,
        "glStencilOp" => h_glStencilOp_bs,
        "glTexImage2D" => h_glTexImage2D_bs,
        "glTexParameteri" => h_glTexParameteri_bs,
        "glTexStorage2D" => h_glTexStorage2D_bs,
        "glTexSubImage2D" => h_glTexSubImage2D_bs,
        "glUniform1f" => h_glUniform1f_bs,
        "glUniform1fv" => h_glUniform1fv_bs,
        "glUniform1i" => h_glUniform1i_bs,
        "glUniform1iv" => h_glUniform1iv_bs,
        "glUniform2f" => h_glUniform2f_bs,
        "glUniform2fv" => h_glUniform2fv_bs,
        "glUniform3fv" => h_glUniform3fv_bs,
        "glUniform4fv" => h_glUniform4fv_bs,
        "glUniformMatrix4fv" => h_glUniformMatrix4fv_bs,
        "glUseProgram" => h_glUseProgram_bs,
        "glVertexAttribPointer" => h_glVertexAttribPointer_bs,
        "glViewport" => h_glViewport_bs,
    }
}

#[cfg(test)]
mod tests {
    use rt_gpu_hal::gl_state::{
        GL_AHB_USAGE_CPU_READ_RARELY, GlPbufferCache, GlProcAction, classify_gl_proc,
        decode_egl_caps, share_ahb_desc,
    };

    #[test]
    fn host_gl_policies_cover_android_workarounds() {
        let caps = decode_egl_caps("EGL_KHR_surfaceless_context EGL_KHR_fence_sync");
        assert!(caps.surfaceless && caps.fence_sync && !caps.native_buffer);
        assert!(GlPbufferCache::needs_pbuffer(true, true, true));
        assert_ne!(
            share_ahb_desc(16, 16).usage & GL_AHB_USAGE_CPU_READ_RARELY,
            0
        );
        assert_eq!(
            classify_gl_proc(true, false, true, false, -1, false),
            GlProcAction::MissingWideWrapped
        );
    }
}
