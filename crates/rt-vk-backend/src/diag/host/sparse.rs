// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Sparse images and buffer windows share one queue timeline. A 64 KiB NVN
//! page maps to one standard Vulkan tile. Levels tiled only by Vulkan, and the
//! mip tails, stay resident. The caller falls back to dense images on failure.
use super::readiness::answers::{Answer, FEATURES, PROPERTIES};
use super::red;
use super::replay::{vka_hung, vka_replay_device, vka_rt_cfg};
use super::vk::*;
use crate::diag::sparse_binds::{self, Bind};
use crate::memory::vk::SubmitInfo;
use rt_memory::sparse_tiles::{
    PN_MEM_TILE as TILE, PN_MEM_TILE_BLOCK_TILES, PnTileLevels, TileBlocks,
};
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

const BLOCK: u64 = TILE * PN_MEM_TILE_BLOCK_TILES as u64;
const MIB: f64 = 1048576.;
static BYTES: AtomicU64 = AtomicU64::new(0);
unsafe extern "C" {
    safe fn vka_mem_grew(bytes: u64);
    safe fn vka_hang_ns() -> u64;
    fn vka_gpu_stuck(result: i32, what: *const c_char);
}

// Vulkan 1.2, 64-bit replay ABI.
#[repr(C)]
#[derive(Default, Copy, Clone)]
pub(super) struct Requirements {
    aspect: u32,
    granularity: [u32; 3],
    flags: u32,
    first_tail: u32,
    size: u64,
    offset: u64,
    stride: u64,
}
#[repr(C)]
#[derive(Copy, Clone)]
struct Tile {
    aspect: u32,
    level: u32,
    layer: u32,
    offset: [u32; 3],
    extent: [u32; 3],
    memory: u64,
    at: u64,
    flags: u32,
}
#[repr(C)]
struct Group<T> {
    handle: u64,
    count: u32,
    binds: *const T,
}
#[repr(C)]
struct SemaphoreType {
    kind: i32,
    next: *const c_void,
    ty: i32,
    initial: u64,
}
#[repr(C)]
pub(super) struct SemaphoreInfo {
    kind: i32,
    next: *const SemaphoreType,
    flags: u32,
}
#[repr(C)]
pub(super) struct WaitInfo {
    kind: i32,
    next: *const c_void,
    flags: u32,
    count: u32,
    semaphores: *const u64,
    values: *const u64,
}
#[repr(C)]
struct Timeline {
    kind: i32,
    next: *const c_void,
    waits: u32,
    wait: *const u64,
    signals: u32,
    signal: *const u64,
}
#[repr(C)]
pub(super) struct BindInfo {
    kind: i32,
    next: *const Timeline,
    waits: u32,
    wait: *const u64,
    buffers: u32,
    buffer: *const Group<Bind>,
    tails: u32,
    tail: *const Group<Bind>,
    images: u32,
    image: *const Group<Tile>,
    signals: u32,
    signal: *const u64,
}
const _: () = assert!(
    size_of::<Requirements>() == 48
        && size_of::<Bind>() == 40
        && size_of::<Tile>() == 64
        && size_of::<BindInfo>() == 96
);

struct Caps {
    enabled: bool,
    space: u64,
}
fn caps() -> &'static Caps {
    static CAPS: OnceLock<Caps> = OnceLock::new();
    CAPS.get_or_init(|| {
        let dev = vka_replay_device();
        let mut props = Answer::new(PROPERTIES);
        let mut features = Answer::new(FEATURES);
        let mut count = dev.family + 1;
        // VkQueueFamilyProperties is six words. Only the replay queue's flags matter.
        let mut families = vec![[0u32; 6]; count as usize];
        // SAFETY: query the same physical device and family selected at replay setup.
        let configured = unsafe {
            vkGetPhysicalDeviceProperties(dev.physical, props.plain());
            vkGetPhysicalDeviceFeatures(dev.physical, features.plain());
            vkGetPhysicalDeviceQueueFamilyProperties(
                dev.physical,
                &mut count,
                families.as_mut_ptr(),
            );
            vka_rt_cfg().as_ref().is_none_or(|c| c.tex.sparse_res)
        };
        Caps {
            enabled: configured
                && dev.family < count
                && families[dev.family as usize][0] & 8 != 0
                && features.on("sparseBinding")
                && features.on("sparseResidencyImage2D")
                && props.on("residencyStandard2DBlockShape")
                && props.on("residencyNonResidentStrict"),
            space: props
                .wide("sparseAddressSpaceSize")
                .saturating_sub(64 << 20),
        }
    })
}

