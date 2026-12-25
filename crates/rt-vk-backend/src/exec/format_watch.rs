// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Measuring only: the formats the driver is given for a pass, for its images and for the pipelines drawn with in it.
//!
//! The wrappers sit between the replay (its encoder included) and the driver, so they see the calls in the order and with
//! the numbers the driver sees. A draw whose pipeline was made for other formats than its pass has is logged, and so is a
//! target viewed in another format than its image's. Each large pass without a depth buffer is logged with the pass before
//! it, once for each pair of the two.

use super::vk::{Handle, RenderingInfo};
use crate::facts::PnVkbRect;
use crate::pipeline::vk::{Graphics, PartInfo, PartList, Rendering};
use rt_pso::compile_guard::say;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fmt::Write;
use std::mem::transmute;
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// Lines of one kind at most.
const LINES: usize = 400;
/// A pass this wide without a depth buffer is one of those looked at.
const WIDE: u32 = 400;
/// The library part that has the target formats (`VK_GRAPHICS_PIPELINE_LIBRARY_FRAGMENT_OUTPUT_INTERFACE_BIT_EXT`).
const OUTPUT_PART: u32 = 8;
const UNUSED: u32 = u32::MAX;

/// `VkFormat`s of the targets, 0 = none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Formats {
    color: [u32; 8],
    n: u32,
    depth: u32,
    stencil: u32,
}

impl std::fmt::Display for Formats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = (self.n as usize).min(8);
        write!(
            f,
            "{:?} depth {} stencil {}",
            &self.color[..n],
            self.depth,
            self.stencil
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Pass {
    formats: Formats,
    size: [u32; 3],
    /// Bit i: target i is cleared at the begin.
    clears: u32,
    classic: bool,
}

impl std::fmt::Display for Pass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [w, h, layers] = self.size;
        let kind = if self.classic { " classic" } else { "" };
        write!(
            f,
            "{w}x{h}x{layers} {} clears {:#x}{kind}",
            self.formats, self.clears
        )
    }
}

/// A command buffer being recorded.
#[derive(Default)]
struct Buffer {
    pass: Option<Pass>,
    pipeline: u64,
    checked: bool,
}

#[derive(Default)]
struct Watch {
    images: HashMap<u64, u32>,
    /// A view's format and its image's (0 = not known: a swapchain's).
    views: HashMap<u64, (u32, u32)>,
    pipelines: HashMap<u64, Formats>,
    passes: HashMap<u64, Formats>,
    buffers: HashMap<usize, Buffer>,
    /// The last pass begun, and in which command buffer.
    last: Option<(Pass, usize)>,
    pairs: HashSet<(Pass, Option<Pass>, bool)>,
    foreign: HashSet<(u32, u32)>,
    wrong: HashSet<(Formats, Formats)>,
    /// Passes begun, first draws of a pipeline in a pass, and those of a pipeline or pass nobody saw being made.
    begun: u64,
    draws: u64,
    unknown: u64,
}

static WATCH: LazyLock<Mutex<Watch>> = LazyLock::new(Mutex::default);

fn watch() -> MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a draw with a pipeline made for `p` fits a pass of `t`: the same targets, but for ones the pass has not.
fn fits(p: &Formats, t: &Formats) -> bool {
    let color = (0..8).all(|i| t.color[i] == 0 || p.color[i] == t.color[i]);
    color && p.n == t.n && p.depth == t.depth && p.stencil == t.stencil
}

impl Watch {
    fn view(&mut self, view: u64) -> u32 {
        let Some(&(format, image)) = self.views.get(&view) else {
            return 0;
        };
        if image != 0 && image != format && self.foreign.insert((format, image)) {
            say(&format!(
                "[vk] format watch: a target is viewed as format {format}, its image is format {image}"
            ));
        }
        format
    }

