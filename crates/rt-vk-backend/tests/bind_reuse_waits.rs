// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! The descriptor reuse of `DM_VK_BIND_REUSE` next to the replay's uniform buffers. `Replay` does what `bind_sets`,
//! `ubo_desc`, `ub_flush`, `vka_rp_ub_defer` and `vka_ub_forget` in `vka_draw.c` do, with the same queue and cache
//! functions, over a small guest memory. Each draw is checked against what a draw without the reuse binds.

use std::ptr::null;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rt_rendergraph::{
    PnRgUbQueue, pn_rg_ub_apply, pn_rg_ub_defer, pn_rg_ub_free, pn_rg_ub_memo_clear,
    pn_rg_ub_memo_find, pn_rg_ub_memo_prev, pn_rg_ub_memo_put, pn_rg_ub_overlaps, pn_rg_ub_reset,
};
use rt_vk_backend::bind_reuse::*;

const BASE: u64 = 0x5000_0000;
/// Uniform buffers from here on lie outside placed memory: `ubo_desc` binds a copy of the CPU's bytes.
const UNPLACED: u64 = BASE + 0x6000;
const MEMORY: usize = 0x8000;
const UB_RANGE: u64 = 65536;
const GUEST: u64 = 1;
const COPIES: u64 = 2;

/// The cache is the process's own, as in the replay: one test at a time.
static ALONE: Mutex<()> = Mutex::new(());

/// What the GPU reads through a uniform buffer descriptor.
#[derive(PartialEq)]
enum Reads {
    /// Guest memory when the draw runs.
    InPlace(u64),
    /// The bytes copied when the draw was recorded.
    Copy(Vec<u8>),
}

struct Replay {
    guest: Vec<u8>,
    q: Box<PnRgUbQueue>,
    /// Which copy each memo slot of the queue has.
    spans: [usize; 512],
    copies: Vec<Vec<u8>>,
    flushes: u64,
    barriers: u64,
    hits: u32,
    draws: u32,
    _alone: MutexGuard<'static, ()>,
}

impl Drop for Replay {
    fn drop(&mut self) {
        // SAFETY: the queue is this replay's own.
        unsafe { pn_rg_ub_free(&mut *self.q) }
    }
}

fn uniform(binding: u16, addr: u64, size: u64) -> PnVkbStageRes {
    PnVkbStageRes {
        what: 1,
        desc: 6,
        binding,
        addr,
        size,
        ..Default::default()
    }
}

impl Replay {
    fn new() -> Self {
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the only user of the cache, and all zero is an empty queue.
        let mut q: Box<PnRgUbQueue> = unsafe {
            pn_vkb_bind_reuse_reset();
            Box::new(std::mem::zeroed())
        };
        q.m_hash = 1;
        Self {
            guest: (0..MEMORY).map(|i| i as u8).collect(),
            q,
            spans: [0; 512],
            copies: Vec::new(),
            flushes: 1,
            barriers: 1,
            hits: 0,
            draws: 0,
            _alone: alone,
        }
    }

    fn cpu_write(&mut self, addr: u64, data: &[u8]) {
        let at = (addr - BASE) as usize;
        self.guest[at..at + data.len()].copy_from_slice(data);
    }

    /// `OP_WAIT_EVENT` / `OP_WAIT_SYNC` that holds already (`vka_ub_forget`): the pass stays open.
    fn wait(&mut self) {
        // SAFETY: the queue is this replay's own.
        unsafe { pn_rg_ub_memo_clear(&mut *self.q) }
    }

    fn barrier(&mut self) {
        self.barriers += 1;
    }

    fn flush(&mut self) {
        if self.q.n == 0 {
            return;
        }
        let guest = self.guest.as_mut_ptr();
        // SAFETY: as above; `guest` holds MEMORY bytes from BASE on.
        unsafe {
            pn_rg_ub_apply(&*self.q, BASE, guest, MEMORY);
            pn_rg_ub_reset(&mut *self.q);
        }
        self.flushes += 1;
    }

    /// `OP_UPDATE_UB`.
    fn update(&mut self, dst: u64, data: &[u8]) {
        let (n, mut changed) = (data.len() as u64, false);
        // SAFETY: as above; `data` holds `n` bytes.
        unsafe {
            if !pn_rg_ub_defer(&mut *self.q, dst, n, data.as_ptr(), &mut changed) {
                self.flush();
                self.cpu_write(dst, data);
                self.barrier();
            } else if changed {
                pn_vkb_bind_reuse_invalidate_ub(dst, n, UB_RANGE);
            }
        }
    }

