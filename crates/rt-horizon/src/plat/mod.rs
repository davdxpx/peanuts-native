// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Cold platform helpers migrated from `engine/host/plat/plat_android.c` (stable byte sort and
//! `/proc` + device queries). Pure parsers and sorting run on every host for unit tests; the
//! `plat_*` C ABI symbols export on Android only so desktop/native C test stubs never collide.

mod proc;
mod sort;
mod sys;
