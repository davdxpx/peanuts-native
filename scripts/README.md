# scripts

The commands a person runs: building a game on a computer, the checks before a pull request, kits and tables, and the
maintainer's release steps.

| Files | What they are |
|---|---|
| `peanuts_build.py`, `peanuts-build.*`, `peanuts-packer.*`, `pack_gui.py`, `packer_env.py`, `prepare_pc_translator.py` | building a game on a computer, in one command or a window ([BUILDER.md](../peanuts-docs/development/BUILDER.md)) |
| `pack_android.py`, `pack_dump.py`, `dump_layout.py`, `nsp_extract.py`, `nup-extract.py`, `nup_meta.py`, `nup_drop_base.py`, `pack_origfill.py`, `push-pack.py` | the steps of a build: dump layouts, `.nup` files, the pack, and copying it to a phone |
| `pr_ready.py`, `pr_checks.sh`, `pr_impact.py`, `check-publish.sh`, `install-hooks.sh`, `docs_style.py`, `check_game_ids.py`, `game_lane.py`, `vk_impact.py` | the checks of a branch and a pull request |
| `kits.py`, `release-kits.sh`, `tables.py` | build kits and mod kits ([BUILD-KITS.md](../peanuts-docs/development/BUILD-KITS.md)) and the large tables ([tables.md](../peanuts-docs/development/tables.md)) |
| `games_catalog.py`, `credits.py`, `issue_forms.py`, `beta-release.sh`, `check-apk-holes.py`, `check-min-api.py`, `check-profiles.sh`, `check-runtime-*.sh` | release work: the generated pages and lists, the beta channel, the checks of a release APK |
| `device_smoke.py`, `smoke_halve.py`, `home_layout.py`, `incremental-check.py`, `cheat_log_check.py`, `log_digest.py`, `bug_report.py`, `fps-survey.sh` | runs on a phone and their logs |
| `nvn_rename.py`, `amiibo-db.py`, `icons.py`, `theme_unlock.py`, `touch_legacy_snapshots.py`, `mncf-vendor.sh`, `cheat_anchor.py`, `game_levels.py`, `dropped.py`, `repo_move.py`, `ondevice-stage.sh`, `optimize_android_shader.py` | single jobs: app data files, vendoring, reports, the repository move, the rename away from the Metal names (`nvn_mtl.h` to `nvn_gpu.h`, `mtl_*` to `gpb_*`) |
| `build_ipa_from_nsp.py` | a new game's survey and provisional profile ([NEW-GAME.md](../peanuts-docs/development/NEW-GAME.md)); its iPhone and Mac stages are gone |

## When you touch it

A new command a person runs goes here, and exits non-zero on an error. A tool that a build or a script calls goes in `packer/`, and a hand-run diagnostic in
`tools/` ([AGENTS.md, Rules](../AGENTS.md#rules)).

## Rules

- **Some scripts run on the phone too.** `app/build.gradle` (`nxPackTools`) packs `pack_android.py`, `pack_dump.py`,
  `dump_layout.py`, `nsp_extract.py`, `nup_meta.py`, `log_digest.py` and `packer_env.py` into the app's `tools.zip`; a change to
  them reaches every player's builds, and `pr_ready.py` reports it as every-game scope.
- **Names are kept.** Peanuts Native Builder copies `scripts/` whole and calls `peanuts_build.py`, `pack_android.py`,
  `packer_env.py` and `prepare_pc_translator.py` by path, and reads `push-pack.py` by name in the build's output. Do not rename
  them, and check every caller before renaming any other.
- **A script that writes a generated page or list is the only writer of it**: change its source and run it again
  ([STYLE.md, Generated pages](../peanuts-docs/STYLE.md#generated-pages)).
- Before a pull request: `python3 scripts/pr_ready.py`, and `sh scripts/check-publish.sh` must print "clean" before any push
  ([CONTRIBUTING.md, Commit and PR rules](../CONTRIBUTING.md#commit-and-pr-rules)).

## Tests

Most scripts are tested in `tests/` (`test_pr_ready.py`, `test_kits.py`, `test_tables.py`, `test_peanuts_build.py`), `pack_android.py`
in `packer/tests/` (`test_pack_android*.py`). A new test goes beside the existing tests of the same script:
[tests/README.md](../tests/README.md).