    /// The bytes of the range as the GPU has them at this point of the submission.
    fn bytes(&self, addr: u64, size: u64) -> Vec<u8> {
        let at = (addr - BASE) as usize;
        let mut out = self.guest[at..at + size as usize].to_vec();
        // SAFETY: `out` holds `size` bytes.
        unsafe { pn_rg_ub_apply(&*self.q, addr, out.as_mut_ptr(), out.len()) }
        out
    }

    fn waits(&self, addr: u64, size: u64) -> bool {
        // SAFETY: a plain query.
        unsafe { pn_rg_ub_overlaps(&*self.q, addr, size) }
    }

    /// `ubo_desc`.
    fn describe(&mut self, r: &PnVkbStageRes) -> PnVkbVkBufInfo {
        let (addr, range) = (r.addr, r.size);
        let copy = if self.waits(addr, range) {
            let q = &raw mut *self.q;
            // SAFETY: the queue is this replay's own.
            let have = unsafe { pn_rg_ub_memo_find(q, addr, range, 0) };
            if have >= 0 {
                self.spans[have as usize]
            } else {
                // SAFETY: as above.
                let before = unsafe { pn_rg_ub_memo_prev(q, addr, range, 0) };
                let bytes = if before >= 0 {
                    let mut bytes = self.copies[self.spans[before as usize]].clone();
                    // SAFETY: `bytes` holds `range` bytes.
                    unsafe { pn_rg_ub_apply(q, addr, bytes.as_mut_ptr(), bytes.len()) }
                    bytes
                } else {
                    self.bytes(addr, range)
                };
                self.copies.push(bytes);
                // SAFETY: as above.
                let slot = unsafe { pn_rg_ub_memo_put(q, addr, range, 0) } as usize;
                self.q.m[slot].clean = 1;
                self.spans[slot] = self.copies.len() - 1;
                self.spans[slot]
            }
        } else if addr < UNPLACED {
            return PnVkbVkBufInfo {
                buffer: GUEST,
                offset: addr,
                range,
            };
        } else {
            self.copies.push(self.bytes(addr, range));
            self.copies.len() - 1
        };
        PnVkbVkBufInfo {
            buffer: COPIES,
            offset: copy as u64,
            range,
        }
    }

    /// `bind_sets` for one stage: what its descriptors read, and whether they were reused.
    fn draw(&mut self, stage: u32, shader_key: u64, res: &[PnVkbStageRes]) -> (Vec<Reads>, bool) {
        let n = res.len();
        let mut key = PnVkbStageKey {
            shader_key,
            trk_epoch: self.barriers,
            ub_flush_epoch: self.flushes,
            submission_id: 1,
            res_count: n as u32,
            ..Default::default()
        };
        let mut buffers = vec![PnVkbVkBufInfo::default(); n];
        let mut images = vec![PnVkbVkImgInfo::default(); n];
        let (mut texels, mut dims) = (vec![0u64; n], vec![0u8; n]);
        let mut packed = vec![PnVkbDescEntry::default(); n];
        let mut writes: Vec<PnVkbVkWrite> = res
            .iter()
            .zip(&buffers)
            .map(|(r, b)| PnVkbVkWrite {
                s_type: 35,
                _pad: 0,
                p_next: 0,
                dst_set: 0,
                dst_binding: r.binding.into(),
                dst_array_element: r.elem.into(),
                descriptor_count: 1,
                descriptor_type: r.desc.into(),
                p_image_info: null(),
                p_buffer_info: b,
                p_texel_buffer_view: null(),
            })
            .collect();
        let (mut count, mut entry) = (0, 0);
        // SAFETY: every array holds `n` items, and this is the only user of the cache.
        let hit = unsafe {
            pn_vkb_bind_reuse_lookup_vk(
                true,
                stage,
                &mut key,
                res.as_ptr(),
                n as u32,
                0,
                n as u32,
                writes.as_mut_ptr(),
                buffers.as_mut_ptr(),
                images.as_mut_ptr(),
                texels.as_mut_ptr(),
                dims.as_mut_ptr(),
                packed.as_mut_ptr(),
                &mut count,
                &mut entry,
            )
        };
        self.draws += 1;
        self.hits += u32::from(hit == PN_VKB_LOOKUP_HIT);
        if hit != PN_VKB_LOOKUP_HIT {
            for (b, r) in buffers.iter_mut().zip(res) {
                *b = self.describe(r);
            }
            if hit == PN_VKB_LOOKUP_MISS {
                // SAFETY: as above.
                unsafe {
                    pn_vkb_bind_reuse_store_vk(
                        stage,
                        &key,
                        res.as_ptr(),
                        n as u32,
                        0,
                        n as u32,
                        writes.as_ptr(),
                        dims.as_ptr(),
                        packed.as_mut_ptr(),
                        null(),
                        0,
                        false,
                    );
                }
            }
        }
        let reads = buffers
            .iter()
            .map(|b| match b.buffer {
                GUEST => Reads::InPlace(b.offset),
                _ => Reads::Copy(self.copies[b.offset as usize].clone()),
            })
            .collect();
        (reads, hit == PN_VKB_LOOKUP_HIT)
    }

