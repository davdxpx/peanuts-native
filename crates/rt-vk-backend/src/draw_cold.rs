// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold setup, caching, and diagnostic helpers moved out of `vka_draw.c`.
//!
//! None of these functions run inside per-draw hot loops: they cover one-shot
//! classic render-pass policy, `VkRenderPass`/`VkFramebuffer` handle caches,
//! block-compressed and depth-colour shadow slot tables, shared-memory spill
//! dispatch chunking, numeric-class mismatch log deduplication, storage-buffer
//! range sizing, and vegetation/D16 profile key checks.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;

const BCSH_MAX: usize = 256;
const ZRT_MAX: usize = 16;
const CLASS_SEEN_CAP: usize = 4096;
const CLASS_SEEN_MAX: usize = 3072;
const CLASS_LOG_MAX: usize = 64;

/// Decides classic render passes once per run (`imagelessFramebuffer` required).
#[derive(Default)]
struct ClassicRpPolicy {
    decided: Option<bool>,
}

impl ClassicRpPolicy {
    fn resolve(
        &mut self,
        cfg_classic_rp: i32,
        policy_is_classic: bool,
        hal_default: bool,
        imageless: bool,
        log_fn: impl FnOnce(String),
    ) -> bool {
        if let Some(on) = self.decided {
            return on;
        }
        let want = if cfg_classic_rp >= 0 {
            cfg_classic_rp != 0
        } else if policy_is_classic {
            true
        } else {
            hal_default
        };
        let on = want && imageless;
        self.decided = Some(on);
        if on {
            log_fn("[vk] classic render passes (DM_VK_CLASSIC_RP)".into());
        } else if want {
            log_fn(
                "[RED] vk: classic render passes (DM_VK_CLASSIC_RP) need imagelessFramebuffer, which this device lacks: dynamic rendering"
                    .into(),
            );
        }
        on
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BcrtKey {
    fmt: i32,
    w: u32,
    h: u32,
    nl: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ZrtKey {
    fmt: i32,
    w: u32,
    h: u32,
    nl: u32,
    slot: u32,
}

struct ClassNoteState {
    seen: Vec<u64>,
    used: usize,
    logged: usize,
}

impl ClassNoteState {
    fn new() -> Self {
        Self {
            seen: vec![0; CLASS_SEEN_CAP],
            used: 0,
            logged: 0,
        }
    }

    fn take(&mut self, shader_key: u64, stage: i32, binding: u32, want: i32) -> bool {
        if self.logged >= CLASS_LOG_MAX {
            return false;
        }
        let h = (shader_key
            ^ ((stage as u64) << 56)
            ^ (u64::from(binding) << 40)
            ^ ((want as u64) << 38))
            | 1;
        let mut s = (h.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize;
        for _ in 0..CLASS_SEEN_CAP {
            let cur = self.seen[s];
            if cur == h {
                return false;
            }
            if cur == 0 {
                break;
            }
            s = (s + 1) & (CLASS_SEEN_CAP - 1);
        }
        self.used += 1;
        if self.used > CLASS_SEEN_MAX {
            self.logged = CLASS_LOG_MAX;
            return false;
        }
        self.seen[s] = h;
        true
    }

    fn mark_logged(&mut self) {
        self.logged = self.logged.saturating_add(1);
    }
}

static CLASSIC_POLICY: Mutex<ClassicRpPolicy> = Mutex::new(ClassicRpPolicy { decided: None });
static RP_CACHE: Mutex<Vec<(Vec<u8>, u64)>> = Mutex::new(Vec::new());
static FB_CACHE: Mutex<Option<HashMap<Vec<u8>, u64>>> = Mutex::new(None);
static FB_LOGGED_CAP: Mutex<usize> = Mutex::new(1024);
static BCRT_TABLE: Mutex<Vec<BcrtKey>> = Mutex::new(Vec::new());
static ZRT_TABLE: Mutex<Vec<ZrtKey>> = Mutex::new(Vec::new());
static CLASS_NOTES: Mutex<Option<ClassNoteState>> = Mutex::new(None);
static CS_ALIAS_SEEN: Mutex<Vec<(u64, u16)>> = Mutex::new(Vec::new());
static TBUF_GW_SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
static DFEED_SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
static MESH_LOG_SEEN: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
static BINDLOG_PAIRS: Mutex<Vec<(u64, u64, u32)>> = Mutex::new(Vec::new());
static BINDLOG_OVERFLOW: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Resolves and latches whether classic imageless render passes are enabled for
/// the entire run so pipelines and passes always agree.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_classic_rp_decide(
    cfg_classic_rp: i32,
    policy_is_classic: bool,
    hal_default: bool,
    imageless: bool,
) -> bool {
    let mut p = CLASSIC_POLICY.lock().unwrap_or_else(|e| e.into_inner());
    p.resolve(
        cfg_classic_rp,
        policy_is_classic,
        hal_default,
        imageless,
        |msg| rt_config::log::log(format_args!("{msg}")),
    )
}

/// Looks up a cached `VkRenderPass` handle by raw `rpkey` bytes. `0` = miss.
///
/// # Safety
///
/// `key` must point to `key_len` readable bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_rp_cache_get(key: *const u8, key_len: usize) -> u64 {
    if key.is_null() || key_len == 0 {
        return 0;
    }
    // SAFETY: caller guarantees `key_len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(key, key_len) };
    let table = RP_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    for (k, handle) in table.iter() {
        if k.as_slice() == bytes {
            return *handle;
        }
    }
    0
}

/// Inserts a newly created `VkRenderPass` handle under raw `rpkey` bytes.
///
/// # Safety
///
/// `key` must point to `key_len` readable bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_rp_cache_put(key: *const u8, key_len: usize, handle: u64) {
    if key.is_null() || key_len == 0 || handle == 0 {
        return;
    }
    // SAFETY: caller guarantees `key_len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(key, key_len) };
    let mut table = RP_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    for (k, _) in table.iter() {
        if k.as_slice() == bytes {
            return;
        }
    }
    table.push((bytes.to_vec(), handle));
    let n = table.len();
    drop(table);
    if n >= 256 && (n & (n - 1)) == 0 {
        rt_config::log::log(format_args!("[vk] classic render passes: {n} shapes"));
    }
}

/// Looks up a cached imageless `VkFramebuffer` handle by raw `fbkey` bytes. `0` = miss.
///
/// # Safety
///
/// `key` must point to `key_len` readable bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_fb_cache_get(key: *const u8, key_len: usize) -> u64 {
    if key.is_null() || key_len == 0 {
        return 0;
    }
    // SAFETY: caller guarantees `key_len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(key, key_len) };
    let guard = FB_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_ref() {
        if let Some(&h) = map.get(bytes) {
            return h;
        }
    }
    0
}

