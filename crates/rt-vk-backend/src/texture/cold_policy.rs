// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Pure decision, planning, and formatting helpers for the cold paths of
//! `engine/gfx/vk_android/vka_tex.c` (`vka_tex_follow_line`, `vka_tex_csa_probe`,
//! `vka_tex_alias_copy`, `vka_tex_prepare`, `vka_tex_demote_astc`).

#![forbid(unsafe_code)]
#![cfg_attr(
    not(any(target_os = "android", feature = "c-host", test)),
    allow(dead_code)
)]

use core::fmt::Write as _;

/// Maximum compute storage bindings probed together by `vka_tex_csa_probe`.
pub const CSA_MAX_BINDS: usize = 32;

/// Number of scratch slots in the compute-storage-alias cache (`VKA_CSA_CACHE` in `pn_texture.h`).
#[cfg_attr(not(any(target_os = "android", feature = "c-host")), allow(dead_code))]
pub const CSA_CACHE_SLOTS: usize = 8;

/// Number of `PN_TF_*` texture-follow counters (`engine/include/pn_texture.h`).
pub const TF_N: usize = 9;
pub const TF_FIRST_KEY: usize = 0;
pub const TF_FIRST: usize = 1;
pub const TF_FIRST_EMPTY: usize = 2;
pub const TF_FIRST_GPU: usize = 3;
pub const TF_FLUSH_NEW: usize = 4;
pub const TF_FLUSH_REDO: usize = 5;
pub const TF_FLUSH_GPU: usize = 6;
pub const TF_REUP: usize = 7;
pub const TF_SKIP_GPU: usize = 8;

/// Vulkan constants matching `third_party/vulkan-headers/include/vulkan/vulkan_core.h`.
pub const VK_IMAGE_VIEW_TYPE_CUBE: i32 = 3;
pub const VK_IMAGE_VIEW_TYPE_CUBE_ARRAY: i32 = 6;
pub const VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT: u32 = 0x0000_0002;
pub const VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT: u32 = 0x0000_0008;
pub const VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT: u32 = 0x0000_0010;
pub const VK_IMAGE_CREATE_EXTENDED_USAGE_BIT: u32 = 0x0000_0100;

/// GPU write record kind (`enum { GW_COPY, GW_FILL, GW_UPDATE, GW_OPAQUE }` in `vka_tex.c`).
pub const GW_COPY: u32 = 0;
pub const GW_FILL: u32 = 1;
pub const GW_UPDATE: u32 = 2;

/// One binding's metadata gathered under `g_tmu` by `vka_tex_csa_probe`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CsaProbeInput {
    pub live: u8,
    pub rw: u8,
    pub has_map: u8,
    pub _pad: u8,
    pub owner: u64,
    pub serial: u64,
    pub mem_lo: u64,
    pub mem_hi: u64,
}

/// Candidate aliasing bitmasks computed by [`compute_csa_candidates`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CsaCandidates {
    /// Bindings participating in at least one potentially aliasing (read, write) pair.
    pub cand_mask: u32,
    /// Subset of `cand_mask` without an existing `smap_ent` that must be materialized.
    pub get_mask: u32,
}