    /// What the draw has to read: guest memory in place, or a copy of the bytes as they are now.
    fn right(&self, res: &[PnVkbStageRes]) -> Vec<Reads> {
        res.iter()
            .map(|r| {
                if r.addr < UNPLACED && !self.waits(r.addr, r.size) {
                    Reads::InPlace(r.addr)
                } else {
                    Reads::Copy(self.bytes(r.addr, r.size))
                }
            })
            .collect()
    }

    fn check(&mut self, stage: u32, shader: u64, res: &[PnVkbStageRes], what: &str) -> bool {
        let (reads, reused) = self.draw(stage, shader, res);
        assert!(
            reads == self.right(res),
            "{what}: older bytes are bound (reused: {reused})"
        );
        reused
    }
}

/// Four shadow cascades with one program and one block at one address: an inline update gives each its matrix, the CPU
/// writes the rest of the block and signals. The wait for that signal comes inside the pass and holds already.
#[test]
fn a_cascade_after_a_wait_reads_what_the_cpu_wrote_before_its_signal() {
    let mut r = Replay::new();
    let (block, split) = (BASE + 0x1000, BASE + 0x1040);
    let caster = [uniform(0, block, 0x100)];
    for cascade in 0..4u8 {
        r.update(block, &[cascade; 64]);
        assert!(!r.check(0, 0xca5c, &caster, "the cascade's first draw"));
        assert!(r.check(0, 0xca5c, &caster, "the cascade's second draw"));
    }
    r.cpu_write(split, &[0xee; 16]);
    r.wait();
    r.check(0, 0xca5c, &caster, "the first draw after the wait");
    assert!(r.check(0, 0xca5c, &caster, "the second draw after the wait"));
}

/// The same for a block outside placed memory, which is always bound as a copy of the CPU's bytes.
#[test]
fn a_copy_of_unplaced_memory_is_made_again_after_a_wait() {
    let mut r = Replay::new();
    let res = [uniform(0, UNPLACED + 0x100, 0x100)];
    r.check(0, 0xc0b1, &res, "before the wait");
    r.cpu_write(UNPLACED + 0x100, &[0xee; 16]);
    r.wait();
    r.check(0, 0xc0b1, &res, "after the wait");
}

/// A stage without uniform buffers keeps its set: a storage buffer is always bound in place.
#[test]
fn a_wait_keeps_the_sets_without_uniform_buffers() {
    let mut r = Replay::new();
    let res = [PnVkbStageRes {
        desc: 7,
        ..uniform(0, BASE, 0x100)
    }];
    assert!(!r.draw(0, 0x55b0, &res).1);
    r.wait();
    assert!(r.draw(0, 0x55b0, &res).1);
}

/// Random updates, waits, pass ends and draws. The CPU writes only before a wait, as a game that signals does.
#[test]
fn a_reused_set_reads_what_a_new_one_would() {
    let mut r = Replay::new();
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) % n
    };
    for step in 0..60_000u32 {
        let fill = [step as u8; 0x180];
        match rnd(100) {
            0..12 => {
                let n = 16 * (1 + rnd(24));
                r.update(
                    BASE + 16 * rnd((UNPLACED - BASE - n) / 16),
                    &fill[..n as usize],
                );
            }
            12..14 => {
                let at = BASE + 16 * rnd(MEMORY as u64 / 16 - 16);
                r.cpu_write(at, &fill[..16 * (1 + rnd(16) as usize)]);
                r.wait();
            }
            14 => r.flush(),
            15 => r.barrier(),
            _ => {
                let shader = rnd(24);
                let blocks = MEMORY as u64 / 0x100 - 4;
                let res: Vec<_> = (0..1 + shader % 3)
                    .map(|b| {
                        let at = (shader * 7 + b * 29 + 40 * rnd(2)) % blocks;
                        uniform(b as u16, BASE + 0x100 * at, 0x100 << (shader % 3))
                    })
                    .collect();
                for _ in 0..1 + rnd(3) {
                    r.check(
                        (shader % 2) as u32,
                        shader + 1,
                        &res,
                        &format!("step {step}"),
                    );
                }
            }
        }
    }
    assert!(
        r.hits * 4 > r.draws,
        "only {} of {} draws were reused",
        r.hits,
        r.draws
    );
}