/// Inserts a newly created imageless `VkFramebuffer` handle under raw `fbkey` bytes.
///
/// # Safety
///
/// `key` must point to `key_len` readable bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_fb_cache_put(key: *const u8, key_len: usize, handle: u64) {
    if key.is_null() || key_len == 0 || handle == 0 {
        return;
    }
    // SAFETY: caller guarantees `key_len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(key, key_len) };
    let mut guard = FB_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    map.entry(bytes.to_vec()).or_insert(handle);
    let len = map.len();
    drop(guard);
    let mut cap = FB_LOGGED_CAP.lock().unwrap_or_else(|e| e.into_inner());
    if len * 2 > *cap {
        let next = (*cap).saturating_mul(2);
        *cap = next;
        drop(cap);
        rt_config::log::log(format_args!(
            "[vk] classic render passes: framebuffer table {next} entries"
        ));
    }
}

/// Computes block-aligned shadow dimensions for a block-compressed render target
/// level, rounding tail mips smaller than one block (e.g. `2x2`, `1x1`) up to one
/// whole block.
///
/// # Safety
///
/// `out_bw` and `out_bh` must be valid writable pointers when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_bc_block_dims(
    mw: u32,
    mh: u32,
    nbw: u32,
    nbh: u32,
    out_bw: *mut u32,
    out_bh: *mut u32,
) -> bool {
    if nbw == 0 || nbh == 0 || out_bw.is_null() || out_bh.is_null() {
        return false;
    }
    let bw = mw.max(1).div_ceil(nbw);
    let bh = mh.max(1).div_ceil(nbh);
    // SAFETY: caller provides writable pointers.
    unsafe {
        *out_bw = bw;
        *out_bh = bh;
    }
    true
}

