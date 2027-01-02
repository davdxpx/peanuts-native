// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Guest debug probes (`DM_PROBE`, `DM_PROBE_LIVE`, `DM_PROBE_WATCH`, `DM_PROBE_POLL`,
//! `DM_PROBE_DUMP`) and dynamic resolution steering (`DM_DRS`, `nxhost_drs_set`),
//! migrated from `engine/host/probe.c`.

mod decode;
mod drs;
mod parse;

#[cfg(all(target_os = "android", not(test)))]
mod sys;