#[unsafe(no_mangle)]
extern "C" fn vks_on() -> i32 {
    caps().enabled.into()
}
#[unsafe(no_mangle)]
extern "C" fn vks_va_take(n: u64) -> i32 {
    let limit = caps().space;
    let mut s = state();
    if limit == 0 || n > limit.saturating_sub(s.va) {
        return 0;
    }
    s.va += n;
    1
}
#[unsafe(no_mangle)]
extern "C" fn vks_va_give(n: u64) {
    let mut s = state();
    s.va = s.va.saturating_sub(n);
}
#[unsafe(no_mangle)]
extern "C" fn vks_va_free() -> u64 {
    caps().space.saturating_sub(state().va)
}
#[unsafe(no_mangle)]
extern "C" fn vks_bytes_nolock() -> u64 {
    BYTES.load(Relaxed)
}

// The replay owns the opaque token. Only the mutex-protected map owns mutable
// residency. Pending commands store handles, never pointers into the map.
struct Image {
    handle: u64,
    tiled: u32,
}
struct Residency {
    kind: u32,
    layout: PnTileLevels,
    slots: Vec<u32>,
    tail: Vec<u32>,
    // Unbound slots stay with this image until submit or successful retirement.
    released: Vec<u32>,
    bound: u64,
    last: u64,
}
#[derive(Default)]
struct Pending {
    seq: usize,
    tiles: Vec<(u64, usize, Tile)>,
    tails: Vec<(u64, usize, Bind)>,
    buffers: Vec<(u64, usize, Bind)>,
}
impl Pending {
    fn clear(&mut self) {
        self.seq = 0;
        self.tiles.clear();
        self.tails.clear();
        self.buffers.clear();
    }
    fn remove(&mut self, image: u64) {
        self.tiles.retain(|x| x.0 != image);
        self.tails.retain(|x| x.0 != image);
    }
}
struct State {
    blocks: TileBlocks,
    images: HashMap<u64, Residency>,
    pending: Pending,
    semaphore: u64,
    signal: u64,
    last: u64,
    va: u64,
    batches: u64,
    binds: u64,
    failures: u8,
}
fn state() -> MutexGuard<'static, State> {
    static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
        Mutex::new(State {
            blocks: TileBlocks::new(),
            images: HashMap::new(),
            pending: Pending::default(),
            semaphore: 0,
            signal: 0,
            last: 0,
            va: 0,
            batches: 0,
            binds: 0,
            failures: 0,
        })
    });
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}
impl State {
    fn timeline(&mut self) -> bool {
        if self.semaphore != 0 {
            return true;
        }
        let ty = SemaphoreType {
            kind: 1_000_207_002,
            next: null(),
            ty: 1,
            initial: 0,
        };
        let info = SemaphoreInfo {
            kind: 9,
            next: &ty,
            flags: 0,
        };
        let mut sem = 0;
        // SAFETY: the output and the timeline description outlive the call.
        let rc = unsafe { vkCreateSemaphore(vka_replay_device().device, &info, null(), &mut sem) };
        if rc != 0 {
            red!("sparse timeline not made ({rc})");
            return false;
        }
        self.semaphore = sem;
        true
    }
    fn trim(&mut self) {
        let dev = vka_replay_device().device;
        let semaphore = self.semaphore;
        self.blocks.trim(
            || completed(semaphore),
            |memory| {
                // SAFETY: trim selects empty blocks past their last use.
                unsafe { vkFreeMemory(dev, memory, null()) };
                BYTES.fetch_sub(BLOCK, Relaxed);
            },
        )
    }
}
/// The last value the GPU reached on the timeline `semaphore`: 0 without one or if the query fails, `u64::MAX` after a hang.
fn completed(semaphore: u64) -> u64 {
    if vka_hung() != 0 {
        return u64::MAX;
    }
    let mut value = 0;
    // SAFETY: the timeline lives for the lifetime of the device.
    if semaphore != 0
        && unsafe { vkGetSemaphoreCounterValue(vka_replay_device().device, semaphore, &mut value) }
            != 0
    {
        return 0;
    }
    value
}
fn give(blocks: &mut TileBlocks, id: u32, at: u64) {
    if id != 0 && !blocks.give(id, at) {
        red!("sparse tile slot {} given back twice", id - 1);
    }
}
fn take(blocks: &mut TileBlocks, kind: u32) -> Option<u32> {
    let id = blocks.take(kind);
    if id != 0 {
        return Some(id);
    }
    let info = AllocateInfo {
        size: BLOCK,
        memory_type: kind,
        ..Default::default()
    };
    let mut memory = 0;
    // SAFETY: the image's memory type was selected by the replay.
    let rc = unsafe { vkAllocateMemory(vka_replay_device().device, &info, null(), &mut memory) };
    if rc != 0 {
        static ERRORS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if ERRORS.fetch_add(1, Relaxed) < 8 {
            red!("sparse tile block of 64 MiB not allocated ({rc}); its tiles stay unbound")
        }
        return None;
    }
    blocks.add(kind, memory);
    BYTES.fetch_add(BLOCK, Relaxed);
    vka_mem_grew(BLOCK);
    Some(blocks.take(kind))
}
#[unsafe(no_mangle)]
extern "C" fn vks_timeline() -> i32 {
    state().timeline().into()
}
#[unsafe(no_mangle)]
extern "C" fn vks_buf_bind(buffer: u64, offset: u64, size: u64, memory: u64, at: u64) -> i32 {
    queue_window(
        buffer,
        &[rt_memory::vwin::PnVwBind {
            off: offset,
            size,
            mem: memory,
            moff: at,
        }],
    )
    .into()
}