    fn begin(&mut self, cmd: usize, pass: Pass) {
        self.begun += 1;
        let before = self.last.replace((pass, cmd));
        let f = &pass.formats;
        if f.depth == 0 && f.stencil == 0 && pass.size[0] >= WIDE && self.pairs.len() < LINES {
            let cut = before.is_some_and(|(_, other)| other != cmd);
            let before = before.map(|(p, _)| p);
            if self.pairs.insert((pass, before, cut)) {
                let mut line = format!("[vk] format watch: pass {} no depth: {pass}", self.begun);
                match before {
                    Some(p) => _ = write!(line, "; before it: {p}"),
                    None => line += "; the first",
                }
                line += if cut {
                    ", in another command buffer"
                } else {
                    ""
                };
                say(&line);
            }
        }
        let b = self.buffers.entry(cmd).or_default();
        (b.pass, b.checked) = (Some(pass), false);
        if self.begun.is_multiple_of(100_000) {
            say(&format!(
                "[vk] format watch: {} passes, {} draws checked, {} not known, {} pairs of formats wrong",
                self.begun,
                self.draws,
                self.unknown,
                self.wrong.len()
            ));
        }
    }

    fn draw(&mut self, cmd: usize) {
        let Some(b) = self.buffers.get_mut(&cmd).filter(|b| !b.checked) else {
            return;
        };
        b.checked = true;
        self.draws += 1;
        let (Some(pass), Some(p)) = (b.pass, self.pipelines.get(&b.pipeline)) else {
            self.unknown += 1;
            return;
        };
        let wrong = !fits(p, &pass.formats) && self.wrong.len() < LINES;
        if wrong && self.wrong.insert((*p, pass.formats)) {
            say(&format!(
                "[RED] vk: format watch: pass {}: a pipeline for {p} draws into {pass}",
                self.begun
            ));
        }
    }

    /// The formats a pipeline is made for: its own, its render pass's, or those of the part that has them.
    ///
    /// # Safety
    /// A valid `VkGraphicsPipelineCreateInfo`.
    unsafe fn made_for(&self, info: &Graphics) -> Option<Formats> {
        if let Some(f) = self.passes.get(&info.pass) {
            return Some(*f);
        }
        let (mut own, mut part, mut linked) = (None, None, None);
        let mut next = info.next;
        while !next.is_null() {
            // SAFETY: the chain of a valid structure; each is what its type says.
            unsafe {
                match *next.cast::<u32>() {
                    1_000_044_002 => {
                        let r = &*next.cast::<Rendering>();
                        own = Some(Formats {
                            color: first(r.colors, r.color_count),
                            n: r.color_count,
                            depth: r.depth,
                            stencil: r.stencil,
                        });
                    }
                    1_000_320_002 => part = Some((*next.cast::<PartInfo>()).flags),
                    1_000_290_000 => {
                        let l = &*next.cast::<PartList>();
                        let parts = (0..l.count as usize).map(|i| *l.parts.add(i));
                        linked = parts.filter_map(|p| self.pipelines.get(&p)).next().copied();
                    }
                    _ => {}
                }
                next = *next.cast::<*const c_void>().add(1);
            }
        }
        // the other parts have no target formats, and a link takes its own part's
        if part.is_some_and(|flags| flags & OUTPUT_PART == 0) {
            return None;
        }
        linked.or(own)
    }
}

/// # Safety
/// `p` points to `n` formats, or is null.
unsafe fn first(p: *const u32, n: u32) -> [u32; 8] {
    std::array::from_fn(|i| {
        let there = i < n as usize && !p.is_null();
        // SAFETY: the caller's promise.
        if there { unsafe { *p.add(i) } } else { 0 }
    })
}

/// `VkImageCreateInfo` and `VkImageViewCreateInfo`, up to the format.
#[repr(C)]
pub struct ImageStart {
    head: [u64; 2],
    flags: u32,
    kind: i32,
    format: u32,
}
#[repr(C)]
pub struct ViewStart {
    head: [u64; 2],
    flags: u32,
    image: u64,
    kind: i32,
    format: u32,
}

/// `VkRenderPassCreateInfo` with one subpass, up to that.
#[repr(C)]
pub struct PassInfo {
    head: [u64; 2],
    flags: u32,
    count: u32,
    attachments: *const [u32; 9],
    subpasses: u32,
    subpass: *const Subpass,
}
#[repr(C)]
struct Subpass {
    flags: u32,
    bind: i32,
    inputs: u32,
    input: *const [u32; 2],
    colors: u32,
    color: *const [u32; 2],
    resolve: *const [u32; 2],
    depth: *const [u32; 2],
}
/// `VkRenderPassBeginInfo`, up to its area.
#[repr(C)]
pub struct PassBegin {
    head: [u64; 2],
    pass: u64,
    framebuffer: u64,
    area: PnVkbRect,
}

