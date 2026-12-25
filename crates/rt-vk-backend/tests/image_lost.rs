// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
// A texture whose drawn image went with nvnTextureFinalize and that a texture ID still reads is named in the log. A device
// that makes nothing.
use rt_config::PnLiveControls;
use rt_gpu_hal::live::PnMemorySample;
use rt_ir::objects::PnNvnTexture;
use rt_texture::content::{PnTexFirstRules, PnTexFirstUse};
use rt_texture::image::PnTexImg;
use rt_texture::live_images::pn_tex_live_add;
use rt_texture::serial_map::pn_tex_map_put;
use rt_vk_backend::texture::*;
use std::ffi::{CStr, c_char, c_void};
use std::mem::{MaybeUninit, size_of};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

unsafe extern "C" fn nothing() -> u64 {
    0
}

/// A struct whose function pointers all do nothing.
fn all_nothing<T>() -> T {
    let mut t = MaybeUninit::<T>::uninit();
    let words = t.as_mut_ptr().cast::<unsafe extern "C" fn() -> u64>();
    for i in 0..size_of::<T>() / size_of::<usize>() {
        // SAFETY: within `t`.
        unsafe { words.add(i).write(nothing) };
    }
    // SAFETY: a struct of pointers, each set.
    unsafe { t.assume_init() }
}

static FRAME: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn frame() -> u64 {
    FRAME.load(Relaxed)
}

unsafe extern "C" fn memory(_: bool) -> PnMemorySample {
    PnMemorySample {
        total: 8 << 30,
        available: 4 << 30,
        some: -1.0,
        full: -1.0,
    }
}

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

unsafe extern "C" fn log(line: *const c_char) {
    // SAFETY: a NUL-terminated text.
    let line = unsafe { CStr::from_ptr(line) };
    LINES.lock().unwrap().push(line.to_str().unwrap().into());
}

unsafe extern "C" fn no(_: *mut c_void) -> bool {
    false
}

#[test]
fn a_texture_read_after_its_drawn_image_went_is_named() {
    let mut host: PnVkbTexHost = all_nothing();
    static SEGMENTS: AtomicU64 = AtomicU64::new(0);
    host.segments = SEGMENTS.as_ptr().cast();
    (host.frame, host.log, host.limit.memory) = (frame, log, memory);
    // SAFETY: numbers, flags and null pointers.
    let mut dev: PnVkbTexDevice = unsafe { std::mem::zeroed() };
    let live: &PnLiveControls = Box::leak(Box::default());
    (dev.live, dev.fns) = (live, all_nothing());
    // SAFETY: complete, and copied.
    unsafe { assert!(pn_vkb_tex_init(&host, &dev)) };

    // SAFETY: integers and pointers: all zero is a texture and an image of nothing.
    let (mut t, im): (PnNvnTexture, &mut PnTexImg) =
        unsafe { (std::mem::zeroed(), Box::leak(Box::new(std::mem::zeroed()))) };
    (t.serial, t.mem, t.L.size) = (5, std::ptr::without_provenance_mut(0x4000), 0x1000);
    (im.serial, im.mem, im.L.size, im.bytes) = (5, t.mem, 0x1000, 2 << 20);
    (im.refs, im.inited, im.gpu_owned, im.last_frame, im.wr_last) = (1, 1, 1, 7, 6);
    let of = PnVkbTexStorage {
        has_data: no,
        image_at: no,
        image_over: no,
        flushed: no,
        tracked: no,
        video: no,
    };
    let u = PnTexFirstUse {
        serial: 5,
        width: 800,
        height: 900,
        format: 0x3d,
        has_storage: true,
        has_pool: true,
        sampled: true,
        ..Default::default()
    };
    let read = || {
        let mut counts = [0u64; 32];
        // SAFETY: as declared; the only thread.
        unsafe {
            let rules = PnTexFirstRules::default();
            pn_vkb_tex_first_use(&u, &rules, &of, null_mut(), counts.as_mut_ptr());
        }
    };
    // SAFETY: the only thread, valid objects.
    unsafe {
        assert!(pn_vkb_reg_set(300, &t, null(), false, 0));
        assert!(pn_tex_live_add(&raw mut pn_vkb_tex_cache.live, im, im.mem));
        assert!(pn_tex_map_put(&raw mut pn_vkb_tex_cache.images, 5, im));
        pn_vkb_tex_cache.bytes += im.bytes;
        FRAME.store(10, Relaxed);
        assert!(pn_vkb_tex_end(5, 0, true, true, true));
        FRAME.store(20, Relaxed);
        pn_vkb_tex_linger_prune();
    }
    read();
    let lines = LINES.lock().unwrap();
    println!("{lines:#?}");
    let line = lines.iter().find(|l| l.starts_with("lost image")).unwrap();
    assert!(line.contains("texture IDs [300] serial 5 800x900"));
    assert!(line.contains("its drawn image ended (Finalize in frame 10, "));
    assert!(line.contains("drawn 6)"));
    drop(lines);
    FRAME.store(700, Relaxed);
    // SAFETY: the only thread.
    unsafe { pn_vkb_tex_prune(false) };
    let lines = LINES.lock().unwrap();
    let census = lines.iter().rfind(|l| l.starts_with("lost image census"));
    println!("{census:?}");
    assert!(
        census
            .unwrap()
            .contains(": Finalize 1 (2.0 MiB), without a newer one over them 1 (2.0 MiB); Other 0")
    );
}