// Vulkan forbids binding a byte twice in one batch. Keep disjoint intervals
// ordered by buffer and start. A replacement can leave a prefix and suffix
// of an older mapping, including when the older submit failed.
pub(crate) fn queue_window(buffer: u64, binds: &[rt_memory::vwin::PnVwBind]) -> bool {
    let list = &mut state().pending.buffers;
    if binds.iter().any(|b| {
        b.size == 0 || b.off.checked_add(b.size).is_none() || b.moff.checked_add(b.size).is_none()
    }) || list.try_reserve(binds.len().saturating_mul(2)).is_err()
    {
        return false;
    }
    for b in binds {
        let end = b.off + b.size;
        let mut i = list.partition_point(|(h, _, old)| {
            *h < buffer || (*h == buffer && old.offset + old.size <= b.off)
        });
        while i < list.len() && list[i].0 == buffer && list[i].2.offset < end {
            let old = list[i].2;
            let old_end = old.offset + old.size;
            if old.offset < b.off {
                list[i].2.size = b.off - old.offset;
                i += 1;
            } else {
                list.remove(i);
            }
            if old_end > end {
                let at = if old.memory == 0 {
                    0
                } else {
                    old.at + (end - old.offset)
                };
                list.insert(
                    i,
                    (
                        buffer,
                        0,
                        Bind {
                            offset: end,
                            size: old_end - end,
                            at,
                            ..old
                        },
                    ),
                );
                break;
            }
        }
        list.insert(
            i,
            (
                buffer,
                0,
                Bind {
                    offset: b.off,
                    size: b.size,
                    memory: b.mem,
                    at: if b.mem == 0 { 0 } else { b.moff },
                    flags: 0,
                },
            ),
        );
    }
    true
}