/// Finds or allocates a slot index (`0..256`) for a BC render-target shadow.
/// Returns `-1` when the table is full.
///
/// # Safety
///
/// `is_new` must be valid when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_bcrt_slot(
    fmt: i32,
    w: u32,
    h: u32,
    nl: u32,
    is_new: *mut bool,
) -> i32 {
    let key = BcrtKey { fmt, w, h, nl };
    let mut table = BCRT_TABLE.lock().unwrap_or_else(|e| e.into_inner());
    for (idx, item) in table.iter().enumerate() {
        if *item == key {
            if !is_new.is_null() {
                // SAFETY: caller guarantees writable bool pointer.
                unsafe { *is_new = false };
            }
            return idx as i32;
        }
    }
    if table.len() >= BCSH_MAX {
        return -1;
    }
    let idx = table.len();
    table.push(key);
    if !is_new.is_null() {
        // SAFETY: caller guarantees writable bool pointer.
        unsafe { *is_new = true };
    }
    idx as i32
}

/// Finds or allocates a slot index (`0..16`) for a depth-as-colour shadow.
/// Returns `-1` when the table is full.
///
/// # Safety
///
/// `is_new` must be valid when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_zrt_slot(
    fmt: i32,
    w: u32,
    h: u32,
    nl: u32,
    slot: u32,
    is_new: *mut bool,
) -> i32 {
    let key = ZrtKey {
        fmt,
        w,
        h,
        nl,
        slot,
    };
    let mut table = ZRT_TABLE.lock().unwrap_or_else(|e| e.into_inner());
    for (idx, item) in table.iter().enumerate() {
        if *item == key {
            if !is_new.is_null() {
                // SAFETY: caller guarantees writable bool pointer.
                unsafe { *is_new = false };
            }
            return idx as i32;
        }
    }
    if table.len() >= ZRT_MAX {
        return -1;
    }
    let idx = table.len();
    table.push(key);
    if !is_new.is_null() {
        // SAFETY: caller guarantees writable bool pointer.
        unsafe { *is_new = true };
    }
    idx as i32
}

/// Returns true on milestone log counts for depth-as-colour shadow passes.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_zrt_milestone(n: u64) -> bool {
    n <= 8 || matches!(n, 100 | 1000 | 10_000 | 100_000 | 1_000_000)
}

/// Computes the byte capacity of the shared-memory spill buffer.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_spill_cap(spill_mb: u32, max_storage_range: u64, shared_max: u64) -> u64 {
    let mut cap = u64::from(spill_mb) << 20;
    if max_storage_range != 0 && cap > max_storage_range {
        cap = max_storage_range;
    }
    let min_slice = shared_max.saturating_mul(2);
    if cap < min_slice {
        cap = min_slice;
    }
    cap
}

/// Splits an `(x, y, z)` dispatch into contiguous workgroup chunks of at most
/// `ns` workgroups each, marking `barrier = true` before every chunk after the first.
///
/// # Safety
///
/// `emit` must be safe to call synchronously with `ctx`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_spill_dispatch(
    x: u32,
    y: u32,
    z: u32,
    ns: u64,
    ctx: *mut c_void,
    emit: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            bx: u32,
            by: u32,
            bz: u32,
            cx: u32,
            cy: u32,
            cz: u32,
            barrier: bool,
        ),
    >,
) {
    let Some(emit_fn) = emit else {
        return;
    };
    if x == 0 || y == 0 || z == 0 || ns == 0 {
        return;
    }
    let mut first = true;
    let mut send = |bx: u32, by: u32, bz: u32, cx: u32, cy: u32, cz: u32| {
        // SAFETY: caller provides valid callback and context for this call.
        unsafe { emit_fn(ctx, bx, by, bz, cx, cy, cz, !first) };
        first = false;
    };
    let xy = u64::from(x) * u64::from(y);
    if xy <= ns {
        let step = (ns / xy) as u32;
        let mut z0 = 0u32;
        while z0 < z {
            let cz = step.min(z - z0);
            send(0, 0, z0, x, y, cz);
            z0 = z0.saturating_add(step);
        }
    } else if u64::from(x) <= ns {
        let step = (ns / u64::from(x)) as u32;
        for zz in 0..z {
            let mut y0 = 0u32;
            while y0 < y {
                let cy = step.min(y - y0);
                send(0, y0, zz, x, cy, 1);
                y0 = y0.saturating_add(step);
            }
        }
    } else {
        let step = ns as u32;
        for zz in 0..z {
            for yy in 0..y {
                let mut x0 = 0u32;
                while x0 < x {
                    let cx = step.min(x - x0);
                    send(x0, yy, zz, cx, 1, 1);
                    x0 = x0.saturating_add(step);
                }
            }
        }
    }
}