/// `VK_FORMAT_*` with a depth, and with a stencil.
fn planes(format: u32) -> [u32; 2] {
    [
        if matches!(format, 124..=126 | 128..=130) {
            format
        } else {
            0
        },
        if matches!(format, 127..=130) {
            format
        } else {
            0
        },
    ]
}

macro_rules! table {
    ($($slot:ident = $wrapper:ident: $type:ty,)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[derive(Clone, Copy)]
        enum Slot { $($slot,)* N }
        static NEXT: [AtomicPtr<c_void>; Slot::N as usize] =
            [const { AtomicPtr::new(std::ptr::null_mut()) }; Slot::N as usize];
        const WRAPPERS: [fn() -> *mut c_void; Slot::N as usize] = [$(|| {
            let f: $type = $wrapper;
            f as *mut c_void
        },)*];
        mod entry {
            use super::*;
            $(pub(super) fn $wrapper() -> $type {
                // SAFETY: what the table's place for this function held.
                unsafe { transmute::<*mut c_void, $type>(NEXT[Slot::$slot as usize].load(Relaxed)) }
            })*
        }
    };
}

type Create<T> = unsafe extern "C" fn(Handle, *const T, *const c_void, *mut u64) -> i32;

table! {
    IMAGE = create_image: Create<ImageStart>,
    VIEW = create_view: Create<ViewStart>,
    PASS = create_pass: Create<PassInfo>,
    PIPELINES = create_pipelines:
        unsafe extern "C" fn(Handle, u64, u32, *const Graphics, *const c_void, *mut u64) -> i32,
    BUFFER = begin_buffer: unsafe extern "C" fn(Handle, *const c_void) -> i32,
    BEGIN = begin_rendering: unsafe extern "C" fn(Handle, *const RenderingInfo),
    BEGIN_PASS = begin_pass: unsafe extern "C" fn(Handle, *const PassBegin, i32),
    BIND = bind: unsafe extern "C" fn(Handle, i32, u64),
    DRAW = draw: unsafe extern "C" fn(Handle, u32, u32, u32, u32),
    DRAW_INDEXED = draw_indexed: unsafe extern "C" fn(Handle, u32, u32, u32, i32, u32),
    DRAW_INDIRECT = draw_indirect: unsafe extern "C" fn(Handle, u64, u64, u32, u32),
    DRAW_INDEXED_INDIRECT = draw_indexed_indirect:
        unsafe extern "C" fn(Handle, u64, u64, u32, u32),
}

// SAFETY, for all of these: the caller's arguments go on to the driver's function as they came, and what is read of them is
// what that function reads.
unsafe extern "C" fn create_image(
    d: Handle,
    i: *const ImageStart,
    a: *const c_void,
    out: *mut u64,
) -> i32 {
    unsafe {
        let r = entry::create_image()(d, i, a, out);
        if r == 0 {
            watch().images.insert(*out, (*i).format);
        }
        r
    }
}

unsafe extern "C" fn create_view(
    d: Handle,
    i: *const ViewStart,
    a: *const c_void,
    out: *mut u64,
) -> i32 {
    unsafe {
        let r = entry::create_view()(d, i, a, out);
        if r == 0 {
            let mut w = watch();
            let image = w.images.get(&(*i).image).copied().unwrap_or(0);
            w.views.insert(*out, ((*i).format, image));
        }
        r
    }
}

unsafe extern "C" fn create_pass(
    d: Handle,
    i: *const PassInfo,
    a: *const c_void,
    out: *mut u64,
) -> i32 {
    unsafe {
        let r = entry::create_pass()(d, i, a, out);
        if r == 0 && (*i).subpasses == 1 {
            let s = &*(*i).subpass;
            let of = |p: *const [u32; 2]| match p.as_ref() {
                Some(&[at, _]) if at != UNUSED => (*(*i).attachments.add(at as usize))[1],
                _ => 0,
            };
            let color = std::array::from_fn(|k| {
                let there = k < s.colors as usize;
                if there { of(s.color.add(k)) } else { 0 }
            });
            let [depth, stencil] = planes(of(s.depth));
            let n = s.colors;
            let f = Formats {
                color,
                n,
                depth,
                stencil,
            };
            watch().passes.insert(*out, f);
        }
        r
    }
}