/// A window's buffer is going: a refused batch may still hold its binds for a retry. Whether all batches submitted so far are done.
pub(crate) fn forget_buffer(buffer: u64) -> bool {
    let mut s = state();
    s.pending.buffers.retain(|x| x.0 != buffer);
    completed(s.semaphore) >= s.last
}

/// Memory about to be freed: a refused batch may still hold binds to it for a retry. Their ranges are unbound instead.
pub(crate) fn forget_memory(memory: u64) {
    sparse_binds::forget_memory(&mut state().pending.buffers, memory);
}

impl Residency {
    fn tile(
        &mut self,
        handle: u64,
        blocks: &mut TileBlocks,
        p: &mut Pending,
        [level, layer, x, y]: [u32; 4],
        want: bool,
    ) -> bool {
        let Some(i) = self.layout.index(level, layer, x, y) else {
            return false;
        };
        let old = self.slots[i];
        if want == (old != 0) || p.tiles.try_reserve(1).is_err() {
            return old != 0;
        }
        let id = if want {
            let Some(id) = take(blocks, self.kind) else {
                return false;
            };
            self.bound += 1;
            id
        } else {
            if self.released.try_reserve(1).is_err() {
                return true;
            }
            self.released.push(old);
            self.bound -= 1;
            0
        };
        self.slots[i] = id;
        let (memory, at) = blocks.memory(id).unwrap_or_default();
        let r = self.layout.rect(level, x, y);
        p.tiles.push((
            handle,
            p.seq,
            Tile {
                aspect: ASPECT_COLOR,
                level,
                layer,
                offset: [r.x, r.y, 0],
                extent: [r.width, r.height, 1],
                memory,
                at,
                flags: 0,
            },
        ));
        p.seq += 1;
        want
    }
    fn release(self, s: &mut State) {
        for id in self.slots.into_iter().chain(self.tail).chain(self.released) {
            give(&mut s.blocks, id, s.last)
        }
        s.trim();
    }
    fn populate(
        &mut self,
        img: &Image,
        s: &mut State,
        sr: &Requirements,
        tails: u32,
    ) -> Option<()> {
        // NVN packs these levels into its tail, but Vulkan still tiles them.
        for layer in 0..self.layout.layers {
            for level in img.tiled..self.layout.levels {
                for y in 0..self.layout.down[level as usize] {
                    for x in 0..self.layout.across[level as usize] {
                        if !self.tile(
                            img.handle,
                            &mut s.blocks,
                            &mut s.pending,
                            [level, layer, x, y],
                            true,
                        ) {
                            return None;
                        }
                    }
                }
            }
        }
        let each = sr.size.div_ceil(TILE);
        let count = usize::try_from(each.checked_mul(tails.into())?).ok()?;
        self.tail.try_reserve_exact(count).ok()?;
        let list = &mut s.pending.tails;
        list.try_reserve(count).ok()?;
        for layer in 0..tails {
            let base = sr
                .offset
                .checked_add(sr.stride.checked_mul(layer.into())?)?;
            for j in 0..each {
                let offset = base.checked_add(j * TILE)?;
                let id = take(&mut s.blocks, self.kind)?;
                self.tail.push(id);
                let (memory, at) = s.blocks.memory(id)?;
                list.push((
                    img.handle,
                    list.len(),
                    Bind {
                        offset,
                        size: TILE.min(sr.size - j * TILE),
                        memory,
                        at,
                        flags: 0,
                    },
                ));
                self.bound += 1;
            }
        }
        Some(())
    }
}
#[unsafe(no_mangle)]
extern "C" fn vks_new(
    handle: u64,
    kind: u32,
    w: u32,
    h: u32,
    levels: u32,
    layers: u32,
    tw: u32,
    th: u32,
    tiled: u32,
) -> *mut Image {
    let mut req = [Requirements::default(); 4];
    let mut n = 0;
    let device = vka_replay_device().device;
    // SAFETY: replay supplies a live image. The second call writes at most n records.
    unsafe {
        vkGetImageSparseMemoryRequirements(device, handle, &mut n, null_mut());
        if n > 4 {
            static MANY: std::sync::Once = std::sync::Once::new();
            MANY.call_once(|| {
                red!("sparse image: {n} requirements exceed four, using dense images")
            });
            return null_mut();
        }
        vkGetImageSparseMemoryRequirements(device, handle, &mut n, req.as_mut_ptr());
    }
    let req = &req[..n as usize];
    // Metadata needs separate binds. Nonstandard blocks cannot map one NVN page.
    if let Some(meta) = req.iter().find(|r| r.aspect & 8 != 0) {
        static META: std::sync::Once = std::sync::Once::new();
        META.call_once(|| {
            red!(
                "sparse image requires {} metadata bytes, using dense images",
                meta.size
            )
        });
        return null_mut();
    }
    let sr = req
        .iter()
        .rfind(|r| r.aspect & ASPECT_COLOR != 0)
        .copied()
        .unwrap_or_default();
    if sr.aspect == 0 || sr.granularity[..2] != [tw, th] || sr.flags & 4 != 0 {
        static SHAPE: std::sync::Once = std::sync::Once::new();
        SHAPE.call_once(|| {
            red!(
                "sparse image: driver tile {}x{} flags {:#x}, NVN {tw}x{th}, using dense images",
                sr.granularity[0],
                sr.granularity[1],
                sr.flags
            )
        });
        return null_mut();
    }
    let Some(layout) = PnTileLevels::new([w, h], [tw, th], layers, levels.min(sr.first_tail))
    else {
        return null_mut();
    };
    let img = Image {
        handle,
        tiled: tiled.min(layout.levels),
    };
    let tails = if layout.levels == levels || sr.size == 0 {
        0
    } else if sr.flags & 1 != 0 {
        1
    } else {
        layers
    };
    let mut slots = Vec::new();
    let count = layout.layer_tiles as usize * layers as usize;
    if slots.try_reserve_exact(count).is_err() {
        return null_mut();
    }
    slots.resize(count, 0);
    let mut r = Residency {
        kind,
        layout,
        slots,
        tail: Vec::new(),
        released: Vec::new(),
        bound: 0,
        last: 0,
    };
    // Box::try_new is unstable on the project's MSRV. Preserve the dense
    // fallback if even the replay token cannot be allocated.
    // SAFETY: Image has nonzero size. Initialize the allocation before taking
    // ownership with Box, which uses the same global allocator and layout.
    let img = unsafe {
        let token = std::alloc::alloc(std::alloc::Layout::new::<Image>()).cast::<Image>();
        if token.is_null() {
            return null_mut();
        }
        token.write(img);
        Box::from_raw(token)
    };
    let mut s = state();
    if s.images.contains_key(&handle) || s.images.try_reserve(1).is_err() || !s.timeline() {
        return null_mut();
    }
    if r.populate(&img, &mut s, &sr, tails).is_none() {
        s.pending.remove(handle);
        r.release(&mut s);
        return null_mut();
    }
    s.images.insert(handle, r);
    Box::into_raw(img)
}