/// Checks and records `(shader_key, stage, binding, want)` in the numeric-class
/// mismatch dedup table (capped at 3072 entries and 64 logged lines).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_class_note_take(
    shader_key: u64,
    stage: i32,
    binding: u32,
    want: i32,
) -> bool {
    let mut guard = CLASS_NOTES.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(ClassNoteState::new);
    state.take(shader_key, stage, binding, want)
}

/// Records that one numeric-class mismatch diagnostic line was emitted.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_class_note_logged() {
    let mut guard = CLASS_NOTES.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(ClassNoteState::new);
    state.mark_logged();
}

/// Returns true when `key` appears in `keys[..count]`.
///
/// # Safety
///
/// `keys` must point to `count` readable `u64` entries when `count > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_vkb_key_listed(keys: *const u64, count: usize, key: u64) -> bool {
    if keys.is_null() || count == 0 {
        return false;
    }
    // SAFETY: caller guarantees `count` readable keys.
    let slice = unsafe { std::slice::from_raw_parts(keys, count) };
    slice.contains(&key)
}

/// Returns true when a shader binding may be omitted by `vegetation_cut`.
/// Any writable, atomic, slotless, gmem-log, or unknown binding keeps the draw.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_veg_bind_safe(
    flags: u32,
    kind: u32,
    deny_flags: u32,
    gmem_log_kind: u32,
    unknown_kind: u32,
) -> bool {
    (flags & deny_flags) == 0 && kind != gmem_log_kind && kind != unknown_kind
}

/// Returns true when a vegetation-cut omission count should be logged.
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_veg_log_due(count: u64) -> bool {
    count == 1 || count % 4096 == 0
}

/// Evaluates whether an indirect-count multi-draw can be issued on the GPU.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn pn_vkb_mdi_gpu_ok(
    expand: bool,
    draw_count_feat: bool,
    enabled: bool,
    indexed: bool,
    n: u32,
    stride: u32,
    max_count: u32,
    has_fn: bool,
) -> bool {
    let min_stride = if indexed { 20 } else { 16 };
    !expand
        && draw_count_feat
        && enabled
        && has_fn
        && n > 0
        && stride >= min_stride
        && (stride & 3) == 0
        && n <= max_count
}

/// Deduplicates and logs a compute storage alias copy (up to 8 distinct pairs).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_cs_alias_log(key: u64, binding: u16, serial: u64, fmt: i32) {
    let mut seen = CS_ALIAS_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() >= 8 || seen.contains(&(key, binding)) {
        return;
    }
    seen.push((key, binding));
    drop(seen);
    rt_config::log::log(format_args!(
        "[vk] compute storage alias: shader {key:016x} binding {binding} (serial {serial} fmt {fmt}): reading from a copy (DM_VK_CS_IMG_ALIAS=0: in place)"
    ));
}