/// Computes which storage bindings can alias a written binding in the same dispatch.
///
/// Mirrors `vka_tex_csa_probe`'s exact rules:
/// - Only up to [`CSA_MAX_BINDS`] (32) bindings are examined.
/// - Two live bindings where `i` is read-only (`rw == 0`) and `j` is written (`rw != 0`, `j != i`):
///   - If both have map entries, they may alias only if both have non-zero equal owners.
///   - If either has a map entry with a null owner, they cannot alias.
///   - Otherwise they may alias if serials match or their non-empty memory ranges overlap.
pub fn compute_csa_candidates(inputs: &[CsaProbeInput]) -> CsaCandidates {
    let nb = inputs.len().min(CSA_MAX_BINDS);
    let mut cand: u32 = 0;
    for i in 0..nb {
        let a = inputs[i];
        if a.rw != 0 || a.live == 0 {
            continue;
        }
        for (j, &b) in inputs.iter().enumerate().take(nb) {
            if j == i || b.rw == 0 || b.live == 0 {
                continue;
            }
            let may = if a.has_map != 0 && b.has_map != 0 {
                a.owner != 0 && a.owner == b.owner
            } else if (a.has_map != 0 && a.owner == 0) || (b.has_map != 0 && b.owner == 0) {
                false
            } else {
                a.serial == b.serial
                    || (a.mem_lo != 0
                        && b.mem_lo != 0
                        && a.mem_lo < b.mem_hi
                        && b.mem_lo < a.mem_hi)
            };
            if may {
                cand |= (1u32 << i) | (1u32 << j);
            }
        }
    }
    let mut get_mask: u32 = 0;
    for (k, &inp) in inputs.iter().enumerate().take(nb) {
        if (cand & (1u32 << k)) != 0 && inp.has_map == 0 {
            get_mask |= 1u32 << k;
        }
    }
    CsaCandidates {
        cand_mask: cand,
        get_mask,
    }
}

/// Computes `VkImageCreateFlags` for a compute-storage-alias scratch image.
pub fn csa_image_flags(img_f: u32, view_f: u32, view_type: i32, img_feats: u32) -> u32 {
    let mut flags = if view_f != img_f {
        VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT
    } else {
        0
    };
    if (img_feats & VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT) == 0 {
        flags |= VK_IMAGE_CREATE_EXTENDED_USAGE_BIT;
    }
    if view_type == VK_IMAGE_VIEW_TYPE_CUBE || view_type == VK_IMAGE_VIEW_TYPE_CUBE_ARRAY {
        flags |= VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT;
    }
    flags
}

/// Whether `vka_tex_alias_copy` can create a scratch view for `(view_f, view_feats, src_img)`.
pub fn csa_view_usable(view_f: u32, view_feats: u32, src_img: u64) -> bool {
    view_f != 0 && (view_feats & VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT) != 0 && src_img != 0
}

/// Snapshot of cumulative texture-follow and dirty-tracker counters for `vka_tex_follow_line`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FollowSnap {
    pub frame: u64,
    pub counts: [u64; TF_N],
    pub faults: u64,
    pub mprotect_calls: u64,
    pub mprotect_pages: u64,
    pub mprotect_ns: u64,
    pub upload_bytes: u64,
    pub flush_marked: u64,
}

/// Formats the delta summary line for `vka_tex_follow_line`, or `None` on the first window / non-advancing frame.
#[allow(clippy::too_many_arguments)]
pub fn format_follow_line(
    prev: &FollowSnap,
    cur: &FollowSnap,
    mode: i32,
    kf: i32,
    kd: i32,
    tf_f: i32,
    tf_d: i32,
    fl_reg: u64,
    ntrk: i32,
    ntf: i32,
    ngw: i32,
) -> Option<String> {
    if prev.frame == 0 || cur.frame <= prev.frame {
        return None;
    }
    let nf = (cur.frame - prev.frame) as f64;
    let dc = |idx: usize| cur.counts[idx].wrapping_sub(prev.counts[idx]) as f64 / nf;
    let mut s = String::with_capacity(384);
    let _ = write!(
        s,
        "texture follow up to frame {}: mode {} (profile keys flush {} dirty {}, in force {} / {}); \
per frame: first uses tracked {:.2} by a key, {:.2} by the rule ({:.2} empty), declined over GPU content {:.2}; \
flushes marked {:.2} (registered {}; rule: before first use {:.2}, after {:.2}, declined {:.2}); \
rule re-uploads {:.2}, declined after a GPU write {:.2}; write faults {:.1}, mprotect calls {:.1} pages {:.1} ms {:.3}; \
uploads {:.2} MB; tracked images {} ({} by the rule), GPU-written ranges {}",
        cur.frame,
        mode,
        kf,
        kd,
        tf_f,
        tf_d,
        dc(TF_FIRST_KEY),
        dc(TF_FIRST),
        dc(TF_FIRST_EMPTY),
        dc(TF_FIRST_GPU),
        cur.flush_marked.wrapping_sub(prev.flush_marked) as f64 / nf,
        fl_reg,
        dc(TF_FLUSH_NEW),
        dc(TF_FLUSH_REDO),
        dc(TF_FLUSH_GPU),
        dc(TF_REUP),
        dc(TF_SKIP_GPU),
        cur.faults.wrapping_sub(prev.faults) as f64 / nf,
        cur.mprotect_calls.wrapping_sub(prev.mprotect_calls) as f64 / nf,
        cur.mprotect_pages.wrapping_sub(prev.mprotect_pages) as f64 / nf,
        cur.mprotect_ns.wrapping_sub(prev.mprotect_ns) as f64 / 1e6 / nf,
        cur.upload_bytes.wrapping_sub(prev.upload_bytes) as f64 / 1_048_576.0 / nf,
        ntrk,
        ntf,
        ngw,
    );
    Some(s)
}

