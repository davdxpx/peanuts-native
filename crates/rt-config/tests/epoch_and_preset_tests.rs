// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;
use std::path::Path;

use rt_config::epochs::{EPOCH_GATE_META, holds_mask_from_names, overdue_gates};
use rt_config::{
    EPOCH_GATES, PN_EPOCH_FLOOR, PnEngineConfig, PnEngineFamily, PnEpochGateId, PnTexLingerPolicy,
};

#[test]
fn epoch_meta_covers_all_gates_with_unique_names() {
    assert_eq!(EPOCH_GATES.len(), EPOCH_GATE_META.len());

    let mut seen_names = HashSet::new();
    for (gate, meta) in EPOCH_GATES.iter().zip(EPOCH_GATE_META.iter()) {
        assert_eq!(gate.id, meta.id);
        assert!(
            seen_names.insert(meta.canonical_name),
            "duplicate canonical gate name: {}",
            meta.canonical_name
        );
        assert_eq!(meta.id.canonical_name(), meta.canonical_name);
        assert_eq!(PnEpochGateId::from_name(meta.canonical_name), Some(meta.id));
        if let Some(sw) = meta.env_switch {
            assert_eq!(PnEpochGateId::from_name(sw), Some(meta.id));
        }
    }

    assert_eq!(
        PnEpochGateId::from_name("VkImgDead"),
        Some(PnEpochGateId::VkImgDead)
    );
    assert_eq!(PnEpochGateId::from_name("nonexistent.gate"), None);
}

#[test]
fn epoch_meta_matches_env_switches_and_retired_tsvs() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let switches_tsv = repo_root
        .join("peanuts-docs")
        .join("reference")
        .join("env_switches.tsv");
    let retired_tsv = repo_root
        .join("peanuts-docs")
        .join("reference")
        .join("env_gates_retired.tsv");

    let switches_text = std::fs::read_to_string(&switches_tsv).expect("read env_switches.tsv");
    let mut tsv_gates = 0usize;
    for line in switches_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() >= 6 && !cols[3].is_empty() {
            tsv_gates += 1;
            let name = cols[0];
            let epoch: u32 = cols[3].parse().expect("numeric epoch");
            let old_default: i32 = cols[4].parse().expect("numeric old_default");
            let retire_by = cols[5];

            let gate = PnEpochGateId::from_name(name)
                .unwrap_or_else(|| panic!("TSV gate {name} missing from EPOCH_GATE_META"));
            let info = EPOCH_GATES
                .iter()
                .find(|g| g.id == gate)
                .expect("gate in EPOCH_GATES");
            assert_eq!(info.epoch, epoch, "epoch mismatch for {name}");
            assert_eq!(
                info.old_default, old_default,
                "old_default mismatch for {name}"
            );
            assert_eq!(
                gate.meta().retire_by,
                Some(retire_by),
                "retire_by mismatch for {name}"
            );
        }
    }
    assert!(tsv_gates > 0, "expected gated rows in env_switches.tsv");

    let retired_text = std::fs::read_to_string(&retired_tsv).expect("read env_gates_retired.tsv");
    let mut max_retired = 0u32;
    for line in retired_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() >= 2 && !cols[1].is_empty() {
            max_retired = max_retired.max(cols[1].parse().expect("numeric retired epoch"));
        }
    }
    assert_eq!(max_retired, PN_EPOCH_FLOOR);
}

#[test]
fn holds_mask_resolution_and_overdue_dates() {
    let mask = holds_mask_from_names(["gpu.tex_dead_sweep_v2", "DM_VK_UB_INC", ""])
        .expect("valid hold names");
    assert_ne!(mask, 0);
    assert!(holds_mask_from_names(["unknown.gate"]).is_err());

    assert!(overdue_gates("2026-12-17").is_empty());
    assert!(overdue_gates("bad-date").is_empty());
    assert_eq!(overdue_gates("2027-01-12").len(), 6);
}

#[test]
fn runtime_profile_applies_baseline_holds_family_aliases_and_presets() {
    let b0_toml = r#"
format = "pnk-runtime/1"
[engine]
family = "ue4"
preset = "ue4_v1"
[metadata]
title_id = "0100149019460000"
baseline = 0
"#;
    let cfg_b0 = PnEngineConfig::from_runtime_toml(b0_toml).expect("valid baseline=0 profile");
    assert_eq!(cfg_b0.identity.engine_family, PnEngineFamily::Ue4);
    assert_eq!(cfg_b0.baseline_epoch, 0);
    assert_eq!(cfg_b0.gpu.chunk_draws, 150);
    assert_eq!(cfg_b0.gpu.tex_linger, PnTexLingerPolicy::Off);

    let b4_toml = r#"
format = "pnk-runtime/1"
[engine]
family = "sead"
preset = "nintendo_sead_v1"
[metadata]
title_id = "0100000000010000"
baseline = 4
"#;
    let prof_b4 = pnk_profile::parse_runtime_toml(b4_toml.as_bytes()).expect("parse b4");
    let hold_chunk = holds_mask_from_names(["gpu.chunk_baseline_600_v4"]).expect("valid hold");
    let cfg_held =
        PnEngineConfig::from_runtime_profile_with_holds(&prof_b4, hold_chunk).expect("apply held");
    assert_eq!(
        cfg_held.identity.engine_family,
        PnEngineFamily::NintendoSead
    );
    assert_eq!(cfg_held.gpu.chunk_draws, 150);
    assert!(cfg_held.gpu.ubwc_enabled);

    let override_toml = r#"
format = "pnk-runtime/1"
[engine]
family = "re_engine"
preset = "re_engine_v1"
[policies.gpu]
chunk_draws = 300
[metadata]
baseline = 4
"#;
    let cfg_ovr = PnEngineConfig::from_runtime_toml(override_toml).expect("explicit override");
    assert_eq!(cfg_ovr.identity.engine_family, PnEngineFamily::Custom);
    assert_eq!(cfg_ovr.gpu.chunk_draws, 300);

    let bad_preset =
        "format = \"pnk-runtime/1\"\n[engine]\nfamily = \"ue4\"\npreset = \"bogus_v99\"\n";
    assert!(PnEngineConfig::from_runtime_toml(bad_preset).is_err());
}