/// Deduplicates and logs a `tbuf gw` binding notice (up to 32 distinct entries).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn pn_vkb_tbuf_gw_log(
    frame: u64,
    key: u64,
    binding: u32,
    addr: u64,
    bytes: u64,
    path: i32,
    off: u32,
    al: u32,
    path_place: i32,
    path_gpu: i32,
) {
    let h = key ^ (u64::from(binding) << 8) ^ ((path as u64) << 4);
    let mut seen = TBUF_GW_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() >= 32 || seen.contains(&h) {
        return;
    }
    seen.push(h);
    drop(seen);
    let how = if path == path_place {
        "in place"
    } else if path == path_gpu {
        "through a copy made on the GPU before the dispatch"
    } else {
        "through the CPU's copy all the same, which may be stale: it cannot be viewed in place and is bound to a draw or is not in placed memory"
    };
    rt_config::log::log(format_args!(
        "[vk] tbuf gw: frame {frame} shader {key:016x} binding {binding}: the texel buffer at {addr:#x} ({bytes} bytes, offset % {al} = {off}) holds stores of work that is not done: read {how} (DM_VK_TBUF_GW=0: the CPU's copy)"
    ));
}

/// Deduplicates and logs a depth-feedback split (up to 16 fragment shaders).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_dfeed_log(key: u64, width: u32, height: u32) {
    let mut seen = DFEED_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() >= 16 || seen.contains(&key) {
        return;
    }
    seen.push(key);
    let count = seen.len();
    drop(seen);
    rt_config::log::log(format_args!(
        "[vk] depth feedback split: fragment {key:016x} samples the depth its pass wrote ({width} x {height}): the pass ends before it ({count} shaders so far; DM_VK_DEPTH_FEEDBACK_SPLIT=0: as before)"
    ));
}

/// Deduplicates and logs a `DM_VK_MESH_LOG` entry (up to 256 mesh/pixel pairs).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_mesh_log(
    task_key: u64,
    mesh_key: u64,
    frag_key: u64,
    indirect: bool,
    count: i32,
    per_prim: bool,
) {
    let mut seen = MESH_LOG_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() >= 256 || seen.contains(&(mesh_key, frag_key)) {
        return;
    }
    seen.push((mesh_key, frag_key));
    drop(seen);
    let kind = if indirect { "indirect" } else { "direct" };
    let prim_note = if per_prim {
        ", per-primitive outputs"
    } else {
        ""
    };
    rt_config::log::log(format_args!(
        "[vk] mesh draw: task {task_key:016x} mesh {mesh_key:016x} pixel {frag_key:016x}, {kind} {count} workgroups{prim_note}"
    ));
}