/// Urgent OS memory-trim plan for `vka_tex_prepare`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrepareUrgentPlan {
    pub drain_after: bool,
    pub trim_aggressive: bool,
    pub scratch_budget: u64,
}

/// Computes the memory-trim plan for `vka_tex_prepare` when OS trim pressure is urgent.
/// `level >= 15` corresponds to Android `TRIM_MEMORY_RUNNING_CRITICAL` / `TRIM_MEMORY_COMPLETE`.
pub fn plan_prepare_urgent(urgent: bool, level: i32) -> Option<PrepareUrgentPlan> {
    if !urgent {
        return None;
    }
    let aggressive = level >= 15;
    Some(PrepareUrgentPlan {
        drain_after: true,
        trim_aggressive: aggressive,
        scratch_budget: if aggressive { 0 } else { 16u64 << 20 },
    })
}

/// Whether `vka_tex_prepare` must drain queued BC alias copies from previous submissions
/// before recording the current submission's commands (bindless fallback for `r[i].tid == 0`).
pub fn prepare_alias_drain_needed(queued_copies: i64) -> bool {
    queued_copies != 0
}

/// Human-readable GPU write kind label matching `vka_tex_prepare`'s log line.
pub fn gw_entry_kind_name(kind: u32) -> &'static str {
    match kind {
        GW_COPY => "copy",
        GW_FILL => "fill",
        GW_UPDATE => "inline update",
        _ => "store",
    }
}

/// Formats the periodic NaN-scan summary line emitted every 600 calls to `vka_tex_prepare`.
pub fn format_gw_nan_summary(
    kinds: [u64; 4],
    gml_pages: u64,
    gml_full: u64,
    gml_none: u64,
    gw_late: u64,
) -> String {
    format!(
        "NaN scan: GPU writes into guest memory done so far: {} copies, {} fills, {} inline updates, {} stores / texture -> buffer copies ({} pages from raw global memory logs, {} logs full, {} without a log); textures re-uploaded after them {}",
        kinds[0], kinds[1], kinds[2], kinds[3], gml_pages, gml_full, gml_none, gw_late
    )
}

/// Inputs to the `vka_tex_prepare` full-scan clock gate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrepareScanClocks {
    pub dirty_now: u64,
    pub sparse_gen: u64,
    pub video_writes: u64,
    pub video_epoch: u64,
}

