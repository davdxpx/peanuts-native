// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Measuring only: which images the GPU drew went, why, and which texture is sampled afterwards without them.
//!
//! What the GPU draws is in the image alone; most of it is never written back into the texture's storage. A texture that is
//! sampled for the first time, or again after its image went, starts from that storage. Every such first use is logged with
//! the texture IDs that name it, the end of its own last image, and the drawn images that lay or lie over its storage.
//!
//! The caller of everything here holds the cache's lock.

use super::lifetime::cache;
use super::registry::named;
use super::{Tex, tex};
use crate::diag::cfmt::Hex;
use rt_texture::content::PnTexFirstUse;
use rt_texture::image::PnTexImg;
use std::collections::{HashSet, VecDeque};
use std::fmt::Write;
use std::sync::Mutex;

/// How many ended images are remembered, and how many lines are written.
const KEPT: usize = 4096;
const LINES: u32 = 400;
/// How many images one line names beside the texture's own.
const NAMED: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    /// `nvnTextureFinalize`.
    Finalize,
    PoolFinalize,
    /// Any other: evicted, replaced.
    Other,
}

/// An image the GPU drew, as it ended.
#[derive(Clone, Copy, Debug)]
struct Ended {
    /// Its address while it is still there, 0 = it went.
    image: usize,
    serial: u64,
    storage: [u64; 2],
    bytes: u64,
    shape: Shape,
    why: End,
    /// The frames of its end, of its going and of the GPU's last write.
    end: u64,
    gone: u64,
    drawn: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape([u32; 4], i32);

impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Shape([w, h, d, levels], format) = *self;
        write!(
            f,
            "{w}x{h}x{d} levels {levels} format {}",
            Hex(u64::from(format as u32))
        )
    }
}

struct Lost {
    ended: VecDeque<Ended>,
    /// The frame of the next census.
    due: u64,
    lines: u32,
}

static LOST: Mutex<Lost> = Mutex::new(Lost {
    ended: VecDeque::new(),
    due: 0,
    lines: 0,
});

impl Lost {
    /// `e` ended; or it goes now, and its end was noted before.
    fn note(&mut self, e: Ended, goes: bool) {
        let known = self.ended.iter_mut().rev().find(|o| o.image == e.image);
        if goes {
            if let Some(o) = known {
                (o.image, o.gone) = (0, e.end);
                return;
            }
        }
        if self.ended.len() == KEPT {
            self.ended.pop_front();
        }
        let (image, gone) = if goes { (0, e.end) } else { (e.image, 0) };
        self.ended.push_back(Ended { image, gone, ..e });
    }

    /// The image at `image` has a texture again.
    fn taken(&mut self, image: usize) {
        self.ended.retain(|o| o.image != image);
    }

    /// The newest end of an image of the texture `serial`, and the newest ones of others over `storage`.
    fn of(&self, serial: u64, storage: [u64; 2]) -> (Option<Ended>, Vec<Ended>) {
        let newest = || self.ended.iter().rev().copied();
        let own = newest().find(|o| o.serial == serial);
        let over = newest()
            .filter(|o| o.serial != serial && meet(o.storage, storage))
            .take(NAMED)
            .collect();
        (own, over)
    }
}

fn meet(a: [u64; 2], b: [u64; 2]) -> bool {
    a[0] < b[0] + b[1] && b[0] < a[0] + a[1]
}

fn shape(im: &PnTexImg) -> Shape {
    Shape(
        [im.d.width, im.d.height, im.d.depth, im.d.levels].map(|v| v as u32),
        im.d.format,
    )
}

fn lost() -> std::sync::MutexGuard<'static, Lost> {
    LOST.lock().unwrap_or_else(|e| e.into_inner())
}

/// The texture `serial` lets go of `im` for `why`; `goes`: nothing refers to the image any more.
pub(super) fn ends(t: &Tex, im: &PnTexImg, serial: u64, why: End, goes: bool) {
    if im.gpu_owned == 0 || im.mem.is_null() || !im.par.is_null() {
        return;
    }
    let e = Ended {
        image: std::ptr::from_ref(im).addr(),
        serial,
        storage: [im.mem.addr() as u64, im.L.size],
        bytes: im.bytes,
        shape: shape(im),
        why,
        end: t.frame(),
        gone: 0,
        drawn: im.wr_last,
    };
    lost().note(e, goes);
}

pub(super) fn taken(im: *const PnTexImg) {
    lost().taken(im.addr());
}