/// Tracks up to 12 `DM_VK_BIND_LOG` draws per `(vs, ps)` pair (64 pairs max).
/// Returns the 1-based draw number for the pair (`0` when suppressed).
#[unsafe(no_mangle)]
pub extern "C" fn pn_vkb_bindlog_pair_take(vs: u64, ps: u64) -> u32 {
    let mut pairs = BINDLOG_PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    for entry in pairs.iter_mut() {
        if entry.0 == vs && entry.1 == ps {
            if entry.2 < 12 {
                entry.2 += 1;
                return entry.2;
            }
            return 0;
        }
    }
    if pairs.len() < 64 {
        pairs.push((vs, ps, 1));
        return 1;
    }
    drop(pairs);
    let prev = BINDLOG_OVERFLOW.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if prev < 12 { prev + 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_rp_policy_and_imageless_requirement() {
        let mut logs = Vec::new();
        let mut p = ClassicRpPolicy::default();
        assert!(p.resolve(1, false, false, true, |m| logs.push(m)));
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains("classic render passes"));

        let mut p2 = ClassicRpPolicy::default();
        let mut logs2 = Vec::new();
        assert!(!p2.resolve(1, false, false, false, |m| logs2.push(m)));
        assert!(logs2[0].contains("imagelessFramebuffer"));

        let mut p3 = ClassicRpPolicy::default();
        assert!(p3.resolve(-1, true, false, true, |_| {}));

        let mut p4 = ClassicRpPolicy::default();
        assert!(!p4.resolve(0, true, true, true, |_| {}));

        let mut p5 = ClassicRpPolicy::default();
        assert!(p5.resolve(-1, false, true, true, |_| {}));
    }

    #[test]
    fn classic_rp_latch_decided_once_per_run() {
        let mut p = ClassicRpPolicy::default();
        assert!(p.resolve(1, false, false, true, |_| {}));
        // Even if later arguments ask for off or lack imageless, the run keeps its first choice.
        assert!(p.resolve(0, false, false, false, |_| {}));
    }

    #[test]
    fn bc_block_dims_rounds_tail_mips_up_to_one_block() {
        let (mut bw, mut bh) = (0, 0);
        // SAFETY: valid local output variables.
        unsafe {
            assert!(pn_vkb_bc_block_dims(16, 12, 4, 4, &mut bw, &mut bh));
            assert_eq!((bw, bh), (4, 3));
            assert!(pn_vkb_bc_block_dims(2, 2, 4, 4, &mut bw, &mut bh));
            assert_eq!((bw, bh), (1, 1));
            assert!(pn_vkb_bc_block_dims(1, 1, 4, 4, &mut bw, &mut bh));
            assert_eq!((bw, bh), (1, 1));
            assert!(pn_vkb_bc_block_dims(5, 9, 4, 4, &mut bw, &mut bh));
            assert_eq!((bw, bh), (2, 3));
            assert!(!pn_vkb_bc_block_dims(4, 4, 0, 4, &mut bw, &mut bh));
        }
    }

    #[test]
    fn spill_cap_and_dispatch_chunking_keep_order_and_barriers() {
        assert_eq!(pn_vkb_spill_cap(16, 64 << 20, 48 << 10), 16 << 20);
        assert_eq!(pn_vkb_spill_cap(32, 8 << 20, 48 << 10), 8 << 20);
        assert_eq!(pn_vkb_spill_cap(0, 0, 64 << 10), 128 << 10);

        #[derive(Default)]
        struct Rec(Vec<(u32, u32, u32, u32, u32, u32, bool)>);
        unsafe extern "C" fn cb(
            ctx: *mut c_void,
            bx: u32,
            by: u32,
            bz: u32,
            cx: u32,
            cy: u32,
            cz: u32,
            bar: bool,
        ) {
            // SAFETY: points to local `Rec`.
            let rec = unsafe { &mut *ctx.cast::<Rec>() };
            rec.0.push((bx, by, bz, cx, cy, cz, bar));
        }

        // Split on Z: 2*2=4 <= 8 -> step 2 along Z.
        let mut r1 = Rec::default();
        // SAFETY: local `r1` outlives the call.
        unsafe {
            pn_vkb_spill_dispatch(2, 2, 5, 8, (&mut r1 as *mut Rec).cast(), Some(cb));
        }
        assert_eq!(
            r1.0,
            vec![
                (0, 0, 0, 2, 2, 2, false),
                (0, 0, 2, 2, 2, 2, true),
                (0, 0, 4, 2, 2, 1, true),
            ]
        );

        // Split on X: x=5 > 2 -> step 2 along X.
        let mut r2 = Rec::default();
        // SAFETY: local `r2` outlives the call.
        unsafe {
            pn_vkb_spill_dispatch(5, 1, 1, 2, (&mut r2 as *mut Rec).cast(), Some(cb));
        }
        assert_eq!(
            r2.0,
            vec![
                (0, 0, 0, 2, 1, 1, false),
                (2, 0, 0, 2, 1, 1, true),
                (4, 0, 0, 1, 1, 1, true),
            ]
        );
    }

    #[test]
    fn class_note_dedups_and_caps_at_limit() {
        let mut st = ClassNoteState::new();
        assert!(st.take(0x1111, 1, 3, 2));
        assert!(!st.take(0x1111, 1, 3, 2));
        assert!(st.take(0x1111, 1, 4, 2));
        for _ in 0..CLASS_LOG_MAX {
            st.mark_logged();
        }
        assert!(!st.take(0x2222, 1, 5, 0));
    }

    #[test]
    fn key_listed_matches_d16_pass_end_keys() {
        let keys = [0xaaaa_1111u64, 0xbbbb_2222u64];
        // SAFETY: valid slice pointer and length.
        unsafe {
            assert!(pn_vkb_key_listed(keys.as_ptr(), keys.len(), 0xaaaa_1111));
            assert!(pn_vkb_key_listed(keys.as_ptr(), keys.len(), 0xbbbb_2222));
            assert!(!pn_vkb_key_listed(keys.as_ptr(), keys.len(), 0xcccc_3333));
            assert!(!pn_vkb_key_listed(std::ptr::null(), 0, 0xaaaa_1111));
        }
        let d_turnip =
            rt_gpu_hal::defaults::backend_defaults(&rt_gpu_hal::defaults::PnBackendDefaultsInput {
                backend: rt_gpu_hal::PnGpuBackend::TurnipAdreno as u8,
                driver_id: 0,
                driver_version: 0,
                adreno_740: false,
                adreno_810: false,
                adreno_735_750: false,
            });
        assert!(d_turnip.d16_depth_split);
        let d_qualcomm =
            rt_gpu_hal::defaults::backend_defaults(&rt_gpu_hal::defaults::PnBackendDefaultsInput {
                backend: rt_gpu_hal::PnGpuBackend::QualcommStock as u8,
                driver_id: 0,
                driver_version: 0,
                adreno_740: false,
                adreno_810: false,
                adreno_735_750: false,
            });
        assert!(!d_qualcomm.d16_depth_split);
    }

    #[test]
    fn vegetation_cut_rejects_writes_and_unknown_bindings() {
        let deny = 0x1 | 0x2 | 0x4;
        assert!(pn_vkb_veg_bind_safe(0, 1, deny, 9, 99));
        assert!(!pn_vkb_veg_bind_safe(0x1, 1, deny, 9, 99));
        assert!(!pn_vkb_veg_bind_safe(0x2, 1, deny, 9, 99));
        assert!(!pn_vkb_veg_bind_safe(0x4, 1, deny, 9, 99));
        assert!(!pn_vkb_veg_bind_safe(0, 9, deny, 9, 99));
        assert!(!pn_vkb_veg_bind_safe(0, 99, deny, 9, 99));
        assert!(pn_vkb_veg_log_due(1));
        assert!(!pn_vkb_veg_log_due(2));
        assert!(pn_vkb_veg_log_due(4096));
    }

    #[test]
    fn zrt_milestones_and_slot_caps_hold() {
        for n in 1..=8 {
            assert!(pn_vkb_zrt_milestone(n));
        }
        assert!(!pn_vkb_zrt_milestone(9));
        assert!(pn_vkb_zrt_milestone(100));
        assert!(pn_vkb_zrt_milestone(1_000_000));
        assert!(!pn_vkb_zrt_milestone(101));

        let mut is_new = false;
        // SAFETY: local bool out pointer.
        unsafe {
            let a = pn_vkb_zrt_slot(0x25, 64, 64, 1, 0, &mut is_new);
            assert!(is_new);
            let b = pn_vkb_zrt_slot(0x25, 64, 64, 1, 0, &mut is_new);
            assert!(!is_new);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn mdi_gpu_and_bindlog_pair_rules_hold() {
        assert!(pn_vkb_mdi_gpu_ok(
            false, true, true, false, 4, 16, 1024, true
        ));
        assert!(pn_vkb_mdi_gpu_ok(
            false, true, true, true, 4, 20, 1024, true
        ));
        assert!(!pn_vkb_mdi_gpu_ok(
            true, true, true, false, 4, 16, 1024, true
        ));
        assert!(!pn_vkb_mdi_gpu_ok(
            false, false, true, false, 4, 16, 1024, true
        ));
        assert!(!pn_vkb_mdi_gpu_ok(
            false, true, true, true, 4, 16, 1024, true
        ));
        assert!(!pn_vkb_mdi_gpu_ok(
            false, true, true, false, 4, 18, 1024, true
        ));
        assert!(!pn_vkb_mdi_gpu_ok(
            false, true, true, false, 0, 16, 1024, true
        ));
        assert!(!pn_vkb_mdi_gpu_ok(
            false, true, true, false, 1025, 16, 1024, true
        ));
        assert!(!pn_vkb_mdi_gpu_ok(
            false, true, true, false, 4, 16, 1024, false
        ));

        for expected in 1..=12u32 {
            assert_eq!(pn_vkb_bindlog_pair_take(0xabc1, 0xdef2), expected);
        }
        assert_eq!(pn_vkb_bindlog_pair_take(0xabc1, 0xdef2), 0);
        assert_eq!(pn_vkb_bindlog_pair_take(0xabc1, 0xdef3), 1);
    }
}