unsafe extern "C" fn create_pipelines(
    d: Handle,
    cache: u64,
    n: u32,
    i: *const Graphics,
    a: *const c_void,
    out: *mut u64,
) -> i32 {
    unsafe {
        let r = entry::create_pipelines()(d, cache, n, i, a, out);
        let mut w = watch();
        for k in 0..n as usize {
            let made = *out.add(k);
            if made == 0 {
                continue;
            }
            match w.made_for(&*i.add(k)) {
                Some(f) => w.pipelines.insert(made, f),
                None => w.pipelines.remove(&made),
            };
        }
        r
    }
}

unsafe extern "C" fn begin_buffer(cmd: Handle, i: *const c_void) -> i32 {
    watch().buffers.remove(&cmd.addr());
    unsafe { entry::begin_buffer()(cmd, i) }
}

unsafe extern "C" fn begin_rendering(cmd: Handle, i: *const RenderingInfo) {
    unsafe {
        let info = &*i;
        let mut w = watch();
        let mut clears = 0;
        let color = std::array::from_fn(|k| {
            if k >= info.color_count as usize {
                return 0;
            }
            let at = &*info.colors.add(k);
            clears |= u32::from(at.load == 1) << k;
            w.view(at.view)
        });
        let [depth, stencil] =
            [info.depth, info.stencil].map(|p| p.as_ref().map_or(0, |at| w.view(at.view)));
        let n = info.color_count;
        let pass = Pass {
            formats: Formats {
                color,
                n,
                depth,
                stencil,
            },
            size: [info.area.width, info.area.height, info.layers],
            clears,
            classic: false,
        };
        w.begin(cmd.addr(), pass);
        drop(w);
        entry::begin_rendering()(cmd, i);
    }
}

unsafe extern "C" fn begin_pass(cmd: Handle, i: *const PassBegin, contents: i32) {
    unsafe {
        let info = &*i;
        let mut w = watch();
        let formats = w.passes.get(&info.pass).copied().unwrap_or_default();
        let pass = Pass {
            formats,
            size: [info.area.width, info.area.height, 0],
            clears: 0,
            classic: true,
        };
        w.begin(cmd.addr(), pass);
        drop(w);
        entry::begin_pass()(cmd, i, contents);
    }
}

unsafe extern "C" fn bind(cmd: Handle, point: i32, pipeline: u64) {
    if point == 0 {
        let mut w = watch();
        let b = w.buffers.entry(cmd.addr()).or_default();
        (b.pipeline, b.checked) = (pipeline, false);
    }
    unsafe { entry::bind()(cmd, point, pipeline) }
}

unsafe extern "C" fn draw(cmd: Handle, n: u32, instances: u32, first: u32, instance: u32) {
    watch().draw(cmd.addr());
    unsafe { entry::draw()(cmd, n, instances, first, instance) }
}

unsafe extern "C" fn draw_indexed(
    cmd: Handle,
    n: u32,
    instances: u32,
    first: u32,
    base: i32,
    instance: u32,
) {
    watch().draw(cmd.addr());
    unsafe { entry::draw_indexed()(cmd, n, instances, first, base, instance) }
}

unsafe extern "C" fn draw_indirect(cmd: Handle, buffer: u64, at: u64, n: u32, stride: u32) {
    watch().draw(cmd.addr());
    unsafe { entry::draw_indirect()(cmd, buffer, at, n, stride) }
}

unsafe extern "C" fn draw_indexed_indirect(cmd: Handle, buffer: u64, at: u64, n: u32, stride: u32) {
    watch().draw(cmd.addr());
    unsafe { entry::draw_indexed_indirect()(cmd, buffer, at, n, stride) }
}