/// Decides whether `vka_tex_prepare` should run a full scan of live images.
pub fn should_run_prepare_scan(
    prev: &PrepareScanClocks,
    cur: &PrepareScanClocks,
    wbf_wait: bool,
    hot_active_count: usize,
) -> (bool, bool) {
    let vid_new = cur.video_writes != prev.video_writes || cur.video_epoch != prev.video_epoch;
    let full_scan = cur.dirty_now != prev.dirty_now || cur.sparse_gen != prev.sparse_gen || vid_new;
    (full_scan || wbf_wait || hot_active_count != 0, full_scan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_line_formats_deltas_and_skips_first_or_non_advancing_frame() {
        let mut prev = FollowSnap::default();
        let cur = FollowSnap {
            frame: 100,
            counts: [10, 20, 4, 2, 6, 8, 2, 12, 4],
            faults: 50,
            mprotect_calls: 20,
            mprotect_pages: 40,
            mprotect_ns: 2_000_000,
            upload_bytes: 2 * 1_048_576,
            flush_marked: 10,
        };
        assert!(format_follow_line(&prev, &cur, 1, 1, 0, 1, 0, 99, 5, 3, 2).is_none());
        prev.frame = 100;
        assert!(format_follow_line(&prev, &cur, 1, 1, 0, 1, 0, 99, 5, 3, 2).is_none());
        prev.frame = 90;
        let line = format_follow_line(&prev, &cur, 2, 1, 0, 1, 0, 7, 5, 3, 2).unwrap();
        assert!(line.contains("frame 100: mode 2 (profile keys flush 1 dirty 0, in force 1 / 0)"));
        assert!(line.contains("first uses tracked 1.00 by a key, 2.00 by the rule (0.40 empty), declined over GPU content 0.20"));
        assert!(line.contains("flushes marked 1.00 (registered 7; rule: before first use 0.60, after 0.80, declined 0.20)"));
        assert!(line.contains("rule re-uploads 1.20, declined after a GPU write 0.40"));
        assert!(line.contains("write faults 5.0, mprotect calls 2.0 pages 4.0 ms 0.200"));
        assert!(
            line.contains(
                "uploads 0.20 MB; tracked images 5 (3 by the rule), GPU-written ranges 2"
            )
        );
    }

    #[test]
    fn csa_candidates_detect_owner_serial_and_mem_overlap_and_skip_unaliased() {
        let base = CsaProbeInput::default();
        // Empty and non-aliased disjoint ranges return 0.
        assert_eq!(compute_csa_candidates(&[]), CsaCandidates::default());
        let disjoint = [
            CsaProbeInput {
                live: 1,
                rw: 0,
                serial: 1,
                mem_lo: 0x100,
                mem_hi: 0x200,
                ..base
            },
            CsaProbeInput {
                live: 1,
                rw: 1,
                serial: 2,
                mem_lo: 0x200,
                mem_hi: 0x300,
                ..base
            },
        ];
        assert_eq!(compute_csa_candidates(&disjoint), CsaCandidates::default());

        // Same owner with maps -> both candidate, neither in get_mask.
        let same_owner = [
            CsaProbeInput {
                live: 1,
                rw: 0,
                has_map: 1,
                owner: 0xabc,
                serial: 10,
                ..base
            },
            CsaProbeInput {
                live: 1,
                rw: 1,
                has_map: 1,
                owner: 0xabc,
                serial: 11,
                ..base
            },
        ];
        assert_eq!(
            compute_csa_candidates(&same_owner),
            CsaCandidates {
                cand_mask: 0b11,
                get_mask: 0
            }
        );

        // One mapped with null owner suppresses aliasing even if serial matches.
        let null_owner = [
            CsaProbeInput {
                live: 1,
                rw: 0,
                has_map: 1,
                owner: 0,
                serial: 7,
                ..base
            },
            CsaProbeInput {
                live: 1,
                rw: 1,
                has_map: 0,
                owner: 0,
                serial: 7,
                ..base
            },
        ];
        assert_eq!(
            compute_csa_candidates(&null_owner),
            CsaCandidates::default()
        );

        // Unmapped overlapping memory ranges -> both candidate AND both in get_mask.
        let overlap = [
            CsaProbeInput {
                live: 1,
                rw: 0,
                serial: 1,
                mem_lo: 0x100,
                mem_hi: 0x250,
                ..base
            },
            CsaProbeInput {
                live: 1,
                rw: 1,
                serial: 2,
                mem_lo: 0x200,
                mem_hi: 0x300,
                ..base
            },
            CsaProbeInput {
                live: 1,
                rw: 0,
                serial: 3,
                mem_lo: 0x900,
                mem_hi: 0xa00,
                ..base
            },
        ];
        assert_eq!(
            compute_csa_candidates(&overlap),
            CsaCandidates {
                cand_mask: 0b011,
                get_mask: 0b011
            }
        );

        // Same serial with one mapped and one unmapped -> only unmapped in get_mask.
        let mixed = [
            CsaProbeInput {
                live: 1,
                rw: 0,
                has_map: 1,
                owner: 0x55,
                serial: 42,
                ..base
            },
            CsaProbeInput {
                live: 1,
                rw: 1,
                has_map: 0,
                serial: 42,
                ..base
            },
        ];
        assert_eq!(
            compute_csa_candidates(&mixed),
            CsaCandidates {
                cand_mask: 0b11,
                get_mask: 0b10
            }
        );
    }

    #[test]
    fn csa_image_flags_and_view_usability() {
        assert_eq!(
            csa_image_flags(10, 10, 1, VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT),
            0
        );
        assert_eq!(
            csa_image_flags(10, 20, VK_IMAGE_VIEW_TYPE_CUBE, 0),
            VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT
                | VK_IMAGE_CREATE_EXTENDED_USAGE_BIT
                | VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT
        );
        assert_eq!(
            csa_image_flags(
                10,
                10,
                VK_IMAGE_VIEW_TYPE_CUBE_ARRAY,
                VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT
            ),
            VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT
        );
        assert!(!csa_view_usable(0, VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT, 1));
        assert!(!csa_view_usable(37, 0, 1));
        assert!(!csa_view_usable(37, VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT, 0));
        assert!(csa_view_usable(
            37,
            VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT,
            0x99
        ));
    }

    #[test]
    fn prepare_urgent_plan_levels_and_alias_drain_fallback() {
        assert!(plan_prepare_urgent(false, 80).is_none());
        assert_eq!(
            plan_prepare_urgent(true, 10),
            Some(PrepareUrgentPlan {
                drain_after: true,
                trim_aggressive: false,
                scratch_budget: 16u64 << 20,
            })
        );
        assert_eq!(
            plan_prepare_urgent(true, 15),
            Some(PrepareUrgentPlan {
                drain_after: true,
                trim_aggressive: true,
                scratch_budget: 0,
            })
        );
        // Bindless fallback drain (ledger L2963): drains only when queued copies are non-zero.
        assert!(!prepare_alias_drain_needed(0));
        assert!(prepare_alias_drain_needed(1));
        assert!(prepare_alias_drain_needed(3));
    }

    #[test]
    fn prepare_scan_gate_and_gw_summary_and_astc_bl_addr() {
        let prev = PrepareScanClocks {
            dirty_now: 1,
            sparse_gen: 2,
            video_writes: 3,
            video_epoch: 4,
        };
        assert_eq!(
            should_run_prepare_scan(&prev, &prev, false, 0),
            (false, false)
        );
        assert_eq!(
            should_run_prepare_scan(&prev, &prev, true, 0),
            (true, false)
        );
        assert_eq!(
            should_run_prepare_scan(&prev, &prev, false, 2),
            (true, false)
        );
        let mut cur = prev;
        cur.dirty_now = 2;
        assert_eq!(should_run_prepare_scan(&prev, &cur, false, 0), (true, true));
        let mut cur_vid = prev;
        cur_vid.video_epoch = 5;
        assert_eq!(
            should_run_prepare_scan(&prev, &cur_vid, false, 0),
            (true, true)
        );

        assert_eq!(gw_entry_kind_name(GW_COPY), "copy");
        assert_eq!(gw_entry_kind_name(GW_FILL), "fill");
        assert_eq!(gw_entry_kind_name(GW_UPDATE), "inline update");
        assert_eq!(gw_entry_kind_name(3), "store");
        let sum = format_gw_nan_summary([1, 2, 3, 4], 10, 5, 6, 7);
        assert!(sum.contains("1 copies, 2 fills, 3 inline updates, 4 stores"));
        assert!(sum.contains("10 pages from raw global memory logs, 5 logs full, 6 without a log"));
        assert!(sum.contains("re-uploaded after them 7"));
    }
}