/// Every 600 frames: what it would take to keep the drawn images that went although a texture ID of a live pool names them,
/// and how much of that no newer drawn image lies over.
pub(super) unsafe fn census(t: &Tex) {
    let frame = t.frame();
    let mut l = lost();
    if frame < l.due {
        return;
    }
    l.due = frame + 600;
    // SAFETY: the caller holds the cache's lock, here and below.
    let named = unsafe { t.named_serials() };
    let mut seen = HashSet::new();
    let newest = l.ended.iter().rev();
    let kept: Vec<&Ended> = newest
        .filter(|e| e.gone != 0 && named.contains(&e.serial) && seen.insert(e.serial))
        .collect();
    // SAFETY: as above: live images are valid.
    let live: Vec<&PnTexImg> = unsafe { (*cache()).live().iter().map(|&im| &*im).collect() };
    let covered = |e: &Ended| {
        live.iter().any(|im| {
            im.gpu_owned != 0
                && im.wr_last > e.drawn
                && meet([im.mem.addr() as u64, im.L.size], e.storage)
        })
    };
    let line = [End::Finalize, End::Other].map(|why| {
        let all = || kept.iter().filter(|e| e.why == why);
        let free = || all().filter(|e| !covered(e));
        let mib = |bytes: u64| bytes as f64 / 1_048_576.0;
        format!(
            "{why:?} {} ({:.1} MiB), without a newer one over them {} ({:.1} MiB)",
            all().count(),
            mib(all().map(|e| e.bytes).sum()),
            free().count(),
            mib(free().map(|e| e.bytes).sum())
        )
    });
    t.log(format!(
        "lost image census: frame {frame}: drawn images that went and that a live texture ID names: {}; {}; {} live images, {:.0} MiB",
        line[0],
        line[1],
        live.len(),
        live.iter().map(|im| im.bytes).sum::<u64>() as f64 / 1_048_576.0
    ));
}

/// The texture `u` is sampled or copied from for the first time, and has no image. `empty`: its storage is all zero.
pub(super) unsafe fn first_use(u: &PnTexFirstUse, empty: bool) {
    // SAFETY: the caller holds the cache's lock.
    let (Some(t), Some((ids, mem, size))) = (tex(), unsafe { named(u.serial) }) else {
        return;
    };
    let storage = [mem, size];
    let mut l = lost();
    let (own, over) = l.of(u.serial, storage);
    if (own.is_none() && !empty) || l.lines == LINES {
        return;
    }
    l.lines += 1;
    drop(l);
    let is = Shape([u.width, u.height, u.depth, u.levels], u.format);
    let mut line = format!(
        "lost image: frame {}: texture IDs {ids:?} serial {} {is} flags {} storage {}+{}, {}, first use a {}: ",
        t.frame(),
        u.serial,
        Hex(u.flags.into()),
        Hex(mem),
        Hex(size),
        if empty { "all zero" } else { "with data" },
        if u.sampled { "sample" } else { "copy source" },
    );
    let went = |o: &Ended| {
        format!(
            "{:?} in frame {}, gone {}, drawn {}",
            o.why, o.end, o.gone, o.drawn
        )
    };
    match &own {
        Some(o) => line += &format!("its drawn image ended ({})", went(o)),
        None => line += "no drawn image of it ended",
    }
    for o in &over {
        let _ = write!(
            line,
            "; ended over it: serial {} {} ({})",
            o.serial,
            o.shape,
            went(o)
        );
    }
    // SAFETY: as above: live images are valid.
    let live = unsafe { (*cache()).live().iter().map(|&im| &*im) };
    let over =
        |im: &&PnTexImg| im.gpu_owned != 0 && meet([im.mem.addr() as u64, im.L.size], storage);
    for im in live.filter(over).take(NAMED) {
        let _ = write!(
            line,
            "; live over it: serial {} {} (drawn {}, used {})",
            im.serial,
            shape(im),
            im.wr_last,
            im.last_frame
        );
    }
    t.log(line);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(image: usize, serial: u64, start: u64, end: u64) -> Ended {
        Ended {
            image,
            serial,
            storage: [start, 0x100],
            bytes: 1,
            shape: Shape([1; 4], 1),
            why: End::Finalize,
            end,
            gone: 0,
            drawn: 1,
        }
    }

    #[test]
    fn an_image_that_lingers_goes_later_under_its_texture() {
        let mut l = Lost {
            ended: VecDeque::new(),
            due: 0,
            lines: 0,
        };
        l.note(ended(7, 1, 0x1000, 10), false);
        l.note(ended(7, 9, 0x1000, 13), true);
        l.note(ended(8, 2, 0x1080, 20), true);
        l.note(ended(9, 3, 0x1100, 21), false);
        let (own, over) = l.of(1, [0x1000, 0x100]);
        let own = own.unwrap();
        assert_eq!((own.end, own.gone, own.image), (10, 13, 0));
        assert_eq!(over.iter().map(|o| o.serial).collect::<Vec<_>>(), [2]);
        // the same address again is another image
        l.note(ended(7, 4, 0x1000, 30), true);
        assert_eq!(l.of(1, [0; 2]).0.unwrap().gone, 13);
        // one a texture took over did not end
        l.taken(9);
        assert!(l.of(3, [0; 2]).0.is_none());
    }
}