/// Puts the wrappers into the replay's function table: `places` are those of `vkCreateImage`, `vkCreateImageView`,
/// `vkCreateRenderPass`, `vkCreateGraphicsPipelines`, `vkBeginCommandBuffer`, `vkCmdBeginRendering`, `vkCmdBeginRenderPass`,
/// `vkCmdBindPipeline`, `vkCmdDraw`, `vkCmdDrawIndexed`, `vkCmdDrawIndirect` and `vkCmdDrawIndexedIndirect`.
///
/// # Safety
/// `places` points to twelve of them, before anything else reads the table.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_format_watch_install(places: *const *mut *mut c_void) {
    let mut n = 0;
    for (i, wrapper) in WRAPPERS.iter().enumerate() {
        // SAFETY: the caller's contract.
        let place = unsafe { &mut **places.add(i) };
        if !place.is_null() {
            NEXT[i].store(*place, Relaxed);
            *place = wrapper();
            n += 1;
        }
    }
    say(&format!(
        "[vk] format watch: on, {n} of {} functions; lost images are watched too (a build for measuring)",
        WRAPPERS.len()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn made(
        _: Handle,
        _: *const ImageStart,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        // SAFETY: the test's own.
        unsafe { *out += 1 };
        0
    }
    unsafe extern "C" fn view(
        _: Handle,
        _: *const ViewStart,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        // SAFETY: as above.
        unsafe { *out += 1 };
        0
    }
    unsafe extern "C" fn pipelines(
        _: Handle,
        _: u64,
        _: u32,
        _: *const Graphics,
        _: *const c_void,
        out: *mut u64,
    ) -> i32 {
        // SAFETY: as above.
        unsafe { *out += 1 };
        0
    }
    unsafe extern "C" fn begun(_: Handle, _: *const RenderingInfo) {}
    unsafe extern "C" fn bound(_: Handle, _: i32, _: u64) {}
    unsafe extern "C" fn drawn(_: Handle, _: u32, _: u32, _: u32, _: u32) {}

    #[test]
    fn a_pipeline_of_other_formats_than_its_pass_is_found() {
        type P = *mut c_void;
        let mut table: [P; 12] = [std::ptr::null_mut(); 12];
        table[0] = made as Create<ImageStart> as P;
        table[1] = view as Create<ViewStart> as P;
        table[3] = pipelines as *const () as P;
        table[5] = begun as *const () as P;
        table[7] = bound as *const () as P;
        table[8] = drawn as *const () as P;
        let places = table.each_mut().map(|p| p as *mut P);
        let cmd: Handle = std::ptr::without_provenance_mut(0x10);
        let null = std::ptr::null::<c_void>();
        let seen = || {
            let w = watch();
            (w.draws, w.wrong.len())
        };
        // SAFETY: the table above, and complete structures.
        unsafe {
            pn_vkb_format_watch_install(places.as_ptr());
            let mut image = ImageStart {
                head: [0; 2],
                flags: 0,
                kind: 1,
                format: 37,
            };
            let (mut i, mut v) = (100, 200);
            create_image(cmd, &image, null, &mut i);
            image.format = 9;
            let views = ViewStart {
                head: [0; 2],
                flags: 0,
                image: i,
                kind: 1,
                format: 37,
            };
            create_view(cmd, &views, null, &mut v);
            assert_eq!(watch().views[&v], (37, 37));
            let pipeline = |format: &u32, parts: &[u64], p: &mut u64| {
                let list = PartList {
                    count: parts.len() as u32,
                    parts: parts.as_ptr(),
                    ..Default::default()
                };
                let r = Rendering {
                    next: if parts.is_empty() {
                        null
                    } else {
                        (&raw const list).cast()
                    },
                    color_count: 1,
                    colors: format,
                    ..Default::default()
                };
                let g = Graphics {
                    next: (&raw const r).cast(),
                    ..Default::default()
                };
                create_pipelines(cmd, 0, 1, &g, null, p);
            };
            let (mut right, mut wrong, mut linked) = (300, 400, 500);
            pipeline(&37, &[], &mut right);
            pipeline(&9, &[], &mut wrong);
            pipeline(&37, &[7, wrong], &mut linked);
            assert_eq!(watch().pipelines[&linked].color[0], 9, "its part's");

            let color = super::super::vk::Attachment {
                view: v,
                load: 1,
                ..Default::default()
            };
            let info = RenderingInfo {
                area: PnVkbRect {
                    width: 800,
                    height: 900,
                    ..Default::default()
                },
                layers: 1,
                color_count: 1,
                colors: &color,
                ..Default::default()
            };
            begin_rendering(cmd, &info);
            bind(cmd, 0, right);
            draw(cmd, 3, 1, 0, 0);
            assert_eq!(seen(), (1, 0));
            bind(cmd, 0, wrong);
            draw(cmd, 3, 1, 0, 0);
            draw(cmd, 3, 1, 0, 0);
            assert_eq!(seen(), (2, 1));
            // the same pass again after itself is a new pair, a third time it is not
            begin_rendering(cmd, &info);
            begin_rendering(cmd, &info);
            assert_eq!(watch().pairs.len(), 2);
        }
    }
}