// Replay passes a live token until the exclusive vks_free call.
#[unsafe(no_mangle)]
unsafe extern "C" fn vks_tile(
    ptr: *const Image,
    level: u32,
    layer: u32,
    x: u32,
    y: u32,
    want: i32,
) -> i32 {
    // SAFETY: the token is immutable until destruction.
    let img = unsafe { &*ptr };
    if level >= img.tiled {
        return 1;
    }
    let State {
        blocks,
        images,
        pending,
        ..
    } = &mut *state();
    images
        .get_mut(&img.handle)
        .is_some_and(|r| r.tile(img.handle, blocks, pending, [level, layer, x, y], want != 0))
        .into()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn vks_tile_bound(
    ptr: *const Image,
    level: u32,
    layer: u32,
    x: u32,
    y: u32,
) -> i32 {
    // SAFETY: the token is immutable until destruction.
    let img = unsafe { &*ptr };
    if level >= img.tiled {
        return 1;
    }
    state()
        .images
        .get(&img.handle)
        .is_some_and(|r| {
            r.layout
                .index(level, layer, x, y)
                .is_some_and(|i| r.slots[i] != 0)
        })
        .into()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn vks_tiled(ptr: *const Image) -> u32 {
    // SAFETY: the token is immutable until destruction.
    unsafe { (*ptr).tiled }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn vks_img_bytes(ptr: *const Image) -> u64 {
    // SAFETY: the token is immutable until destruction.
    let img = unsafe { &*ptr };
    state()
        .images
        .get(&img.handle)
        .map_or(0, |r| r.bound * TILE)
}
pub(crate) fn stopped() -> bool {
    vka_hung() != 0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn vks_free(ptr: *mut Image) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: replay returns ownership exactly once before vkDestroyImage.
    let img = unsafe { Box::from_raw(ptr) };
    let mut s = state();
    let Some(r) = s.images.remove(&img.handle) else {
        return;
    };
    s.pending.remove(img.handle);
    let sem = s.semaphore;
    drop(s);
    if r.last != 0 && vka_hung() == 0 {
        let info = WaitInfo {
            kind: 1_000_207_004,
            next: null(),
            flags: 0,
            count: 1,
            semaphores: &sem,
            values: &r.last,
        };
        // SAFETY: the semaphore is device-wide and both references stay live.
        let rc = unsafe { vkWaitSemaphores(vka_replay_device().device, &info, vka_hang_ns()) };
        if rc != 0 {
            // SAFETY: outside the residency lock. Stop submissions and leave
            // the image and its backing slots to device teardown.
            unsafe { vka_gpu_stuck(rc, c"a sparse image retirement".as_ptr()) }
            return;
        }
    }
    if vka_hung() != 0 {
        return;
    }
    r.release(&mut state());
}

// Each group points into the accompanying contiguous array, kept alive through
// vkQueueBindSparse. Never append to the array once pointers have been taken.
fn grouped<T: Copy>(src: &[(u64, usize, T)]) -> Option<(Vec<T>, Vec<Group<T>>)> {
    let mut data = Vec::new();
    let mut groups = Vec::new();
    data.try_reserve_exact(src.len()).ok()?;
    data.extend(src.iter().map(|x| x.2));
    let mut start = 0;
    for run in src.chunk_by(|a, b| a.0 == b.0) {
        groups.try_reserve(1).ok()?;
        groups.push(Group {
            handle: run[0].0,
            count: run.len().try_into().ok()?,
            binds: &data[start],
        });
        start += run.len();
    }
    Some((data, groups))
}
impl State {
    fn submit(&mut self) -> Option<i32> {
        let p = &mut self.pending;
        // The newest operation for each tile wins, including after a failed submit.
        let key = |(h, _, t): &(u64, usize, Tile)| (*h, t.layer, t.level, t.offset[1], t.offset[0]);
        p.tiles
            .sort_unstable_by_key(|x| (key(x), std::cmp::Reverse(x.1)));
        p.tiles.dedup_by_key(|x| key(x));
        p.tails.sort_unstable_by_key(|x| (x.0, x.1));

        let (_tiles, images) = grouped(&p.tiles)?;
        let (_tails, tails) = grouped(&p.tails)?;
        let (_buffers, buffers) = grouped(&p.buffers)?;
        // Queue order alone does not order sparse bindings. An empty submission
        // covers earlier work, including uploads which signal no replay semaphore.
        let queue = vka_replay_device().queue;
        let pre = self.signal + 1;
        let next = pre + 1;
        let waits = u32::from(self.signal != 0);
        let before = Timeline {
            kind: 1_000_207_003,
            next: null(),
            waits,
            wait: &self.signal,
            signals: 1,
            signal: &pre,
        };
        let sem = &self.semaphore;
        let mut submit = SubmitInfo::new(waits, sem, &STAGE_ALL, 0, null(), 1, sem);
        submit.next = (&raw const before).cast();
        // SAFETY: all semaphore and timeline inputs live through submission under the queue lock.
        let rc = unsafe { vkQueueSubmit(queue, 1, &submit, 0) };
        if rc != 0 {
            return Some(rc);
        }
        self.signal = pre;
        let timeline = Timeline {
            waits: 1,
            wait: &pre,
            signal: &next,
            ..before
        };
        let info = BindInfo {
            kind: 7,
            next: &timeline,
            waits: 1,
            wait: sem,
            buffers: buffers.len() as u32,
            buffer: buffers.as_ptr(),
            tails: tails.len() as u32,
            tail: tails.as_ptr(),
            images: images.len() as u32,
            image: images.as_ptr(),
            signals: 1,
            signal: sem,
        };
        // SAFETY: each group and its backing array remain live until this call returns.
        let rc = unsafe { vkQueueBindSparse(queue, 1, &info, 0) };
        if rc != 0 {
            return Some(rc);
        }
        self.signal = next;
        self.last = next;
        self.batches += 1;
        self.binds += (p.tiles.len() + p.tails.len() + p.buffers.len()) as u64;
        for h in images
            .iter()
            .map(|g| g.handle)
            .chain(tails.iter().map(|g| g.handle))
        {
            if let Some(r) = self.images.get_mut(&h) {
                for id in r.released.drain(..) {
                    give(&mut self.blocks, id, next);
                }
                r.last = next
            }
        }
        self.pending.clear();
        self.trim();
        Some(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn vks_queue_locked(n: *mut u32, ws: *mut u64, wv: *mut u64, wst: *mut u32) {
    let mut s = state();
    if s.semaphore == 0 {
        return;
    }
    if vka_hung() != 0 {
        s.pending.clear();
        return;
    }
    let p = &s.pending;
    if !(p.tiles.is_empty() && p.tails.is_empty() && p.buffers.is_empty()) {
        let previous = s.signal;
        let result = s.submit();
        let rc = result.unwrap_or(-1);
        if rc == DEVICE_LOST {
            // SAFETY: the diagnostic is static and the callback takes neither lock.
            unsafe { vka_gpu_stuck(rc, c"a sparse bind batch".as_ptr()) }
        }
        if rc != 0 && s.failures < 8 {
            s.failures += 1;
            let op = if result.is_none() {
                "building batch"
            } else if s.signal == previous {
                "vkQueueSubmit"
            } else {
                "vkQueueBindSparse"
            };
            let p = &s.pending;
            red!(
                "sparse batch ({} tile, {} tail, {} buffer binds): {op} failed ({rc}), retrying next submission. Uploads before retry may be lost",
                p.tiles.len(),
                p.tails.len(),
                p.buffers.len()
            );
        }
    }
    if s.last != 0 {
        // SAFETY: caller holds the replay queue lock and reserves one extra wait.
        unsafe {
            let i = *n as usize;
            ws.add(i).write(s.semaphore);
            wv.add(i).write(s.last);
            wst.add(i).write(STAGE_ALL);
            *n += 1;
        }
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn vks_stats(out: *mut c_char, n: usize) {
    let s = state();
    let (blocks, used) = s.blocks.count();
    // SAFETY: replay supplies n writable bytes. Types match the C format string.
    unsafe {
        libc::snprintf(out,n,c"sparse images: %llu, %.0f MiB of address space; tiles %.1f MiB bound in %u blocks (%.0f MiB); %llu bind batches, %llu binds".as_ptr(),s.images.len() as u64,s.va as f64/MIB,used as f64*TILE as f64/MIB,blocks,vks_bytes_nolock() as f64/MIB,s.batches,s.binds);
    }
}
