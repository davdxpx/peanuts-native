# Upstream edits — marker status and contribution candidates

- Upstream candidate: Retro SNVN reader handles zstd records, aligned control sections and 60-byte ADIR entries. Synthetic records cover the changed reader; see docs/reference/shaders.md.

- Upstream candidate: Android combined-handle uniform tables read both texture and sampler pools, retaining the upper sampler bits beyond the fixed 32-entry translation. Separate/raw tables retain the old path. See docs/reference/shaders.md.

- Upstream candidate: descriptor pools. A small pool (NVN's 256 reserved descriptors plus a few of the game's) takes a host range for its own IDs only; its reserved IDs below 256 read as no descriptor on Android (macOS: TODO); 1,024 slots, per-table limits (textures `NVN_DPOOL_TEX_IDS`, 16 M; samplers 16,384) that hold for small pools only, pools over the same memory share a range, and the least recently used small pool gives its slot up when the table is full (large pools are never given up) (`dm/gfx/nvn/nvn_dpool.h`, `hle_nvn.c`, `vka_treg.h`, `dm/host/tests/t_nvn_dpool.c`; [rendering.md](../docs/reference/rendering.md#many-small-descriptor-pools-read-another-pools-textures)). ASTLIBRA Revision keeps hundreds of 272-entry pools live. With `tex_pool_range` set (#859), its per-pool limit applies on top of the host ID the pool table gives (`hle_nvn.c` `texpool_reg_id`); without it, registrations take that host ID unchanged. `dm/tools/tests/test_nvn_texpool_range.py`'s stub memory pool has the `mem` field `dpool_store` reads, and its reused range is a small pool's (base = range start - 256).

- NSP Direct Stage 2 (peanuts-only): direct NSP/XCI Prepare and launch without `.nup` copy (`peanuts/docs/NSP-DIRECT.md`). Marked hooks added in `dm/host/romfs_image.h` (refcounted `aux_free` release for shared host/companion `nsp:` images), `dm/tools/romfs.py` (`nsp-direct.tsv:` resolver), `scripts/pack_dump.py` (`is_direct`, `version_part`, `scan`, `dlc_required_version`), `android/app/build.gradle` (`dm/peanuts/nsp_romfs.py` in `tools.zip`), `DumpLayout.java` (`Direct` manifest reader + `contents`/`path`/`hasRomfs`/`find`), `RomfsCheck.java` (`DumpLayout.Direct.readFile`), `Pack.java` (`romfsPath` -> `nsp:...` and `aocLinks` -> `<idx>.nsp`), `PackService.java` (`DM_NXIMPORT_LIB`, `DM_NX_KEYS`, direct AOC split arg, `lack`/`inRomfs`), and `GameActivity.java` (`DM_NX_KEYS`, `NspDirect.gameHome` for mods, direct launch log label). `CheatsBridge.java` (`cheatsDirs`) and `MainActivity.java` (`launchModShaders`) take the mods' home from `NspDirect.gameHome` too (one trailing `// PEANUTS:` each).

- Upstream candidate: Vulkan cubemap view recovery for six-face textures registered with a single cube layer. Opt-in via DM_VK_CUBE_VIEW_FIX; verified in Bayonetta on Qualcomm System Driver and TurnipZ 0.3.0. Its rows: `docs/env_switches.tsv`, `docs/advanced_settings.tsv` (developer).

- Upstream candidate: an Android H.264 movie whose output order is its decode order (pic_order_cnt_type 2 or Baseline) is decoded by MediaCodec in low latency, and each packet waits for its picture, so the last picture reaches a player that sends no end of stream (`avc_sps_in_order`, `dm/host/plat/movie_avc_android.c`). Only for a profile with `avc_low_latency on` (Donkey Kong Country Returns HD), off for every other game until its movies are checked; the key is wired as `tex_pool_range` is (`dm/games/game.py`, `dm/peanuts/profile/`: `AVC_LOW_LATENCY` scalar, `avc_low_latency` u32 appended to the layout), with its `SWITCH_BINDING` entry in `dm/tools/docs_patches.py` and its row in `dm/games/README.md`.

- Upstream candidate: H.264 movie pictures leave the decoder with no packet waiting (`md_pump`), and an Android profile key `avc_reorder` gives MediaCodec an SPS reorder bound when the stream has none (`avc_sps_with_reorder`): Metroid Prime Remastered's menu movie 24 → 58.6 new pictures a second. See the 2026-11-30 section.

- Upstream candidate: Vulkan direct texture and sampler bindings resolve against the executing queue’s descriptor pools. The CPU registry retains sparse texture IDs beyond one full pool without enlarging GPU tables. Trails through Daybreak II rotates three such pools.

- Scarlet and Violet 4.0.0 and Kakarot 1.70 add game profiles and generated shader tables. The PC splitter accepts build-specific regular variation pairs, and the packer loads optional shader keys once per split. The host adds elapsed integer timing rows and offline Bluetooth replies.
- Guest Vulkan presentation path (opt-in per profile): `pack_android.py`, `Pack` and `GameActivity` verify a profile's `guest_spirv` main build and embedded SPIR-V bank before the launcher sets `DM_GUEST_VULKAN`, which selects the `dm/host/hle.c` guest Vulkan imports (`vka_guest.c`). `android/app/build.gradle` `shaderInputsOf` (one marked block) checks the profile's `guest_spirv` row and writes `spirv:<build>:<offset>:<size>:<sha256>` as the shader inputs, which is what `Pack` checks. The Android window hooks in `vka_present.c` and `vk_android.h` supply the guest swapchain without starting the NVN renderer, and `vka_dev.c` `vka_init` (one marked block and its include) makes no host device while `DM_GUEST_VULKAN` is set, so startup's pipeline prewarm cannot start the NVN present thread. `GameActivity.tail` also takes `[vk] fps: ` as the first frame (two marked lines): a guest Vulkan game logs none of the NVN lines, and the start log stayed over the picture for the whole run. Every other profile keeps the NVN library path. Upstream candidate.
- Guest Vulkan for a game whose SPIR-V is in its RomFS (Hades, `0100535012974000`): a `guest_vulkan <main build>` profile row is the gate where a game has no SPIR-V bank in `main` (`pack_android.py verified_guest_bank`, `Pack.guestVulkan`, `build.gradle` `shaderInputsOf` writes `vulkan:<build>`; each with `PEANUTS` markers). `vka_guest.c` (a Peanuts file) adds the `vkGet*ProcAddr` wrappers, the rest of the Vulkan 1.0 / 1.1 core, the host FPCR and big stack for the driver calls, swapchain images matched to the count the game asked for, `VK_SUBOPTIMAL_KHR` reported as success, no guest allocation callbacks to the driver, host-owned surface and swapchain handles that survive a lost window (the present copies into the real Android swapchain), a lock per queue, and the host frame limit before each present (`dm_fps_lock_tick`). See `docs/reference/rendering.md`, "Guest Vulkan on Android". Upstream candidate, with the path above.

Generated by hand during the P0 marker-hygiene pass (2026-11-12), cross-checking
`git log --author=igawa6 --format= --name-only | sort -u` against `git log --author=igawa6 -p -- <file>`
for each upstream (non-Peanuts-owned, non-new) file. Peanuts-owned paths (`dm/peanuts/**`,
`android/app/src/main/java/dev/peanuts/**`, `android/app/src/peanuts/**`, `peanuts/**`, `PEANUTS.md`)
and files we added from scratch (`dm/gfx/tools/split_pool.py`, `dm/gfx/tools/ue_ondevice.py`,
confirmed with `git log --diff-filter=A` + `git cat-file -e upstream/android:<path>`) are out of scope.

## Round 2 (2026-11-12) — hunk-level re-check

A review simulated `upstream-update.sh`'s coming `--check` mode: every
added/changed line block vs `git merge-base HEAD upstream/android` must carry a `PEANUTS` marker
within the hunk or on the line directly above it — a header comment several lines above a later
hunk in the same file does **not** satisfy a later hunk. Round 1's file-header-only markers on
`shader_split.py`, `vka_tex.c`, `vka_exec.c`, `hle_audren.c` and `hle_fpslock.c` left 24 hunks
failing. Re-ran the check as `git diff -U1 <merge-base> -- <file>`, split into `@@`-hunks, and added
one trailing or line-above `PEANUTS`/`PEANUTS(upstream-candidate)` marker per still-unmarked hunk
(comment-only edits, code semantics unchanged — `py_compile` and the importer's cmake build both
still pass clean).

**Per-file hunks vs markers (round 2 close-out):**

| File | Hunks | Marked before round 2 | Marked after round 2 |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 14 | 7 | 14 |
| `dm/gfx/vk_android/vka_tex.c` | 12 | 3 | 12 |
| `dm/gfx/vk_android/vka_exec.c` | 3 | 1 | 3 |
| `dm/host/hle_audren.c` | 9 | 4 | 9 |
| `dm/host/hle_fpslock.c` | 5 | 4 | 5 |

All five files now have a marker in/above every hunk vs the merge-base. No shader-digest exception
file was touched this round either (`vk_android_build.py`, `vk_android_same.tsv` untouched, still
logged above).

**`dm/gfx/tools/split_pool.py` is a Peanuts-owned new file, not an upstream edit** (confirmed again
via `git log --diff-filter=A` + `git cat-file -e upstream/android:dm/gfx/tools/split_pool.py` → does
not exist upstream). The critic's simulated check flagged it as "1/1 unmarked" because it lives
under `dm/gfx/tools/` (an upstream directory) and the script's `is_peanuts_owned` exclusion list
does not yet cover that path — **this is a script bug, not a missing marker**, and per the
coordinator's instruction I did not add a marker to it. Package D (adding `--check` /
`is_peanuts_owned`) should list `dm/gfx/tools/split_pool.py` (and `dm/gfx/tools/ue_ondevice.py`,
already correctly excluded by file-ownership, not by path) as Peanuts-owned exclusions.

## Shader-chain exceptions (not edited, by instruction)

These files' bytes feed `DMSH_VK_CHAIN` (`dm/gfx/tools/dmsh_chain.py` FILES list) or
`DMSH_VK_CHAIN`/`DMSH_VK_ABI` directly (`dm/gfx/nvn/dmsh_chain_vk.h`); any edit — including adding
a comment — forces re-translating every installed game's shader library on the next build. Per the
brief, these are listed here rather than marked:

| File | Hunk summary (from `git log --author=igawa6 -p`) | Why unmarked | Upstream candidate |
|---|---|---|---|
| `dm/gfx/tools/vk_android_build.py` | `vk_android_build.py` changes referenced across several Peanuts commits (worker pool, zstd level plumbing read by `PackService`/`ue_ondevice.py`'s callers) | feeds `DMSH_VK_CHAIN` | Yes — the worker-pool and zstd-level changes are general perf wins (per review), not Peanuts-specific; should go upstream as a PR so this cost stops recurring on every sync |
| `dm/gfx/tools/vk_android_same.tsv` | two added rows mapping our tool digests onto the current chain version | feeds `DMSH_VK_CHAIN` (comparison table, byte-sensitive) | No — these rows are proof-of-no-change evidence for *our* specific chain state; they need to be re-proven against each new upstream chain version, not sent upstream as-is |
| `dm/gfx/tools/vk_android_delta.py` + `vk_android_build.py` (2026-11-30) | `package_keys(..., runtime)`: a validated-absent selection that leaves nothing is an empty library when every key of the map is a `/glslc_capture/` one (The Binding of Isaac: Afterbirth+'s first on-device pass); `vk_android_build.py` passes the map's run-time keys. `PEANUTS begin`/`end` in `vk_android_delta.py`, `# PEANUTS:` on the call | feeds `DMSH_VK_CHAIN`; tools digest `087bdbe62ec3`, held at `64c452c06378` by a `vk_android_same.tsv` row (a 43- and a 523-shader library: `dmsh_vk.lib` and `_vk_build.json` byte-identical) | Yes, with `RuntimeShaders`' capture: any all-run-time profile |
| `dm/gfx/tools/vk_android_spv.py` | `_remap_operands`: OpImageWrite and OpAtomicStore (instructions with no result id) get their own branches, so a promoted local's load is replaced in the image write's coordinate too (2026-11-14, OCTOPATH TRAVELER 0, issue #9: 2,142 of its 2,521 compute shaders failed spirv-val with "ID has not been defined"); `OP_ATOMIC_STORE` constant | feeds `DMSH_VK_CHAIN`; the change moves the chain version (`dmsh_chain_vk.h` 4b1886941d10 → 4ccbdc391b15) | Yes — a plain correctness fix in a translator post-pass; it changes the output only of modules that failed validation before |

| `dm/gfx/tools/vk_android_spv.py` (2026-11-14, second edit) | `buffer_textures_split`: a buffer texture the translator declares as a combined image and sampler of Dim Buffer becomes a plain sampled Buffer image (UNIFORM_TEXEL_BUFFER, no sampler); `OP_IMAGE` constant (OCTOPATH TRAVELER 0: 6,749 compute, 2,090 vertex and 74 pixel shaders' bindings read as unbound) | feeds `DMSH_VK_CHAIN` | Yes — a general fix: Vulkan has no combined descriptor of a texel buffer |
| `dm/gfx/tools/vk_android_build.py` (2026-11-14, second edit) | calls `buffer_textures_split` before reflection; the kinds `TEX_DYN` / `SAMP_DYN` for Ryujinx's `<stage>_tb_cb0_40000000` / `_s_cb0_40000000` fallback arrays (profile key `tex_dyn_slots`) | feeds `DMSH_VK_CHAIN` | Yes, with the host side (vka_bind.c) |
| `dm/gfx/nvn/dmsh_abi_vk.h` | `DMSH_VK_KIND_TEX_DYN` (23) and `DMSH_VK_KIND_SAMP_DYN` (24) | feeds `DMSH_VK_CHAIN` and `DMSH_VK_ABI` | Yes, with the two edits above |
| `dm/gfx/tools/vk_android_spv.py` (2026-11-21) | `dual_source`: a float `vec4` output 1 (`Location 0`, `Index 1`) is written through a Private shadow variable that is copied whole to the new Output variable before each return, instead of per component (FINAL FANTASY XII THE ZODIAC AGE: Qualcomm 512.676 refused 25 of 94 pipelines with `VK_ERROR_INITIALIZATION_FAILED`; Turnip accepts both forms) | feeds `DMSH_VK_CHAIN`; the change moves it (`dmsh_chain_vk.h` e084efc69b46 → 55c71414d9fc, regenerated; `DMSH_VK_ABI` stays 3d4e8bb1e1e8: old libraries keep playing while the delta runs). The hunk carries a `PEANUTS(upstream-candidate)` marker as well | Yes — a general fix: no game-specific branch; any dual-source shader on that driver |
| `dm/gfx/tools/vk_android_build.py` (2026-11-27) | `S.io_locations` (`vk_android_spv.py`; in the native passes `vk_android_spvn.py` / `spvn.c` `list_io_locations`, the same dictionary): a Location-decorated interface array covers one location per element. Used for `vin` (the library's `vin_mask` / `vin_types`), for `PS_INPUTS` (both where a pixel shader is translated and where a reused result is read) and for the vertex shaders' padding, which skips a location an output array already covers. The translator declares the generic attributes as one `vec4[16]` at location 0 when a shader indexes them at run time; the replay bound attribute 0 only and attributes 1–15 read undefined values (Metroid Prime Remastered: 3,858 vertex shaders with `vin_mask 0x1`; the Frigate's holograms drew as flat, opaque quads, `dm/games/010012101468C000/README.md`) | feeds `DMSH_VK_CHAIN` and moves it; `dmsh_chain_vk.h` is left to the maintainer (CONTRIBUTING); `DMSH_VK_ABI` unchanged. No `vk_android_same.tsv` row: the libraries' bytes change by design. The hunks carry `PEANUTS(upstream-candidate)` markers as well | Yes — a general fix: no game-specific branch; any game whose shaders index their attributes or varyings at run time |
| `dm/gfx/tools/vk_android_spv.py` (2026-11-27) | `io_locations` (above) and `split_input_arrays`: a vertex shader's Location-decorated Input array (the translator's `vec4[16]` for attributes indexed at run time) becomes one Input `vec4` per element at its location, the array a Private variable the entry function fills from them before its body; called from `vk_android_build.py` `finish_with()` for vertex shaders (the native passes run it in Python on a fresh copy, as `dual_source`, when `list_io_locations` counts an Input array). The replay retypes a vertex input to its attribute format's integer class only as a whole variable (`vka_spvpatch.c` `vka_spv_vin_retype`), so integer attributes in the array were read as floats (Metroid Prime Remastered: 4 skinned vertex shaders, the bone indices RGBA8UI; `[RED] … not retyped: no vec4 float input type`). Checked offline on `9b97258ddcf23736`: the split and the replay's retype of location 5 both pass spirv-val | feeds `DMSH_VK_CHAIN` and moves it (header left to the maintainer); `DMSH_VK_ABI` unchanged. No `vk_android_same.tsv` row. The hunks carry `PEANUTS(upstream-candidate)` markers | Yes — general: any vertex shader that indexes its attributes at run time |

`dm/gfx/tools/vk_android_delta.py` is untouched; it is an exception by the same rule if a future change
touches it.

The 2026-11-21 `vk_android_spv.py` edit's test, `test_dual_source_whole_store` and its `FS_DUAL` module in `dm/tools/tests/test_vk_android_abi.py`,
is marked `PEANUTS(upstream-candidate)` and goes upstream with it. No `vk_android_same.tsv` row: the library's bytes for a dual-source
shader change by design, so there is no same-bytes claim to record.

Since the update to Banana Native v0.3.26 (Round 17) `dm/gfx/nvn/dmsh_abi_vk.h` also differs from upstream's in one number: upstream's new kind
`DMSH_VK_KIND_IMG_UBO` is 25 here (23 upstream), because 23 and 24 are this fork's `TEX_DYN` and `SAMP_DYN` in every library its releases built.

## Marker status of every upstream file we touch

Legend: **marked** = every igawa6 hunk in the file now carries a `PEANUTS`/`PEANUTS(upstream-candidate)`
comment (verified by diffing `git log --author=igawa6 -p` against the current file); **fixed this
pass** = was unmarked before 2026-11-12's P0 pass, now marked; **exception** = shader-chain digest,
not edited (see table above).

| File | Status | Upstream-candidate general fix? |
|---|---|---|
| `android/app/build.gradle` | marked | no (Peanuts-specific: applicationId/targets/res overlay) |
| `android/app/.gitignore` | marked | no |
| `android/app/src/main/AndroidManifest.xml` | marked | no |
| `android/app/src/main/java/dev/nxnative/android/AppStorage.java` | **fixed this pass (2026-11-13)** — `pack()` routes a new pack to a build folder's `<title ID>/pack` when one is set and the title has no pack in app storage yet | no (Peanuts-specific: `PeanutsPrefs.buildPackDir`, the owner's custom-build-folder feature) |
| `android/app/src/main/cpp/CMakeLists.txt` | marked | no |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | marked | no |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | marked | no |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | marked | no |
| `android/app/src/main/java/dev/nxnative/android/PadFocus.java` | marked (2026-11-14, Round 7) | no |
| `android/app/src/main/java/dev/nxnative/android/Signer.java` | marked (rebrand) | no |
| `android/app/src/main/java/dev/nxnative/android/Ui.java` | marked (rebrand) | no |
| `android/app/src/main/java/dev/nxnative/android/Updater.java` | marked (rebrand) | no |
| `android/app/src/ondevice/AndroidManifest.xml` | marked | no |
| `android/app/src/ondevice/java/dev/nxnative/android/Job.java` | marked | no |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | marked | no (Peanuts-specific worker/env wiring) |
| `android/host/CMakeLists.txt` | marked (as last checked; may have further changes since) | no |
| `dm/games/01006BB00C6F0000/game.tsv` | **fixed this pass** | no (per-game data row) |
| `dm/games/01008CF01BAAC000/game.tsv` + `README.md` | **fixed this pass** | no (per-game data row) |
| `dm/games/0100BA4026E94000/game.tsv` | marked (pre-existing, Castlevania `mem_map_limit off`) | no |
| `dm/games/01002E7016C46000/game.tsv` + `README.md` | marked (Cult of the Lamb `mem_map_limit off`) | no |
| `dm/games/0100A9D01C446000/game.tsv` + `README.md` | marked (DRAGON QUEST VII Reimagined: the 1.0.0 and 1.1.0 code builds, #575) | no (per-game data rows) |
| `dm/games/01006A800016E000/README.md` | marked (Super Smash Bros. Ultimate, Android notes) | no |
| `dm/games/010055D009F78000/game.tsv` + `README.md` + the `docs/reference/rendering.md` entry "Buffer textures over a storage buffer the GPU writes (Android)" | marked (Fire Emblem: Three Houses `sb_gw on`, issue #281, from #833) | no (per-game data row; the mechanism is `sb_gw`) |
| `dm/games/010012101468C000/README.md` | marked (Metroid Prime Remastered, Android notes and the interface array fix, 2026-11-27) | no (per-game notes; the fix itself is the `vk_android_build.py` row above) |
| `dm/games/010035F022078000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for DRAGON BALL: Sparking! ZERO |
| `dm/games/01006B601380E000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Kirby's Return to Dream Land Deluxe |
| `dm/games/010008301AA96000/` (new: `game.tsv`, `README.md`, `dual_want.tsv`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, `dual_want.tsv`'s header, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Tiebreak |
| `dm/games/01007E3006DDA000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Kirby Star Allies |
| `dm/games/0100C5000F294000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Battle Brothers |
| `dm/games/0100DE501433A000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Tetris Effect: Connected |
| `dm/games/010085500130A000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for LEGO CITY UNDERCOVER |
| `dm/games/01008FE00E2F6000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: new One Piece Pirate Warriors 4 profile |
| `dm/games/01006F600FFC8000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for LEGO MARVEL Super Heroes |
| `dm/games/0100A7C01B792000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Minecraft Dungeons II |
| `dm/games/0100F9F00C696000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Crash Team Racing Nitro-Fueled |
| `dm/games/0100A0F00DA68000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Monster Sanctuary (provisional: packed on a PC, not run on a device) |
| `dm/games/0100B63016916000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for My Time at Sandrock (provisional: packed on a PC, not run on a device) |
| `dm/games/0100C9302832C000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | K-Pop Rising - Dream to Shine 1.0.6962, Android bring-up |
| `dm/games/01008C2019598000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | Bluey: The Videogame 1.0.13, tested on AYN Thor |
| `dm/games/0100CAC01C2E4000/` and its row in `dm/games/README.md` | profile and note marked, generated shader tables allow-listed | Rita's Rewind 1.0.7, tested on AYN Thor |
| `dm/games/010065301A2E0000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for STAR OCEAN THE SECOND STORY R (plays on an AYN Thor, Turnip) |
| `dm/games/01003D200BAA2000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: no profile for this game in igawa6/peanuts-native (provisional: packed on a PC, tried on one handheld) |
| `dm/games/01003D200BAA2000/patches.py` | new: ThreadedStreamBuffer load-acquires, 131 `ldr` to `ldar` cuts of main 1.0.0 (the start hang); `docs/agents/game-patches.md` regenerated, one Found-on bullet in `docs/reference/threads.md`; marked `# PEANUTS:` | could be: the same race, fixed per build, is in FINAL FANTASY CRYSTAL CHRONICLES Remastered Edition's `patches.py` upstream |
| `dm/games/0100F7E00C70E000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be, once it plays: Banana Native has no profile for Hogwarts Legacy |
| `dm/games/0100739018020000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be, once it plays: Banana Native has no profile for LEGO 2K Drive |
| `dm/games/0100DAE01E4C8000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for STORY OF SEASONS: Grand Bazaar |
| `dm/games/0100F4300BF2C000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for New Pokemon Snap |
| `dm/games/010062E01FE0C000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Digimon Story Time Stranger |
| `dm/games/0100BC0018138000/` (new: nxnative's profile, `README.md` and the shader tables as nxnative has them) + its row in `dm/games/README.md` | marked (`app_pool`'s `# PEANUTS` line in `game.tsv`, the note's Android section, the row); the other files allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Super Mario RPG; nxnative's 1 GB pool crashes on Android, 2 GB runs |
| `dm/games/01003D100E9C6000/` (new: The Witcher 3 EU, from nxnative's RU profile `0100A0800E9C4000`) + its row in `dm/games/README.md` | marked (`game.tsv` header and frame-rate rows, the note, the row); the tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no Witcher profile |
| `dm/gfx/tools/shader_split.py` (REDengine 3 readers `rdhs_shaders` / `fzlc_shaders`, nxnative a4c82979) | marked `PEANUTS(upstream-candidate)` (header line, begin/end around the readers and their dispatch) | **yes** — nxnative's own readers; a later sync brings them |
| `dm/gfx/tools/shader_split.py` (Big Ant Studios' readers `chained` / `bigant_shaders`, their calls in `unsized` / `scan_blob` and the `scan_whole` prefilter, Tiebreak 2026-12-01) | marked `PEANUTS(upstream-candidate)` on every hunk | **yes** — a general container reader, tried only where no other reader takes the file |
| `dm/host/hle_svc.c` (QueryMemory: free host memory answered as one span, `host_free_span`, in every run, not only with a hook module, 2026-12-01) | marked `PEANUTS(upstream-candidate)` | **yes** — Horizon answers a free region whole; a walk of the address space from 0 answered a page at a time never ends |
| `dm/gfx/nvn/nvn_obj.h`, `hle_nvn.c`, `nvn_capture.c`, `dm/gfx/vk_android/vka.h`, `vka_draw.c`, `vka_exec.c`, `vka_gkey.h`, `vka_pso.c`, `vka_pwlist.h` (tessellated draws on Vulkan: `OP_PATCH_SIZE`, patch pipelines with the game's control points, `vka_gkey.patch_cp` in former padding) | marked `PEANUTS(upstream-candidate)` on every hunk | **yes** — every game with hull/domain shaders (The Witcher 3; nxnative lists Luigi's Mansion 3, Ori, TTYD, Golf) |
| `dm/host/hle_codec.c` (the hardware Opus decoder's logging hooks through `HLE_FORCE_BIG`) | marked `PEANUTS(upstream-candidate)` on each line | **yes** — any game that sets up its decoders on a small thread stack (The Witcher 3: 4 KB) |
| `dm/games/0100563010E0C000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for WarioWare: Get It Together! |
| `dm/gfx/nvn/hle_nvn.c` | marked (the pool-builder getters; New Pokemon Snap) | **yes** — any NVN title that reads a pool builder back needs the four `nvnMemoryPoolBuilderGet*` getters |
| `dm/gfx/tools/drp.py` | marked (2026-11-21, New Pokemon Snap's DRPF reader); ported from kwsch/NewSnap's DRPF implementation (ISC licence, credited in the file header), not original Peanuts work | **yes** — a general reader for a Switch 1 format; Banana Native has no profile for the title |
| `dm/gfx/tools/shader_split.py` | **fixed this pass** (header note + 6 def-site tags covering DM_SPLIT_DIRECT/WORKER, DM_UE_DECODE; the DRPF reader hook, 2026-11-21); 2026-11-24: the bare-zlib Snowdrop reader (`snowdrop_zlib` / `snowdrop_objects`), ported from nxnative, marked `PEANUTS(upstream-candidate)` | **yes** — the on-device process-pool split and the comment-insensitive table comparison (`table_rows`) are general infra, not game-specific; the bare-zlib Snowdrop reader is likewise general (another Snowdrop record format, ported from nxnative upstream) |
| `dm/gfx/tools/tool_lock.py` | marked (2026-11-21: the Darwin-only xcrun guard behind `sys.platform == 'darwin'`; the pre-existing `xlate_command`/`no_run_message` Linux lines carry `PEANUTS`) | **yes** — xcrun is macOS-only and dotnet starts the portable translator dlls on Linux: general portability, one PR with `vk_android_build.py`'s hunk |
| `dm/gfx/tools/vk_android_build.py` | exception (2026-11-21: `translate()` starts the translator through `tool_lock.xlate_command`); allow-listed in `peanuts/upstream-unmarked.txt`, feeds `DMSH_VK_CHAIN` | **yes** — same portability fix as `tool_lock.py`'s hunk (the §3.3 run is in its section at the end) |
| `dm/games/010003F003A34000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Pokémon: Let's Go, Pikachu! |
| `dm/games/0100187003A36000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Pokémon: Let's Go, Eevee! |
| `dm/games/010089B01AB44000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for SPY×ANYA: Operation Memories |
| `dm/gfx/tools/shader_split.py` | **fixed this pass** (header note + 6 def-site tags covering DM_SPLIT_DIRECT/WORKER, DM_UE_DECODE) | **yes** — the on-device process-pool split and the comment-insensitive table comparison (`table_rows`) are general infra, not game-specific |
| `dm/gfx/tools/uepak.py` | marked (`_nxaes` off-Mac AES path) | **yes** — lets the packer run without CommonCrypto/OpenSSL, general portability fix |
| `dm/gfx/tools/uepak.py` (`DELETED`, `Pak.deleted`), `dm/gfx/tools/shader_split.py` (`ue_legacy_jobs`), `docs/reference/shaders.md` (the entry) | marked `PEANUTS(upstream-candidate)` (2026-11-30): a version 11 patch pak's deletion records (location `INT32_MIN`) are kept apart from its entries, and the split's pak view drops the paths they delete; read as entries they stopped the whole patch pak (SD GUNDAM BATTLE ALLIANCE 1.0.1: `pakchunk0-Switch_0_P.pak`, `pakchunk6-Switch_0_P.pak`) | **yes**: any Unreal 4.26+ update that deletes a file |
| `dm/gfx/vk_android/vka_draw.c` | **fixed this pass** | **yes** — indirect quad/line-loop draws read on CPU instead of being skipped (Three Houses) |
| `dm/gfx/vk_android/vka_exec.c` | **fixed this pass** | **yes** — sRGB↔linear converting copy between formats (Link's Awakening) |
| `dm/gfx/vk_android/vka_exec.c` (`copy_t2t`: a multisample resolve takes the region both textures have) | marked `PEANUTS(upstream-candidate)` | **yes** — any game that downsamples a larger multisample target into a smaller texture (Digimon Story Time Stranger in handheld mode, issue #552) |
| `dm/gfx/tools/vk_android_build.py` (`type2_sampler`, `sampler_half`), `dm/gfx/nvn/dmsh_abi_vk.h` (`DMSH_VK_BF_SAMP_RAW`), `dm/gfx/vk_android/vka_bind.c` (`samp_of`), `dm/gfx/nvn/dmsh_chain_vk.h` (regenerated) | marked `PEANUTS(upstream-candidate)` (the chain header is generated) | **yes** — handle-type-2 samplers (SeparateSamplerId) on Vulkan, every game that has them; nxnative ca26ef65 is the Metal side |
| `dm/gfx/tools/vk_android_build.py` (`tess_mode_read`, `tess_modes_set`), `dm/gfx/vk_android/vka_pso.c` (lower-left tessellation domain origin), `dm/gfx/nvn/dmsh_chain_vk.h` (regenerated) | marked `PEANUTS(upstream-candidate)` | **yes** — every game's domain shaders take their own tessellation mode; nxnative 48dca7a4 reads the same fields for Metal |
| `dm/gfx/vk_android/vka_present.c` | marked (pre-existing, `peanuts_tick()` hook) | no (the hook itself is Peanuts-specific; it is also the one documented allowed hook site in PEANUTS.md) |
| `dm/gfx/vk_android/vka_tex.c` | **fixed this pass** (3 features: buffer textures, NULL-texture clear, sampler table size) | **yes**, all three — MK8D NULL-registration fix, Three Houses sampler-table and buffer-texture fixes are general correctness fixes |
| `dm/gfx/vk_android/vka_tex.c` (descriptor memo invalidation) | marked `PEANUTS(upstream-candidate)` | **yes** — dropping a mapping invalidates its serial bucket, while image replacement and retirement still invalidate all descriptors |
| `dm/host/crash.c` | **fixed this pass** | **yes** — stripped-library lib+offset printing is a general diagnostics improvement |
| `dm/host/hle_audren.c` | **fixed this pass** | **yes** — clock-paced render thread fixes AAudio's bursty release cadence generally, not just for Android/Peanuts |
| `dm/host/hle_fpslock.c` | **fixed this pass** (5 hunks: new lock kind + 2 per-game rows + 2 code paths) | partial — `EXTRA_VSYNCS_U8` kind and its read/write paths are general infra (**yes**); the two per-game rows (Link's Awakening, Echoes of Wisdom) are game tweaks, **candidates to move into a `peanuts.tsv` overlay** once that mechanism exists ("nice to have"), not upstream PRs |
| `dm/host/loader.c` | **fixed this pass** (module arena, 1 header + 3 call sites) | **yes** — fixes a real OOB read on Android's top-down mmap layout (Link's Awakening), general to any Android host |
| `dm/host/loader.c` `aspect_apply_plan()` (2026-11-21) | marked (one block before `fpslocker_apply_plan()` and one call line in it); `dm/host/aspect_plan.h` and `dm/tools/tests/test_aspect_plan.py` are new, Peanuts-headed files; `build.gradle` `aspectPlanOf`, `Profile.aspectPlan` and `GameActivity`'s two hunks marked; `game.tsv` key `aspect_plan` (Kirby and the Forgotten Land) block-marked | possible — profile rows that make a game's own 16:9 number the picture's shape are general to any Android host, but the feature rests on `DM_VK_PICTURE_ASPECT` |
| `dm/host/plat/plat_android.c` | **fixed this pass** | **yes** — excludes the guard page from the reported stack range, general Bionic-vs-glibc/Darwin correctness fix |
| `docs/env_switches.tsv` | fixed (drift + new rows) | n/a (docs) |
| `CONTRIBUTING.md`, `.github/pull_request_template.md` | marked `PEANUTS` (2026-11-28): the base branch is `dev` where Banana Native's text still said `android` (the branch to start again from after a history rewrite, Large changes, How changes get in, the template's source-only checkbox); the base and CI lines are the owner's (71dfa1c7); the template's visible "Fixes #" and "Depends on: #" lines and its "Tested on" line, the phone line renamed (2026-11-29) | no (Peanuts-specific) |
| `scripts/pack_android.py` | **fixed this pass (2026-11-13)** — `--modules`/`--mod-exefs`/`--mod-patches`, block-marked (Round 5) | no (Peanuts-specific: code mods, DESIGN-MODS.md) |
| `scripts/pack_android.py` | marked (2026-11-14, PR #13): the AppleDouble skip in `split_shaders`/`swap_in`, `peanuts_env` | partly: the AppleDouble skip yes (summary 11); `peanuts_env` no |
| `scripts/pack_android.py`, `docs/reference/packing.md`, `dm/games/0100F7E00C70E000/README.md` | marked `PEANUTS(upstream-candidate)` (2026-11-25, issue #495): `copy_time` (block), its calls in `copy_counted` and `pack_shaders`, the `errno` import; the reference entry and Hogwarts Legacy's "Found on this game" line | **yes** (summary 14) |
| `docs/guides/pc-mac-packing.md` | marked (`<!-- PEANUTS begin/end -->` section: send the pack to the phone) | no (Peanuts-specific) |
| `dm/host/hle_hid.c`, `dm/host/tests/t_hid.c`, `docs/reference/services.md`, `dm/games/01008CF01BAAC000/README.md` | marked `PEANUTS(upstream-candidate)` (2026-11-26, issue #872): `DisconnectNpad` leaves the Handheld npad connected; its test in `t_assign`; the reference entry and the note's "Found on this game" line | **yes** (summary 16) |

| `dm/gfx/nvn/nvn_tex.c`, `dm/gfx/tex/tests/t_tex.c` (2026-11-27) | marked `PEANUTS` on each hunk: `sparse3d_tile` gives a SPARSE 3D texture without a packaged layout, at least one tile in each dimension, the standard 3D block shape for its 64 KB tiles (block height / depth log2 2/5, 2/5, 2/4, 1/4, 1/4 for 1, 2, 4, 8, 16 bytes per block) instead of the automatic 1-GOB height; storage sizes unchanged for whole tiles; `DM_SPARSE3D_STD=0` keeps the old layout; test S3. Metroid Prime Remastered's light volumes (`dm/games/010012101468C000/README.md`) | **yes** — general: any game with sparse 3D textures; the Mac host shares `nvn_tex.c` |
| `dm/games/0100EB100AB42000/` (new: `game.tsv`, `README.md`, the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be, once it plays: Banana Native has no profile for FINAL FANTASY XII THE ZODIAC AGE (plays on the Android test app on Turnip; the system driver shows the texture issues known from other games) |
| `dm/games/010088401495E000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for THE HOUSE OF THE DEAD: Remake |
| `dm/games/01007A3024D10000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for THE HOUSE OF THE DEAD 2: Remake |
| `dm/games/01006C7021024000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for MotoGP 25 |
| `dm/games/01002A000CD48000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Resident Evil 6 |
| `dm/games/0100276009872000/` (new, from nxnative's profile: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for ŌKAMI HD |
| `dm/tools/patch_nso.py` (`check_before_copy` table-base `adrp`/`add`) + `dm/tools/tests/test_jump_copies.py` | marked (`PEANUTS(upstream-candidate)`); `dm/tools/rewriter_equiv/patch_nso.py.aa0f78aee5ab` (the file after #654) allow-listed in `peanuts/upstream-unmarked.txt` | **yes** — fallback-only jump-table recognition fix (Crash Bandicoot N. Sane Trilogy) |
| `dm/games/010020D01AD24000/README.md` (an Android section: both-driver runs on the current host, the game-owned pacing, and the no-data-section `.nup` gap) | marked (`<!-- PEANUTS: ... -->` on the heading, `<!-- PEANUTS -->` per paragraph); `game.tsv` and the tables untouched | no (per-game notes); the `.nup`-without-RomFS gap it records is general — see the PR's note for where that belongs |
| `dm/gfx/tools/shader_split.py` (`iga_entries` v12) + `dm/tools/tests/test_split_iga.py` | marked (`PEANUTS(upstream-candidate)`) | **yes** — accept Alchemy `igArchive` version 12 (Crash Bandicoot N. Sane Trilogy), byte-compatible with version 13 |
| `dm/host/hle_audio.c` (`h_au_Flush`) | marked (`PEANUTS(upstream-candidate)`) | **yes** — `FlushAudioOutBuffers` HLE hook releasing queued buffers only when stopped (SDK 8.2.0, Devil May Cry 3 Special Edition) |
| `dm/host/hle_sdk16.c` (`h_diag_Put`, `diag_flush_repeats`, `diag_abort`) + `dm/host/dm.h`, `crash.c` (`on_crash`, a weak no-op default), `hle_lifecycle.c` (`dm_host_shutdown`), `dm/host/tests/t_diag_dedup.c`, `dm/host/tests/Makefile` | marked (`PEANUTS begin` / `PEANUTS end`, `PEANUTS`) | **yes** — identical consecutive `nn::diag` log lines collapse into a repeat count, flushed at the next other line, every 10 s, and before the log ends (an `nn::diag` abort, a crash with a trylock, the graceful exit, `exit()`) (#976); log only |
| `dm/gfx/vk_android/vka_tex.c` (the sampler table and its registration bounds 4096 * 4 -> 4096 * 8: `g_nsamp_slots`, `mtl_reg_samp`, `g_sver`, `g_sdflag`, `vka_samp_id_rec`, `vka_tex_img_samp_rec`, #1002) + the comments on the small pools' 16,384 limit in `dm/gfx/nvn/hle_nvn.c` (`g_spt`, unchanged) and `dm/gfx/nvn/nvn_dpool.h`, the `docs/reference/rendering.md` entry and the Dark Souls Remastered note | marked (`PEANUTS(upstream-candidate)` on each line; `PEANUTS(upstream-candidate) begin` / `end` around the rendering.md entry; `PEANUTS` on the note's bullet) | **yes** — any game whose sampler pools reach ID 16,384 (Dark Souls Remastered: 12 pools of 2,304 entries, to 27,647), still capped by the device's update-after-bind sampler limits; games below it get the same descriptors in a larger table |
| `dm/gfx/vk_android/vka_draw.c` (depth feedback loops kept in the pass, #978: `R.dloop`, `depth_writes_d` / `depth_writes`, `dloop_keep_note`; under `V.fb_loop` a draw that samples and writes depth keeps the pass open and every later depth-writing draw of the pass keeps the depth aspect in `vkCmdSetAttachmentFeedbackLoopEnableEXT`; without `V.fb_loop`, or for a depth sampler that writes only stencil, the `R.dread` split as before) + the `docs/reference/rendering.md` entry | marked (`PEANUTS` / `PEANUTS begin` / `PEANUTS end`) | could be, after device runs (upstream has the same `R.dread` split) |
| `dm/games/0100D1B006744000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Crash Bandicoot N. Sane Trilogy |
| `dm/host/hle_movie.c`, `dm/games/game.py`, `dm/peanuts/profile/` (`movie_nv12_colorspace`) | marked `PEANUTS` | per-game `nv12-colorspace` override (`0` default from VUI, `1`–`5` override) so host code stays game-agnostic |
| `dm/games/01007B600D5BC000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for Devil May Cry 3 Special Edition |
| `dm/gfx/nvn/hle_nvn.c` (`nvnTextureBuilderSetPackagedTextureLayout`: packaged byte 1 kept in `pkg_block_h` bits 16-23) + `dm/gfx/nvn/nvn_tex.c` (`pkg_tile_w`, `level_walk`), `nvn_tex.h` (the field comment), `dm/gfx/tex/tests/t_tex.c` (section P), the `docs/reference/rendering.md` entry "Packaged textures laid out in 64 KB tiles without the SPARSE flag" | marked (`PEANUTS(upstream-candidate)` on each line; `PEANUTS(upstream-candidate) begin` / `end` around the test section; the marker comment under the rendering.md heading) | **yes** - any NVN title that creates a texture without `SPARSE` but with a packaged layout whose byte 1 (log2 of the 64 KB tile width in GOBs) is non-zero now gets the tiled level layout its files hold (Bayonetta 3: 1024x1024 ASTC 6x6 character textures had 2,183 all-zero blocks per level 0); byte 1 = 0 lays out as before |
| `dm/gfx/nvn/hle_nvn.c` (`nvnTextureBuilderSetPackagedTextureLayout`: packaged byte 1 kept in `pkg_block_h` bits 16-23) + `dm/gfx/nvn/nvn_tex.c` (`pkg_tile_w`, `level_walk`), `nvn_tex.h` (the field comment), `dm/gfx/tex/tests/t_tex.c` (section P), the `docs/reference/rendering.md` entry "Packaged textures laid out in 64 KB tiles without the SPARSE flag" | marked (`PEANUTS(upstream-candidate)` on each line; `PEANUTS(upstream-candidate) begin` / `end` around the test section; the marker comment under the rendering.md heading) | **yes** - any NVN title that creates a texture without `SPARSE` but with a packaged layout whose byte 1 (log2 of the 64 KB tile width in GOBs) is non-zero now gets the tiled level layout its files hold (Bayonetta 3: 1024x1024 ASTC 6x6 character textures had 2,183 all-zero blocks per level 0); byte 1 = 0, and any `SPARSE` texture whatever its byte 1, lays out as before |
| `dm/games/0100189018E56000/` (new: `game.tsv`, `README.md`, and the shader tables) + its row in `dm/games/README.md` | marked (`game.tsv`, the note, the row); tables allow-listed in `peanuts/upstream-unmarked.txt` | could be: Banana Native has no profile for GrimGrimoire OnceMore |
| `dm/host/hle_thread.c`, `dm/host/hle_bigstack.c`, `dm/host/hle_oe.c`, `dm/host/hle_net.c`, `dm/host/hle.h`, `dm/host/tests/t_pause_native_wait.c`, `dm/host/tests/t_bigstack.c`, `dm/host/tests/Makefile`, `docs/reference/threads.md` | marked `PEANUTS(upstream-candidate)` | **yes** - every game: `SetThreadActivity` (SVC 0x32) and `GetThreadContext3` (SVC 0x33) pause a guest thread blocked in a native HLE wait (`dm_thread_native_wait`, `h_oe_PopMsg`, `dm_host_lock`) only when the wait was entered on the host big stack, whose guest stack and callee-saved registers `dm_bigstack_enter` saved at the guest call (`dm_bigstack_guest_ctx`); other native waits are signalled as before (no register snapshot taken in C code); an exact waiter parks on native-wait exit without holding host mutexes |

## Generic host runtime-profile sites

Behind `-PnxGenericHost=true` only (`DM_RUNTIME_PROFILE`, defined by `dm/peanuts/profile/game_profile_generic.h`); the default per-title build and the
Mac/iOS Makefile build take the unchanged `#else` branch at every one of these, byte for byte. Listed here so a person rebasing a conflict at one of
these lines knows the `#ifdef DM_RUNTIME_PROFILE` branch needs the same fix, not just the `#else` one, and so a *new* `DM_GAME_*` macro's two other
required edits (a `gen_runtime_profile.py` table entry, and - only for a brace-initializer macro - a converted call site here) are not missed on the
next sync (found in review: upstream added 6 macros in the 73 commits since the fork point).

| File : site | Macro(s) | What the runtime branch does |
|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` `nvn_api()` | `NVN_API_MAJOR`/`MINOR` | reads `g_profile.has_nvn_api` instead of `#ifdef` |
| `dm/host/hle_sdk16.c` `font_skip()` | `SHARED_FONT_TTF` | reads `g_profile.has_shared_font_ttf` instead of `#ifdef` |
| `dm/host/hle_sdk16.c` `h_oe_DispVer()` | `DISPLAY_VERSIONS` | reads `g_profile.display_versions[]`/`ndisplay_versions` instead of a `static const` array |
| `dm/host/hle_cheats.c` `profile_version()` | `DISPLAY_VERSIONS` | same table, second call site (the cheat panel's version line) |
| `dm/host/main.c` `host_preload()` module list | `MODULES` | reads `g_profile.modules[]` instead of `static const char *def[]` |
| `dm/host/main.c` `host_preload()` top | - | calls `profile_rt_load()`/`profile_rt_load_seed()`, before any `DM_GAME_*` read in this function |
| `dm/gfx/vk_android/vka_shader.c` `one_lane_forced()` | `SUBGROUP_ONE_LANE` | reads `g_profile.subgroup_one_lane[]` |
| `dm/gfx/vk_android/vka_draw.c` `vegetation_cut()` | `MESH_VEGETATION_CUT` | reads `g_profile.mesh_vegetation_cut[]` |
| `dm/gfx/vk_android/vka_draw.c` `prepass_listed()`/`mesh_cut()`/`prepass_draw()` | `MESH_PREPASS_CUT` | each reads `g_profile.mesh_prepass_cut[i][0..3]` (same `uint64_t[4]` row shape) |
| `dm/host/loader.c` `window_apply()` | `WINDOW_FN` | reads `g_profile.window_fn[]` |
| `dm/host/loader.c` `levels_apply()` | `RES_LEVELS` | reads `g_profile.res_levels[]` |
| `dm/host/probe.c` `drs_install()` | `DRS_CTL` | reads `g_profile.drs_ctl[]` |
| `dm/host/hle_fpslock.c` `k_steps`/`NSTEPS` | `FPS_STEPS`/`NFPS_STEPS` | `NSTEPS` becomes the profile's fixed row capacity (it also sizes other file-scope arrays); `k_steps` is a lazily-filled, `pthread_once`-guarded copy of `g_profile.fps_steps[]` |
| `dm/host/hle_render.c` `k_rcfg`/`k_rq` | `RENDER_CFG`/`NRENDER_CFG`, `RENDER_QUALITY`, `RENDER_DEFAULT_OUT` | `k_rcfg` is `dm_pf_rcfg_rows()` (loader.c), `k_rq` is `g_profile.render_quality`; the count and default output are plain scalars |
| `dm/host/loader.c` `dm_pf_rcfg_rows()` (new) | `RENDER_CFG` | builds `rcfg_row_t` rows (pointers into `g_profile.render_cfg[].build`) once, `pthread_once`; used by `render_cfg_row()`, `rt_pool_apply()` and hle_render.c |
| `dm/host/loader.c` `render_cfg_row()`, `rt_pool_apply()` | `RENDER_CFG`/`NRENDER_CFG` | read `dm_pf_rcfg_rows()` instead of a `static const` array |
| `dm/host/loader.c` `dm_pf_rtpool_rows()` (new), `rt_pool_apply()` | `RT_POOL`/`NRT_POOL` | builds `rtpool_row_t` rows over `g_profile.rt_pool[]` once, `pthread_once` |
| (no site edit) | `EVENT_WAIT`, `OCCLUSION_SPLIT_PASS`, `LOW_RAM_PLACE_PART_MB`, `LOW_RAM_IMG_CACHE_MAX_MB`, `LOW_RAM_APP_POOL_MB`, `IMAGE_RAW32`, `SPARSE_PLAIN_ALL` (Peanuts' own keys) | scalars read at run time (vka_worker.c, vka_exec.c, vka_tex.c, hle_svc.c); `game_profile_generic.h` maps each to its `g_profile` field |
| `dm/gfx/vk_android/vka_pso.c` | seed (`vk_prewarm_seed.h`) | not edited: `dm/peanuts/profile/vk_prewarm_seed_generic.h` defines the same `dm_vk_prewarm_seed`/`_len` symbols, set by `profile_rt_load_seed()` |
| `dm/gfx/vk_android/vka_replay.c` `nxhost_replay()` top | - | calls `profile_rt_load()`/`profile_rt_load_seed()` too (nxreplay needs a profile for its `DM_GAME_ID` capture check) |

Also gated, but not `#ifdef`-paired with upstream code (new Peanuts-owned files/functions, not a duplicated site):
`android/host/CMakeLists.txt` (`nxhost_add_generic()`), `android/app/src/main/cpp/CMakeLists.txt` (one `nxlaunch` target), `android/app/build.gradle`
(`nxGenericHost` property, `nxGenericProfiles` task), `android/app/src/main/java/dev/nxnative/android/Native.java` (`load()`),
`android/app/src/ondevice/java/dev/nxnative/android/PackService.java` (`DM_UE_HOST_LIB`, `DM_PROFILE_PATH`/`DM_PROFILE_SEED` for the Oodle worker).

## Summary of good upstream-contribution candidates (general fixes, not Peanuts-specific)

- MT Framework ARC v7 short-path layout and streamed SPK records ([shader reader](../docs/reference/shaders.md#arc-v7-archives-with-short-paths)).

1. `dm/host/plat/plat_android.c` — stack guard-page exclusion (IL2CPP GC crash fix)
2. `dm/host/crash.c` — stripped-library lib+offset in crash output
3. `dm/host/loader.c` — module arena (fixes an Android-only OOB read vs the console's layout)
4. `dm/host/hle_audren.c` — clock-paced render thread (fixes AAudio catch-up/audio drag)
5. `dm/gfx/vk_android/vka_tex.c` — NULL-texture-registration clear, sampler descriptor table sized
   for every pool's span, buffer textures as 2D row-wrapped images
6. `dm/gfx/vk_android/vka_exec.c` — sRGB↔linear converting copy between formats
7. `dm/gfx/vk_android/vka_draw.c` — indirect quad/line-loop draws read on the CPU instead of skipped
8. `dm/gfx/tools/shader_split.py` — on-device worker-pool split + comment-insensitive table compare
9. `dm/gfx/tools/uepak.py` — off-Mac AES path (`_nxaes`) for the packer
10. `dm/gfx/tools/vk_android_build.py` (exception, not edited directly, but referenced wiring in
    `PackService.java`) — worker-pool/zstd-level changes, per review
11. `scripts/pack_android.py`: `split_shaders` and `swap_in` move a listing's files by rename; on an exFAT/FAT drive
    macOS moves each file's AppleDouble `._<name>` with it, so the listing's `._` entry is gone by its turn and the pack
    stops with FileNotFoundError (found packing Link's Awakening from a .nup on an exFAT drive). Both skip an entry that is
    gone. The same file's `peanuts_env` (the phone packer's DM_SPLIT_DIRECT=1 and DMSH_VK_ZSTD_LEVEL=6 for a computer's
    pack) is Peanuts-specific and stays local
12. Windows paths in the survey and the Unreal split: `dm/games/profile_guess.py` `romfs_files` (`as_posix()`), `dm/gfx/tools/uepak.py`
    `Toc` file names and `dm/gfx/tools/shader_split.py`'s two pak labels (`posixpath.normpath`). On Windows `os.path.normpath` / `str(Path)` gave `\`,
    so the provisional profile's `romfs_marker` read `TetrisEffect\Content\…` and the shader map's sources `..\..\..\Engine\…`
    instead of `Engine/…` (found on Tetris Effect: Connected, `dm/games/0100DE501433A000/README.md`). No change on macOS or Linux
13. `dm/tools/docs_patches.py` writes `docs/agents/game-patches.md` with `newline='\n'`: on Windows `Path.write_text` translated every line end to CR LF,
    so a regeneration showed the whole page changed. No change on macOS or Linux
14. `scripts/pack_android.py` `copy_time` (issue #495): the shader library's and the stamp's copies into the pack take only src's modification time,
    not `shutil.copystat` / `copy2`. A microSD card or a USB drive on Android refuses `os.utime` (EPERM), which stopped Prepare at "Finishing the pack"
    after the whole build; there the copy is kept without its time and the next pack copies it again
    (`docs/reference/packing.md`, found on Hogwarts Legacy, `dm/games/0100F7E00C70E000/README.md`)
15. `dm/gfx/vk_android/vka_draw.c` — depth / stencil dynamic state set again at each render pass (Qualcomm 512.676 loses it at a new pass)
16. `dm/host/hle_hid.c` `DisconnectNpad` (issue #872): the Handheld npad, the console's own controls, stays connected, as on a console. Echoes of Wisdom
    disconnects every npad again and again on its load screen, and the built-in controller, let go until a button press, lost its stick there
    (`docs/reference/services.md`, found on Echoes of Wisdom, `dm/games/01008CF01BAAC000/README.md`)

`dm/host/hle_fpslock.c`'s new `EXTRA_VSYNCS_U8` lock kind is also upstream-worthy infra; its two
per-game rows (Link's Awakening, Echoes of Wisdom) should instead move to a Peanuts-owned
`dm/games/<id>/peanuts.tsv` overlay once that mechanism lands, so upstream's own `k_locks[]` table
stops needing a local edit at all.
- Scheduled signed-offset jump tables through x18 ([rewriter reference](../docs/reference/rewriter.md#offset-jump-tables-with-a-distant-unsigned-guard)).

## Round 3 (2026-11-13) — launcher support

Two new upstream hunks, both one-liner hooks per PEANUTS.md rule 2 (its "Allowed hook sites" list was
updated in the same change to name both sites explicitly):

| File | Hunk | Marker |
|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | one new line in `onCreate`, right after the existing `dev.peanuts.Companion.start` hook: `dev.peanuts.launch.RecentGames.touch(...)` | trailing `// PEANUTS: last-3-played dynamic shortcuts (LAUNCHERS.md)` |
| `android/app/src/main/AndroidManifest.xml` | one new `<activity-alias>` block, `dev.peanuts.launch.LaunchActivity`, beside the existing `${applicationId}.Launch` alias | a `<!-- PEANUTS: ... -->` comment directly above the block |

Both files were already "marked" in the table above for earlier Peanuts hunks; this round adds one more
hunk to each, still fully marked. No upstream-candidate general fix here: both lines only call out to
Peanuts-owned code (`dev.peanuts.launch.*`) or declare a Peanuts-owned manifest component. Detail and the
device-verification checklist: `peanuts/docs/LAUNCHERS.md`.

## Round 4 (2026-11-13) — custom build folder

One new upstream hunk, a minimal marked hook per PEANUTS.md rule 2 (the "Allowed hook sites" list was
updated in the same change to name the new site):

| File | Hunk | Marker |
|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/AppStorage.java` | `pack()`: when app storage has no pack for the title yet, reads a build folder's `<title ID>/pack` (`dev.peanuts.PeanutsPrefs.buildPackDir`) instead of always returning `packs/<title ID>` | trailing/line-above `// PEANUTS: ...` on the new `if` block |

No upstream-candidate general fix: the behaviour only exists because of the Peanuts-owned build-folder
setting (Settings › Library › Build folders). `AppStorage.pack(...)` supplies the default destination.
`android/app/src/main/java/dev/nxnative/android/Folders.java` adds the configured folders' existing packs to
`PackFind` in a marked hunk. The game sheet can choose a destination for a single title.

## Round 5 (2026-11-13) — code mods wired into the on-device build

Five upstream hunks, all additive and all behind "nothing given, nothing changes" guards (a normal,
unmodded build takes none of `--modules`/`--mod-exefs`/`--mod-patches`, never sets `mod_args`, never
calls `reuseShaders`):

| File | Hunk | Marker |
|---|---|---|
| `scripts/pack_android.py` | `--modules`/`--mod-exefs`/`--mod-patches` argparse flags, `merge_mod_modules()`, `apply_mod_patches()`, the variant `profile.bin` write in `main()` | `PEANUTS begin`/`PEANUTS end` blocks (too much logic for a one-line hook, per rule 2's own documented exception for a "genuinely can't be a hook" feature) |
| `android/app/src/ondevice/java/dev/nxnative/android/Job.java` | `modArgs()`/`modArgs(String)`/`reuseShaders(File)` | `PEANUTS begin`/`PEANUTS end` block after `adopt()` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | the "rewrite" case appends `Job.modArgs()`'s tokens to its argv when not empty | `PEANUTS begin`/`PEANUTS end` block |
| `android/app/src/main/java/dev/nxnative/android/AppStorage.java` | the class and `pack()` made `public` | a `PEANUTS:` comment directly above the class declaration |
| `android/app/src/ondevice/AndroidManifest.xml` | one new `<service>` line, `dev.peanuts.build.ModBuildService`, beside the existing `BuildService` line | trailing `<!-- PEANUTS: ... -->` comment |

No upstream-candidate general fix: every one of these exists only to carry a Peanuts-owned feature
(build-time code mods) through files the normal, unmodded build also uses — none of it is a correctness
fix to the normal path. `dm/peanuts/profile/gen_runtime_profile.py`'s new `profile-modules` subcommand
and all of `dev.peanuts.build.ModdedBuild`/`ModBuildService`/`ModBuildPipeline`/`ModBuildRequest` and the
`dev.peanuts.ui.Upstream.game()` addition are Peanuts-owned new code, not upstream edits, so they are out
of scope for this file. `dev.peanuts.settings.ModsSection`'s and `dev.peanuts.ui.GameSheet`'s edits are
Peanuts-owned files too. Full detail, the variant's on-disk layout and the device-test recipe: the mods
build report (owner's session log) and `PEANUTS.md`'s 2026-11-13 "build-time half" status entry.

## Round 6 (2026-11-14) — code mods whose modules branch into each other

A mod made for the console may branch straight from one module into another (Luminescent Platinum for
Pokemon Brilliant Diamond 1.3.0: 106 `b`/`bl` patched into main that go to the `subsdk1` it adds, and 1,228
from that module into main), at the distances the modules have on the console. The packer works those out
(`dm/tools/xmod.py`, new), the rewriter checks and lists them, the loader aims them again. Upstream hunks,
all behind "a build without code mods takes none of this":

| File | Hunk | Marker |
|---|---|---|
| `dm/tools/patch_nso.py` | `--xmod <layout file>` parsed with the other arguments; `xmod_table()` before the final summary line writes `<module>.xmod.tsv` or refuses the build. Without `--xmod` the output is byte for byte what it was (main and subsdk0 of Pokemon Brilliant Diamond 1.3.0 rewritten before and after: 16 of 16 output files the same, `build_src.sha256` apart, which records the rewriter's own hash), so the file before the change is kept as `dm/tools/rewriter_equiv/patch_nso.py.125819eecaa9` and existing packs stay up to date | a `PEANUTS:` comment and a `PEANUTS begin`/`PEANUTS end` block |
| `dm/host/loader.c` | `xmod_apply()`/`xmod_apply_all()` and its one call in `load_modules()`, after every module is mapped and before relocation: each row's `imm26` set for the bases the modules got here | `PEANUTS begin`/`PEANUTS end` block, a `PEANUTS:` comment on the call |
| `scripts/pack_android.py` | `cross_module()`, `xmod_keys()`, the `xmod` argument of `rewrite()`/`upgrade_keys()` (a module rewritten with a layout is keyed with it), an added module placed in the console's order (`merge_mod_modules`), `mod_build` rows in `pack.tsv` for the modules a mod supplies (a `build` row is compared with the game's own file, `BuildCheck.build`) | inside the existing `PEANUTS begin`/`PEANUTS end` blocks, `PEANUTS` comments on the single lines |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | the "pack" case appends `Job.modArgs()`'s tokens too: `pack.tsv` listed the game's own modules and the host never loaded the added one | `PEANUTS begin`/`PEANUTS end` block |

Second pass, same day: the addresses such a module keeps as data. The mod's subsdk1 has 116 relative
relocations whose addend lies outside the module (its GOT entries for globals and functions of main, at the
console's distance); the first one read stopped the game at subsdk1+0x172b8. `patch_nso.py`'s `xmod_table()`
lists them as `ptr` rows (the same block; the file before is `rewriter_equiv/patch_nso.py.e9e2bc834168`, the
output without `--xmod` again byte for byte the same: main and subsdk0, 16 of 16 files), `loader.c`'s
`xmod_apply()` stores the real address after `relocate()` (the same block, a second marked call),
`pack_android.py`'s `cross_module()` reads them with `xmod.far_pointers()` (inside its block; `import struct`
marked).

No upstream-candidate general fix here either. `dm/tools/ips.py`, `dm/tools/patch_ips.py` (a patch's offsets
count the NSO's 0x100-byte header, as Atmosphère applies them; a patch file named by the whole build ID),
`dm/tools/xmod.py` and `dev.peanuts.build.ModBuild`/`ModdedBuild`/`Prepare` are Peanuts-owned files.

## Round 7 (2026-11-14) — haptics and motion inside a game's page

The launcher's haptics and motion (`dev.peanuts.ui.Haptics` / `Motion`, the vocabulary of `design/haptics-motion-proposal.md`) reach the page a
held cover opens, which upstream draws. One hook per widget kind, each a call into `dev.peanuts.ui.Feel` (Peanuts-owned, all the logic); no call
site of a row, a switch or a dialog is edited. Twelve hunks in four files, every one additive: a listener runs exactly as it did, with a haptic
before it; with haptics off and motion reduced (Settings › Library) or in another process of the app (the game, the readiness check) the hooks do
nothing.

| File | Hunks | Hook | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/Ui.java` | 5 | `Ui.Setting`'s constructor (`Feel.row`: a row's tap), `Ui.Setting.toggle` (`Feel.toggled`: a switch), `Ui.button` (`Feel.button`), `Ui.Segmented` (`Feel.picked`), `Ui.navItem` (`Feel.nav`: a rail entry, and its pane's entrance) | trailing `// PEANUTS: ...` on each line |
| `android/app/src/main/java/dev/nxnative/android/PadFocus.java` | 2 | `Builder.create()` (`Feel.dialog`: a choice picked in the list), a `setPositiveButton` override (`Feel.confirm`: a confirm button with a listener) | trailing `// PEANUTS: ...`; a `PEANUTS begin`/`PEANUTS end` span |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 3 | `gameSettings()` (`Feel.page`: the page enters), `gameSettingsTop()` (`Feel.tab` around `build()`: a tab's tap and L1 / R1), `gameTab()`'s game-files list (`Feel.added`: the rows read off the main thread) | trailing `// PEANUTS: ...` on each line |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 2 | the header's Play (`Feel.launch`), `radio()` (`Feel.picked`: its dialog is a plain `AlertDialog.Builder`) | trailing `// PEANUTS: ...` on each line |

`Ui.java` and `PadFocus.java` are shared with upstream's other screens, so those get the same feedback from the same hooks (Home's cards and
Settings: rows, switches, buttons, choice dialogs, confirms); `dev.peanuts.ui.PUi` stays the copy without them (Peanuts' own screens call
`Haptics` themselves). No upstream-candidate general fix: every line calls Peanuts-owned code. The list of what plays where:
`android/app/src/main/java/dev/peanuts/settings/HOOKS.md`, section 4.

## Round 8 (2026-11-14) — Console mode and Resolution scale

Two settings for every game, each a Peanuts-owned file in upstream's launcher package (`Ui.Setting`, `Prefs.of` and `Profile` are package-private there) with
one-line hooks: `ScreenMode.java` (Console mode: the host's `DM_OPMODE`) and `ResScale.java` (Resolution scale: the host's `DM_RES_SCALE`).

Resolution scale is also a host feature, stage 1 of a general render-target scale. Its logic is in three Peanuts-owned files: `dm/gfx/vk_android/vka_resscale.h`
(the arithmetic and the module scan, no Vulkan; `dm/host/tests/t_android_resscale.c`, `make android-resscale`), `dm/gfx/vk_android/vka_resscale.inc` (the images:
included by `vka_tex.c`, since it works on the texture cache's tables under its lock) and `ResScale.java`. The hooks in upstream files, all guarded by
`vka_rs_on()` or by an image's `rsc` flag (both false with the setting at 1x, where the replay records what it did before):

| File | Hunks | Hook | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 3 | `vka_img.rsc` / `rs_no`; the declarations (`vka_rs_q`, `vka_rs_st`, `vka_rs_mu`, `vka_tex_rs_*`, `vka_rp_rs`, `vka_rs_rect`); `vka_shader.rs_fetch` and `rs_fb` (the 2D textures it fetches from or sizes by pixel, #703) | trailing `// PEANUTS: ...`; a `PEANUTS begin`/`PEANUTS end` span |
| `dm/gfx/vk_android/vka_tex.c` | 8 | `g_rswant` and the scaled extent in `img_create_`; the include; `upload()` and the region writes never go into a scaled image; `img_storage_upgrade` and `vka_tex_id_storage_pending` make it 1x for a shader image binding; `rt_gpu` reads it through a 1x scratch image | trailing `// PEANUTS: ...`; a `PEANUTS begin`/`PEANUTS end` span |
| `dm/gfx/vk_android/vka_draw.c` | 14 | `R.rsc` / `R.rsf`; `vka_rp_rs` (one scale per pass) and `rs_sc` (a scissor in the pass's pixels) with their three uses and `rp_begin`'s call; the viewport; `rs_support` (the support buffer's `render_scale`) and its call; `rs_fetch_fix` and its two calls; the memo's and the walk's resets; the NDSR stand-in's images at 1x | trailing `// PEANUTS: ...`; `PEANUTS begin`/`PEANUTS end` spans |
| `dm/gfx/vk_android/vka_exec.c` | 9 | `scissored`; `clear_color` / `clear_ds` ask `vka_rp_rs`; `clear_tex`'s region; `copy_bt`; `copy_t2t`'s rectangles and the scaled / unscaled cases; the DLSS stand-in's images at 1x (2); the statistics line | trailing `// PEANUTS: ...`; a `PEANUTS begin`/`PEANUTS end` span |
| `dm/gfx/vk_android/vka_present.c` | 3 | `present_one` reads the window texture under `vka_rs_mu` and scales the crop; the unlock; `present_main` takes it around `vka_fg_frame` | trailing `// PEANUTS: ...` |
| `dm/gfx/vk_android/vka_framegen.c` | 1 | the crop in a scaled window texture's pixels | trailing `// PEANUTS: ...` |
| `dm/gfx/vk_android/vka_shader.c` | 2 | `rs_scan` (what a shader does with the translator's scale code) and its call in `vka_shader_make` | a `PEANUTS begin`/`PEANUTS end` span; trailing `// PEANUTS: ...` |
| `dm/gfx/vk_android/vka_dev.c` | 1 | `vka_rs_init()` before the present starts | trailing `// PEANUTS: ...` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_RES_SCALE`, `DM_RES_SCALE_POT` in the restart-only names | `/* PEANUTS: ... */` |
| `dm/host/tests/Makefile` | 1 | `t_android_resscale`, `android-resscale` | a `# PEANUTS begin`/`# PEANUTS end` span |
| `docs/env_switches.tsv` | 2 rows | `DM_RES_SCALE`, `DM_RES_SCALE_POT` | `(PEANUTS; ...)` in the row |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 1 | `console_mode`, `res_scale` in `GAME_SETTINGS` (Reset to defaults) | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 2 | `ScreenMode.env`, `ResScale.env` in `settingsEnv` | trailing `// PEANUTS: ...` on each line |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 2 | `ScreenMode.row`, `ResScale.row` in Picture | trailing `// PEANUTS: ...` on each line |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 2 | `ScreenMode.defaultRow`, `ResScale.defaultRow` in Game defaults (since Round 17: the card Performance and picture, upstream's Settings has no Game defaults any more) | trailing `// PEANUTS: ...` on each line |

Upstream candidate: the host side as a whole is general (nothing in it names a game or Peanuts), but it is a first slice (see the header of
`vka_resscale.inc` for what scales and what falls back) and has not run on a device yet; not proposed upstream until it has.

### Round 8, after the first device run (2026-11-15): queued region writes and forced image drops

Breath of the Wild at 1.5x aborted after 131 s in `img_destroy` (a second free). The cache gives an image up whatever its reference count in two places
(eviction, `vka_tex_prune_locked` / `img_evict_locked`, and `vka_tex_drop_pool`), and a queued region write (`mtl_tex_write_region`: WriteTexels) holds its
image by pointer with a reference only. An image the game writes but has not drawn for two frames can be evicted and freed at once with writes still queued;
the next prepare then copies into, and releases, whatever has taken the freed `vka_img`'s memory. With the resolution scale that can be the old image of an
in-place swap (it was made right after a prune, with a count of 1), which the stray release destroys once more than its own callback. Without the scale the
same stray release lands on a new image of the cache. This is the cause as far as reading the code and a model of it go
(`dm/host/tests/t_android_imglife.c`, `make android-imglife`; `build/t_android_imglife old` shows the fault); it has not been confirmed on the device.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 1 | `vka_img.rw_pend`: region writes queued for the image | `// PEANUTS: ...` |
| `dm/gfx/vk_android/vka_tex.c` | 7 | `rw_cancel_locked` and its forward declaration; `mtl_tex_write_region` counts a queued write (and sends a write to a scaled image through the whole upload); the drain skips a cancelled entry and counts down; `vka_tex_prune_locked` does not evict an image with queued writes; `vka_tex_drop_pool` takes them back first | `// PEANUTS: ...` on or above each line |
| `dm/host/tests/Makefile` | (same span) | `t_android_imglife`, `android-imglife` | inside the `# PEANUTS begin`/`# PEANUTS end` span of Round 8 |

Upstream candidate: yes, the `rw_pend` part (eviction and pool drops against queued region writes) is a general fix, independent of the resolution scale.
In `vka_resscale.inc` (Peanuts-owned): no prune inside a change of scale any more, and the old image's holder gets a count no stray release can bring to zero.

## Round 10 (2026-11-15): six more games

A shader-chain change, on purpose: `DMSH_CHAIN` 9b2613d5216b → 9474b20069ad, `DMSH_VK_CHAIN` c3959e8b8f88 → 80271a5f763d → 4d3a924dcd04 (the second step, before anything was published on the first: the two spirv-val rewrites in the table; `DMSH_VK_ABI` unchanged, so a library of the older version still plays until its game is prepared again). No `vk_delta.tsv` was published for the new version, so that update is a full translation per game.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/third_party/ryujinx/src/Ryujinx.Graphics.Shader/StructuredIr/AstOptimizer.cs` | 2 | `ReadsWritableMemory`: a load of memory the shader can write is not propagated to its use (nx2android's rule; Final Fantasy Resonance's radix sort, blinking fog and fire) | `// PEANUTS ...` |
| `dm/gfx/tools/dmsh_xlate_bin/*.dll`, `dm/gfx/tools/dmsh_chain.lock`, `dm/gfx/nvn/dmsh_chain.h`, `dm/gfx/nvn/dmsh_chain_vk.h` | generated | the PC translator rebuilt on Linux (.NET 10.0.114) and the versions that follow; the lock's two Apple lines are as they were (not measurable on Linux: a Mac release measures them again) | generated |
| `dm/gfx/tools/shader_split.py` | 1 | `oodle`: on the phone the game's decoder runs in the app's host library (Pokémon Legends: Arceus's GFPAK archives) | `# PEANUTS begin`/`end` |
| `dm/gfx/nvn/hle_nvn.c`, `dm/gfx/vk_android/vka.h`, `vka_dev.c`, `vka_draw.c`, `vka_exec.c`, `vka_shader.c`, `vka_ctl.c`, `dm/host/tests/Makefile`, `docs/env_switches.tsv` | several | transform feedback on the Vulkan replay (`vka_tf.c`, `vka_tf_spv.c`, `vka_tf.h` are Peanuts-owned): `VK_EXT_transform_feedback`, the Xfb decorations patched into the vertex module when it is made; `DM_VK_XFB=0` turns it off | `// PEANUTS ...` |
| `dm/gfx/nvn/nvn_dirty.c` | 5 | `born`: a pool made over memory an earlier pool held counts older stamps as written (nxnative's fix, which Skyward Sword HD's profile depends on) | `// PEANUTS ...` |
| `dm/host/hle_fpslock.c` | 1 | the Unity targetFrameRate row for Pokémon Shining Pearl's `main` | `// PEANUTS ...` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 1 | files the split could not decode get their own failure text (not "the dump may be damaged") | `// PEANUTS begin`/`end` |
| `dm/gfx/tools/vk_android_spv.py`, `dm/gfx/tools/vk_android_build.py`, `dm/gfx/nvn/dmsh_chain_vk.h` | 1 + 1, generated | `extended_format_caps`: a module with an image type of a format outside the base set (Rg32ui) declares `StorageImageExtendedFormats`; `workgroup_plain_arrays`: a Workgroup variable whose array type carries `ArrayStride` (shared memory of 8 words has the type of the support block's `uint[8]` member) gets an undecorated array type of its own. Final Fantasy Resonance: 105 + 10 of its 73,496 shaders failed spirv-val, all 115 build now. Python only: no translator rebuild, `DMSH_CHAIN` stays 9474b20069ad; `DMSH_VK_CHAIN` 80271a5f763d → 4d3a924dcd04 (`DMSH_VK_ABI` unchanged). Control: 5,324 other shaders of the game (its other 2,819 compute shaders, 2,001 pixel, 500 vertex, 4 geometry) built with the tools before and after have the same library entry hash, every one | `# PEANUTS begin`/`end`, `# PEANUTS` |

Upstream candidates: the `ReadsWritableMemory` rule and `born` are upstream's own already (nxnative has both).

### Round 10, pacing on the panel's own refresh (2026-11-15)

`dm/gfx/vk_android/vka_panel.h` (Peanuts-owned, test `dm/host/tests/t_android_panel.c`, `make android-panel`): the panel's refresh period and phase estimated from the
actual present times `VK_GOOGLE_display_timing` reports. Two switches, both default on: `DM_VK_PACE_PANEL` (the host's pacing clocks tick in whole measured refreshes
instead of a free-running 60.000 Hz) and `DM_VK_PRESENT_GRID` (every game frame gets a desired present time on the measured grid). Frame generation's own timing is
as it was.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_present.c` | 5 | the include; the estimator's state; `timing_poll` feeds it every actual present time; `present_one` takes a grid time for a game frame whose period is a whole number of refreshes (the limit's period when longer), before the older rule; `vka_panel_tick` (the accessor) and `vka_panel_line` (the `[vk] panel` statistics line: period, the pacer's source, on-screen intervals in refreshes, the companion's state) | `// PEANUTS ...`, `// PEANUTS begin`/`end` |
| `dm/gfx/nvn/hle_nvn.c` | 6 | weak defaults of the two functions; `tsummary` prints the line after the on-screen line; the present's slot period goes through `vka_panel_tick` (what the game is told about its period does not change); the on-screen statistics ask for a present's time by its ticket (`g_pres_tk`, kept at each present), not by the window's count of presents, which starts again when the game makes its window again: every reading after that was lost ("no timing 300", Final Fantasy Resonance) | `// PEANUTS ...` |
| `dm/host/hle_fpslock.c` | 1 | `fps_limit_wait`: the limit's period through `vka_panel_tick` | `// PEANUTS ...` |
| `dm/host/hle_sdk16.c` | 1 | the vi vsync event's period through `vka_panel_tick`, unless `DM_VSYNC_HZ` is set | `// PEANUTS ...` |
| `dm/host/tests/Makefile` | 1 | `android-panel` | `# PEANUTS begin`/`end` |
| `docs/env_switches.tsv` | 2 rows | the two switches | generated table, rows by hand |

`dm/peanuts/peanuts.c` (ours) counts the second-screen page's frame requests for the line. Upstream candidate: yes, as a whole (upstream paces the same way on Android).

### Round 10, the adb control interface (2026-11-15)

`dev.peanuts.ctl` (Peanuts-owned, `peanuts/docs/CONTROL.md`): commands over `am start` behind `android.permission.DUMP`, and a status file. It reaches upstream's
package-private classes through reflection (`dev.peanuts.ctl.Up`, as `dev.peanuts.ui.Upstream` does), so the upstream files carry only these hooks:

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/AndroidManifest.xml` | 1 | the activity `dev.peanuts.ctl.Command`: exported, `android:permission="android.permission.DUMP"`, no display | `<!-- PEANUTS: ... -->` above it |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 4 | `onCreate` and `onNewIntent`: `Ctl.attach(this)` (commands that waited for the screen run; they come from the package's own queue, no extra is read); `build()`: `Ctl.screen()` (the status file names the page); `start(Game)`: `Ctl.started(...)` (Play's answer, and the pack the game started with) | `// PEANUTS: ...` on each line |

Each hook returns at once until a command was received in the process. Not an upstream candidate (upstream has its own adb extras, `AdbControl`).

### Round 10, texel buffers the GPU writes (2026-11-15)

`dm/gfx/vk_android/vka_tbuf.h` (Peanuts-owned, test `dm/host/tests/t_android_tbuf.c`, `make android-tbuf`): how a read-only buffer texture bound to a texel buffer slot
is read. The copy of the CPU's bytes taken at recording (`DM_VK_TBUF_COPY`, our own earlier addition) is wrong for a buffer the GPU writes earlier in the same work.
Final Fantasy Resonance on an AYN Thor: the particle instance counts, written by compute dispatches through storage texel buffers, were read from leftover memory in a
scene's first frame, the indirect draws got a huge instance count and the GPU timed out in 40-50 % of the loads. Stores through a storage texel buffer are now kept as
GPU writes of that range, and while one is not done a read-only texel buffer over it is viewed in place, or for a dispatch copied on the GPU when the device cannot view
it there. `DM_VK_TBUF_GW=0` is the behaviour before. Buffers the GPU has not written keep the CPU's copy.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tex.c` | 6 | the include; `gw_add` keeps the storage texel buffer flag when the same opaque range is recorded again; `vka_tex_gw_tbuf` (the flagged opaque write) and `vka_tex_gw_tbuf_pending` (such a write over a range is not done); `g_gw_tb` counts the flagged writes kept (raised in `gw_add`, lowered where a done write is dropped), so `vka_tex_gw_tbuf_pending` returns at once when there is none | `// PEANUTS ...`, `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka.h` | 1 | the two declarations | `// PEANUTS ...` |
| `dm/gfx/vk_android/vka_draw.c` | 5 | the include; `tbuf_gcopy_end` and `tbuf_gw_note` (the `tbuf gw` log line, once per shader, binding and path); `tbuf_view`: the choice through `vka_tbuf_path`, the copy on the GPU (`vkCmdCopyBuffer` into scratch memory after a full barrier), the pending dispatch barrier recorded before a dispatch that reads such a buffer in place; `tbuf_view`: a writable storage texel buffer marks its range; `vka_dispatch`: the barrier after the copies, before the dispatch | `// PEANUTS ...`, `// PEANUTS begin`/`end` |
| `dm/host/tests/Makefile` | 1 | `android-tbuf` | `# PEANUTS begin`/`end` |
| `docs/env_switches.tsv` | 1 row | `DM_VK_TBUF_GW` | generated table, row by hand |

Left as it was: a draw's read-only texel buffer that the GPU wrote and the device cannot view in place (no copy can be recorded inside the draw's pass: the CPU's copy,
with a `tbuf gw` line saying so); ranges written through storage buffers, raw global memory or texture to buffer copies (their marks can cover far more than was
written, so they do not take the CPU's copy away); buffer textures read as 2D images (`DM_VK_TBUF`, `vka_tex.c`), which are uploaded again once a GPU write is done.

### Round 10, draws that are not skipped for a background pipeline (2026-11-15)

`dm/gfx/vk_android/vka_psosync.h` (Peanuts-owned, test `dm/host/tests/t_android_psosync.c`, `make android-psosync`): with `DM_VK_PSO_ASYNC` on (the launcher's default) a draw
whose pipeline the cache lacks is skipped until a background thread has made it. Super Mario Odyssey on an AYN Thor drew a black picture with only the HUD for a whole
first run (no pipeline cache yet), and still did with every pipeline made: a skipped draw's result was kept by the game. One fixed rule, with no switch, on whenever
`DM_VK_PSO_ASYNC` is: two kinds of draw get a missing pipeline on the frame path instead, as with `DM_VK_PSO_ASYNC=0`: a draw into a target of at most 64x64 of the
game's pixels, and a draw that writes memory or runs with the rasterizer off. Verified on the AYN Thor (Odyssey's first launch is right with the first kind alone).
Two more kinds were tried the same day and taken out with their switches: draws of at most 6 vertices (a 2D game draws everything that way: OCTOPATH TRAVELER 0
had 99 pipelines held on the frame, frames up to 564 ms) and draws into targets not drawn every frame (no game needed it; 36 more held there).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_pso.c` | 9 | the include; the stats line's buffer in `mtl_pso_line` (960 bytes, was 200: the line was cut before the new counts); the counters; `as_main` notes its thread on the entry it builds and puts its priority back after each build (2 hunks); `vka_pso_async_line`: the counts of the draws not skipped, by kind, and their frame time (2 hunks); `last_g` at file scope; `vka_gfx_pipeline_now` (the last lookup's queued job taken back and built on the frame path, or the frame waits for the thread that has it; the first of each kind logged) | `// PEANUTS ...`, `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka.h` | 1 | the declaration | `// PEANUTS ...` |
| `dm/gfx/vk_android/vka_draw.c` | 2 | the include; `draw_body`: when the pipeline lookup returns none, `vkps_why` decides and `vka_gfx_pipeline_now` makes it | `// PEANUTS ...`, `// PEANUTS begin`/`end` |
| `dm/host/tests/Makefile` | 1 | `android-psosync` | `# PEANUTS begin`/`end` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1 entry, generated | "A draw skipped for its pipeline left a result the game kept (Android)" | `PEANUTS` in the Symptom text (the index copies it) |

Left as it was: a kept result drawn into a larger target (a cube map, a shadow atlas, a texture drawn once with scene geometry) is skipped while its pipeline is
made. Upstream candidate: yes, as a whole (upstream's asynchronous pipelines skip the same draws).

### Round 10, texture copies go by the textures' formats (2026-11-15)

Super Mario Odyssey on an AYN Thor (Adreno 740, Turnip; the same picture on an Adreno 840 with Qualcomm's driver, issue #21): water, crystal and other refracting materials
drew flat bright green. `copy_t2t` chose between a plain copy and a converting blit by the two images' formats; a copy between two R11G11B10 textures, the second sharing
an R32 float texture's image (learned view formats), was converted into the float image and read back as R11G11B10. The copy now goes by the textures' formats, and a copy
that does convert with such a side goes through scratch images of the textures' formats. Verified on the device with learned view formats on. A profile key that turned
learned view formats off for the game was written first and taken out again: the profile's format is as it was.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_exec.c` | 6 | `SCONV_N` 8 (was 4); `copy_t2t`: `tsf` / `tdf`, the textures' formats, and `fs` / `fd`; the plain copy's condition, its note and the blit's checks go by them; a converting copy with a side whose image has another format goes through `sconv_image` scratch images | `// PEANUTS ...` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1 entry, generated | "Refracting materials flat green through a shared image of two formats (Android)" | `PEANUTS` in the Symptom text (the index copies it) |
| `dm/games/0100000000010000/README.md` | 2 | the Rendering item and an Open item (the opening not checked again) | `PEANUTS` in the text |
| `docs/env_switches.tsv` | 1 row | the missing row of `DM_OODLE_OOZ` (the opt-in worker of this round's `shader_split.py` / `ue_ondevice.py` hook) | generated table, rows by hand |

Not audited: other operations that take an image's format where the texture's is meant (the DLSS stand-in's blit, clears outside a pass). Upstream candidate: yes
(upstream's `copy_t2t` judges by the images the same way).

### Round 10, Oodle and Unreal games built on a Linux PC (2026-11-15)

The PC builder refused every game with Unreal shader archives, and Pokémon Legends: Arceus stopped at its shader split: a PC has neither the Mac host nor the
phone's host library to run the game's own Oodle decoder. `dm/third_party/ooz` now holds the open-source ooz decoder (powzix/ooz `05038060`: `kraken.cpp` and
`stdafx.h` byte for byte, GPL-3.0-or-later by the notice in `kraken.cpp`) with `unoodle`, a worker program around it that answers `DM_OODLE_SERVE`'s requests.
`peanuts_build.py` builds it on x86-64 Linux and sets `DM_OODLE_OOZ` and `DM_UE_DECODE` for the four games it lists (`PC_DECODE`: Arceus, FINAL FANTASY RESONANCE,
OCTOPATH TRAVELER 0, DRAGON QUEST III HD-2D Remake, the last without the worker). The worker is a program of its own behind a pipe, linked with no MIT file, and is
not in the APK. Its output is taken only when the split's shader keys are exactly the profile's.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `scripts/pack_android.py` | 3 | `ooz_split_checked`: with `DM_OODLE_OOZ` the split counts only when its keys are the profile's (one missing or one more stops the pack, the message names the ooz decoder); `split_shaders` calls it and refuses a profile without a `shader_map.tsv` | `# PEANUTS begin`/`end`, `# PEANUTS ...` |
| `dm/gfx/tools/shader_split.py` | 1 | `oodle`: a failed stream's message names the ooz worker when `DM_OODLE_OOZ` is set (it said "the game's decoder in the Mac host") | `# PEANUTS ...` |
| `dm/third_party/README.md` | 1 row | `ooz/` | `[PEANUTS]` in the row |
| `docs/env_switches.tsv` | 1 row | `DM_OODLE_OOZ`: who sets it, and the key check | generated table, rows by hand |
| `dm/third_party/ooz/` | new folder | `README.md`, `build.sh`, `unoodle.cpp`, `ooz-port.patch`, `ooz-guards.patch` (each marked `PEANUTS` at its top); `kraken.cpp`, `stdafx.h` and `COPYING` are in `peanuts/upstream-unmarked.txt` (kept byte for byte) | see left |

Peanuts-owned, no marker needed: `peanuts/scripts/peanuts_build.py` (`pc_decode`, `build_unoodle`, `build_nxaes`), `dm/gfx/tools/ue_ondevice.py` (`OozWorker`, the log
line), `peanuts/tests/test_unoodle.py`, `peanuts/tests/test_peanuts_build.py`, `peanuts/docs/BUILDER.md`. Not touched: the shader library version chains
(`dmsh_chain.py` `FILES`, `vk_android_build.py` `VK_FILES`), the Android app. Upstream candidate: no (upstream builds on a Mac, which has the game's decoder; and
ooz has no licence file upstream, `dm/third_party/ooz/README.md`).

### Round 10, missing shaders that point at DLC that was not imported (2026-11-15)

(Corrected below, "Round 10, the shaders of another listed version": this round took Mario Kart 8 Deluxe's 135 missing shaders for DLC that was not imported.
They are update 4.0.1's. What follows is kept for the message it added, which no known game needs.)
A dump lacked shaders of the profile's map (29,650 of 29,785 found), and both builders said
the dump was of another version, incomplete or modified ("dump the game again"). The missing shaders' rows in the profile's `shader_map.tsv` name their files, so the
message now asks the game files: shaders whose files are not there, in an import without add-on content, are reported as DLC that was not imported, with what to do
(the phone: set the DLC folder, delete the `.nup`, build again; the PC: pass the DLC `.nsp` and `--force-nup`). Files that are there with other shaders, or missing
files in an import that has add-on content, keep the old words with a count and an example; an import that cannot be asked keeps them with the DLC named as a
possibility. No profile says whether its game has add-on content, so the cause is worded as the usual one (the PC's words were made weaker since: "Round 10, the tools before the release"). The split itself is not changed.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `scripts/pack_android.py` | 3 | `lacking_shaders`: the message of a split that lacks shaders, from the map's sources, the RomFS the split read and the dump's add-on count; `split_shaders` raises it; `main` keeps the count (`a.dlc_count`) | `# PEANUTS begin`/`end`, `# PEANUTS ...` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 3 | `splitMatchesProfile`: `lack()` reads what the split lacks before its tables are deleted (`Lack`, `inRomfs`: a `.nup`'s package or a dump folder), and the three messages | `// PEANUTS begin`/`end`, `// PEANUTS ...` |
| `android/app/src/main/java/dev/nxnative/android/PrepareText.java` | 1 | `addonNotImported`, `shadersDiffer` with a count and an example, `shadersDifferUnread`, `shown` | `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/ShaderLibs.java` | 1 | `missingSources`: the keys a split lacks and the RomFS path each row names | `// PEANUTS begin`/`end` |
| `android/app/src/jvmtest/java/dev/nxnative/android/PrepareTextJvmTest.java`, `ShaderLibsJvmTest.java` | 1, 2 | the three texts; a `missing` command | `// PEANUTS begin`/`end`, `PEANUTS` in the line |
| `dm/tools/tests/test_pack_android_builds.py`, `test_android_preparetext.py`, `test_android_shader_delta.py` | 1 each | `lacking_shaders`' four cases; the service's wiring; `missingSources` | `# PEANUTS ...` |

Peanuts-owned, no marker needed: `peanuts/docs/FAQ.md` (the new question), `peanuts/docs/BUILDER.md` (the flag list). Not touched: `shader_split.py` and the
on-device worker (the evidence is in the tables and the game files), the shader library version chains (`dmsh_chain.py` `FILES`, `vk_android_build.py` `VK_FILES`;
`scripts/pack_android.py` is in neither). Not done: a warning before the import (the importer's `probe` reports the titles in the given files only), and a
re-import action in the app (a build reuses a `.nup` that is there; the message says to delete it). Not run on a device or against the game's files.
Upstream candidate: the count and the example yes; the DLC wording names this fork's Settings and builder.

### Round 10, a game read from its dumps, stage 1 (2026-11-15)

The host can mount a game's RomFS and its add-on content straight from the player's NSP or XCI dumps at run time (`DM_ROMFS=nsp:<base>[|<update>]`, keys from
`DM_NX_KEYS`), with no `.nup`: `peanuts/docs/NSP-DIRECT.md`. The image over the dumps and the reader are Peanuts-owned (`dm/peanuts/peanuts_nsp.c`, the importer's
`nx_nca.c`, `nx_crypto.c`, `nx_lz4.c`); the host's file system gets a third kind of image entry beside the plain and the zstd ones. Native code and PC tests only:
the app does not set the new form yet, and the build still uses the `.nup`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_fs.c` | 9 | the include of `peanuts_nsp.h`; `img_open` opens a dump spec, checking the dumps against the running game's program ID and main build ID; `mount_ex`, `romfs_work_size` and `dm_aoc_usable` take a dump spec where they take a `.nup` spec; `aoc_dir` knows `<index>.nsp` (a dump, a link to one, a link to `fd:<n>/<name>`); `img_serve` reads a `.zs` file's first bytes through the section reader; `h_fs_ReadFile` serves an `IMG_ENT_NSP` entry (and logs it for `DM_FSLOG`); `h_fs_MountRom` takes `DM_NSP_ROMFS` in place of `DM_ROMFS` (the diagnostic switch, the only way in until the launcher side is built) | `// PEANUTS begin`/`end`, `// PEANUTS: ...` |
| `dm/host/hle_misc.c` | 1 | `aoc_load` counts `<index>.nsp` entries of `DM_AOC_DIR` | `/* PEANUTS: ... */` |
| `android/host/CMakeLists.txt` | 3 | `NSP_C`: `peanuts_nsp.c` and the importer's three reader files in the host library, at `-O2`; `DM_NSP_DIRECT` in both host targets' definitions | `# PEANUTS begin`/`end`, `# PEANUTS: ...` |
| `docs/env_switches.tsv` | 4 rows | `DM_NX_KEYS`, `DM_NSP_ROMFS` (new); `DM_ROMFS` and `DM_AOC_DIR` name the new forms | `[PEANUTS]` in each row |

Without `DM_NSP_DIRECT` (the Mac and iOS hosts, the host's unit tests) `peanuts_nsp.h` gives stand-ins: a dump spec is recognised and refused with a reason, and
nothing of `dm/peanuts` is linked. A `DM_ROMFS` that names a `.nup`, a RomFS image or a folder takes the paths it took before.

Peanuts-owned, no marker needed: `dm/peanuts/peanuts_nsp.c`/`.h` (new); `dm/peanuts/import/nx_nca.c` and `nx_internal.h` (`nx_container_open_rt`: by descriptor,
no read-ahead hint; `preadv_all` under `ctr_read_at`: a range off the 16-byte grid in one system call; the shared cache of decoded LZ4 entries and `nx_sec_share`;
personalized tickets counted); `dm/peanuts/peanuts_nup.c`/`.h` (a dump spec is one layer of the companion's provider); `dm/peanuts/peanuts.c` (the package folder
beside the first dump); `dm/peanuts/import/CMakeLists.txt` and `tests/nsp_test.c`, `nsp_fixture.h`, `nsp_compare.c` (new); `peanuts/docs/NSP-DIRECT.md` (new).
Not touched: the Java side, `scripts/pack_android.py`, the importer's `.nup` writer, the shader library version chains (`dmsh_chain.py` `FILES`,
`vk_android_build.py` `VK_FILES`). Not run on a device. Upstream candidate: no (upstream has no importer; its phone app unpacks dumps on a computer).

### Round 10, Import again, and a build that asks before it goes on without DLC shaders (2026-11-15)

Three gaps the round above left ("Round 10, missing shaders that point at DLC that was not imported"):

1. The build pressed Try anyway for the player on every failure that offers it, so the new message was never seen and the game was built without the
   shaders. `dev.peanuts.build.Prepare` now stops for one cause, add-on content that was not imported, and the build card offers "Import again with DLC" (or
   "Set the DLC folder") and "Try anyway". The other failures that offer Try anyway are tried as before (`dev.peanuts.build.AutoRelax`).
2. Nothing imported a game a second time: Build and Rebuild use the `.nup` that is there. The game sheet has "Import again…" for a game whose base is a `.nup`
   (`dev.peanuts.build.Reimport`, `GameSheet.importAgain`): it names what is missing and does nothing, or asks and then makes the `.nup` anew from the dumps
   found now. The new file is written beside the old one, which is replaced only when the import is complete (`BuildService.stepImport`); deleting the old file
   first is a second choice when both do not fit. The control interface has the same as `reimport` (`peanuts/docs/CONTROL.md`).
3. A pack finished without those shaders counted as up to date, so a build after a new import answered "Already prepared". The pack folder gets a note of its
   own beside `pack.tsv` (`peanuts-pack.tsv`, `dev.peanuts.build.PackNote`; `pack.tsv` and its format are not changed, and a pack without the file reads as
   before): `stale` is written by the import before a new `.nup` takes an old one's place, and `Prepare` then leaves the old job and makes the shaders and the
   pack again; `without` says how many shaders a Try anyway build left out for add-on content, and the sheet shows it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/PrepareText.java` | 3 | `Failure` carries a cause and its counts (the three-argument constructor is kept); `CAUSE_ADDON`; `addonNotImported` names the cause and says "Import again" where it said to delete the `.nup` by hand | `// PEANUTS begin`/`end`, `/** PEANUTS: ... */`, inside the round's `// PEANUTS begin`/`end` |
| `android/app/src/ondevice/java/dev/nxnative/android/Job.java` | 2 | `fail` writes `cause` and, for add-on content, `addon_missing` (kept through Try anyway, dropped by a failure of another cause); `state` removes `cause` | `// PEANUTS begin`/`end`, `// PEANUTS: ...` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 1 | the log sentence of the same failure names Import again | inside the round's `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | the Build again row's line no longer says it remakes the `.nup` | the row's `// PEANUTS: ...` |
| `android/app/src/jvmtest/java/dev/nxnative/android/PrepareTextJvmTest.java` | 3 | the new words, the cause and its counts, no cause on the other failures | inside the round's `// PEANUTS begin`/`end` |
| `dm/tools/tests/test_android_preparetext.py` | 1 | the cause reaches `job.json` and the counts outlive Try anyway | `# PEANUTS: ...` |

Peanuts-owned, no marker needed: `dev.peanuts.build` (`AutoRelax`, `PackNote`, `Reimport` new; `Prepare`, `BuildService`, `BuildRequest`, `BuildListener`),
`dev.peanuts.ui` (`GameSheet`, `Library`, `CtlPort`), `dev.peanuts.ctl` (`Ctl`, `Request`, `Status`), `peanuts/tests/test_reimport.py` (new) and `test_ctl.py`,
`peanuts/docs/FAQ.md` and `CONTROL.md`. Not touched: the importer, `scripts/pack_android.py`, the split, the shader library version chains (`dmsh_chain.py`
`FILES`, `vk_android_build.py` `VK_FILES`). All the app's Java compiles with `javac` against the Android API jar and the last build's `R.jar`; no APK was built
and nothing was run on a device. Open: the phone's split reads the game version's RomFS only (`PackService` "split" passes no add-on roots), so an import with the DLC
can only bring back shaders the importer puts into that RomFS; no game is known where it does (see the next round). Upstream candidate: no (upstream has no importer and no build card).

### Round 10, the shaders of another listed version (2026-11-15)

A correction first. Commit 1d034f07's message, and the two rounds above, say Mario Kart 8 Deluxe lacked 135 of 29,785 shaders because it was imported without
its Booster Course Pass. That was wrong. The profile's `game.tsv` has `shader_versions v1441792 v1507328`: its tables are the union of updates 4.0.0 and 4.0.1,
and the 135 are 4.0.1's own (the 135 rows of `shader_map.tsv` whose source starts with `/v1507328/`). The game's add-on content holds only `contents.dat` and
`version.txt`; the courses are in the update. The dump was 4.0.0 alone, so nothing was missing from it. The example file named in that round's test
(`/Course/B3ds_WuhuTown/course.ptcl`) was made up, not seen.

`dm/games/README.md` gives the rule for `shader_versions`: a version is built from the profile as it is only when all listed versions are there, else from a
derived profile with that version's own tables. Only `scripts/build_ipa_from_nsp.py` did that. The pack now does the smallest equivalent, on the PC and the phone
alike: when the dump's version is one of several listed, the map's rows tagged with the other listed versions (`/v<N>/…`, `main@v<N>`, as `shader_split.py`
writes a shader that first appears in a later version) are keys the dump may lack, exactly as the keys of `shader_optional.tsv` are. The build goes on with no
failure and no Try anyway, says one line (`N of M shaders in this app's table belong to other versions of the game (vB): not needed for vA`), and the pack is not
marked as built without shaders. Downstream needed nothing: the phone's shaders step already builds from a key list without the absent keys with
`DMSH_VK_REQUIRE_ALL=1`, and the PC's already leaves the keys of `_absent.tsv` out. No shader-chain file is changed.

The bound is exact, not a guess: only tagged rows of other listed versions may be lacking (135 for Mario Kart 8 Deluxe 4.0.0), and any other missing key is
refused as before. What the tags cannot say is which untagged rows a later version dropped, so a dump of 4.0.1 alone that lacks 4.0.0-only shaders is still
refused; `shader_optional.tsv` is the way to name those (Super Mario Bros. Wonder's names both sides: 3,457 of 1.2.1 only, which are exactly its tagged rows, and
3,451 of 1.0.0 only). A dump whose version is not in `shader_versions`, and a profile with one version, behave as before.

The add-on content message of the earlier round stays, but only for a profile whose tables are of one version, and after this check. No game is known that needs
it, and it is untested against a real one. Import again (the round above) stands on its own: a newer update or added DLC still needs it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `scripts/pack_android.py` | 7 | `shader_versions`, `other_versions`, `other_version_keys`, `may_lack` (new); `absent_optional`, `ooz_split_checked` and `split_shaders` take the dump's version and ask `may_lack` where they asked `optional_keys`; the log line; `lacking_shaders` does not say DLC for tables of several versions; `main` keeps the version (`a.pack_ver`); the round's comment no longer names Mario Kart 8 Deluxe as a DLC case | `# PEANUTS begin`/`end`, `# PEANUTS ...` |
| `android/app/src/main/java/dev/nxnative/android/ShaderLibs.java` | 2 | `shaderVersions`, `otherVersions`, `otherVersionKeys`, `otherVersionsLine` (new); `absentOptional` with the dump's version (the two-argument form is kept) | `// PEANUTS begin`/`end`, `// PEANUTS ...` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 6 | the shaders step and `splitMatchesProfile` pass `j.version()`; the line into logcat and `shaders.log`; `Lack.versions`, and the add-on message only when it is at most 1 | `// PEANUTS begin`/`end`, `// PEANUTS ...` |
| `android/app/src/main/java/dev/nxnative/android/PrepareText.java` | 1 | the comment of the round's block | inside its `// PEANUTS begin`/`end` |
| `android/app/src/jvmtest/java/dev/nxnative/android/ShaderLibsJvmTest.java`, `PrepareTextJvmTest.java` | 2, 1 | a `versions` command; the add-on text's example is no real game | `PEANUTS` in the line, inside the round's block |
| `dm/tools/tests/test_pack_android_builds.py`, `test_android_shader_delta.py`, `test_android_preparetext.py` | 2, 1, 1 | two listed versions and a dump of one, an unlisted version, every key otherwise, the two real profiles; the order of the checks in the service | `# PEANUTS begin`/`end`, `# PEANUTS ...` |

Peanuts-owned: `peanuts/docs/FAQ.md`, `BUILDER.md`. Not run on a device or against the game's files: the counts come from the profile's own tables. Upstream
candidate: yes (`may_lack` and its Java twin; upstream's Android pack has the same gap for any profile with two `shader_versions`).

### Round 10, a pack from before main.orig.bin gets the file at the game's start (2026-11-15)

A companion package's load plan (the helper that lets it call the game's own functions) is installed only when the pack has `main.orig.bin`, which the rewriter has
written since 2026-11-14. A pack built before that lost the helper without a word: The Legend of Zelda: Echoes of Wisdom's companion on a pack from 2026-11-12
pressed buttons where it should have equipped an echo directly. Such a pack is kept as it is by design (the earlier rewriter counts as equivalent), so
`scripts/pack_android.py`'s `write_orig`, which runs in a build, never reached it.

No upstream file is changed. All of it is Peanuts-owned:

| File | Change |
|---|---|
| `android/app/src/main/java/dev/peanuts/pack/OrigFill.java` (new) | `main.orig.bin` from the game's `main` (an NSO read as a stream, LZ4 through a 64 KiB window) and the pack's `main.changed.tsv`; written only when the table's build ID is the file's, the code matches the header's SHA-256, and `main.patched.bin` equals the file outside the table's runs; through `main.orig.bin.part`, once. No Android classes |
| `android/app/src/main/java/dev/peanuts/pack/PackUpgrade.java` (new) | at a game's start: makes the `.part` file, runs `OrigFill` on its own thread with the game's `main` from upstream's readers (`Pack.gameVersion`, `BuildCheck.mod`, `Nup.read`, by reflection), logs the result, keeps the reason of a failure per title |
| `android/app/src/main/java/dev/peanuts/Companion.java` | `start` calls `PackUpgrade.atGameStart` first (the existing hook in `GameActivity.onCreate`, before the host starts) |
| `android/app/src/main/java/dev/peanuts/settings/CompanionSection.java` | a row under the installed companion when the last start could not make the file: what the companion lost, and that a rebuild fixes it |
| `dm/peanuts/peanuts.c` | `rt_orig_pending`: the companion runtime does not start while `main.orig.bin.part` is there and less than a minute old, so the first start already reads the file |
| `peanuts/scripts/pack_origfill.py` (new) | the same for a pack on a computer: `pack_origfill.py <pack> <game .nup or dump folder> [--module NAME or all]` |
| `peanuts/tests/test_origfill.py` (new), `peanuts/docs/PACK-UPGRADE.md` (new) | the tests and the description |

The pack's state does not change with the file: what the app compares is each module's `.android.key`, `pack.tsv` and the shader library's version (`PackCheck`,
`Pack.libraryProblem`), and `build_src.sha256` lists the rewriter's own files, none of which is touched. Not touched either: `scripts/pack_android.py`, the
rewriter, the shader library version chains. Checked: a pack made by `dm/tools/patch_nso.py` gets the same file back from the Python and from the Java
(`test_origfill.py`, 27 tests); a real pack of 2026-11-11 (Link's Awakening) gets the same 21,584 bytes from both; all the app's Java compiles with `javac` against
the Android API jar; `peanuts.c` passes the NDK compiler's syntax check with the build's own flags. No APK was built and nothing was run on a device. A `main`
stored in ZBIC is not read by the Java (the decoder is reached from the build's Python only): such a pack keeps the log line and the row, and needs a rebuild.
Upstream candidate: no (upstream has no companion runtime).

### Round 10, the tools before the release (2026-11-16)

- Upstream candidate: [ZIP member names with different path separators](../docs/reference/shaders.md#zip-member-names-with-different-path-separators). Synthetic coverage in `peanuts/tests/test_split_zip_names.py`.

Three faults of the PC tools, found in review:

1. A list argument of `shader_split.py` (RomFS, main, DLC) was parted at every `,`, so a game file or a folder named with a comma ("Yoru, Tomosu") became two
   paths that do not exist (`FileNotFoundError`). `path_list` takes an argument that names something there whole (what `pack_android.py` and the phone's split
   pass: one path each, so the app needs no change), parts at the ASCII unit separator when the argument has one, and only otherwise at `,`.
   `scripts/build_ipa_from_nsp.py` (the Mac's script, not used by this fork's builder) still joins its lists with `,`.
2. A split that read no shader made a pack with an empty shader library (a first-draft profile of Farming Simulator, since removed: its map had no rows, so nothing was
   "lacking"). `split_shaders` now stops unless the profile says the game has no NVN shaders (`no_nvn_shaders`: "no NVN shaders" in its `shader_note`, or a
   `vk_capture.tsv` / `gl_capture.tsv`; the six profiles of Vulkan and OpenGL games with an empty map all do), and `pack_shaders` asks the same of a profile
   whose map has no rows before it takes a shader package or a library an earlier run left (`require_shaders`). The phone's build is not changed.
3. `lacking_shaders` named add-on content as the usual cause of missing shaders, which no game has shown. It is now named as one possible reason, and only
   when the profile's tables are of one version, the dump is that version, the dump has no add-on content, and every missing shader's file is absent. The
   phone's words (`PrepareText.addonNotImported`) still say "usually".

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 3 | `LIST_SEP`, `path_list`; `main` parts its three list arguments with it | `# PEANUTS begin`/`end`, `PEANUTS` in the two lines |
| `scripts/pack_android.py` | 5 | `no_nvn_shaders`, `empty_split`, `require_shaders` and the checks in `split_shaders` and `pack_shaders`; `lacking_shaders`' condition and words; its call passes whether the tables are of this one version | `# PEANUTS begin`/`end`, `# PEANUTS ...` |
| `dm/games/README.md` | 1 | the `shader_note` row says what the pack reads in it | `PEANUTS` in the sentence |
| `dm/tools/tests/test_split_path_list.py` (new), `test_pack_android_builds.py` | whole file, 3 | paths with a comma, brackets and letters outside ASCII through a real split; an empty split; which profiles say "no NVN shaders"; the add-on words and when they are said | `PEANUTS` in the docstring, `# PEANUTS begin`/`end`, `# PEANUTS ...` |

Peanuts-owned: `peanuts/scripts/peanuts_build.py` (a `DM_OODLE_OOZ` written with `~` is expanded for the tools), `dm/gfx/tools/ue_ondevice.py` (an unused
import). Checked on a PC against two real games: Yoru, Tomosu's `.nup` reached through a path with a comma, brackets and Japanese letters splits to 35 of its
profile's 35 shader keys, and Farming Simulator's draft profile (since removed) stopped with the new message. No shader-chain file is changed. Upstream candidate: `path_list` and the
empty split, yes.

### Round 10, runtime 25 (2026-11-16)

The companion runtime under `dm/peanuts/rt` is now a lift of Eden Duo v1.4.0 (`DualScreenRuntimeVersion = 25`; it was v1.3.5.1, runtime 24). No upstream file
is touched: everything here is Peanuts-owned or lifted from Eden Duo, and the lifted files keep the rule of `dm/peanuts/rt/PORT.md`, byte-identical to Eden Duo's
except inside hunks marked `PNRT`.

| File | Change |
|---|---|
| `dm/peanuts/rt/mods/` (14 files) | replaced by v1.4.0's, byte for byte: `mod_actions.cpp`, `mod_host_values.{cpp,h}`, `mod_input.cpp`, `mod_load_plan.cpp`, `mod_map_view_rect.h`, `mod_types.h`, `mod_types_action.h`, `mod_types_page.h`, `mod_ui.cpp`, `mod_ui.h`, `mod_ui_internal.h`, `mod_ui_map_widget.cpp`, `mod_view_default.h` |
| `dm/peanuts/rt/mods/` (6 files) | three-way merged, the `PNRT` hunks kept as they were: `mod_assets.cpp`, `mod_manifest.cpp`, `mod_module_host.cpp`, `mod_redraw.cpp`, `mod_runtime.cpp`, `mod_runtime.h` |
| `dm/peanuts/rt/mods/mod_launch_gate.{h,cpp}` (new) | lifted with v1.4.0 (`mod_load_plan.cpp` includes it); nothing here sets the gate |
| `dm/peanuts/rt/mods/mod_map.cpp`, `map_overview.h`, `mod_runtime.h`, `mod_redraw.cpp`, `mod_runtime.cpp`, `mod_module_host.cpp` | the 29 hunks of the map work of 2026-11-14 that had no mark carry one now (comments only; `PEANUTS` in `mod_module_host.cpp` became `PNRT`) |
| `dm/peanuts/rt/shim/video_core/dsmod/aux_routing.h` | v1.4.0's header with the same `UiSink` hunks |
| `dm/peanuts/rt/shim/core/frontend/framebuffer_layout.h` (new) | stand-in for the one layout function the new `aux_routing.h` names |
| `dm/peanuts/rt/CMakeLists.txt` | `mods/mod_launch_gate.cpp` in the lifted list |
| `dm/peanuts/rt/test/check_pnrt_marks.py` (new) | fails when a lifted file differs from a given Eden Duo tree outside a `PNRT`-marked hunk |
| `dm/peanuts/rt/test/rt_test.cpp` | the version gate (a package asking 25 is accepted, 26 refused), a map probe (fade steps, incremental composites, the pulse memo), `--panel <w>x<h>` for the module run |
| `dm/peanuts/rt/test/aux_sink_test.cpp` (new) | a partial publish reaches the host's sink as its own rectangle |
| `dm/peanuts/rt/mods/` (the `PNRT` hunks) | with the host's tick at 60 Hz the 30 Hz corrections are gone (halved `fade_ticks`, publish on every tick, a fade step on every tick) and the map lock is never waited for on the tick thread; the pulse image's memo lookup uses the area's name; the memo is cleared with the other map caches; the sink gets the rectangle of each partial publish |
| `android/app/src/main/java/dev/peanuts/Installer.java` | `RUNTIME_VERSION` 24 to 25 |
| `dm/peanuts/rt/PORT.md` | the present state, the hunk table, what runtime 25 needs of the host, how to take the next runtime |

What a package gains: the two published packages that ask for runtime 25 (My Time at Sandrock, Resident Evil 4) are accepted instead of getting the
update-required page, and runtime 25's fixes that also serve older packages come with it (a module's font decode no longer waits on the module loader, map
overlays keep their last picture). What stays as it was: this host has no one-screen mode and no Mode "Off", so `@screen.mode` always reads "physical" and the
launch gate is never set; the second screen's size a package reads is the fixed size the host passes at the runtime's start. Checked on a PC: the marker check
passes against the v1.4.0 tree (97 files, 57 hunks, all marked); `rt_test` draws the same pictures as before for Link's Awakening and Echoes of Wisdom 1.0.2 and
loads both runtime-25 packages; the runtime's C++ files pass the NDK compiler's syntax check with the build's flags. No APK was built and nothing was run on a
device. No shader-chain file is changed. Upstream candidate: no (upstream has no companion runtime).

### Round 11, the companion runtime's host services (2026-11-16)

The services the companion runtime's shims answered "unavailable": texture readback (the runtime's module extension of runtime 24), `sysfont:`, `aoc:`, the
battery behind `@device.*`, the frame totals behind `@perf.*`, and a manifest's `patches`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_readback.h`, `vka_readback.inc` (new) | whole files | texture readback on the replay: the contract and pure rules (the header, plain C), and the work (the `.inc`, included by `vka_tex.c` because the picker walks its private live list) | `// PEANUTS:` at the top of each |
| `dm/gfx/vk_android/vka.h` | 2 | `vka_img` gets its readback notes (`rb_gen`, `rb_fence` and the pair before, `rb_frame`, `rb_rt`, `rb_redrawn`, `rb_srgb`, `rb_holds`); the hooks' prototypes and flags | `// PEANUTS:` / `PEANUTS begin`..`end` |
| `dm/gfx/vk_android/vka_tex.c` | 7 | two forward declarations; `vka_img_written_at` notes the write, its batch and a colour target's use, and `vka_tex_get` a new image's first use, both once a companion has asked for a texture; `img_storage_upgrade` and `vka_tex_id_storage_pending` no longer count a readback's hold as a reader of the image; the include of `vka_readback.inc` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_draw.c` | 1 | a pass's colour target says so (and its view's format) to the write note that follows | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_exec.c` | 1 | a colour clear's target likewise | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_present.c` | 4 | the result of the wait for a frame slot's fence is kept; with it the present hands over the copies that rode on that fence, records queued ones in its command buffer and notes their fence, all behind one load of `vka_rb_on` | `// PEANUTS:` |
| `android/host/CMakeLists.txt` | 1 | `dm/peanuts/peanuts_services.c` in `HOST_C` | `# PEANUTS:` |
| `docs/env_switches.tsv` | 1 row | `DM_VK_READBACK_LOG` | `[PEANUTS]` |

Peanuts-owned, no upstream file: `dm/peanuts/rt/shim/pnrt_services.h`, `shim_readback.cpp`, `shim_services.cpp` (the runtime's side), `dm/peanuts/rt/peanuts_patches.{h,cpp}`
(manifest patches), `dm/peanuts/peanuts_services.{c,h}` (the host's side of battery, frame totals and add-on content, and the `Bridge.battery` entry; the header
holds the parts that only compute), `dm/peanuts/rt/test/svc_test.cpp` and `vka_readback_test.c`, and the test targets of `dm/peanuts/rt/CMakeLists.txt`
(`svc_test`, `gaps_test`, `vka_readback_test`, run by `ctest`).

Texture readback. A module asks for one texture's level 0 as R8 or as four bytes a pixel, by the address of its storage or as the newest of a size, optionally only
colour targets, only sRGB or linear ones, only ones drawn into in two frames. The request is only queued; the present thread picks the image under the texture cache's
lock with the runtime's own rule, holds it, records one `vkCmdCopyImageToBuffer` into the present's command buffer (the method of `DM_VK_IMG_DUMP`'s diagnostic) and
hands the bytes to a worker thread when the present has next waited for that submission's fence (three presents later; no fence is queried, since a status query
blocks on the drivers `vka_dev.c` probes for). The present's command buffer is queued ahead of the batch still being recorded, so each image carries the fence of the
batch that last wrote it: a copy reports the newest generation whose batch is on the queue, and an image made or first written in a batch not yet queued waits for
the next present. A request no present takes within two seconds is answered as failed by the next request, so a paused game never leaves the two slots taken.
Formats are the emulator's: plain 8-bit R8, RGBA8 and BGRA8, linear or sRGB, the stored bytes; nothing compressed, float, packed or multisampled. The limits are
the runtime's (2048 a side, 16 MiB, two requests a second, two at once), so at most 32 MiB a second is copied. With no request queued the present pays one relaxed
load and a branch; a GPU write's note, a new image's first use and a colour target's site pay one each, false until a companion's first request. A rescaled image
(`DM_RES_SCALE`) is not read. A request's address is the texture's storage address in the game's memory: this host has no GPU address space.

The smaller services. `sysfont:` serves the firmware fonts the importer wrote as `.ttf` (`DM_SHARED_FONT`, `DM_SHARED_FONT_EXT`, `cjk_*.ttf` beside the standard
font) under the firmware's file names, in the stored form the lifted source decrypts; never a file of `DM_FONT_DIR`, none over 64 MiB. `aoc:` is the lowest index
of `DM_AOC_DIR` (a folder, a `.nup` or a dump; when that index cannot be read, nothing). The battery is what the app pushes through `Bridge.battery`, else the
kernel's power supply files. `@perf.fps` counts the replay's frames; `@perf.frametime_ms` is the GPU's busy time a frame (the emulator's is a frame's time without
its waits). A manifest's patches are written with the game's threads stopped and no thread inside them, only where main holds the file's own instructions and what
it held before the package's load plan was installed; a patch that cannot be written just now is tried again on later ticks; the pages keep their protection.

The shims and stubs that call these functions are files of other work in progress; `dm/peanuts/rt/PORT.md` says what is true once their lines are in. Checked on a
PC: `vka_readback_test` (the replay's `.inc` compiled against a stub Vulkan table: 53 checks over submit, record, the wait for a batch, hand-over, timeout and every
failure), `svc_test` (135 checks: the lifted broker over a fake replay, the six firmware fonts byte for byte, add-on content, host values, patches, and the same
through `Tegra::GPU`, `PerfStats`, `GetPowerStatus`, `OpenAocRomfs` and a package with patches loaded by `pn_rt_create`), My Time at Sandrock's package in `rt_test`
with a fake texture source, its live-fog code against the broker, and the NDK compiler's syntax check of every new and changed file. No APK was built and nothing was
run on a device. No shader-chain file is changed (`dmsh_chain.py` `FILES` and `vk_android_build.py` `VK_FILES` name none of the replay's files). Upstream candidate:
no (upstream has no companion runtime).

### Round 11, what the host owes the companion runtime (2026-11-16)

The companion runtime (`dm/peanuts/rt`, fork-owned) asked the host for things it did not have: every game thread stopped around a write, a look at where
the stopped threads stand, the controller's state and a gate over what the game reads of it, word of the game's pause and resume, a helper's code counted
as game code, and the render thread's pacing waits counted as waits.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_thread.c` | 7 | `thr_t.world`, `thr_t.nat_sp` (set in `dm_thread_native_wait`); `dm_guest_code_range` and its use in the pause signal (a companion helper's pages beside main are game code: a thread in them was never stopped); `dm_guest_stop_all` / `dm_guest_resume_all` / `dm_guest_stopped_in`, built on the pause `SetThreadActivity` uses, with a bound, threads looked at again on every pass, the game's own pauses waited for and left alone; `SetThreadActivity`'s pause takes a thread over from a stop under way and sets `paused` from what holds now | `// PEANUTS begin`/`end`, `// PEANUTS:`, `// PEANUTS(upstream-candidate):` |
| `dm/host/hle_hid.c` | 2 | `fill` hands each state through `dm_pad_gate` when one is set; `dm_pad_raw`, player 1's state before the gate, without taking a press latch | `// PEANUTS begin`/`end` |
| `dm/host/dm_input.h` | 1 | the two declarations | `// PEANUTS begin`/`end` |
| `dm/host/android/input_android.c` | 3 | `suspend_apply` calls the weak `peanuts_lifecycle` after the game is told to stop and before it runs again | `// PEANUTS:` |
| `dm/gfx/nvn/hle_nvn.c` | 4 | `sleep_until_ns` and the two waits at the end of `nvnWindowAcquireTexture` are bracketed with `dm_thread_native_wait` (weak here): a stop of all threads no longer waits a pacing sleep out | `// PEANUTS:` |
| `dm/host/tests/Makefile` | 1 | `peanuts-host` and its three programs, in `run` on Linux | `# PEANUTS begin`/`end` |
| `dm/host/tests/t_peanuts_stopworld.c`, `t_peanuts_padgate.c`, `t_peanuts_host.c`, `t_peanuts_hid_stubs.c`, `stub_android/android/log.h` (new) | whole files | the stop with real threads (game code, host code, an SVC, a native wait, a helper's range, the game's own pause complete and under way, a thread started or exiting during a stop, two stoppers, return addresses on a stack, 300 stops in a row); the raw pad and the gate over `t_hid.c`'s stand-ins; `dm/peanuts/peanuts.c`'s thread, presence, pad reads and guarded reads | `PEANUTS` in the first line |

`make GAME=<id> peanuts-host` in `dm/host/tests` builds and runs the three on a Linux PC, the host's files compiled as if for Android
(`-D__ANDROID__=1 -D__aarch64__=1 -D_ASM_X86_SIGCONTEXT_H -include stdbool.h`). Not run on a device. No shader-chain file is changed: the hunks in
`hle_nvn.c` are two calls around waits and feed nothing a shader key is made of.
Upstream candidate: the `paused` line of `SetThreadActivity` yes (a stale flag after "paused inside an SVC, resumed before the SVC ended"); the rest no
(upstream has no companion runtime).

### Round 11, three faults in the host's waits, and what a thread dump says (2026-11-16)

Found while looking for a lost wake-up behind a rare freeze of Echoes of Wisdom (none was found in these paths: the condition variable, mutex, event,
address and exit paths read as the kernel's and held through twenty minutes of a stress test with real threads, which does catch the old
"release the mutex, then write the key" order within a second).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_thread.c` | 14 | (1) a native wait entered inside another counted down instead of up (the stack-address line of the round above had taken the `else`): the outer leave then stopped the process; (2) `thr_runnable` took a thread held by a stop of all threads for a blocked one, so the thread that woke a higher-priority peer on its core ran beside it after the stop; the game's own `SetThreadActivity` pause still counts as blocked; (3) on Android a guest wait's timeout is measured on the monotonic clock: on the wall clock, a clock set back during play left a timed wait asleep for that long; (4) `svc_thread_dump` adds three lines a thread: `wait:` (how long, the timeout, for `WaitSynchronization` each handle's kind and whether it is signalled, a pending cancel), `sched:` (runnable or why not, whose handoffs hold it, whom its own handoff waits for) and `history:` (its last eight synchronisation calls: age, call, two arguments, result, time blocked, who ended the wait, how many threads it woke) | `PEANUTS` in each hunk |
| `dm/host/tests/Makefile` | 1 | `peanuts-sync` (part of `peanuts-host`, 3 s) and `peanuts-sync-control` (the old order must fail) | inside the `PEANUTS begin`/`end` block |
| `dm/host/tests/t_peanuts_syncstress.c` (new) | whole file | the three faults (each fails on the code before), then a storm: pool waiters and signallers with the SDK's "signal only if the key is not 0", events signalled from a host thread and a game thread against waits with and without timeouts, cancels, address waits, threads made and ended, mixed core masks, optionally stops of all threads throughout | `PEANUTS` on its first line |

Run on a Linux PC only (also under TSan). The Mac's tests of the scheduler (`t_preempt`, `t_system_event`, `t_notify_sched`) were not run and should be,
since `thr_runnable` changed for threads held by a stop of all threads. No shader-chain file is changed. Upstream candidate: (3) yes; (4) the `wait:`
and `history:` lines yes; (1) and (2) no (they are in code only this fork has).

### Round 12, the release notes crashed the launcher on Android 13 (2026-11-16)

The update popup for 0.1.2 closed the app on an AYN Thor (Android 13): `NoSuchMethodError` for `Matcher.appendTail(StringBuilder)` in
`ReleaseNotes.htmlImages`. The `StringBuilder` forms of `appendReplacement`/`appendTail` arrived in API 34; the app's `minSdk` is 33.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/ReleaseNotes.java` | 1 | `htmlImages` collects into a `StringBuffer`, whose forms exist on every API level | `PEANUTS(upstream-candidate)` |

Upstream candidate: yes (Banana Native's `ReleaseNotes.java` has the same call and the same `minSdk`).

Gone with the update to Banana Native v0.3.26 (Round 17): upstream made the same change ("Android 13: the release page no longer crashes the app"), so the
line is upstream's own and carries no marker.

### Round 12, after it: releases the broken versions do not see, and an update page that cannot close the app (2026-11-16)

0.1.1 and 0.1.2 are in people's hands with the fault of round 12, and they check for a release at every start. A release they can see closes them on
Android 13 and older; neither can be mended from outside.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/UpdateCheck.java` | 1 | a release tag may end in `-<number>` (`v0.1.3-1`): the old versions take only a bare `vX.Y.Z`, so a release tagged with the suffix is invisible to them. Every Peanuts release from 0.1.3 on is tagged so | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/Updater.java` | 1 | `popup` catches whatever the release page throws and says where to get the version instead | `// PEANUTS:` |
| `android/app/src/jvmtest/java/dev/nxnative/android/UpdateCheckJvmTest.java` | 1 | the suffix's cases | `PEANUTS` in each line |

Upstream candidate: the catch in `popup`, yes. The tag suffix, no (it answers this fork's two releases).

### Round 13, lz4.frame in the on-device packer's Python (2026-11-16)

On the phone, Prepare of Kirby's Return to Dream Land Deluxe stopped at the shaders step ("9,693 of 47,099 are missing"): `shader_split.py`'s
`unsized()` opens HAL's LZ4-framed `.cmp` containers (all of `ptcl/`) with `lz4.frame`, which `android/ondevice/build.sh` never built (only `lz4` and
`lz4.block`), so each container stayed closed (`[RED] …: a size-prefixed frame that did not open (No module named 'lz4.frame')`). The dump was fine:
the Mac's split of the same game found them.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/ondevice/build.sh` | 1 | builds `lz4/frame/_frame` (with `lz4frame.c`, `xxhash.c`) and copies `lz4/frame/*.py` into the stage | `# PEANUTS(upstream-candidate) begin`/`end` |
| `peanuts/tests/test_ondevice_lz4.py` (new) | whole file | every `lz4.<sub>` the tools in `tools.zip` import is built by `build.sh`; fails on the old `build.sh` | Peanuts-owned |

Run: `build.sh <work dir> python`, then on the AYN Thor with `dm_pack_cli`, `shader_split.unsized()` on linked and independent-block LZ4 frames: both
open; with `lz4/frame` moved away, the same `[RED]` line as the failed Prepare. Not run: a whole Prepare of the game on the phone (it needs the full
stage, `build.sh … tools`, and an APK built with it). No shader-chain file is changed. Upstream candidate: yes (upstream's `build.sh` has the same gap).

Still needed after the update to Banana Native v0.3.26 (Round 17): upstream's `build.sh` builds `lz4` and `lz4.block` only, so the block stays, marked as before.

### Round 14, one upstream fix taken ahead of the next update (2026-11-16)

Banana Native `4299044a` (v0.3.22-test1), asked for in issues #24 and #39: on Exynos Xclipse the game's start showed Android's "isn't responding" because the
Vulkan device was made on the UI thread (over 10 s inside the driver) and the audio port list was read there too. The commit is taken as it is; the fork is still
on v0.3.21 otherwise (upstream is at v0.3.26, 128 commits on).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 3 | the audio device callback is registered on its own thread, and dropped if the screen went meanwhile | `PEANUTS(backport)` |
| `dm/gfx/vk_android/vka_present.c` | 1 | no `vka_init()` on the UI thread: the host thread's first Vulkan call makes the device | `PEANUTS(backport)` |

The markers go when the fork takes upstream's v0.3.22 or later: the lines are then upstream's own.

Done with the update to Banana Native v0.3.26 (Round 17): both files hold upstream's lines, and no `PEANUTS(backport)` marker is left in the tree.

### Round 15, Mario Kart 8 Deluxe 4.0.1 dumps and 4.0.0's own effect shaders (2026-11-16)

A pack of a 4.0.1 dump (base + update 4.0.1 from NSPs, on a Mac) stopped with `the dump's shaders lack 134 of the 29785`. All 134 are rows of 4.0.0's
`Common/Effect/common.ptcl` (its BNSH at `0x7e2000`); 4.0.1 rebuilt the file (BNSH at `0x7e3000`, 135 rows tagged `/v1507328/`). As the first version's
rows they carry no version tag, so `may_lack` could not tell they belong to 4.0.0 only: the case `pack_android.py`'s comment leaves to `shader_optional.tsv`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100152000022000/shader_optional.tsv` (new) | whole file | the 134 keys, "4.0.0 (v1441792) only" | its header comment (a profile data file, no code) |
| `dm/games/0100152000022000/README.md` | 1 | the finding under Files and shaders | `<!-- PEANUTS -->` |

Run: the 4.0.1 dump packed (`shaders: 134 … shader_optional.tsv`, library `v-4d3a924dcd04` of 29,651 shaders) and played on an AYN Thor (Adreno 740,
Turnip 27.0.0-R2) for about 4 minutes: 59.6-59.7 fps, every frame on screen for one refresh. Not run: the system driver, a 4.0.0 dump. `shader_optional.tsv`
is not a shader-cache input, so no library version moves. Upstream candidate: yes (Banana Native's profile has the same gap).

### Round 16, a firmware that waits instead of failing (2026-11-16)

GitHub issue #42 ("Firmware not added") and a fresh install on an Android 17 phone: the firmware was picked before the keys, or before All files access was
given, the row said "not added", and it kept saying so after the keys or the access came, until the firmware was picked a second time.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | `onResume` calls `dev.peanuts.ui.LibrarySettings.resume`: back from Android's All files access page, a firmware that waited for the access is read | `// PEANUTS:` |

Peanuts-owned (`dev/peanuts/ui/LibrarySettings.java`): a firmware folder picked without All files access waits for it; a firmware that is set but not
read is read when the keys are accepted, when the access is given, and once at the row's drawing; the zip picker also offers a zip the phone labels with
another type than `application/zip`. Seen on an AYN Thor (Android 13): access taken away and given back, keys taken away and picked again, each time the
firmware read by itself. The release 0.1.3 on a OnePlus (Android 17) adds a firmware zip once the keys are in. Upstream candidate: no.

## Round 17 (2026-11-16): the update to Banana Native v0.3.26

`upstream/android` at v0.3.26 (`0fa3de18`: 128 commits, about 500 files after v0.3.21) merged into the fork as a merge commit, 36 files resolved by hand. What
follows is what happened to the hunks of the rounds above, and the hunks the update added. A hunk not named here merged as it was.

Now upstream's own (the fork's lines and markers are gone):

| File | Was | Now |
|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/ReleaseNotes.java` | Round 12: `htmlImages` collects into a `StringBuffer` | upstream's line |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java`, `dm/gfx/vk_android/vka_present.c` | Round 14: upstream `4299044a` taken ahead | upstream's lines |
| `android/app/src/ondevice/java/dev/nxnative/android/Job.java`, `PackService.java` | `Job.xlate`: the shaders step's results in the app's own storage (`xlate/<title ID>`) | upstream's `Job.results` / `deleteResults` (`Outputs.results`: the same folder; a job an earlier app began beside the job finishes there). `Job.ueShaders` and its delete stay, marked |
| `dm/gfx/tools/shader_split.py` | `table_rows`: the targeted split's tables compared without their comment lines | upstream's `tables_data`; the `DM_SPLIT_DIFF_DIR` dump stays, marked |
| `dm/host/hle_misc.c` | Round 10: `aoc_load` counts `<index>.nsp` | upstream's line (it reads a plaintext NSP there) |
| `dm/gfx/tools/vk_android_spv.py` | `_remap_operands`: OpImageWrite and OpAtomicStore | upstream lists both in `NO_RESULT_OPS` now; the fork's two branches stay in front of that one (OpImageWrite's image operands mask, a literal, is not taken for an id), `OP_ATOMIC_STORE` stays |

Adapted to upstream's new code:

| File | Hunk | What changed |
|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | the page width (900) | upstream's condition gained `!advancedOpen`; the Advanced page is 900 wide here too |
| | "Screens off" in Home's header | upstream's header buttons are a function now (`headerButtons`: the wiki, Settings); the fork's row holds "Screens off" and that function's view |
| | `ScreenMode.defaultRow`, `ResScale.defaultRow` | upstream split the card into Display, Controls and Performance and picture; both rows follow the Frame rate cap into Performance and picture |
| | `launch`: code mods | upstream's edition switch (`Edition`) comes first, then the fork's block on the game it chose |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | `Companion.start`, `RecentGames.touch`; the host's name in the log | beside upstream's `CtrlScreen.screen` / `UserPicker.screen` and its cheat note |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | `GAME_SETTINGS` | upstream's `cheats` and the fork's `console_mode`, `res_scale` |
| `android/app/build.gradle` | `handheldGames` | before upstream's `cheatsOf` / `timeOfDayOf` and its longer profile row |
| `dm/gfx/tools/shader_split.py` | `_pool_init`, `pool` | `direct` before upstream's `large_lock`; `pool` takes upstream's named arguments and `direct`, gives the process pool upstream's lock, and the phone's pipe workers none (its Python cannot make one) |
| | `plain_blob` | upstream's whole-file read is `scan_whole` behind its large-file lock; `plain_blob` answers `'shn'` for upstream's new SHN archives, asked where upstream asks |
| | `oodle` | upstream split it into `oodle_ask` / `oodle_red` / `oodle_supposed`; the fork's worker choice is in `oodle_ask`, its name of the decoder that failed in `oodle_red` |
| | `DM_UE_DECODE` | `uepak.unreal_paks` takes upstream's `mains`; AppleDouble names are left out of the decoded list too |
| | `cpk_jobs(names=…)` | beside upstream's `by_head` list for the archives found by their first bytes |
| `scripts/pack_android.py` | the fork's blocks before `split_shaders`; `peanuts_env`, the ooz check | `split_shaders` has upstream's `aoc` and `nros` arguments and `DM_NRO_DIR` |
| | `a.dlc_count`, `a.pack_ver` | before upstream's `--program` branch |
| | `rewrite(…, xmod_files)`, `upgrade_keys(…, xmod_files)` | with upstream's collected NROs (`srcs \| nros`); an NRO has no layout file and is rewritten as upstream rewrites it |
| | `mod_build` rows | with upstream's `dlc_index` and its `program` rows |
| `dm/gfx/nvn/dmsh_abi_vk.h`, `dm/gfx/tools/vk_android_build.py`, `dm/gfx/vk_android/vka_abi_compat.h` | `TEX_DYN` 23, `SAMP_DYN` 24 | upstream's `IMG_UBO` is 25 here; the table's ABI is this tree's (`cb5a89b39291`), with a row for the fork's releases (`d9c33f6111c1`, no difference) before upstream's two. Upstream's own ABI of v0.3.22 to v0.3.26 (`4fbeb79f5ab7`) is no row |
| `dm/gfx/vk_android/vka_draw.c` | `tbuf_view` (texel buffer bindings; Round 10's texel buffers the GPU writes) | upstream has its own buffer textures now (`vka_tbuf.c`). A texel buffer binding takes the fork's view first and upstream's `vka_tbuf_view` where that has none and for a texture record; upstream's `DM_VK_TBUF` (0, 2) holds for both. `vka_dispatch` refreshes upstream's images, then binds inside the fork's `g_tbuf_disp` bracket |
| `dm/gfx/vk_android/vka_tex.c`, `vka_draw.c` | buffer textures as 2D images of rows | upstream has its own image of a buffer texture now (`vka_tbuf.c`: a copy the GPU makes of the guest memory when it runs, every frame, viewed in the texture's own format). The fork's row image stays the one a shader reads (made of the CPU's bytes when the draw is recorded, uploaded where the CPU wrote, viewed in the shader's numeric class), outside the pass as before: `vka_tex_id_pending` counts a buffer texture again. Upstream's copy is taken only where `tbuf_img_gpu` (vka_draw.c) says so: stores through a storage texel buffer over the range are in work that is not done, and the copy can be made and read (a shape and a format of the binding's class, placed memory). The first form of this merge took upstream's copy whenever it could be made, which read the game's next frame out of a buffer it had refilled (the race of `DM_VK_TBUF_COPY`'s note) and copied Three Houses' lists every frame; corrected in the same round. The answer is kept for the draw or dispatch (`vktb_memo`, `vka_tbuf.h`), since the tracker's answer changes when the draw's own earlier binding records a store, and the tracker reads the completed fence as the submission's prepare read it (`g_gw_done`, `vka_tex.c`), not as the fence watcher has raised it since; the copy is bound only when it was made, or found current, as the draw's images were made. A buffer texture bound as a storage image takes the row image with storage use, as before the merge (upstream binds nothing there): the stores stay in that image, which is said once |
| `dm/gfx/vk_android/vka_tex.c` | `rw_pend` in the prune | with upstream's `nkids`, `vktl_skip_ws` and `g_psi_shrink` |
| | the 3D view's slice range | after upstream's `l0 += im->lvk` (level children) |
| | `img_storage_upgrade`: `rsc`, `rb_holds` | after upstream's refusal of a level child or its parent |
| | `rb_written_locked` in `vka_img_written_at` | before upstream's `img_wb_kind` |
| `dm/gfx/vk_android/vka_exec.c` | `copy_t2t`: `tsf` / `tdf` | upstream's `t2t_path` (a depth draw where a blit cannot write) is asked with the textures' formats |
| | `vka_draw_unplaced` in the statistics | after upstream's `vka_memu_stop_stats` |
| `dm/gfx/vk_android/vka_pso.c` | `as_main` notes its thread | upstream's compute jobs go through the same queue; the line is the same for both |
| `dm/gfx/vk_android/vka.h`, `vka_mem.c`, `dm/host/dm_input.h`, `dm/host/hle_oe.c` | declarations and includes | beside upstream's new ones |
| `dm/host/hle_sdk16.c` | `font_skip`'s runtime branch | upstream's `dm_game_imports` (was `dm_main_imports`) |
| `dm/host/hle_fs.c` | Round 10: `<index>.nsp` in `aoc_dir`, a dump spec in `mount_ex` | upstream's `aoc_dir` finds `<index>.nsp` itself and names it for its reader of plaintext NSPs. The fork's own lookup is gone. An add-on's own dump is still read: `img_open` hands a `.nsp` spec upstream's reader does not take to the dumps' reader, and `aoc_dir` names a link to a descriptor whose name does not end in `.nsp` (an XCI, `DLC.NSP`) for the dumps' reader itself, both under `DM_NSP_DIRECT`; `dm_aoc_usable` no longer counts a name that is neither a spec nor a path that is there. `mount_ex` uses upstream's `g_mnt[s]` |
| `dm/tools/env_switches.py` | the fork's rows | before upstream's families |

New with this update:

| File | Hunks | Change | Marker |
|---|---|---|---|
| `docs/advanced_settings.tsv` | 42 rows | upstream's table for Settings › Advanced needs a row for every switch of `docs/env_switches.tsv`; the fork's switches got theirs from `dm/tools/advanced_switches.py` (tier `developer`: shown by name behind "Show developer options") | generated, in `peanuts/upstream-unmarked.txt` |
| `dm/tools/tests/test_wiki.py` | 1 | the fork's three setting rows that upstream's player wiki does not name (Build again, Delete save data, Resolution scale) are listed as not documented there | `# PEANUTS begin`/`end` |
| `dm/games/0400C3F00006E000/vk_delta.tsv` (removed 2026-11-26 with the Switch 2 profiles) | 1 row | Mario Kart World's manifest names one shader that does not build; it excuses it only for the library version it names, so the version is this tree's (`b09844b02acf`; upstream's file says `19662e4c4a25`). To be written again whenever the version moves (`test_android_shader_delta.py` says so) | in `peanuts/upstream-unmarked.txt` |
| `dm/gfx/tools/dmsh_xlate_bin/*.dll`, `dm/gfx/tools/dmsh_chain.lock`, `dm/gfx/nvn/dmsh_chain.h`, `dm/gfx/nvn/dmsh_chain_vk.h` | generated | the PC translator rebuilt on Linux (.NET 10.0.114) from the merged sources (upstream's newer translator with the fork's `ReadsWritableMemory` rule), and the versions that follow: `DMSH_CHAIN` 20aaebbe3106, `DMSH_VK_CHAIN` b09844b02acf, `DMSH_VK_ABI` cb5a89b39291. The lock's Apple and spirv-cross lines are upstream's (not measurable on Linux) | generated |

Peanuts-owned files changed for it: `dm/gfx/vk_android/vka_readback.inc` (a level child is not read back: its image is its parent's) and the stand-in struct of
`dm/peanuts/rt/test/vka_readback_test.c`; `dm/peanuts/import/tests/nsp_test.c` (`dm_game_imports`).

No new field in the generic host's profile: upstream's `dm/games/game.py` writes the same `DM_GAME_*` macros as at v0.3.21 (`check-runtime-profile.sh`: 151 profiles the
same in both forms). The profile keys upstream added are read by the launcher's build (`time_of_day`, `cheats`: two more columns of `NX_PROFILES`) and by the packer
(`cheats`, `nro_build`), which the generic host's build shares.

The on-device stage must be made again for this tree: `lib/libdmsh_xlate.so` (the translator's sources changed; `xlate_tree.py --check-lib` refuses the old one) and
`lib/libcra.so` (new upstream, `android/ondevice/build.sh`); the rest of the stage is as it was.

What an installed game needs after this update. Nothing is forced. A library of this fork's releases still plays (the row of `vka_abi_compat.h`), and since no
delta manifest of the new version says how to update it in the background, the launcher only offers the update: the card "Shader update available" on the game's
page (`Pack.shaderUpdateAvailable`, upstream's since v0.3.22), whose button opens this fork's build sheet. The pack's code reads as an earlier rewriter's
(`dm/tools/sdk_patches.py` has two more rows) and is redone by the next build; it runs as it is until then. The pack format is the same.

Found by review after the merge, and corrected in this round:

| File | Change | Marker |
|---|---|---|
| `dm/host/loader.c` | an NRO is mapped outside the module arena (`module_mmap`): upstream's packer writes `nro.tsv` and the NROs into Android packs since v0.3.22, and `preload_nros` mapped each into the arena, which is sized for the game's start modules only: the host stopped at "do not fit in the module arena (0 left)" for every pack with NROs. Test: `dm/host/tests/t_peanuts_nroarena.c` (`make peanuts-nro`, part of `peanuts-host`), `load_modules` as the Android host runs it over a pack with an `nro.tsv` | a comment above `module_mmap`, the two calls as before |
| `dm/host/android/input_android.c` | upstream's user selector and controller join screen block the game's thread until the player answers: both waits are native waits (`dm_thread_native_wait`), as Round 11's in `hle_nvn.c`, so a stop of all threads does not time out while they show | `// PEANUTS:` |
| `dm/host/hle_account.c`, `dm/peanuts/peanuts.c` | `dm_account_start_save_dir`: the companion runtime's save folder is the starting user's (upstream's users: `DM_SAVE_user_<uid>`), not always the first user's | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java`, `ModCheats.java` (new, Peanuts-owned in upstream's package) | one `DM_CHEATS`: with the game's Cheats switch on, the enabled mods' cheat files of the build are merged into upstream's list (after the imported ones, each under its own section, each cheat named with its mod), so the panel lists and toggles what the host runs; without upstream's list the mods' folder is passed as before | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java`, `MainActivity.java` | the card "Shader update available" names the app by `R.string.app_name`, and `updateShaders` opens the build sheet (`dev.peanuts.ui.GameSheet`) | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java`, `GameActivity.java` | `start`: the fork's hooks (`Ctl.started`, `GameReturn.remember`, `RecentGames.touch` through the extra `peanuts_list_id`) get the title ID the list holds when upstream's edition switch starts program 1; `WIKI_URL` and the two controls that open it name this fork's questions and answers | `// PEANUTS:`, `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/SaveUi.java` | Delete save data says whose save it deletes when there is more than one user | inside the fork's block |
| `dm/gfx/vk_android/vka_exec.c` | `copy_t2t`: BLIT_DST is asked of the format the blit writes (the scratch image of the texture's format on the fork's paths) | `// PEANUTS:` |
| `dm/gfx/tools/shader_split.py` | `direct_file` reads a large file under upstream's `LARGE_LOCK`; a Python without `_nxaes` gets a plain line for an encrypted pak index | `# PEANUTS` |

Found by a second review, and corrected in this round:

| File | Change | Marker |
|---|---|---|
| `dm/gfx/vk_android/vka_draw.c`, `vka_tex.c` | the buffer-texture choice above is stable within a draw and across a submission (`g_tig`, `g_gw_done`, `tbuf_img_make`); `make_images` makes no row image for a texel buffer binding of either kind | `// PEANUTS` |
| `dm/gfx/vk_android/vka_exec.c` | `copy_t2t`: when no scratch image is to be had the blit goes into the destination's image, whose own format is then asked for BLIT_DST | `// PEANUTS:` |
| `android/app/src/ondevice/java/dev/nxnative/android/Ondevice.java`, `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | upstream's background jobs (`autoUpdate`, `autoCodeUpdate`) start none for a variant's pack (a build with code mods) and none while such a build runs (`Panel.moddedAlive`, set where `onMessage` leaves a modded job to the Mods section); `check()` asks neither for a variant. The build card of a finished job of an earlier app version ("Resume" after an update) opens the build sheet (`goOrPause`) | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java`, `ModCheats.java` | a mod's cheat is named with its mod, so its toggle's key does not depend on which other mods are enabled; a mod's own `<build>.enabled` turns its cheats on once; a mod's file that cannot be read is a note; `cheatsMerged` is decided at each start | `// PEANUTS begin`/`end` |

Peanuts-owned, new: `peanuts/scripts/check-apk-holes.py` with `peanuts/tests/test_check_apk_holes.py` (an APK packaged over an earlier file keeps dead bytes), named
with `check-min-api.py` in `peanuts/docs/CONTRIBUTING.md`; `dm/host/tests/t_android_tbuf.c` covers the choice and a draw's answers; `peanuts/tests/test_mod_cheats.py`.

Peanuts-owned: `dev.peanuts.ctl.Up` (the page `advanced`; `Up.page` closes upstream's Advanced page first), `dev.peanuts.mods.ModRuntime.cheatsDirs`,
`peanuts/docs/CONTROL.md`, `peanuts/tests/test_ctl.py`, `dm/peanuts/import/tests/nsp_test.c` (links to `fd:<n>/dlc6.xci` and `fd:<n>/DLC7.NSP`).

Not run on a device. Checked on a PC: see the commit messages of this round.
### Round 18, what stopped new games in the PC tools (2026-11-16)

Found while making first profiles for My Time at Sandrock, The Binding of Isaac: Afterbirth+, Crash Team Racing Nitro-Fueled and Diablo III on a Linux PC
(`peanuts/docs/NEW-GAME.md`). Each row is one commit with its test in `dm/tools/tests`; none is a shader-cache input (`dmsh_chain.py` `FILES`), so no library
version moves. Nothing here was run on a device: the tools run on the PC.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/unityfs.py` | 2 | `SHADER_2021_3` in `KNOWN_TREES` (type hash `f0c18427…`): the Shader of Unity 2021.3.26f1, for a game whose files and bundles all come without type trees (My Time at Sandrock). The 2021.2 layout plus the player subprograms, the parameter blob indices and the stage counts. Node for node the type tree of AssetRipper's TypeTreeDumps `2021.3.26f1.dump` (2,304 nodes), whose type hash is the key; all 287 Shader objects of the game read to their exact ends and their 8,075 blob entries are code or parameter entries, none else. Other releases with the same hash were not looked up. Test: `test_unity_shader_2021_3.py`. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/gfx/tools/shader_split.py` | 1 | `unity_compute`: a compute kernel variant with 0 bytes of code is left out and counted in one line (`unity compute: N kernel variant(s) without code left out`), where `unity_program` raised and the scan dropped the whole file as unreadable (My Time at Sandrock's `shader` bundle: `SkyboxCompute`'s `CubemapFilteringSecondPassCS`, and 152 Shader objects with it). Code that is there and wrong still stops. Test: `test_unity_compute_empty.py`. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `scripts/build_ipa_from_nsp.py` | 2 | `survey_nros`: the survey lists the NRO files under `romfs_nro`, not every path that ends in `.nro`. The Binding of Isaac: Afterbirth+ keeps its two NROs in a RomFS folder named `.nro`, which `rglob('*.nro')` matched too; `profile_guess.nro_modules` read the folder as a module and the survey stopped with `IsADirectoryError` before writing `survey.md`. Run: the game's survey now ends with exit 0. Test: `test_nsp_survey_nros.py`. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `scripts/pack_android.py` | 3 | `shader_work`: the library build's temporary folder (`WORK`, and Windows' `keys.txt`) is beside the cache `--shader-cache` names, where it was always `<title ID>-work/android-shaders/work` beside the game. A pack of a `.nup` read in place on another drive, with `--out` and `--shader-cache` elsewhere, still made that folder beside the `.nup` (Crash Team Racing Nitro-Fueled's trial pack). Without `--shader-cache` nothing moves. Test: `test_pack_android_shader_work.py`. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/gfx/tools/shader_split.py` | 3 | `unity_shaders`: the same for a Shader's subprograms: a blob entry of 0 bytes, or one whose program code is 0 bytes, is left out and counted (`unity shaders: N subprogram(s) without code left out`). No game was met with one; reading it would have cost the file as the compute kernel did. Test: `test_unity_shader_empty.py`. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |

Local integration review: Windows selected-shader builds use a unique temporary selection folder under `shader_work`, removed after the translator exits.
Sibling `--shader-cache` paths share a work parent; a fixed `keys.txt` there let concurrent games overwrite each other's shader selection.
`test_pack_android_shader_work.py` overlaps two children and checks their distinct selections and cleanup. No device claim.

Local lint cleanup after integrating v0.3.26: 36 added findings in 14 files, separate from the 268 findings already present before the update.
The lint baseline and checker configuration are unchanged. No shader-chain file changes.

| Files | Change | Marker |
|---|---|---|
| `dm/gfx/tools/shader_split.py` | version-bound `ue_paks` defaults; explicit non-null lock guards; one narrow type-checker annotation for the two/three-element unreadable-result tuples produced by `scan_file` and `ue_packages` | `PEANUTS` |
| `dm/tools/advanced_fix.py`, `dm/tools/advanced_switches.py` | bind the current row in diagnostic helpers | `PEANUTS(upstream-candidate)` |
| `dm/tools/nsp.py` | describe PFS offset/size pairs and the package output table; descriptor casts document the existing open-reader contract and change no close behavior; pass each package's table explicitly to its helper | `PEANUTS(upstream-candidate)`, `PEANUTS` |
| `scripts/pack_android.py` | initialize the version path's type before both branches replace it | `PEANUTS(upstream-candidate)` |
| `scripts/cheat_log_check.py`, `scripts/nup_meta.py` | empty description when module documentation is stripped | `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_android_img_ubo.py`, `test_android_shader_delta.py`, `test_cheat_log_check.py`, `test_issue_digest_comment.py`, `test_nsp.py`, `test_nup_meta.py`, `test_pack_android_nro.py` | explicit callable/spec/match/comment guards, scoped annotations for imports after runtime path injection, direct Path-method replacements | `PEANUTS(upstream-candidate)` |

Existing tests cover the affected NSP/NUP readers, targeted split, metadata, cheat checks, Advanced tables, shader deltas, program packs and NRO collection.
No new device evidence is implied by these lint repairs.

Inherited Python lint cleanup: checker imports now preserve the tools' existing precedence and add `scripts/` last; Ruff targets the documented Python 3.12 minimum.
The ordinary tools use explicit optional/link/node types and validated parsed values; test fixtures state their dynamic namespaces and check required values.
Scoped annotations describe optional fallback imports and platform-only APIs absent from the checker's Darwin stubs. All changed upstream hunks are marked.
The game-profile generator's headers were compared over all 153 profiles and are byte-identical to the preceding checkpoint.
The measured ratchet shrink removes 10 obsolete allowances (391 to 381); it adds no finding or increased count. The generated table is allowlisted explicitly.

205 of the 268 inherited excess findings are resolved; 63 remain only in `vk_android_build.py`, `vk_android_spv.py`, `nso.py` and `patch_nso.py`.
Those four files are unchanged in this lint cleanup: shader-library and rewrite-key fingerprints cover them. They need their documented regeneration and
actual game-output byte comparisons before edits can be accepted. No equivalence row was added from inspection, and lint is still reported as failing.
The affected test suite ran 323 tests successfully (two skips); the final review corrections passed 49 tests. No device run is implied.

Protected shader-tool lint cleanup after controlled comparison: 52 findings removed using type metadata and narrowly scoped annotations in
`vk_android_build.py` and `vk_android_spv.py`. Normalized executable ASTs match; a cold full Monster Sanctuary build with each tool set translated all
500 shaders and validated all 523 modules. All 500 entry hashes match, and every byte outside the Vulkan version stamp matches; the literal libraries differ.
No same-version row was added. The generated Vulkan chain is `c13dc8b37b0f`; Apple chain `20aaebbe3106` and ABI `cb5a89b39291` are unchanged.
Mario Kart World's manifest has no reusable hashes, only its known unbuilt-shader exception: its version row follows the generated chain (the profile is removed since 2026-11-26: Switch 1 only).
Existing old-library ABI compatibility remains unchanged, so this offers a shader update rather than invalidating old playable libraries.

The two rewriter-source lint fixes remain outside this primary review tree. Their three-module Monster Sanctuary comparison is byte-identical except
source provenance, but changing their file bytes also changes installed pack rewrite keys: Home can then use the existing `autoCodeUpdate` path for
app-owned packs. That policy consequence is not accepted incidentally for lint cleanup. The primary tree preserves the upstream rewriter bytes and
retains 11 inherited findings. A separate all-clean candidate is prepared for owner review; no global EQUIV claim follows from one game's comparison.

### System-driver warning and firmware/key setup guidance (2026-11-17)

| File | Change | Marker |
|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | warn before system-driver Play; choose the per-game driver, play once anyway, or cancel | `PEANUTS begin/end` and launch helper comment |
| `android/app/src/main/java/dev/nxnative/android/GpuDriver.java` | resolve launch driver with the same environment override order | `PEANUTS begin/end` |
| `android/app/src/main/java/dev/nxnative/android/DriverLaunch.java` | pure effective-driver decision, checked on the JVM | `PEANUTS` class comment |
| `android/app/src/main/java/dev/nxnative/android/FrontendLaunch.java` | route system-driver starts through the warning | `PEANUTS` comment |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | share the per-game driver picker with the warning | `PEANUTS` inline comment |
| `android/README.md`, `dm/tools/tests/test_android_driver_launch.py` | document and check the launch warning | `PEANUTS` comments |

Peanuts-owned Library setup and import screens say: "Firmware and keys should be the same version." This is guidance, not an automatic version check.
The APK built; 50 focused tests passed. Device UI checks remain pending. No shader-chain change.
### Issue-log fixes (2026-11-17)

| Upstream file | Change | Marker |
|---|---|---|
| `android/app/build.gradle` | refuse a native pack stage without `lz4.frame`'s Python wrapper and Android extension before making an APK; issue #78 lost all 9,693 particle shaders with the older stage | `// PEANUTS:` above the required files |
| `dm/games/010055D009F78000/README.md` | issue #81's adopted-library capture gap, regression checks and automatic device capture/repack evidence | existing `<!-- PEANUTS: on-device runtime shader capture regression -->` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | shader-map validation accepts a deficit consisting only of runtime-generated keys and selection translates all static keys before Build captures the rest; other missing or extra keys still fail | each hook marked `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | internal shader preparation: opaque progress screen, separate save, silent capture environment, no play-session companion/recent entry or gameplay input, Build-owned failure/cancellation | each hook marked `PEANUTS` and listed in `PEANUTS.md` |

The implementation of the firmware diagnostics (#22), code-mod companion search (#33) and adopted-pack runtime-shader check (#81) lives entirely
in Peanuts-owned files, with the marked activity hooks above for the preparation UI and packer hooks for a runtime-only initial deficit. No shader-chain file or profile input changes.
The companion lookup passed on system and Turnip during gameplay; Three Houses captured and repacked all nine runtime shaders automatically.
The packaged Kirby splitter recovered every particle key on Android. Full Prepare and migration of an incomplete current-version library
passed; the reported first-stage inhale scene also rendered its particles on Turnip V39 (evidence and remaining driver gap in the game note).
The firmware fixture test, including preservation after a missing-generation rejection, ran on Android arm64. Firmware 23.5.0 imports all six
fonts with matching generation `16` keys on Linux and Android. `Prepare` now also detects missing required static shader entries before treating
an adopted pack as current, covering the older partial Kirby libraries; its map checks exclude runtime capture keys, optional keys, selected
profiles and known omitted add-on content, and run only for matching package-build module IDs. These changes are in Peanuts-owned files.

### Issue #47 guest-memory probe (2026-11-17)

| Upstream file | Change | Marker |
|---|---|---|
| `dm/gfx/vk_android/vka_dev.c` | probe advertised guest-buffer remaps and try the tested exported alias if remapping fails | marked include and block |
| `dm/gfx/vk_android/vka_readiness.c` | temporary device enables advertised placed maps, uses the same remap probe and reports usability/failure; probes the exported alias on failure | every changed hunk marked |
| `android/app/src/main/java/dev/nxnative/android/Readiness.java` | reject an advertised placed-memory feature whose functional probe failed, unless a tested alias satisfies it | marked block |
| `android/app/src/jvmtest/java/dev/nxnative/android/ReadinessJvmTest.java` | failed advertised maps and alias fallback regression checks | marked block |
| `docs/reference/memory.md` | PanVK evidence, probe behavior and explicit verification limits | marked block |

`docs/agents/symptoms.md` is regenerated from the marked symptom bullet; its new row retains that marker.
The shared probe and native regression harness live in Peanuts-owned paths. No shader-chain files changed.
The general remap probe is an upstream candidate. It passed on AYN Thor/Turnip V39; Mali/PanVK rendering
and the exported fallback on that device remain unverified, as described in the memory reference.

### Round 14, -PnxAppId (2026-11-16)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 2 | `-PnxAppId=<suffix>` (default `nxApp`) names the application ID `dev.nxnative.android.<suffix>`, so a development build installs beside the app | `// PEANUTS` on each line |

Upstream candidate: no (it serves `-PnxApp=peanuts`).
### Round 15, macOS's AppleDouble files on an exFAT drive in the Unreal shader step (2026-11-17)

A Mac build of FINAL FANTASY RESONANCE whose work folder was on an exFAT drive stopped twice. macOS writes an AppleDouble `._<name>` beside each file it
creates there and removes it with the file. `ue_ondevice.py`'s `rmtree` walked the folder, removed `X`, then found `._X` gone (`FileNotFoundError`); and the
next run's `shader_split.py` listed `._ShaderArchive-….ushaderbytecode` (4 KB, magic `00 05 16 07`) as a shader archive and stopped with
`not a version 2 shader code archive`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 2 | the two listings of `<ue_shaders>/*.ushaderbytecode` leave out names starting with `._` | `# PEANUTS(upstream-candidate)` |
| `dm/gfx/tools/ue_ondevice.py` | 1 | `rmtree` takes a file already gone as removed | Peanuts-owned file |

Run: the FINAL FANTASY RESONANCE build onto that drive went through both places after the change (the archives reused from `ue_shaders`, then split). No
shader-chain file is changed. Upstream candidate: the `shader_split.py` hunks, yes (the Mac's NSP script writes `ue_shaders` beside the dump, often on such a
drive).

### Xenoblade Chronicles X: Definitive Edition PC bring-up

The Switch 1 profile `0100453019AA8000` starts from nxnative `b32d0bf3b5fa` and registers the locally checked 1.0.2 modules. Its allocator uses the existing atomic function matcher. Android gameplay remains untested; this is not a supported-games claim.

| Files | Change | Marking |
|---|---|---|
| `dm/games/0100453019AA8000/` | profile, allocator patches, generated 1.0.2 shader tables and status note | PEANUTS header; generated tables in upstream-unmarked.txt |
| `dm/gfx/tools/shader_split.py`, `dm/gfx/tests/test_monolith.py` | nxnative ARH2 and mixed Maxwell/NVN2 HCPS reader and regressions from `aa9e0ff71d93` | PEANUTS blocks/header |
| `dm/games/README.md`, `docs/reference/shaders.md` | experimental profile and shared format evidence | PEANUTS markers |

### Xenoblade X graphics warning fixes

| Files | Change | Marking |
|---|---|---|
| `dm/gfx/vk_android/vka_dev.c` | remove the invalid comparison of a freed completion array address with the next allocation; fence invariants remain checked | PEANUTS comment |
| `dm/gfx/vk_android/vka_draw.c` | allocate unbound-image placeholders by numeric class as well as shape, so integer views match their storage before format learning | PEANUTS block |
| `dm/tools/tests/test_vk_placeholder.py` | production placeholder regression with strict image-view format stubs; original source fails, fixed source passes | PEANUTS header |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | causes, fixes and the game's evidence links | PEANUTS block; generated symptom index |

These are host changes; the shader compiler and library versions are unchanged.

## Xenoblade X dynamic frame rates (2026-11-17)

The Android launcher/host FPS foundation is reused from local Peanuts commit
`fb5ce6f7` (the unrelated optional resolution-code feature is excluded).
The 1.0.2 profile adapts FPSLocker Warehouse's exact-build timing corrections,
credited in its game note. Host memory rows add integer constants, reciprocal
clamped elapsed FPS and a 32-bit greater-than movie-state cap. Loader plans
check all expected words before mutation and use separate RX/RW auxiliary pages.
The profile stays experimental: title/movie checks do not validate gameplay.
See [the game note](../dm/games/0100453019AA8000/README.md#experimental-30--60--120-fps).

## Turnip switches for game options: occlusion reports and TU_DEBUG=flushall

Two switches a profile's game option can turn on; both are off unless one does. `dm/gfx/vk_android/vka_exec.c` `oq_on` reads `DM_VK_NO_OCCLUSION=1` as `DM_VK_OCCLUSION=0`
(an option gives only `KEY=1` lines). `android/app/src/main/java/dev/nxnative/android/GameActivity.java` `settingsEnv` adds `TU_DEBUG=flushall` for `DM_VK_TU_FLUSHALL=1`, and
`dm/gfx/vk_android/vka_dev.c` logs what Turnip got. One PEANUTS-marked hunk in each; the rows in `docs/env_switches.tsv` and `docs/advanced_settings.tsv`. `dm/tools/tests/test_android_tu_flushall.py` (new,
PEANUTS on its first line) checks where the `TU_DEBUG` line goes: after the option lines, before the user's.
[Decals reading depth that holds only some 16-pixel tiles](../docs/reference/rendering.md#decals-reading-depth-that-holds-only-some-16-pixel-tiles-android-turnip),
[Samples-passed reports that read 0 on Turnip hide decals](../docs/reference/rendering.md#samples-passed-reports-that-read-0-on-turnip-hide-decals-android)

## Batman: Arkham Knight on Android

On the 0.1.9 release list (in `nxGames` through `peanuts/release-titles.txt`; no readiness row); three game options for the Turnip road fixes (`DM_VK_ONE_LANE` with two
`subgroup_one_lane` rows, `DM_VK_TU_FLUSHALL`, `DM_VK_NO_OCCLUSION`), each recommended on Turnip. PEANUTS-marked hunks in `game.tsv` and the note; no prewarm seed.
[Game note](../dm/games/0100ACD0163D0000/README.md#android)

## Android presentation deadline forwarding

The active game Activity forwards `Display.getPresentationDeadlineNanos()` once during `hostSetup`, then through the existing 500 ms `fpsTick` while active. A missing display sends zero. The JNI bridge preserves positive nanosecond values as 64-bit unsigned values, normalizes nonpositive values to zero and safely ignores a host without the new weak interface. The renderer uses this platform queue-lead requirement when selecting its target presentation grid; half a refresh alone does not describe the compositor's deadline. See the [Android API contract](https://developer.android.com/reference/android/view/Display#getPresentationDeadlineNanos()).

There is no additional timer or persisted preference; the first tick after resuming a paused loop can take up to two seconds. Deadline-aware physical 120 Hz testing still showed uneven presentation despite sufficient reported queue lead. Forwarding the deadline corrects the source's platform contract but does not establish a cure for that platform behavior.

| Files | Marked hook | Purpose |
|---|---|---|
| `GameActivity.java` | `presentationDeadlineUpdate`, `hostSetup`, active `fpsTick` | Forward the current display's required queue lead |
| `Native.java`, `nxlaunch.c` | `presentationDeadlineSet`, weak forwarder | Preserve nanoseconds and handle missing hosts |
| `vk_android.h`, `vka_present.c` | `nxhost_presentation_deadline_set` | Expose and consume the platform's compositor deadline |

`peanuts/tests/test_presentation_deadline.py` compiles the production Activity forwarding helper against JVM stubs and the production JNI bridge against the exported C header. It checks deadline changes, missing displays, 64-bit values, signed-input normalization and unavailable weak host symbols.

### Stable 30 display-mode platform mitigation

For the owner's Stable 30 preference, the game Activity requests a same-resolution mode within 0.5 Hz of 60 Hz only when the fourth field of the running native cap status is 30 and requested native FG state is explicitly off. The third status field is the configured game rate, not an observed frame count; zero means unavailable state. Pending restart preferences never drive this request. Every other cap, unavailable state, FG enablement, pause/background transition and destruction releases it. No global setting is changed.

Final combined physical 60 Hz menu/outdoor/movement windows measured 630/630 uniform two-refresh intervals (378 while walking or moving the camera) while nominal 120 Hz retained 12–18 short/long pairs per 126 intervals despite the platform deadline lead. The remaining high-refresh compositor/HWC cause is open. This is an explicit platform mitigation for stable 30 fps, not a demonstrated root-cause cure; mode selection remains an asynchronous platform request.

| Files | Marked hook | Purpose |
|---|---|---|
| `GameActivity.java` | helper field, active `fpsTick`, pause and destruction | Apply and release the request before updating the display deadline |
| `Lsfg.java` | `push` call-out | Release the Activity request immediately before an in-app native FG enable call |
| `Native.java`, `nxlaunch.c` | `frameGenEnabled`, weak forwarder | An absent interface leaves display selection unrestricted |
| `vk_android.h`, `vka_framegen.c` | `nxhost_framegen_enabled` | Read initialized requested FG state independently of rendering warm-up |

The helpers live under `dev/peanuts/display`. External native cap/FG changes are observed by the active 500 ms tick, with up to two seconds for the first resumed tick. Physical display switching is asynchronous. `peanuts/tests/test_running_display.py` compiles the real policy/helper and in-app enable path against JVM stubs, and the production native getter/setter against C stubs. It checks effective-cap parsing, mode geometry/rate, cap/FG changes, missing state, idempotent window updates and request release before the native enable call.

### Android content-rate and compilation diagnostics (2026-11-17)

| Files | Change | Marking |
|---|---|---|
| `dm/gfx/vk_android/vka_present.c` | Advertise the effective capped content rate without reducing generated output; optional raw presentation tracing | PEANUTS blocks/comments; content hint is an upstream candidate |
| `dm/gfx/vk_android/vka_dev.c`, `vka_ctl.c` | Restart-only `DM_VK_COMPILE_TRACE` times shader-module and graphics/compute pipeline API calls, including helpers and guest-FPCR mode; off by default | PEANUTS block/inline comment |
| `dm/tools/tests/test_vk_frame_rate_vote.py`, `test_vk_compile_trace.py`, `test_vk_present_deadline.py` | Production-block forwarding, cap, FG, FPCR and timing regressions | PEANUTS headers/comments |
| `docs/reference/frame-rate.md`, `docs/env_switches.tsv`, `dm/games/01007EF00011E000/README.md` | Separate cold pipeline compilation from the remaining high-refresh compositor cadence; record diagnostic limits | PEANUTS blocks/rows |

No shader-chain files or shader-library versions changed. See the [frame-rate evidence](../docs/reference/frame-rate.md#uneven-30-fps-presentation-in-a-120-hz-display-mode-android).

### Pipeline cache save failure paths (2026-11-17)

`dm/gfx/vk_android/vka_pso.c` has PEANUTS(upstream-candidate) hunks closing cache, stamp and prewarm streams once, replacing files only after a complete successful close, removing failed temporary files and freeing failed-save blobs. `peanuts/tests/test_pipeline_cache_save.py` injects write, close, rename and open failures in the production writer under ASan/UBSan, including the actual prewarm save function and its dirty-state retry. This is an error-path correction, not an attribution of the observed judder; the measured runs show no cache-save I/O errors.

### Texture release scanned the whole serial map under the texture lock (2026-11-18)

`dm/gfx/vk_android/vka_smap.h` has PEANUTS(upstream-candidate) hunks: each image counts its entries in the serial map (`smap_n`, a PEANUTS field of `vka_img` in `vka.h`), kept by `vksm_put` and `vksm_del_ent`, so `vksm_del_im` returns at once for an image without entries and stops at its last one. Before, every image let go (`unref_locked`, from `nvnTextureFinalize`) walked the whole table while holding `g_tmu`. Measured on the Thor in Breath of the Wild (T30 driver, 30 s simpleperf profile with off-CPU time, frame cap 60, streaming terrain): 3.2 s of CPU in that walk on the game's threads, the replay thread 5.5 s waiting for the lock, 28 waits of 15-76 ms, frames of 50-140 ms with no pipeline or texture work on them. `dm/host/tests/t_android_smap.c` checks the counts against a reference and the empty case. Evidence: `pn-build/botw-userplay-20261117` (local).

### A diagnostic switch read from the environment at every draw (2026-11-18)

`dm/gfx/vk_android/vka_draw.c` `draw_body` has a PEANUTS(upstream-candidate) hunk: `DM_VK_BIND_LOG`'s keys are parsed when a switch changes (`vka_env_gen`, as `skip_fs` does) instead of `getenv` at every draw. In the same Thor profile of Breath of the Wild that `getenv` was 5.6 % of the replay thread's CPU (32 ms a second) with the switch unset. The switch stays live.

### Round 19, Crash Team Racing Nitro-Fueled (2026-11-18)

The game's first profile (`dm/games/0100F9F00C696000/`) and what it needed in the PC tools and the host. The shader reader is not a shader-cache input (`dmsh_chain.py` `FILES`), so no library
version moves. Device state: see the game's note.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 3 | `iga_entries`, `iga_member`, `iga_shaders` and their branch in `scan_file_in`: Alchemy's igArchive version 13 (`IGA\x1a`), whose files are LZMA in 0x8000-byte blocks placed by the archive's small / medium / large block tables; every file is decoded and its whole GLSLC outputs taken. The game's split went from 12 shaders (those in `main`) to 1,945. Checked on all 74,311 files of its 401 archives; the large table (a file over 0x7FFF sectors) follows the same rule and was met on no file. nxnative has an open pull request with a reader of its own (#1077), not used here. Test: `test_split_iga.py`. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_audren.c`, `dm/host/tests/t_audren_layout.c`, `dm/host/tests/t_audren_work.c`, `docs/reference/audio.md` | 71 | The host drives up to 4 audio renderers, each with its own state (`ar_t`), PCM blocks, render thread and output; it drove one, and a second `OpenAudioRenderer` logged `[RED] audren: a second renderer` and was never rendered. A hand port of nxnative 18b435ac38 and a334797d12 (MIT) onto this tree's clock pacing, catch-up queue and `DM_AUDREN_WAIT`, which stay, now per renderer. One renderer behaves as before; its log lines now name the renderer (`renderer 0 …`). Tests: the two host tests, built natively with ASan and UBSan, with a case of two renderers open at once. Not run on a device. Upstream candidate: yes (Banana Native 0.3.42 does not have it) | `PEANUTS(upstream-candidate)` on each file's first hunk, `PEANUTS` on the others |

### Round 20, Hogwarts Legacy on the Odin 2 (2026-11-17, on the tree of Round 17 since 2026-11-18)

The profile (`dm/games/0100F7E00C70E000/`, listed under "Per-game" above) and what the game needed to boot, draw and sound right on Android.

**Boot:** Current upstream already provides `nn::nsd::GetApplicationServerEnvironmentType` as retail `Lp`; no second hook is needed.

**Vulkan shader library** (both change `DMSH_VK_CHAIN`, now f20f62a0ebfb after merging upstream main: a pack's library is built again; the ABI is unchanged, `TEX_UBO` is the existing kind 14):

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/vk_android_build.py` | 2 | a texture handle in a game uniform buffer whose separate sampler is in c2 gets its uniform slot (TEX_UBO); the `nonuniform_arrays` call in `finish` | `# PEANUTS` each |
| `dm/gfx/tools/vk_android_spv.py` | 1 | `nonuniform_arrays` and its constants (one span): a texture or sampler taken from a descriptor array at a computed index is decorated NonUniform | `# PEANUTS begin`/`end` |
| `dm/gfx/nvn/dmsh_chain_vk.h` | 1 | `DMSH_VK_CHAIN` f20f62a0ebfb (generated) | generated header |
| `dm/games/0400C3F00006E000/vk_delta.tsv` (removed 2026-11-26) | 1 row | the version row follows `DMSH_VK_CHAIN` (the manifest only lists the one shader that does not build, and excuses it for the version it names: `test_android_shader_delta`) | allow-listed |
| `dm/tools/tests/test_vk_android_ubo_tex.py`, `test_vk_android_nonuniform.py` (new) | whole files | each pass on a small module | Peanuts-owned |

**Texel buffers in the Vulkan replay** ([rendering.md](../docs/reference/rendering.md)):

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c` | 8 | the view table starts again when 7/8 full; `tbc_ent` / `g_tbc`: a read-only texel buffer is copied once per submission and the copy reused in `tbuf_view`'s CPU path; `tbc_reset` forgets the copies at each submission's start (`vka_draw_sub_begin`); `vka_tbuf_stats`, `g_tbv_made` / `g_tbv_restarts` | `// PEANUTS` each |
| `dm/gfx/vk_android/vka_tbuf.h`, `dm/host/tests/t_android_tbuf.c` | 1 each | `vka_tbuf_copy_live` (a kept copy is bound again only in the submission that made it) and its case | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tex.c` | 1 | `vka_tex_gw_seq`, `vka_tex_gw_since` (inside the existing `PEANUTS begin`/`end` span) | `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka.h`, `vka_exec.c` | 1 each | their declarations; the `texel buffers per frame:` line in the replay's statistics | `// PEANUTS:` |

Beside Round 17's buffer textures: these hunks are all in the texel buffer binding's own path (`tbuf_view`, which Round 17 left as it was and asks first), not in the choice of
the image a buffer texture is read through (`tbuf_img_gpu`, `vktb_memo`: one answer a draw). `vka_tbuf.h` and `t_android_tbuf` hold both rules. A binding `tbuf_view`
gives no view now takes `vka_tbuf_view`'s, so a full view table would read as empty only where that has none either; the restart stays.

**Tables of handles read through the texture pool** ([A table of handles longer than the translator's 32-element array](../docs/reference/shaders.md#a-table-of-handles-longer-than-the-translators-32-element-array-android)); no shader-chain file is changed:

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_spvpatch.c`, `vka_spvpatch.h` | 1 each | `vka_spv_table_pool` and `vka_tabpool` (up to 16 arrays a module) | `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka_shader.c` | 3 | `tabpool_plan` / `tabpool_of` (one span); the rewrite in `lib_words`; the shader's records in `vka_shader_make` | `// PEANUTS begin`/`end`, `// PEANUTS:` |
| `dm/gfx/vk_android/vka_bind.h`, `vka_bind.c` | 1 each | `VKA_BF_TABPOOL`: such a sampler record makes the shader a pool reader | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tex.c`, `vka.h` | 1 each | `vka_bindless_tex_slots` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_VK_TABLE_POOL` in the restart-only table | `/* PEANUTS */` |
| `dm/host/tests/t_android_spvpatch.c` | 2 | the module and its case | `// PEANUTS begin`/`end` |
| `docs/env_switches.tsv` | 1 row | `DM_VK_TABLE_POOL` | `[PEANUTS]` |

**Hardware Opus decoder** ([audio.md](../docs/reference/audio.md)):

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_codec.c` | 10 | the C interface decodes with the game's own libopus when a game module exports it (`DM_OPUS_SDK=1`: the sdk's); the log names the rate, channels, packet bandwidths and failure counts; `DM_OPUS_DUMP` writes each packet with its PCM | `// PEANUTS` |
| `docs/env_switches.tsv` | 2 rows | `DM_OPUS_DUMP` (its new format), `DM_OPUS_SDK` (new) | `[PEANUTS]` |

**Docs:** new sections in `docs/reference/rendering.md`, `shaders.md` and `audio.md` (`<!-- PEANUTS -->` each) and their lines in the generated `docs/agents/symptoms.md`.

Checked on the Odin 2 (Turnip) and the AYN Thor with Hogwarts Legacy only, in a build that also carried other pending changes; `t_android_tbuf` and the two
Python tests pass. Not run: Qualcomm's driver beyond a first look, other games. The tables of handles: on the Odin 2 (Turnip) only, with up to 8 arrays a
module; 16 a module is checked off the device (a 15-array pixel shader of the game rewritten and valid by spirv-val; `t_android_spvpatch` has the one-array case).

**A table's textures made at the draw** ([A table of handles longer than the translator's 32-element array](../docs/reference/shaders.md#a-table-of-handles-longer-than-the-translators-32-element-array-android), its "Also"):

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_bind.h`, `vka_bind.c` | 1 each | `vka_tabpool_record` (the sampler's record keeps the table's uniform slot, offset and length) and `vka_tabpool_ids` (the texture IDs of the table's first entries, each table once) | `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka_shader.c` | 1 | `tabpool_of` writes its records through `vka_tabpool_record` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_draw.c` | 2 | `make_images` makes those textures (or gives one made already its pool slot) before the draw; `DM_VK_TABLE_PREMAKE` | `// PEANUTS begin`/`end`, `// PEANUTS:` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_VK_TABLE_PREMAKE` in the live table | `/* PEANUTS */` |
| `dm/host/tests/t_android_shlib.c` | 1 | the case: two arrays over one table | `// PEANUTS:` |
| `docs/env_switches.tsv` | 1 row | `DM_VK_TABLE_PREMAKE` | `[PEANUTS]` |
| `docs/reference/shaders.md` | 2 lines | the entry's "Also" and its check | inside the entry (`<!-- PEANUTS -->`) |

Checked on the AYN Thor (Turnip Gen8 V38) with Hogwarts Legacy only; on the tree before Round 17; on this tree `t_android_shlib` passes (clang with ASan and UBSan) and the app builds, and it has not run on a device yet. Not run: the Odin 2, Qualcomm's driver, other games. No shader-chain file is changed. The switch has its row in `docs/advanced_settings.tsv`.

### LEGO CITY UNDERCOVER, TT Games' DAT archives (2026-11-22)

The game's first profile (`dm/games/010085500130A000/`) and the split's reader of its archives. The shader reader is not a shader-cache input (`dmsh_chain.py` `FILES`), so no library
version moves.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/ttdat.py` | new | TT Games' DAT archives: the `.CC40TAD` index (version -11), RFPK chunks decoded as the game's `unref` does (main+0xc77ee8 in 1.0.3), stored chunks, ZIPX (RC4) chunks. Checked on all 75,792 files of the game's five archives. Upstream candidate: yes | `PEANUTS` (file header) |
| `dm/gfx/tools/shader_split.py` | 3 | `ttdat_jobs`, `ttdat_shaders`, their branch in `scan_file_in` and their place in `scan_jobs`: every DAT archive (found by its index) read file by file in ranges and each file scanned like a loose one. The game's split went from 331 shaders (those in `main`) to 24,393. Upstream candidate: yes | `PEANUTS` |
| `dm/tools/tests/test_split_ttdat.py` | new | synthetic archive, every `unref` op, overlapping copies, stored and ZIPX chunks, the split's jobs | `PEANUTS` |
| `docs/reference/shaders.md` | 1 | the entry "BNSH files in TT Games' DAT archives" | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_audren_svc.c` (new), `dm/host/hle_sf.c`, `dm/host/hle.h`, `dm/host/hle_thread.c`, `dm/host/hle_audren.c`, `dm/host/tests/t_sf.c`, `docs/reference/audio.md` | 10 | The audio renderer service (`audren:u`) for an SDK with no renderer of its own (SDK 1.3.1: no `ExecuteAudioRendererRendering`): manager and renderer commands, `RequestUpdate` in SDK 1.3.1's layout, and a CPU mixer on a 5 ms render thread into the host's PCM output (PCM16 and DSP-ADPCM voices, the voices' biquads, channel resource volumes, submix matrices, the device sink downmixed to stereo); voice progress comes from the rendering. `hle_sf.c` serves services that read their requests (`sf_req`: arguments, A / B / X / C buffers, copied handles in; data, a handle, a domain object or session out); `hle_thread.c` `hle_signal_event_handle`; `hle_audren.c` hands such an SDK's calls to the SDK. Every SDK with its own renderer is unchanged. Upstream candidate: yes | `PEANUTS` |
| `dm/gfx/nvn/hle_nvn.c`, `dm/gfx/nvn/nvn_obj.h`, `docs/reference/memory.md` | 4 | `copy_span`: `CopyBufferToTexture` / `CopyTextureToBuffer` name the bytes they copy (the region by the format's blocks and the copy strides, tracked per command buffer in `cmd_t`), not the rest of a shader-code pool: LEGO CITY UNDERCOVER's black screen. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_movie.c`, `docs/reference/movies.md` | 2 | `msym2`: SDK 1.3.1's `movie::Buffer` getters without `const`. Upstream candidate: yes | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c`, `dm/gfx/vk_android/vka_exec.c`, `dm/gfx/vk_android/vka.h`, `dm/gfx/nvn/hle_nvn.c`, `docs/env_switches.tsv`, `docs/reference/rendering.md` | 6 | `vka_tex_b2t_mirror` (called from `copy_bt`) packs a buffer → texture copy's source into the level's block-linear guest storage on the GPU, in queue order, with the tiled write-back's compute shader (whole levels of 2D, 2D array and cube textures, block-compressed included); `hle_nvn.c` `b2t_need` asks for the destination storage to be placed when the copy is recorded; switch `DM_VK_B2T_MIRROR` (default 1). LEGO CITY UNDERCOVER's heap defragmenter moved stale storage bytes of copy-filled textures. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_tex.c`, `dm/gfx/vk_android/vka_exec.c`, `dm/gfx/vk_android/vka.h`, `docs/reference/rendering.md` | 5 | `vka_tex_gw_part` (called from `chunk` when a part of a submission goes to the queue) marks the GPU writes recorded so far as queued; `gw_src_overwritten`: a pending copy whose source a later queued or submitted write overlaps is not made again from memory in a texture's upload (`gw_content`) or a read (`vka_tex_gw_read`), and the texture is uploaded again once the copy is done. LEGO CITY UNDERCOVER's menu boxes were cut short by a defragmenter's run of copies made twice. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_sf.c` | 1 | a served service's raw output is cut to the message buffer | `PEANUTS` |
| `dm/host/tests/t_audren_layout.c`, `dm/host/tests/t_audren_work.c` | 2 | a `dm_audren_served` stub: `hle_audren.c` asks the host's renderer service (`hle_audren_svc.c`), which the tests do not link | `PEANUTS` |

### A bindless handle spilled to local memory (#572, 2026-11-25)

**A bindless handle spilled to local memory** ([A bindless handle spilled to local memory](../docs/reference/shaders.md#a-bindless-handle-spilled-to-local-memory)); a shader-chain change: the translator binary, `dmsh_chain.lock` and the chain headers are left to the maintainer's rebuild (the ABI does not change, so a library of the previous version plays while its game is prepared again):

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/third_party/ryujinx/src/Ryujinx.Graphics.Shader/Translation/Optimizations/BindlessElimination.cs` | 1 | `ForwardLocalHandles` / `LocalHandle`: a load from a constant local-memory word takes the c[2] word every store to that word writes, when they all write the same one and no local-memory store has a computed address | `// PEANUTS:` |
| `dm/third_party/ryujinx/src/Ryujinx.Graphics.Shader/Translation/Optimizations/Optimizer.cs` | 1 | the pass runs after `GlobalToStorage` | `// PEANUTS:` |
| `dm/third_party/ryujinx/README.md` | 1 line | the change in the list of local changes | plain text |
| `docs/reference/shaders.md`, `dm/games/0100F7E00C70E000/README.md` | 1 entry, 2 lines | the entry and the game note's lines | `<!-- PEANUTS -->` / the note's |

Checked off the device: a full build of Hogwarts Legacy 1.0.5's library with 0.1.7's translator and with one built from this change (Linux, `vk_android_build.py`): 65,045 of 65,047 both times, 83,431 modules valid for spirv-val, 103 entries differ (all compute); in `c8974ea070ce1208` the 55 `Failed to find handle source` notes go to 0 and its 22 bindings stay as they were. Not run on a device in this exact form.

## Breath of the Wild 1.6.0

| Files | Change | Marker |
|---|---|---|
| `Profile.java`, `GameActivity.java`, `ProfileOptionsJvmTest.java` | Fall back to game timing when a pack build has no matching FPSLocker plan | PEANUTS |
| `dm/games/01007EF00011E000/` | Register the 1.6.0 executable, combine its shader tables with 1.9.0, and add its FPSLocker plan | PEANUTS |

## Captain Tsubasa 2: World Fighters 1.0.6

Added the Peanuts profile and game index entry for `01009720213B0000`. The generated shader tables are listed in `upstream-unmarked.txt` so their bytes match the PC split. [Game note](../dm/games/01009720213B0000/README.md)

`dm/tools/ue_malloc.py` accepts a relocated primary vtable header when the exact Itanium type name matches FMallocBinned3. `dm/host/hle_uemalloc.c` carries that header into the replacement allocator. Both changes carry PEANUTS markers and apply to Unreal builds with RTTI. `dm/tools/tests/test_ue_malloc.py` covers the verified and mismatched type names.

`dm/host/hle_offline.c` adds the PEANUTS-marked SDK hook for the application server environment enum. [Offline NSD environment query](../docs/reference/services.md#nsd-application-server-environment-query-aborts-during-startup)

## Double Dragon Revive

The [profile](../dm/games/01006AE02236C000/README.md) registers the base and update executables with their decoded IoStore shader tables. `dm/tools/ue_region.py` recognizes their startup size store before an outlined reservation helper; `dm/tools/tests/test_ue_region.py` checks the matching global, ambiguity and the caller-only gate. Neither game build is marked Android-playable on host evidence.

## DAVE THE DIVER 1.0.6.1267

The Peanuts Android profile registers the updated executable, PC-generated shader tables and a Vulkan startup prewarm seed from Thor. The exact build uses the shared `step_ticks_u32` memory operation to scale Unity's fixed timestep to the 20–120 fps caps. The generated tables and binary seed are listed in `upstream-unmarked.txt`. [Game note](../dm/games/010097F018538000/README.md)

## Link's Awakening manual frame rate

`Profile.java`, `GameActivity.java` and `SidePanel.java` share the PEANUTS-marked engine-target policy for explicit frame rate modes. `ProfileOptionsJvmTest.java` covers native, static-plan and dynamic FPSLocker modes. [Game note](../dm/games/01006BB00C6F0000/README.md#android-frame-rate-choices)

## Kirby and the Forgotten Land frame rate

The 1.1.0 profile uses reviewed FPSLocker rows for caps from 20 to 120 fps. `build.gradle` and `fpslocker_rows.h` accept four offsets after the module-relative pointer. `test_fpslocker_rows.py` covers the chain and rejects a fifth offset. [Game note](../dm/games/01004D300C5AE000/README.md#android-frame-limits-from-20-to-120)

### Round 21, a Peanuts build known by its build, not its application ID (2026-11-17, rebased onto Banana Native 0.1.4 on 2026-11-18)

`-PnxAppId` (Round 14) gives a development build its own application ID, `peanutstest` in `peanuts/docs/NEW-GAME.md`. The default button map and credits use `BuildConfig.NX_PEANUTS_ID` for every Peanuts build. Automatic release checks use the standard installation ID. Side-by-side builds can configure their own source with `update.txt`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | Settings › About: the fork's credits | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 1 | `padMap()`: the Peanuts default button mapping | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/Updater.java` | 1 | the Peanuts release feed applies to the standard package ID | trailing `// PEANUTS: ...` |

Upstream candidate: no (the three lines are Peanuts' own).

### Round 22, the GPU driver page (2026-11-17, rebased onto Banana Native 0.1.4 on 2026-11-18)

Settings › GPU driver was three list dialogs (`GpuDriver.dialog`, its Install…, `DriverFetch`'s Download…): a source's releases showed as tags
and file names, with no date, notes, size per release or hint which GPU a file is for. It is now a Peanuts page, `dev.peanuts.ui.DriverActivity`:
the drivers on the phone to pick or remove, the download sources, a zip from the app's folder or picked anywhere; a source opens its releases
with their dates, notes (`GitHubText`), files, sizes and the Adreno each file names, and Install downloads with its progress and picks the driver.

| File | Hunks | Hook | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 2 | the GPU driver row's click, and `onActivityResult`'s `ReadinessActivity.FIX_DRIVER`: `dev.peanuts.ui.DriverActivity.open(this)` instead of `GpuDriver.dialog(this, PICK_DRIVER)` | trailing `// PEANUTS: ...` |
| `android/app/src/main/AndroidManifest.xml` | 1 | the `DriverActivity` entry, not exported | trailing `<!-- PEANUTS: ... -->` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 1 | the per-game GPU driver row opens `DriverActivity.openForGame` | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/DriverFetch.java` | 1 | Balemuni Turnip and JimVulkan PanVK release sources in the shared driver list | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 2 | refresh game settings on return and open the same per-game page from the system-driver launch warning | `// PEANUTS: ...` and existing `PEANUTS` block |

Upstream's classes keep doing the work, read through reflection (`DriverPort`): `GpuDriver.installed`, `selected`, `select`, `install` (so
`DriverZip`'s checks stay the only way a zip gets in), `DriverZip.deleteTree`, `DriverFetch.REPOS` (the one list of sources), `GpuGl.name` and
`PadFocus.watch` (Settings' focus frame). The page reads GitHub only once a source is opened, as `DriverFetch` does. `GpuDriver.dialog` and
`DriverFetch.dialog` stay unchanged; nothing opens them any more. No upstream-candidate general fix: the hunks call Peanuts-owned code.

### Known bad GPU driver builds (2026-11-25)

Turnip v27.0.0-R3 (Mesa git-c5ef4bdfab) drew the game's picture and the app's own screens broken on the AYN Thor's Adreno 740. `KnownDrivers.BAD` names such builds
by the driver's own identity (its Vulkan `driverInfo`, else its `meta.json`); the pickers mark them, a start asks once (Play anyway / Change driver), the log gets one `[RED]` line.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/KnownDrivers.java`, `android/app/src/jvmtest/java/dev/nxnative/android/KnownDriversJvmTest.java`, `dm/tools/tests/test_android_known_drivers.py` | new files | the table, its match and texts, and their tests | `PEANUTS` in the first comment |
| `android/app/src/main/java/dev/nxnative/android/GpuDriver.java` | 3 | `Info.description`; `problem` / `problemText`; `dialog`'s label (the main screen's old dialog, still reached from `DriverFetch.dialog`) | `PEANUTS begin/end`, `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 2 | `rememberFacts` also keeps `driver.info` as `vk_info@<driver>`; `driverFacts` | `PEANUTS begin/end` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | `start(Game)`: the notice, in the system-driver warning's block | existing `PEANUTS begin/end` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 3 | `readinessDecide`: the `[RED]` line, written at the start after the readiness line | `PEANUTS begin/end`, `// PEANUTS` |
| `android/README.md` | 1 | Custom GPU drivers: Known bad builds | `<!-- PEANUTS -->` |

### Round 23, Swap screens (2026-11-18, GitHub issue #131)

Some dual-screen setups attach the top screen over USB-C, so Android lists the built-in bottom screen as the default display and the clip-on top screen as an
external one (the Retroid Pocket 5 with its Dual Screen Add-On): the game started on the bottom and the companion on the top. Settings › Library › Swap screens
(`PeanutsPrefs.swapScreens`, only shown with a second display) starts the game on the external display. The companion takes the display the game is not on, so
it also goes to the built-in one when the app itself was started on the external display, with the setting off.

| File | Hunks | Hook | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | `startWithDriver()`: `Screens.startGame(this, intent)` | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/FrontendLaunch.java` | 1 | the game's start: the intent as a local `play`, `Screens.startGame(this, play)` | trailing `// PEANUTS: ...` |
| `android/app/src/main/AndroidManifest.xml` | 1 | `dev.peanuts.CompanionScreen`, process `:game`, its own task affinity, single instance | trailing `<!-- PEANUTS: ... -->` |

`Screens.startGame` checks whether Android allows the external display and retries on the current display if the external launch fails. Android refuses a `Presentation` on the default display, so the companion page (now `CompanionPage`, shared with
`CompanionPresentation`) gets an activity there, `CompanionScreen`. Its own window takes that display's focus but no touch, hides the system bars and takes Back
as the game's Back; the page is a panel above it that never takes the focus, so a tap leaves the controller with the game (#183, all in Peanuts' own files).
Its start still makes the built-in display the top one, which would hand it the controller, so `Companion.refocusGame` starts the game's activity again on its display (singleTask: brought to
the front; an intent with no title ID is a no-op in `GameActivity.onNewIntent`). No upstream-candidate general fix: the lines call Peanuts-owned code.

### Round 31, the game back on its own display (2026-11-20, GitHub issue #183)

A phone's Recents starts the task it is given on the display Recents runs on. With Swap screens on the Retroid Pocket 5, Recents on the bottom screen and
back into the game moved the game to the bottom and the companion to the top. Recents and Home also closed `CompanionScreen`, which came back only after
the game had been in the background. `GameActivity` now tells `Companion` each time it becomes the top activity again. `Companion.place` (rule in
`ScreenPlace`) sends the game back to the display it was started on when it has a task of its own (Swap screens), or lets the companion follow it (the game in Home's task, a refused move, a display that is
gone), and opens the companion again. The same round makes the built-in display stay on top on a phone without per-display focus, where Back from its
navigation bar otherwise found no focused window (`Companion.screenTouched`, all in Peanuts' own files).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `onTopResumedActivityChanged(boolean)`, new: `if (top) dev.peanuts.Companion.gameOnTop(this)` | trailing `// PEANUTS: ...` |

Tests: `peanuts/tests/test_companion_screen.py` (`ScreenPlaceJvmTest`, `ScreenKeysJvmTest`). Upstream candidate: no (it calls Peanuts' companion).

### Round 59, TV and monitors (2026-11-22, GitHub issue #358)

A phone mirroring to a TV (Samsung Smart View) showed the launcher's bottom-screen page on the TV, and the game's picture never reached it: every display
besides the default one counted as the second screen. `dev.peanuts.Screens` now tells the device's own screens from a TV or monitor (`ScreenRole`), Peanuts'
pages use only the device's screens. Settings › TV and monitors leaves the TV to the system by default (Android's mirror, a handheld's own TV mode); Play on
the TV starts a game on a connected TV or monitor. On a TV the game's
surface is at most 1080 lines high (a 4K TV's display hardware scales it), the window asks for the TV's game mode, and `RunningDisplayMode` asks for 60 Hz
when the TV runs 30 or 50 Hz (all in Peanuts' own files). Two lines in `GameActivity` let `TvPicture` fit the picture at the start and when the game moves.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 2 | `onCreate` after `setContentView(root)` and `onConfigurationChanged` after `fitOrientation()`, new: `dev.peanuts.TvPicture.fit(this)` | trailing `// PEANUTS: ...` |

Tests: `peanuts/tests/test_tv_screens.py` (`ScreenRoleJvmTest`), `peanuts/tests/test_running_display.py`, `peanuts/tests/test_swap_screens.py`. Upstream candidate: no (it calls Peanuts' classes).

### Round 24, Share build log (2026-11-18)

A failed, stopped or interrupted build could not be reported: Share log sends game runs only, and the import wrote no log at all (issue #124 had none).
Share build log puts the game's build log, its jobs' step logs and a summary into one `.zip` (`dev.peanuts.build.BuildLogShare`, PEANUTS.md 2026-11-18).
All logic is in Peanuts' own files; the upstream lines only call it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 2 | Settings › Share log's listener calls `BuildLogUi.shareLog(this, this::shareLog)` (unchanged when no build log is newer than the newest run); one Share build log row after the game page's Share log | `PEANUTS` |
| `android/app/src/ondevice/java/dev/nxnative/android/Ondevice.java` | 2 | The Prepare card gets `BuildLogUi.card` after Check for updates (shown while the job has failed or is paused); the Manage sheet one Share build log button | `PEANUTS` |
| `android/app/src/main/AndroidManifest.xml` | 1 | `dev.peanuts.build.BuildLogProvider`, `${applicationId}.buildlog`, not exported, read grants only | `PEANUTS begin` / `PEANUTS end` |
| `android/app/.gitignore` | 1 | `!src/jvmtest/java/dev/peanuts/build/` under the existing marked line: `build/` hid the package's JVM test (`BuildLogJvmTest`) as it hid its sources | `PEANUTS` (the comment above, in the hunk) |

Tests: `dm/tools/tests/test_android_build_log.py`. Upstream candidate: no (it serves Peanuts' build pipeline).

### Round 42, the Share log chooser everywhere (2026-11-21)

Share log asked between the newest game run and the newest build only in Settings, and only when a build log was newer than the newest run. The game's
Storage tab had two rows, the build cards and the Prepare card's menu shared the build only, the "Game stopped" notice the run only. Now every place asks
when the game has both a run log and a build (a build log or a job folder), and shares the one there is otherwise. Each choice says when it happened and
how it ended, from the files' own facts: "Stopped today at 14:32 after 18 min", "Failed while translating shaders yesterday at 21:05 after 3 min"
(`dev.peanuts.ui.LogChoice`: a run's start from its log's name, its end from the log's last change, how it ended from the exit record or its log's end; a
build's newest run from its build log's start, end and progress lines, or its job.json). All logic is in Peanuts' own files; the upstream lines only call it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | The game page's Share log and Share build log rows become one Share log… row: `BuildLogUi.shareLog(this, g.titleId, g.name, null, () -> shareLog(g.titleId))` (upstream's own Share log of the game when the run is picked, and its "No log of this game yet.") | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/ExitWatch.java` | 1 | The notice's Share log calls `BuildLogUi.shareLog` with that run; picking the run sends it with its digest as before (`a.shareLog(log, digest)`) | `PEANUTS` |
| `android/app/src/ondevice/java/dev/nxnative/android/Ondevice.java` | 2 | The Manage sheet's button reads Share log and calls `BuildLogUi.shareLog`; the Prepare card's `BuildLogUi.card` line keeps its call, its comment says Share log | `PEANUTS` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/ui/LogChoice.java` (new), `ui/BuildLogUi.java` (the choice, the card's button, a run shared
through `MainActivity.shareLog(File, File)` by reflection where the caller has no way of its own), `ui/Library.java` (the build card's Share log),
`build/BuildLogShare.java` (`found`: the build log's end and the newest job, as `make` finds them), `android/app/src/jvmtest/java/dev/peanuts/ui/LogChoiceJvmTest.java`
(new), `peanuts/tests/test_share_log_choice.py` (new), `dm/tools/tests/test_android_build_log.py` (the entry points), `peanuts/docs/FAQ.md`,
`peanuts/scripts/issue_forms.py` and the two forms it writes (`.github/ISSUE_TEMPLATE/1_game_problem.yml`, `2_build_problem.yml`, allow-listed in
`peanuts/upstream-unmarked.txt`: Newest game run and Newest build), `peanuts/tests/test_issue_forms.py` (the app's words).

Tests: `peanuts/tests/test_share_log_choice.py`, `dm/tools/tests/test_android_build_log.py`, and upstream's `dm/tools/tests/test_android_game_settings.py` (the game
page still calls `shareLog(g.titleId)`). Upstream candidate: no (it serves Peanuts' build pipeline).

### Shader extraction and build failure cards (2026-11-19)

The marked changes in `dm/gfx/tools/uepak.py` stream decoded LZ4 shader records to disk and reuse the completed
archive during finalization. The Android extractor stopped during a Dragon Quest III 1.1.0 run with an allocator
failure. With the change, all 47,298 shader rows matched the profile. Resonance 1.0.1 matched all 73,496 rows.
`dm/tools/tests/test_uepak_archive.py` covers incremental output and distinguishes an allocation failure from a
codec mismatch.

The marked changes in `PrepareText.java`, `Job.java`, `Ondevice.java` and `PrepareTextJvmTest.java` expose the
failed step and the last recorded tool error beside the existing log-sharing action. The Crash Team Racing
profile's `capture_keys` row advances Language Select during a private capture boot. A fresh Android Build
captured both run-time shaders and reached Ready.

### Round 20, the launcher on the second display (2026-11-17, rebased onto Banana Native 0.1.4 on 2026-11-18)

While the launcher is in front, the second display shows the cover the D-pad is on and what can be done with it (`dev.peanuts.ui.BottomScreen`,
`BottomPanel`, all Peanuts-owned). Home keeps the Settings gear visible and labels its X shortcut.

| File | Hunks | Hook | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 3 | `buildHome()` supplies the panel's Settings action; `headerButtons()` labels the gear; `dispatchKeyEvent()` handles X directly on Home | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/BananaBackgroundView.java` | 2 | `onDraw()` and `popAt()`, after `wx, wy`: `BackgroundFlow.drift(this, BananaGrid.GRID_DEG, BananaGrid.SPEED_X_DP, BananaGrid.SPEED_Y_DP)` replaces them when not null | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/NxApp.java` | 1 | `onCreate()`: `AppScreens.install(this)`, so the Readiness check and the Graphics self-test (their own processes) keep the second display's page | trailing `// PEANUTS: ...` |

The second hook makes the two screens' backgrounds one field: `BackgroundFlow` returns the grid's drift (BananaGrid's `wx, wy`) that puts this view's
grid where the field's is (the two displays placed as on the device, one phase for both), or null without the bottom screen, and the view draws as before.
The same drift goes into `popAt`, so a tap pops the banana where it is drawn. Since 0.1.4 the grid names each banana by its row and column (BananaGrid):
the drift is passed unwrapped, as upstream does.

The secondary panel’s lifecycle, focus and build controls live in `dev.peanuts.ui`.

### On-device packer archive (2026-11-19)

The marked `nxPackTools` exclusion in `android/app/build.gradle` omits developer notes and duplicate prewarm seeds from the phone packer archive. The host receives each seed through its generated runtime asset or compiled header.

The marked `packageRelease` rule requests a full packaging step for Peanuts builds. Incrementally replacing `tools.zip` left the previous 23 MB entry inside the signed APK.

`dm/tools/vk_prewarm.py` reads the declared number of records, including records flagged bad, before merging a capture into a seed. A truncated record header aborts the merge. The parser and its regression in `dm/tools/tests/test_vk_prewarm.py` carry upstream-candidate markers.

The environment and Advanced tables document `DMSH_VK_ABSENT_FILE` as an internal packer path. The troubleshooting wiki documents the build-log share action. The Linux fixtures in `test_vk_encoder_wait.py` and `test_romfs_image.py` now compile the current encoder worker and build their synthetic index validator under GCC warning checks.

### NVN sampler builder getters (2026-11-20)

The host implemented the sampler builder's setters and three of its getters; a game that reads the rest back got the `[RED]` stub, which left the outputs unset. Digimon Story Time Stranger reads every builder back (about 6,100 calls before its first scene) and crashed on them (`CRASH sig=11 addr=0 pc=main+0xbc13f0`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` | 1 | `nvnSamplerBuilderGet*`: LodBias, Compare, BorderColor (f / i / ui), MaxAnisotropy, ReductionFilter, LodSnap return what the setters stored | `PEANUTS begin(upstream-candidate)` |

### Digimon Story Time Stranger: MVGL archives, engine shaders, sampler getters, its frame rate and job pool (2026-11-20)

Digimon Story Time Stranger (`010062E01FE0C000`) keeps every shader in Media.Vision's MVGL archives, in a layout with 32-bit counts and 64-bit offsets (`app_0.nx64.mvgl` is 6.2 GB) whose compressed entries are LZ4 blocks; the split read that archive whole, which fails on macOS for one read of more than 2 GB (`OSError: [Errno 22]`), and found no shader. The engine's own shaders are the same NX?S containers inside `main`, which the control-section heuristic paired none of (black screen). It needs the sampler-builder getters of the section above (it crashed without them). Its FPSLocker Warehouse config needs rate offsets. Its animation job pool empties its job vectors under running workers (stops and crashes): a per-build cut.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/mvgl.py` | 3 | the 64-bit layout (`wide`: its tables end exactly at the data start), read beside the 32-bit one; its entries decoded as LZ4 | `PEANUTS begin(upstream-candidate)` / `PEANUTS(upstream-candidate)` |
| `dm/gfx/tools/shader_split.py` | 5 | `mvgl_jobs` / `mvgl_shaders`: the archives' `shad` entries in ranges, each an `NXVS` / `NXFS` container read by its header (`nxsh_shader`); `nxsh_in`: the NX?S containers inside a module, read first in `raw_shaders`; the dispatch and the job list | `PEANUTS begin`/`end`, `PEANUTS`, `PEANUTS(upstream-candidate)` |
| `dm/host/fpslocker_rows.h` | 3 | row kinds `target_offset_f32` ((fps + a) × b) and `frame_offset_ms_f32` (b × 1000 / (fps + a)) | `PEANUTS` |
| `android/app/build.gradle` | 1 | the reviewed fpslocker row validator accepts the two kinds | `PEANUTS` |
| `dm/games/README.md` | 2 | the profile's row, and the two kinds in the `fps_memory` key's text | `PEANUTS` |
| `dm/tools/tests/test_fpslocker_rows.py` | 1 | the two kinds' values and their refused parameters | `PEANUTS` |
| `docs/reference/threads.md` | 1 | [Job vectors emptied by a tidy while workers take from them](../docs/reference/threads.md#job-vectors-emptied-by-a-tidy-while-workers-take-from-them) | `PEANUTS begin`/`end` |
| `docs/agents/symptoms.md`, `docs/agents/game-patches.md` | 1 each | regenerated (`docs_symptoms.py`, `docs_patches.py`) | generated |
| `dm/games/010062E01FE0C000/patches.py`, `vk_prewarm.bin` | new | the job pool cut (main 1.2.2); the prewarm seed of one Turnip run | Peanuts profile files; `vk_prewarm.bin` allow-listed in `peanuts/upstream-unmarked.txt` |

New and Peanuts-owned: `peanuts/tests/test_mvgl_wide.py`.

### Targeted shader splits for released games (2026-11-19)

`dm/gfx/tools/shader_split.py` resolves a single registered build's paths in multi-version profiles and recognizes
file offsets in Diablo III's CPK sources. A registered executable outside the profile's explicit shader versions triggers a full scan.
Single-build validation checks shader keys, package groups, facts and pairs. Profiles without optional or version-specific keys skip a second parse of the shader map.
The generated `shader_files.tsv` tables for Wonder, both Kirby games, Pokémon Sword and Pokémon Shield include files
that contribute pairs without introducing new shader keys. The targeted packages for those games and Diablo III
matched their full-scan references by SHA-256. The Python hunks and profile tables carry `PEANUTS` markers.
### Round 20, textures placed without a join (2026-11-18)

A texture in a shader-code pool placed its parts and queued a join like a buffer, so one segment of a large pool placed by parts was joined whole again by every texture across its end (Kirby and the Forgotten Land: 32 to 352 MiB, 17 to 84 ms a join, then refused past `DM_VK_PLACE_JOIN_MB`). Nothing reads a texture's storage in one piece; the uses that do ask for themselves. Not a shader-cache input. Reference: [Joins for textures grow one segment until a join is refused](../docs/reference/memory.md#joins-for-textures-grow-one-segment-until-a-join-is-refused-android).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_mem.c` | 5 | `mtl_pool_place`: `mtl_pool_need`'s placement with no join queued and none reported (`pool_need(…, join)`). The per-thread record of asks with nothing left to do (`negent`) notes whether its ask joined, so a placing ask's record does not answer a joining ask of the same range (found in review of the pull request: a linear or buffer texture, a texture's address or a command naming it, asked on the same thread after the texture's placing ask, returned from the record and its two parts were never joined) | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_place.h` | 1 | `vkp_neg_hit`: when a record answers an ask | `PEANUTS(upstream-candidate)` |
| `dm/gfx/nvn/hle_nvn.c` | 1 | a texture in a shader-code pool asks with `mtl_pool_place` | `PEANUTS(upstream-candidate)` |
| `dm/gfx/nvn/nvn_mtl.h`, `dm/gfx/nvn/nvn_mtl.m` | 1 each | the declaration; Metal's no-op | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_android_place.c` | 2 | the model of Kirby's pool: joined for textures a segment grows past 256 MiB, placed only it stays one part; the record's cases | `PEANUTS(upstream-candidate)` |
| `docs/reference/memory.md`, `dm/games/01004D300C5AE000/README.md` | 1 each | the entry and the game's line | `PEANUTS(upstream-candidate)` |

### Android build retries and shader completion reports

`Job.java` saves the PID of the running pack service. `PackService.java` and the game exit notice share
`ExitWatch.exitInfo` to find the first exit for that PID and process name since the recorded run. Older jobs
without a PID keep their worker counts. `PrepareText.java` points an interrupted build at the log for its cause.
The service drains the tool log before the final job save and scans each chunk once. A JVM replay with two pack
processes selected the interrupted job’s native crash. A 2,304,000-byte backlog retained the final shader summary.

### Round 30, an upsample pass reads the level its sampler pins (2026-11-19, GitHub issue #170)

Breath of the Wild's Sheikah glow (the pedestal in the Shrine of Resurrection) came out low-resolution and blocky on the Thor. `view_of` gave every mip-chain pass a view of the levels below its attachment, which assumes the pass downsamples; an upsample pass renders level n and reads level n + 1 through a sampler pinned to it, and Vulkan clamped that read to level n - 1. The rule of nxnative's `fb_pinned_level` (its pull request 1073, MIT; MacNativeGames took it for Tears of the Kingdom) on the Android replay: a sampler that pins one level samples that level alone, any other keeps the levels below. A general fix, to go upstream. Runtime only: the shader chain does not move. Reference: [Upsample pass reading the level above the one it renders (Android)](../docs/reference/rendering.md#upsample-pass-reading-the-level-above-the-one-it-renders-android).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tex.c` | 3 | `fb_samp_pin` (the level a sampler pins), `fb_view_levels` (the pinned level alone, else the levels below), `fb_pin_of` and `t_view_sid` (the draw's sampler, `DM_VK_FB_PIN`); `view_of`'s cut through `fb_view_levels`; `vka_tex_id_view_samp_rec` | `PEANUTS(upstream-candidate)` (begin/end spans) |
| `dm/gfx/vk_android/vka_draw.c` | 1 | a sampled texture binding's view asked with its sampler ID (`vka_tex_id_view_samp_rec`), a storage image's without | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka.h` | 1 | the declaration | `PEANUTS(upstream-candidate)` |
| `docs/env_switches.tsv` | 1 row | `DM_VK_FB_PIN` (diagnostic, live) | `[PEANUTS]` |
| `docs/reference/rendering.md`, `dm/games/01007EF00011E000/README.md` | 1 each | the entry and the game's line | `PEANUTS(upstream-candidate)` |
| `docs/agents/symptoms.md` | 1 | regenerated (`docs_symptoms.py`, allow-listed) | `(PEANUTS, Android)` in the symptom |
| `dm/tools/tests/test_vka_fb_pinned_level.py` (new) | whole file | runs `fb_samp_pin` and `fb_view_levels` from the production file: upsample, DKB's downsample and environment cube, every small view | `PEANUTS(upstream-candidate)` in its docstring |

### Round 27, one progress bar for Peanuts' screens: the cover's strip (2026-11-19)

The Prepare card showed upstream's bar (`Ui.progress`: the platform's thin horizontal bar, scaled 1.6x), the building cover a 6 dp rounded strip of its own.
`dev/peanuts/ui/Strip.java` is that strip (banana deep on its track, 6 dp, rounded ends); the cover, the build card, the second screen's build card, the build
log's and the GPU driver page's bars (which took `PUi.progress`) and the Prepare card use it, so the progress bars of Peanuts' screens look the same.
`PUi` stays a verbatim copy of `Ui`; upstream's own screens (the app update, the game's shader prewarm) keep `Ui.progress`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/ondevice/java/dev/nxnative/android/Ondevice.java` | 1 | The Prepare card's progress bar is `dev.peanuts.ui.Strip.card`, the building cover's 6 dp rounded strip, in place of `Ui.progress` | `PEANUTS` |

### Round 58, the build queue (2026-11-22, issue #348)

A build asked while another runs waits its turn instead of being refused: `dev.peanuts.build.BuildQueue` keeps the games in order in the app's own storage
(`files/build-queue.tsv`), and `BuildService` (now sticky) builds one after the other, also after Android ended the app's process. A game that fails or is
stopped is marked and the next one starts. Before each game the queue waits while upstream's `PackPolicy` says so (heat, battery; read by reflection, with the packer's
remembered Go on anyway, #93), while a game of the app runs and while a build with mods runs; a `.nup` that does not fit the free space, or less
than 0.5 GB where the pack is made, stops that game before anything is written. The library shows the queue (the covers' "Queued, 3 of 5", the Building
filter's Up next card, Remove, Stop all, Resume after a pause, Dismiss on a stopped card), the notification the place ("2 of 5"), Cancel all, and one alert
at the queue's end. Build all… queues every game that needs a build (Build needed, stopped, or built by an earlier version of the app). `Prepare` waits while
the packer still runs another job, and takes the packer's messages only of its own job. Upstream's own Prepare goes into the queue while it runs:

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/ondevice/java/dev/nxnative/android/Ondevice.java` | 1 | `prepare()` asks `dev.peanuts.ui.Library.queuePrepare` first: while the library builds or its queue waits, the Prepare goes into the build queue | `PEANUTS` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/` (`build/BuildQueue.java` new; `build/BuildService`, `BuildPipeline`, `Prepare`,
`Upstream`; `ui/Library`, `ui/GameSheet`, `ui/CtlPort`, `ui/BottomScreen`, `ui/BottomPanel`; `ctl/Ctl`, `ctl/Request`, `ctl/Status`; `settings/ModsSection`), `android/app/src/jvmtest/java/dev/peanuts/build/BuildQueueJvmTest.java`
(new), `peanuts/tests/test_build_queue.py` (new), `peanuts/docs/FAQ.md`, `peanuts/docs/CONTROL.md`.

Tests: `peanuts/tests/test_build_queue.py` (the JVM test: order, the file, a cut-off run, a failure that does not stop the queue, removing, Cancel all, the same
game twice, the batch's places, a pause, a damaged file; and the wiring). Upstream candidate: no (Banana Native has no build service of its own).

### Round 63, the build queue's watchdog: the review of #555 (2026-11-24, issue #348)

A game that crashes, hangs or fills the storage never holds the queue's next one (`dev.peanuts.build.BuildWatch`). A packer job that hangs (no change and no
CPU time used by the `:pack` processes for 30 minutes, or no change for 3 hours) has its processes ended and is kept as paused, and so is a job whose packer
ended and did not come back, or stalled: a packer Android starts later runs nothing behind the next game's back. The job says why with two pause reasons of
the watchdog's, `hung` and `ended`; upstream's `Job.reasonText` gets their words, so its panel and notification do not show the bare reason:

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/ondevice/java/dev/nxnative/android/Job.java` | 1 | `reasonText`: `"hung"` and `"ended"` | trailing `// PEANUTS: ...` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/build/` (`BuildWatch`, `Prepare`, `BuildService`), `ui/Library`,
`android/app/src/jvmtest/java/dev/peanuts/build/BuildWatchJvmTest.java`, `peanuts/tests/test_build_queue.py`.

Tests: `peanuts/tests/test_build_queue.py` (`BuildWatchJvmTest`: the watch over time, CPU time, a packer bound again, the order of a stop, `/proc` read from a
copy, the import's watch, a tombstone's crashed thread). Upstream candidate: no.

### Round 29, compressed game files: .nsz and .xcz (2026-11-19, issue #149)

The importer builds a game from NSP and XCI files compressed with nsz: an `.ncz` entry is an NCA stored as zstd with the keys and counters of its
encrypted ranges, and `dm/peanuts/import/nx_ncz.c` gives the NCA reader its original bytes through a store below it (`nx_nca_open_store`), so the `.nup` is
the uncompressed files' byte for byte. A block NCZ is read in place, a solid one unpacked once into a temporary file beside the `.nup`; each is checked
against its name and its CNMT record before the writer starts. Stop reaches the importer (`nximport_cancel`, `Native.cancel`), also for a plain NSP. The
app lists the files and counts their real size and the temporary space (`dev.peanuts.build.Compressed`, `LibraryScanner`, `GameSheet`, `BuildService`);
the desktop builder takes them (`peanuts_build.py`, `nximport_cli check`). zstd is the vendored decoder (`dm/third_party/zstd`, unchanged), compiled into
`libnximport` from the importer's own CMakeLists. The run-time reader (`peanuts_nsp.c`) still refuses compressed dumps. Docs: `dm/peanuts/import/HOOKS.md`
"Compressed dumps", `peanuts/docs/FAQ.md` "Can I build from NSZ or XCZ files?", `peanuts/docs/BUILDER.md` "Compressed files".

| File | Hunks | Change | Marker |
|---|---|---|---|
| `README.md` | 1 | "your own game dump" names NSZ and XCZ | `PEANUTS` (an HTML comment at the line's end) |
| `.github/workflows/peanuts.yml` | 1 | a step that builds the importer and runs its ctest (`nsp_test`, `font_test`, `ncz_test`, ...), which no workflow ran before | `PEANUTS` (the comment above the step) |

Peanuts' own files, no marker: `dm/peanuts/import/` (`nx_ncz.c` new; `nx_nca.c`, `nx_internal.h`, `nximport.c`, `nximport.h`, `nximport_cli.c`,
`nximport_jni.c`, `CMakeLists.txt`, `HOOKS.md`; `tests/ncz_test.c`, `tests/ncz_fixture.h` new, `tests/nsp_fixture.h`: NCAs named by their SHA-256 and the CNMT's
real hashes and sizes), `android/app/src/main/java/dev/peanuts/` (`build/Compressed.java` new; `BuildService`, `BuildListener`, `Importer`, `SpaceEstimate`,
`BuildLogBundle`, `Reimport`, `importer/Native`, `ui/LibraryScanner`, `ui/GameSheet`, `ui/Library`, `ui/LibrarySettings`), `peanuts/` (`scripts/peanuts_build.py`,
`docs/FAQ.md`, `docs/BUILDER.md`, `docs/README.github.md`, `tests/test_compressed.py` new, `tests/test_peanuts_build.py`, `tests/test_reimport.py`).

Tests: `ncz_test` (ctest; also under ASan, UBSan and TSan), `nsp_test`, `font_test`, `peanuts/tests/test_compressed.py`, `test_peanuts_build.py`,
`test_reimport.py`. Upstream candidate: no (Banana Native takes dump folders and `.nup` files only).

### Game owned by default for a profile (2026-11-20, GitHub issue #153)

`fps_owned_default 1` in a game's profile starts it Game owned until the player picks a frame rate, while the limits from `fps_limit` and `fps_limit_max` stay offered. Kirby and the Forgotten Land uses it: its elapsed-time plan collapsed to 4 fps in the overworld on a Snapdragon 8+ Gen 1, where the game's own pacing held 30.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 1 | the profile's column 38 (`fps_owned_default`) | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Profile.java` | 2 | `ownedByDefault` and its column | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 1 | `paceCap`: the default limit (since 0.1.8's release: 60 fps, see below) before the profile's limit | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 1 | the Default row names the default limit ("Default (60 fps)") | `PEANUTS` |
| `dm/games/README.md`, `dm/tools/docs_patches.py` | 1 each | the key's row and its documentation entry | `PEANUTS` |

Since 0.1.8's release (the owner's call, 2026-11-24) these games, and those with opt-in present pacing (`fps_limit_present` with no `fps_limit`), start at 60 fps when
the player picked no cap (30 when the game's caps have no 60; `FrameRateCaps.ownedBefore`, `defaultLimit`); Game owned stays a choice and a saved pick, Game owned
too, stays. The start passes that limit (`DM_FPS_LIMIT`, `GameActivity.settingsEnv`, which upstream passed for a chosen cap only). Animal Crossing: New Horizons' 60
starts its 60 fps variant; a build without it starts Game owned with a log line and no toast when the 60 was only the default. The stats page's pick that waits
for the next start opens its pop-up again with the note, and the game's log says what was picked and whether it was saved (`GameActivity.noteCapPick`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/FrameRateCaps.java` | 2 | `ownedBefore`, `defaultLimit`; `savedIn` | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 4 | `DM_FPS_LIMIT` for the default limit; the variant's quiet note (`quietNotes`); `noteCapPick` | `PEANUTS` |

### Pokémon Legends: Z-A, update 2.0.2

The Trinity reader in `dm/gfx/tools/shader_split.py` narrows a recognized build to packs of the resource types in its shader map and uses the existing table comparison and full-scan fallback. The profile’s frame timing plan redirects the period table for the verified main build. Measurements are in the [game note](../dm/games/0100F43008C44000/README.md#peanuts-native-on-android).
| `dm/games/0100B8E016F76000/game.tsv`, `dm/games/0100B8E016F76000/README.md` | 2, 1 | NieR:Automata (Asian release) on Android: `depth_mode zero` as the global profile; frame limits 30 to 60 measured on an AYN Thor; the note's Android section | `PEANUTS` |
| `dm/games/0100B8E016F76000/vk_prewarm.bin` | new | its Turnip prewarm seed (225 keys) | allow-listed in `peanuts/upstream-unmarked.txt` |
| `README.md`, `peanuts/docs/README.github.md` | 1 + 1 each | the game's table row and its paragraph under Upcoming in 0.1.6 | inside the files' `PEANUTS` sections |
| `dm/games/01002B00111A2000/game.tsv`, `dm/games/01002B00111A2000/README.md` | 1, 1 | Hyrule Warriors: Age of Calamity on Android: frame limits Game owned, 30 and 60 (the frame step's targets), measured on an AYN Thor; the note's Android section | `PEANUTS` |
| `dm/games/01002B00111A2000/vk_prewarm.bin` | new | its Turnip prewarm seed (242 keys) | allow-listed in `peanuts/upstream-unmarked.txt` |

### First launch: shader parts for the game's depth mode, retyped compute in the prewarm list (2026-11-21)

A first start prepared every program's shader parts for near = -w, the default before a run's stamp says otherwise; a game in near = 0 threw them all away at its first program and compiled them again while it played (Hyrule Warriors: Age of Calamity: 3,441 programs prepared in 77 s for nothing). 18 of the 24 seeds are near = 0. The depth mode now comes from the profile's seed (its graphics keys' `gl_depth`), `DM_VK_PSO_PREP_DEPTH0=0/1` overriding. A compute program bound to integer images runs as a retyped variant (`umask`, `smask`), built on the frame path and never written to the prewarm list, so no seed made it ahead (Age of Calamity: ~10 s of frozen frames at its first battle); it is now a compute record with `klen` 16 holding the two masks, which the prewarm builds. An older host skips such a record (`vka_pw_rec_ok`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_pso.c` | 4 | `prep_depth_seed` and its use in `pcl_open`; `cs_build` notes a retyped variant with its masks; the prewarm passes them to `cs_obtain` | `PEANUTS` |
| `dm/gfx/vk_android/vka_pwlist.h` | 1 | a compute record is `klen` 0 or 16 | `PEANUTS` |
| `dm/host/tests/t_android_pwlist.c` | 1 | the 16-byte compute record accepted, 8 refused | `PEANUTS` |
| `dm/games/01002B00111A2000/vk_prewarm.bin` | seed | 242 -> 267 keys: 13 retyped compute records from a Turnip run | allow-listed in `peanuts/upstream-unmarked.txt` |

### Trails in the Sky 1st Chapter 1.0.7

The [profile](../dm/games/01002C9022770000/README.md), game index row and default Android build selection are marked `PEANUTS`; the five generated metadata tables are listed in `upstream-unmarked.txt`. `draw_body` in `dm/gfx/vk_android/vka_draw.c` recognizes the first chapter's pixel key at the existing Turnip D16 shadow pass split.

The release list (`peanuts/release-titles.txt`) and the README catalog row (`peanuts/games.tsv`) add the game for 0.1.7. `game.tsv` offers experimental display pacing (`fps_limit_present 1`, `PEANUTS`); `vk_prewarm.bin` is its Turnip prewarm seed, allow-listed in `peanuts/upstream-unmarked.txt`.

### Yoshi's Crafted World fixes 1/9: integer buffer-texture classes before a draw's images (2026-11-22, GitHub PR #140, 999sian)

A draw prepared its buffer textures (`make_images`) before it knew which of them the shader reads as integer textures (`tex_masks`), and bound them after. A buffer texture a compute pass had just written could then be prepared under one dimension key and bound under another, which bound an outdated CPU copy instead of the GPU-written rows: Yoshi's Crafted World's Rail-Yard Run hung on a OnePlus Pad 2 (Adreno 750, Turnip T30) and reached its results screen with the fix.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c` | 2 | `draw_body`: the pipeline key and `tex_masks` before `make_images` | `PEANUTS` |

### Yoshi's Crafted World fixes 2/9: image retirement covers the recording submission (2026-11-22, GitHub PR #140, 999sian)

An image whose last reference went during a submission's texture prepare (a queued region copy, an upload) was destroyed after the fence of its last draw, which could be older than the command buffer being recorded. The replay now keeps the highest fence whose recording has begun (`g_recorded_fence`, set at `vka_tex_prepare` from the worker's reserved fence or, inline, the next fence) and retires images no earlier than it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 2 | `vka_rp_sub_begin(reserved)`, `vka_tex_prepare(cb, fence)` | `PEANUTS` |
| `dm/gfx/vk_android/vka_exec.c` | 2 | the submission's fence passed to the texture prepare | `PEANUTS` |
| `dm/gfx/vk_android/vka_worker.c` | 3 | the reserved fence (0 inline) passed to `vka_rp_sub_begin` | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c` | 5 | `g_recorded_fence`; `unref_locked` and `vka_lrz_touch` retire through `vto_retire_fence` | `PEANUTS` |
| `dm/gfx/vk_android/vka_texown.h` | 1 | `vto_retire_fence` | `PEANUTS` |
| `dm/host/tests/t_android_imglife.c` | 5 | the recorded fence in the model; `upload_then_release` for the worker and inline cases | `PEANUTS` |
| `dm/host/tests/Makefile` | 1 | `t_android_imglife` depends on `vka_texown.h` and `nvn_hmap.h` | `PEANUTS` |

### Yoshi's Crafted World fixes 3/9: bounded index and draw ranges (2026-11-22, GitHub PR #140, 999sian)

Index buffers are bound with their real byte range where the device has `maintenance5` (core in Vulkan 1.4, else `VK_KHR_maintenance5`; the instance now asks for 1.4 where the loader has it): `vkCmdBindIndexBuffer2KHR` through the encoder, the legacy bind elsewhere. A direct draw needs its whole index range placed; an indirect one binds every whole mapped index. Indirect-count multi-draws of quads and line loops, which are expanded on the CPU per record, no longer take the native multi-draw path. Expanded index counts are checked before any allocation, a zero-size vertex binding reads zeros, vertex-state ranges are checked without overflow, and the instanced-run fast path checks the memory generation, the device limits and zero-stride streams. The transient blocks carry index and vertex buffer usage.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 2 | `vkCmdBindIndexBuffer2KHR` in the device functions; `vka_mdi_gpu(indexed, prim, n, stride)` | `PEANUTS` |
| `dm/gfx/vk_android/vka_dev.c` | 6 | instance API 1.4 where available; `maintenance5` (core or extension) enabled and `vkCmdBindIndexBuffer2` resolved; index and vertex usage on transient blocks | `PEANUTS` |
| `dm/gfx/vk_android/vka_draw.c` | 24 | `ib_bind` with a size; bounded direct and indirect index ranges; expanded-draw guard; `vka_mdi_gpu` refuses expanded topologies; `ub_hazard` ranges; `vin_bind` size 0; instanced-run guards | `PEANUTS` |
| `dm/gfx/vk_android/vka_draw_range.h` | new | `vkdi_index_span`, `vkdi_arg_span`, `vkdi_expanded_count` | `PEANUTS` |
| `dm/gfx/vk_android/vka_enc.c` | 5 | `vkCmdBindIndexBuffer2KHR` recorded and replayed | `PEANUTS` |
| `dm/gfx/vk_android/vka_exec.c` | 1 | `mdi_rest` passes the primitive | `PEANUTS` |
| `dm/host/tests/t_android_draw_range.c` | new | the range arithmetic | `PEANUTS` |
| `dm/host/tests/Makefile` | 2 | `t_android_draw_range` built and run | `PEANUTS` |

### Yoshi's Crafted World fixes 4/9: a direct sampler chosen by the view's format (2026-11-22, GitHub PR #140, 999sian)

A direct combined descriptor pairs the guest's sampler with one image view. Where that view's format has no `FILTER_LINEAR` (or `FILTER_MINMAX` for a min/max reduction), linear filtering is invalid, so that pairing gets a nearest-only variant of the guest sampler (same wrap, LOD range, bias and border); every other pairing keeps the guest's filters. The format is the one the view was really made in, after class retypes and format-list fallback (`image_view`'s `actual`, kept in the view memo). The guest sampler cache was capped by the bindless sampler table's size, which is 0 before that table is made or where it is not made; it is now capped by `maxSamplerAllocationCount`. The Vulkan self-test samples its checkerboard linearly and checks an edge texel.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 2 | `vka_tbuf_image_view`, `vka_tex_id_view_rec`, `vka_tex_id_view_samp_rec` report the view format; `vka_samp_id_rec(id, view_fmt)` replaces `vka_samp_id` | `PEANUTS` |
| `dm/gfx/vk_android/vka_draw.c` | 7 | `stage_writes` passes the view's format to the sampler; a placeholder view takes the default sampler | `PEANUTS` |
| `dm/gfx/vk_android/vka_tbuf.c` | 1 | the row image's view format | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c` | 16 | `image_view` with `strict` and `actual`; the view memo keeps the format; `vka_samp_id_rec` with per-ID filtered and nearest variants; `sampler_of` capped by `maxSamplerAllocationCount` | `PEANUTS` |
| `dm/gfx/vk_android/vka_sampfilter.h` | new | `vksf_required`, `vksf_nearest` | `PEANUTS` |
| `dm/gfx/vk_android/vka_selftest.c` | 5 | linear checkerboard sampler, a direct sampler before any submission, the edge texel read back | `PEANUTS` |
| `dm/host/tests/t_android_sampfilter.c` | new | the filter requirements | `PEANUTS` |
| `dm/host/tests/Makefile` | 2 | `t_android_sampfilter` built and run | `PEANUTS` |

### Yoshi's Crafted World fixes 5/9: streamed mips mirrored into guest storage (2026-11-22, GitHub PR #140, 999sian)

Unreal grows a streamed texture by copying its resident levels into a new texture on the GPU, then writing the finer levels from the CPU. The first copy made the whole destination GPU-owned, so the CPU's later writes were dropped (Yoshi's Crafted World 1.0.1: 53 block-compressed images with mip 0 all zero). A plain whole-level copy between compatible, CPU-backed 2D textures now also copies that level in guest storage (`nvn_tex_mirror_t2t`) and the destination keeps following CPU writes; any other GPU write keeps the old ownership rule. The Vulkan self-test reads back a copied level and a later unflushed CPU fill of the finer one.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 1 | `vka_tex_mirror_mip` | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_exec.c` | 1 | `copy_t2t` mirrors a plain image copy | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_tex.c` | 2 | `mirror_mip_storage`, `vka_tex_mirror_mip`; the region-write queue declared before them | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_selftest.c` | 2 | `streamed_mip_test` | `PEANUTS(upstream-candidate)` |

### Yoshi's Crafted World fixes 9/9: the game on Android, its profile and notes (2026-11-22, GitHub PR #140, 999sian)

Yoshi's Crafted World (update 1.0.1) is listed for 0.1.7 with 999sian as its contributor. Its profile offers display-paced caps measured on an AYN Thor, and its note has the OnePlus Pad 2 rendering notes from the pull request and an Android section for the Thor. The prewarm seed `vk_prewarm.bin` (548 keys) is ignored by git and not part of this change.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01006000040C2000/game.tsv` | 1 | `fps_limit_present 1`, `fps_modes 20,30,45,60` | `PEANUTS` |
| `dm/games/01006000040C2000/README.md` | 2 | the Android rendering notes under Rendering; the Android section | `PEANUTS` (HTML comments) |
| `README.md` | 2 | the game's table row and the 0.1.7 count | inside the file's `PEANUTS` section |
| `docs/agents/game-patches.md` | 1 | the `fps_modes 20,30,45,60` row | allow-listed in `peanuts/upstream-unmarked.txt` (generated) |

Peanuts' own files, no marker: `peanuts/games.tsv`, `peanuts/release-titles.txt`, `peanuts/games.json`, `peanuts/docs/README.github.md`.

### account::GetUserId takes any handle (2026-11-21, GitHub issue #239)

nxnative 84e63860 ported. The host aborted with `FATAL account::GetUserId: the handle was not issued by the host (0x2)` when a handle's third word was not the marker its own open calls write; the SDK's accessor copies the first 16 bytes and never reads that word. EA SPORTS FC 27 passes a handle it built for a second controller's player.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_account.c` | 2 | the marker check removed from `GetUserId`; a comment on `HANDLE_MAGIC` | `PEANUTS begin(upstream-candidate)` |
| `dm/host/tests/Makefile` | 2 | `t_account` built and run | `PEANUTS(upstream-candidate)`, `PEANUTS begin(upstream-candidate)` |
| `dm/host/tests/t_account.c` | new | nxnative's test as it is | allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/reference/services.md`, `dm/games/0100C49025D3E000/README.md` | 1 each | the reference entry and the game note's line | `PEANUTS begin(upstream-candidate)`, `PEANUTS(upstream-candidate)` |

### Tetris Effect: Connected 2.0.2.2

The release list (`peanuts/release-titles.txt`) and the README catalog row (`peanuts/games.tsv`) add the game for 0.1.7; the game note says its Thor results are the contributor's report (pull request #330).

### Round 52, two threads of one core in a font engine (2026-11-21, Tomodachi Life: Living the Dream's boot crash)

Tomodachi Life: Living the Dream 1.0.4 crashed about 3 s into a boot in the SDK's font engine (`FSS_get_advance`, `map_char`; reads at 0x20 to 0x28), in 3 of 8 boots with one save on the AYN Thor (8 of 15 in an earlier series) and 1 of 3 in PR #86; with the fix in none of 24 (16 on Turnip, 8 on Qualcomm's driver). NintendoWare Font, linked into the game, keeps one `nn::fontll::ScalableFontEngine` per core and picks it by the caller's core number; the engine takes no lock. The job worker `AppJobThreadPool0` (priority 44) and the `Scene Prepare Thread` (50) are both pinned to core 0: on Horizon they never run at once, on the host they did, and one thread's `SetFont` (`FSS_set_font` clears the state's font pointers before it sets them again) ran while the other was reading them. The host now gives each engine the exclusion a Horizon core gives it: a call never runs beside another, and between two threads pinned to the same core the engine stays with the one that used it last until that one blocks (its next SVC, a native HLE wait, its exit), unless the other has the higher priority, which takes it between two calls.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_fontll.c` (new) | whole file | the engine table, `font_enter` / `font_leave`, the release of a blocking thread's engines, and the take-overs of every engine member that works on its font state | `PEANUTS begin`/`end` around the whole file |
| `dm/host/hle_thread.c` | 4 | `dm_core_excl_held`, `dm_core_excl_release` and `dm_thread_id_self`; the release at `thr_svc_enter` and at a native wait's entry (`dm_thread_native_wait`); `dm_thread_core_excl_wait` (same core, owner runnable, same or higher priority) and `dm_thread_describe` for the log | `PEANUTS` (begin/end spans and line comments) |
| `dm/host/hle.h` | 1 | the declarations | `PEANUTS begin`/`end` |
| `dm/host/hle_sdk16.c` | 3 | `Initialize` and `LoadFont` take-overs enter and leave the engine through hle_fontll.c's pointers (NULL in a test of hle_sdk16.c alone) | `PEANUTS` |
| `dm/host/tests/Makefile` | 1 | `peanuts-fontll` (part of `peanuts-host`) | inside the `PEANUTS begin`/`end` block |
| `docs/reference/threads.md` | 1 | the entry "Two threads of one core in a font engine" | `PEANUTS` (HTML comments) |
| `dm/games/010051F0207B2000/README.md` | 2 | the PR #86 crash resolved; "The boot crash in the font engine" and "Found on this game" | `PEANUTS` |
| `docs/agents/symptoms.md` | 1 | regenerated (`docs_symptoms.py`, allow-listed) | none |
| `dm/host/tests/t_peanuts_fontll.c` (new) | whole file | real guest threads on a fake engine: the race straight into it, then through the take-overs; who waits for whom by core and priority; a native wait and an exit; Finalize | `PEANUTS` in its header |
| `peanuts/games.tsv`, `peanuts/games.json`, `README.md`, `peanuts/docs/README.github.md` | 1 row each | Tomodachi Life's Contributor cell: davdxpx beside intermission88 (`games_catalog.py`, no `--refresh`) | `games.tsv` and `games.json` are Peanuts'; the README tables are inside their `PEANUTS` sections |

Tests: `make GAME=<id> peanuts-fontll` (Linux; with gcc, `CLANG=gcc`): 11 checks pass. A build with exclusion per call only fails 3 of them (the higher-priority thread measured 779 sequences with the other's font; an owner that does not block, and one that exits, were not waited for). Upstream candidate: yes (the Mac host runs a core's threads side by side too).

### Level-5 VFS3 shader objects (2026-11-22, GitHub PR #230, tapionallanaire)

`shader_split.py` reads Level-5's VFS3 archives (version 16, generation 1: Ni no Kuni II's `data/preload_zstd.vfs`), which index names and zstd block lists by file ID and store compressed members as blocks rather than whole frames. `vfs3_members` rebuilds each shader member's frame (with the archive's dictionary where it names one) and checks every range and size; each member's stage must match its extension. On Ni no Kuni II 1.0.0 the split reads 902 distinct shader keys; the game has no profile. `shader_split.py` is not a shader-cache input (`dmsh_chain.py` `FILES`), so no library version moves.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 2 | `VFS3`, `VFS3_STAGES`, `vfs3_members`, and the `scan_file_in` branch for a file starting with the VFS3 header | `PEANUTS` |
| `docs/reference/shaders.md` | 1 | Level-5 VFS3 shader objects | `PEANUTS(upstream-candidate)` |
| `docs/agents/symptoms.md` | 1 | the reference entry's symptom line (`docs_symptoms.py`, allow-listed) | none |
| `dm/tools/tests/test_vfs3.py` (new) | whole file | a synthetic archive: a compressed member, and a member crossing the payload boundary | `PEANUTS` in its header |

### Linux shader tools (2026-11-21)

The packer's shader tools now run on Linux: `dm/gfx/tools/tool_lock.py` guards the macOS-only `xcrun` Metal queries behind `sys.platform == 'darwin'` (Linux has no Metal toolchain), and `dm/gfx/tools/vk_android_build.py` starts the translator through `tool_lock.xlate_command` (on Linux, dotnet runs the portable `dmsh_xlate.dll`; the apphost in the repository is a Mach-O). The shader chain procedure of `peanuts/docs/UPSTREAM.md` §3.3 was run for the `vk_android_build.py` edit. The lock and the chain headers are left to the maintainer, who regenerates them during integration (CONTRIBUTING.md).

1. `tool_lock.py --update-lock` on Linux drops only the two `metal_*` rows; the translator dlls, `xlate_source` and `spirv-cross` (the in-repo Linux build in `spirv_cross_bin/`) are unchanged. The committed lock is the upstream one (with the metal rows), so the tools digest is the same on Linux and macOS.
2. With the upstream lock, the tools digest is `cc4a8ae11c32`; the new `vk_android_same.tsv` row resolves it to `e084efc69b46`, the version upstream's tree expects and the phones carry, so no library version moves.
3. `DMSH_VK_ABI` `3d4e8bb1e1e8` unchanged: the moved chain is a translate pass, not an outage (no full rebuild of installed devices).
4. Byte-compare: a full Mario Kart 8 Deluxe build on Linux (all 29,785 `shader_map.tsv` keys, the 134 the package lacks left out, `DMSH_VK_REQUIRE_ALL=0`, 29,651 shaders) is byte-identical to the same full build with upstream's own tools on the Mac: both files 204,778,511 bytes, SHA-256 `7f1bc569e684efab467d000acb6bee68e89d00cf8ebd30a8644081e25869e336`. The Mac build ran in a worktree at upstream `main` `606320f` with the committed Mach-O apphost; the Linux build ran in this tree with dotnet starting the portable `dmsh_xlate.dll`. Row appended to `dm/gfx/tools/vk_android_same.tsv` (`cc4a8ae11c32 → e084efc69b46`).
5. `vk_android_build.py --check` of the rebuilt library: every module decompresses and passes spirv-val --target-env vulkan1.3.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/tool_lock.py` | 1 | the Darwin-only xcrun guard behind `sys.platform == 'darwin'` | `PEANUTS(upstream-candidate)` |
| `dm/gfx/tools/vk_android_build.py` | 1 | `translate()` starts the translator through `tool_lock.xlate_command` | allow-listed in `peanuts/upstream-unmarked.txt` (feeds `DMSH_VK_CHAIN`); upstream candidate: yes, with `tool_lock.py`'s hunk |
| `dm/gfx/tools/vk_android_same.tsv` | 1 | the row `cc4a8ae11c32 → e084efc69b46` with the build's evidence | allow-listed in `peanuts/upstream-unmarked.txt` (feeds `DMSH_VK_CHAIN` by its rows, takes no marker) |

The lock and the chain headers are not in this change: the maintainer regenerates them during integration (CONTRIBUTING.md).

### New Pokemon Snap: DRPF reader (2026-11-21)

The DRPF reader (`dm/gfx/tools/drp.py`) and its hook in `shader_split.py` read New Pokemon Snap's 1,034 `.drp` archives: each entry decrypted in one XorShift stream under the seed it carries, its Oodle payload decoded by the caller's decoder (the Mac host's or the ooz worker, `DM_OODLE_OOZ`) and checked against the seed, then scanned like a loose file (the shaders are GLSLC outputs in the SSBH shader databases of its `.nushdb` entries). The split reads 3,316 shaders from the dump (8 compute, 2 geometry, 1,743 pixel, 1,563 vertex) where main's 8 GLSLC outputs were all it found before. `shader_split.py` is not a shader-cache input (`dmsh_chain.py` `FILES`), so no library version moves. Provenance: the format and crypto are a port of kwsch/NewSnap's DRPF implementation (`NewSnap.Lib/DRPF/{DrpArchive,DrpFileHeader,DrpFileEntry}.cs` and `NewSnap.Lib/Encryption/XorShift.cs`, ISC licence, credited in drp.py's header), not original Peanuts work, so an upstream PR carries NewSnap's ISC notice; the GPL-3.0-licensed finalpantasy/new-pokemon-snap-recomp census, which describes the same layout, was read for understanding and nothing was copied from it. Test: `peanuts/tests/test_drp.py` (the reader's round trip and the split's DRPF branch, no game data).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/drp.py` (new) | whole file | the DRPF reader: header and chunk crypto (ported from kwsch/NewSnap, ISC), the entry table, the Oodle payload hand-off | `PEANUTS(upstream-candidate)` in the docstring |
| `dm/gfx/tools/shader_split.py` | 3 | the header note, the `DRP` magic constant, and the `scan_file_in` branch that decrypts each entry and scans it | `PEANUTS(upstream-candidate)` on each hunk |

### Level-5 NNDXDHSC shader objects (2026-11-22, GitHub PR #243, tapionallanaire)

`shader_split.py` `nndx_shader` reads Level-5's `NNDXDHSC` version 1 objects (Inazuma Eleven: Victory Road's base CPK members under `data/nx/shader/`), one stage each: the stage tag at `+0x0c` (vertex 1, pixel 2, geometry 3, compute 6), the code and control ranges at `+0x48` / `+0x50`, both checked, and a graphics stage checked against its SPH header. `scan_blob` takes a blob by this magic, not by extension, and the records (`#NNDX`) take the single-stage pairing path. The game has no profile. `shader_split.py` is not a shader-cache input, so no library version moves.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 3 | `nndx_shader`, its `scan_blob` branch, and `#NNDX` in `SINGLE_STAGE` | `PEANUTS(upstream-candidate)`, `PEANUTS` |
| `docs/reference/shaders.md` | 1 | Level-5 NNDXDHSC shader objects | `PEANUTS(upstream-candidate)` |
| `docs/agents/symptoms.md` | 1 | the reference entry's symptom line (`docs_symptoms.py`, allow-listed) | none |
| `dm/tools/tests/test_split_nndx.py` (new) | whole file | the four stages from the header, and refused ranges and stage disagreements | `PEANUTS` in its header |

### New Pokemon Snap: NVN pool-builder getters (2026-11-21)

The game reads the pool builder's device, memory, size and flags back through four getters the host did not answer; the calls returned zero and the game's resource pipeline read a null pool. The getters return the builder's fields. A general fix: any NVN title that reads a builder back needs them.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` | 1 | the four `nvnMemoryPoolBuilderGet*` getters | `PEANUTS(upstream-candidate)` |

### New Pokemon Snap (2026-11-21)

The profile (SDK 10, NVN + Wwise, Bandai Namco nu/nv) and its generated shader tables (3,316 shaders, 4,689 variation pairs). The memory layout is the game's own: it maps its memory into the alias region and asks the SDK's region allocator for a 160-192 MB window at a park run and at the return to the lab, unchecked, so the profile gives it 8 GB of alias in an 8.625 GB block. The tables are the split's output; a marker comment would change the profile's shader inputs digest.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100F4300BF2C000/` (new) | whole profile | `game.tsv`, `README.md` and the generated tables | `PEANUTS` in `game.tsv` and the note; tables allow-listed |
| `dm/games/README.md` | 1 | the games-table row | inline `<!-- PEANUTS: Peanuts-only profile -->` |

### New Pokemon Snap v0

The release list (`peanuts/release-titles.txt`) and the README catalog row (`peanuts/games.tsv`) add the game for 0.1.7; the game note says its Thor results are the contributor's report (pull request #308).

### Round 51, the steady clock runs through sleep and restarts (2026-11-21, GitHub issue #329)

Tomodachi Life: Living the Dream warned at most starts that the system time had changed, and its fountain, market and new foods stopped for days. The host's steady clock was the monotonic clock under one fixed source ID; on Android it stops in deep sleep and starts again at 0 at every boot, so the user clock context's offset grew by every hour the phone slept and `CalculateStandardUserSystemClockDifferenceByUser` reported the sleep as the user setting the clock; read from the two clocks one after the other, it could also come out a second off between two starts. The game then shifted every timestamp in its save by that change, and the time slept never counted. One reading of the host's real-time clock now gives the steady clock (in seconds, the new source ID `dmhost-steady-02`) and the user clock (the same reading plus `DM_TIME` / `DM_TIME_OFFSET`'s offset), as an RTC-based steady clock runs; the first eight comparisons of two steady clocks or a user change are logged. Measurements are in the [game note](../dm/games/010051F0207B2000/README.md#time-and-the-clock-check).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_time.c` | 12 | `STEADY_SOURCE`; `user_clock` reads `CLOCK_REALTIME` once and gives the steady seconds too (`DM_TIME` becomes an offset fixed at the first call); `host_now` (the user time, `DM_FIXED_TIME` first, and a steady time point of one reading); the steady clock, the user clock, the timespec forms, the context and the snapshot through it; `time_note` and its calls in `CalculateSpanBetween` and `CalculateStandardUserSystemClockDifferenceByUser`; comments | `PEANUTS` (begin/end spans and per-line) |
| `dm/host/tests/Makefile` | 1 | `peanuts-time` (part of `peanuts-host`) | `PEANUTS` |
| `docs/reference/services.md` | 2 | the entry "The steady clock runs through sleep and restarts", and the steady clock's line in "Steady clock, clock snapshots and user clocks" | `PEANUTS` (HTML comments) |
| `dm/games/010051F0207B2000/README.md` | 1 | "Time and the clock check" and "Found on this game" | `PEANUTS` (begin/end) |
| `docs/agents/symptoms.md` | 1 | regenerated (`docs_symptoms.py`, allow-listed) | none |
| `dm/host/tests/t_peanuts_time.c` (new) | whole file | sleep, restart, sleep during a run, a custom time, an old time point and clocks at other points within the second, on stand-in clocks, a child process per run | `PEANUTS` in its header |

Tests: `make GAME=<id> peanuts-time` (Linux; with gcc, `CLANG=gcc`): 26 checks pass; the same test against the old `hle_time.c` fails 12. Upstream candidate: yes (a Mac's `CLOCK_MONOTONIC` counts sleep but also starts again at a restart).

### Digimon Story Time Stranger 1.2.2

The release list (`peanuts/release-titles.txt`) and the README catalog row (`peanuts/games.tsv`) add the game for 0.1.7; the game note says its Thor results are the contributor's report (pull request #269).

### Round 40, Mali guidance: PanVK with placed memory maps (2026-11-21, GitHub issues #262 and #20)

On a Mali or Immortalis GPU the start-up notice said "Pick System (the phone's own driver)" when a PanVK build lacked placed memory maps, and
"the custom drivers the app can install are for Adreno GPUs only" on the system driver. Arm's own driver has neither `VK_KHR_map_memory2` nor
`VK_EXT_map_memory_placed` (#20), so System never helps there. On an Arm GPU (vendor ID 0x13B5, else the GPU's name) the notice now asks for a PanVK
build that has them, and says when the picked driver did not load (the check's `driver.custom` is empty: Android's driver ran under the picked
driver's name). The words are Peanuts' own (`dev.peanuts.ui.MaliDriver`); the driver page's Mali hint and Settings › GPU driver's sources follow.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `readinessDecide`: a missing placed map on an Arm GPU takes `MaliDriver.advice` before upstream's two sentences | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/DriverFetch.java` | 1 | faux123's PanVK releases in the shared driver list | trailing `// PEANUTS: ...` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/ui/` (`MaliDriver.java` new; `DriverMatch` takes any file named PanVK as a
Mali build; `DriverActivity`'s source sentence and Mali hint), `android/app/src/jvmtest/java/dev/peanuts/ui/DriverMatchJvmTest.java`,
`peanuts/tests/test_driver_page.py`, `peanuts/docs/FAQ.md`. Upstream candidate: the not-loaded case is general (an Adreno whose Turnip did not load
gets "Pick System" while System already ran), but upstream's custom drivers are Adreno ones, so the Mali words stay here.
### Round 41, Back keeps your place (2026-11-21)

Settings and a game's page came back at their top, a controller's focus on the first row, after Advanced, a size change, or the activity made again
(Android ended the launcher's process behind a sub-page such as the Readiness check, a fold, dark mode). `dev.peanuts.ui.PagePlace` keeps the scroll
position and the focused row across MainActivity's rebuilds; the upstream lines only call it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 5 | `onCreate` after the first `build()`: `PagePlace.restore(saved, ...)` off Home; `onSaveInstanceState`: `PagePlace.save(...)` off Home; `onConfigurationChanged`: `PagePlace.of(...)` before `build()` and `place.restore(...)` after it, off Home (upstream's own scroll keeping for a game's page stays); `openAdvanced`: `PagePlace.cover(...)` before `build()`; `closeAdvanced`: `PagePlace.uncover(...)` after it | `PEANUTS` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/ui/` (`PagePlace.java`, `PlacePick.java` new),
`android/app/src/jvmtest/java/dev/peanuts/ui/PagePlaceJvmTest.java` new, `peanuts/tests/test_page_place.py` new.

Tests: `peanuts/tests/test_page_place.py`. Upstream candidate: possibly (Banana Native rebuilds its pages the same way); the code would then live in
MainActivity.

### Round 43, the bottom screen's peanuts pop (2026-11-21)

Tapping the drifting peanuts on the Thor's bottom screen did nothing: the launcher's page there (`dev.peanuts.ui.BottomPanel`) draws upstream's
`BananaBackgroundView`, but nothing routed a tap to its `popAt`. The panel now tells a tap on its background itself (`BackgroundTap`) and pops the peanut;
the count goes through MainActivity's own counter, so Settings' line follows. All logic is in Peanuts' own files; the upstream line only hands the counter over.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | `onCreate`, after `bananas.setOnPop(...)`: `dev.peanuts.ui.BottomScreen.onPop(this, ...)` with the same count and Settings line as the top screen's pop | `PEANUTS` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/ui/` (`BackgroundTap.java` new, `BottomPanel.java`, `BottomScreen.java`),
`android/app/src/jvmtest/java/dev/peanuts/ui/BackgroundTapJvmTest.java` new, `peanuts/tests/test_bottom_screen_peanuts.py` new.

Tests: `peanuts/tests/test_bottom_screen_peanuts.py`. Upstream candidate: no (the second display is Peanuts').
### Round 44, Settings in ten sections (2026-11-21)

Settings was one long page of eight cards, its Library card holding folders, keys, haptics, both screens and Miis. Its rows now sit in ten sections,
Library, Console, Graphics, Controls, Screens, Users, App, Help, Developer and About, one section shown at a time: on a window 600 dp wide or more a sidebar of the sections at the left, each with its Peanuts icon and the
selected one on banana yellow; on a tablet (its smaller side 600 dp or more) the ten sections as tiles across the screen, a tile opening the section's
page and Back coming back to the tiles; on a narrow phone the section's page with a button that opens a drawer of the sections. Upstream still builds every row as
before, with its listeners, its fields and its `refreshSettings()`; one line at the end of `buildSettings()` hands the column to
`dev.peanuts.ui.SettingsPage.lay`, which moves each row, by its title, into its section's group (`dev.peanuts.ui.SettingsSections`). A row that table does not
know (one upstream adds) goes to the section of the heading it was built under, in a group "More". Each row's emoji tile shows a Peanuts icon instead.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 2 | `buildSettings()`, after `refreshSettings()`: `dev.peanuts.ui.SettingsPage.lay(this, content)`; `onBackPressed()`, after the release page's line: `if (dev.peanuts.ui.SettingsPage.onBack(this)) return;` (a tablet: Back from a section's page to the tiles of the sections) | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/PadFocus.java` | 1 | `watch()`: the focus frame goes on as `dev.peanuts.ui.FocusFrame.at(now, frame(...))`, which draws it where the view shows. A view draws its foreground in its scrolled coordinates and a one-line, centred text scrolls far, so on every button, Segmented tab and chip the frame was off screen: About's Check for updates showed no focus at all, a tab only Android's grey highlight | trailing `// PEANUTS: ...` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/ui/` (`SettingsSections.java`, `SettingsPage.java`, `Icons.java` new; `Motion.java`:
the drawer's window animation), `android/app/src/peanuts/res/` (`drawable/pi_*.xml` new: the icons, written by `peanuts/scripts/icons.py`;
`values/peanuts_icons.xml`, `anim/peanuts_drawer_in.xml`, `anim/peanuts_drawer_out.xml` new), `dev/peanuts/ctl/Ctl.java` (`nav to=settings section=`
picks a section; `screen.settings_section`), `FocusFrame.java` new (the controller's focus frame on a one-line button or tab; in the wide layout the D-pad
stays in the page going up and down, left goes to the selected section, right from the sidebar to where the focus was in the page or its first item), the player texts that name a moved row (`FontGate`, `Library`, `CtlPort`), `peanuts/docs/` (`FAQ.md`,
`CONTROL.md`), `android/app/src/jvmtest/java/dev/peanuts/ui/SettingsSectionsJvmTest.java` new, `peanuts/tests/test_settings_sections.py` new.

Tests: `peanuts/tests/test_settings_sections.py` (the table on the JVM; every row Settings builds has its place and the table names no other; the icons are in
the resources; the one hook), `test_ctl.py`. Upstream candidate: no (a new structure of upstream's page, drawn by Peanuts).

### Round 45, Peanuts cracked: a tapped peanut cracks open (2026-11-21)

Upstream's background pops a tapped banana in a burst of flecks. In Peanuts the background is the app's peanut, and About counts "Peanuts cracked": a tap
now cracks the peanut open, the seam running down it and the halves swinging apart about the foot as on the shader screen (`dev.peanuts.ui.PeanutArt`,
the drawing `PrepareCover` had), then it fades, calmly (900 ms). Only the drawing of those first 900 ms changes: the hit test, the count (upstream's
`Prefs.addBananaPopped`, which Peanuts cracked adds to), the time away and the growing back stay upstream's. A Banana build, and any build while the
system's animations are off, keeps the burst.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/BananaBackgroundView.java` | 1 | `drawBanana`'s first line: `dev.peanuts.ui.Crack.draw(...)` draws the pop while it cracks | `PEANUTS` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/ui/` (`Crack.java`, `CrackedPeanut.java`, `PeanutArt.java`, `Cracked.java`,
`CrackedCount.java`, `AboutPage.java`, `AboutData.java` new; `PrepareCover.java` draws through `PeanutArt`; `SettingsPage.java`, `BottomPanel.java`,
`BottomScreen.java`), `dev/peanuts/build/BuildService.java`, `dev/peanuts/GameReturn.java`, `dev/peanuts/mii/MiiActivity.java` (where points are
counted), `android/app/src/peanuts/res/raw/peanuts_games.json` new (written by `peanuts/scripts/games_catalog.py`, kept by `.github/workflows/catalog.yml`),
`android/app/src/jvmtest/java/dev/peanuts/ui/CrackedCountJvmTest.java` new, `peanuts/tests/test_peanuts_cracked.py` new, `peanuts/tests/test_issue_forms.py`. `.github/workflows/catalog.yml`: one marked line, the catalog's app copy staged with the rest.

Tests: `peanuts/tests/test_peanuts_cracked.py`, `test_issue_forms.py`. Upstream candidate: no (the peanut is Peanuts' own art).

### Round 46, Miis drawn from the firmware's parts, and an editor of their own (2026-11-21)

Upstream's Miis page was a list with steppers. The Miis are now drawn as the console draws them: `dev.peanuts.mii.MiiGl` (OpenGL ES 3, its own thread) reads the
head parts from the MiiModel system data the importer took from the player's own firmware (`files/firmware/miimodel`, never shipped or committed), deswizzles
and decodes their textures (Tegra block-linear; BC4, BC5 and BC7 from bcdec, MIT; ASTC through the GPU) and draws the face's mask, its shapes and a simple upper
body (the firmware has only heads; games draw their own bodies). The colour tables and the mask's placement follow vee (MIT or Apache-2.0), which follows the FFL
decompilation; the PR says so. The Miis page shows the Miis as cards with Edit, Duplicate and Delete on the bottom screen, and `dev.peanuts.mii.MiiEditor` (an
activity for a result) edits one: tabs of picture tiles, the classic colours and all of them, a place pad on the bottom screen, Random, Undo and Done. A firmware
without the parts keeps numbered tiles.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/AndroidManifest.xml` | 1 line | the `dev.peanuts.mii.MiiEditor` activity | `PEANUTS` |
| `android/NOTICE.md` | 1 paragraph | vee and bcdec, whose tables and decoders the Mii code ports (MIT) | `PEANUTS` |

Peanuts' own files, no marker: `README.md` and `dev/peanuts/ui/AboutData.java` (vee and bcdec in the credits and About › Licenses), `android/app/src/main/java/dev/peanuts/mii/` (`MiiParts.java`, `Tegra.java`, `MiiPixels.java`, `MiiLook.java`, `MiiGl.java`,
`MiiView.java`, `MiiEditor.java` new; `MiiActivity.java` the cards; `MiiStore.java` `hex`), `android/app/src/main/java/dev/peanuts/ui/UiPort.java` new
(upstream's `Ui.Segmented` and tabs through reflection), the pieces of `android/app/src/main/java/dev/peanuts/users/` the Miis' pages use (`Bottom.java`: a
page's second half on the bottom screen or below it; `UsersPort.java`, `UserPictures.java`, `UserFace.java`, `FirmwarePictures.java`, `Yaz0.java`,
`UserImages.java` new), `android/app/src/peanuts/res/drawable/pi_mii.xml`, `pi_flip.xml`, `pi_random.xml` and `pi_undo.xml` new (made with
`design/peanuts-native/icons/icons.py`), `android/app/src/jvmtest/java/dev/peanuts/mii/MiiPartsJvmTest.java` new, `peanuts/tests/test_mii_parts.py` new,
`peanuts/tests/test_peanuts_cracked.py` (the first own Mii is counted where the editor saves it). Import Miis (GitHub issue #320): `MiiImport.java` new, reading
the Mii database of Eden, yuzu and Ryujinx (MiiDatabase.dat, the console's "NFDB" layout), a zip of their exported user data that holds it, one StoreData or a
.charinfo file; `MiiActivity.java` its card and the question; `android/app/src/jvmtest/java/dev/peanuts/mii/MiiImportJvmTest.java` and
`peanuts/tests/test_mii_import.py` new.

Tests: `peanuts/tests/test_mii_parts.py` (block-linear order, packed parts, BC4 and BC7 blocks, a synthetic texture and shape file, the colour tables),
`test_mii_import.py` (every field's bits of a StoreData, a database, a zip, a CharInfo, empty slots, Miis already there, the limit of 100).
Upstream candidate: no (Peanuts' pages).

### Round 47, Users in Settings: cards with profile pictures (2026-11-21)

Settings › Users shows the users as cards with their pictures (a letter on a colour until one is picked), Add a user, and the Who's playing? and Miis rows; the
focused user's card with Change picture, Rename, Remove user and Start games as is on the bottom screen. A picture is one of the player's Miis or one of the
firmware's own pictures (system data AvatarImage `010000000000080A`, `chara/*.szs`, Yaz0-packed 256 x 256 RGBA, which the importer now reads with the fonts and
MiiModel into `files/firmware/avatar/chara`; a firmware added before is read again once at the next start), on one of eight backgrounds. The users stay
upstream's (`Users`, its preferences); Peanuts keeps only the pictures (`files/users/pictures.tsv`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/AndroidManifest.xml` | 1 line | the `dev.peanuts.users.PictureActivity` activity | `PEANUTS` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/users/` (`UsersPage.java`, `PictureActivity.java`, `UsersPrefs.java` and
`WhoPlays.java`, the Who's playing? setting and its rule, new), `dev/peanuts/ui/SettingsPage.java` (the Users section
filled by `UsersPage`), `dev/peanuts/ui/LibrarySettings.java` (the firmware read again when its pictures are missing), `dm/peanuts/import/nximport.c`
(AvatarImage), `android/app/src/jvmtest/java/dev/peanuts/users/UserPicturesJvmTest.java` new, `peanuts/tests/test_users_page.py` new.

Tests: `peanuts/tests/test_users_page.py`, `test_settings_sections.py`. Upstream candidate: no.

### Round 48, Who's playing?: when the app opens, and before a game a shortcut starts (2026-11-21)

With two users or more, opening the app from its icon first asks who plays: big cards over the app's drifting peanuts, under its peanut badge, the user playing
now picked, and on the bottom screen Continue as and Always. The pick is upstream's preselected user (`Users.setDefault`, `DM_USER`), so every game started in
the app plays as them. Home's header shows that user's picture at the top right, beside FAQ and Settings; it opens a menu with Profile (Settings › Users) and
the other users to switch to. A game a home screen shortcut or a frontend starts without the app (`FrontendLaunch`'s `frontend` extra) asks for itself, the user
who played it last picked, with Play as and Always for this game; it runs in a task of its own, so Home never shows in between. Settings › Users › Who's
playing? turns both questions off. Nothing of it shows with one user.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/AndroidManifest.xml` | 1 line | the `dev.peanuts.users.WhoPlaysActivity` activity, an empty `taskAffinity` | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | the users line: the preselected user is `WhoPlaysActivity.startUser` (the one picked for this game, else upstream's default) | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 2 | `onCreate`'s `GameReturn.back` line: when no game comes back, `WhoPlaysActivity.appOpened`; `headerButtons` (a Peanuts block): `ProfileButton` after Settings | `PEANUTS` |

Peanuts' own files, no marker: `dev/peanuts/Screens.java` (`startGame`'s first line asks), `dev/peanuts/users/WhoPlaysActivity.java` and
`ProfileButton.java` new (its menu: Profile and Switch profile, which opens a dialog of every user side by side; a switch shows the app's peanut cracking
open over the window for a moment, `dev/peanuts/ui/CrackingPeanut.java` new), `WhoPlays.java` (`atAppStart`, and a start in the app plays as the user playing
now), `UsersPage.java` (Switch to, Playing now).

Tests: `peanuts/tests/test_users_page.py` (`WhoPlays.decide` and `WhoPlays.atAppStart` on the JVM). Upstream candidate: no.

### Round 49, the users' pictures for games: `LoadProfileImage` (2026-11-21)

A game that asks for the user's picture got none. The launcher keeps each picture as the console does, a 256 x 256 JPEG (`files/users/images/<uid>.jpg`,
`dev.peanuts.users.UserImages`), and the host gives it to the game.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_account.c` | 1 | `user_image` (reads `DM_USER_IMAGES/<uid>.jpg`, at most 128 KiB, JPEG only); `LoadProfileImage` returns it, else fails as before; `HLE_FORCE_BIG` for `fopen` | `PEANUTS` block |
| `docs/env_switches.tsv` | 1 row | `DM_USER_IMAGES` | `[PEANUTS]` |
| `docs/reference/services.md` | 1 | the entry "Users' profile pictures" | `PEANUTS` block |
| `docs/agents/symptoms.md` | 1 | regenerated (`docs_symptoms.py`, allow-listed) | `(PEANUTS)` in the symptom |

Peanuts' own files, no marker: `dev/peanuts/build/GameEnv.java` (`DM_USER_IMAGES` when the folder exists; `dev.peanuts.users.UserImages` writes the
files, Round 46).

Tests: none on a game yet (no game in the table is known to call it); the switch was seen reaching the host. Upstream candidate: maybe (the host side, with a
front end that writes the files).

### Round 53, Home's first controller focus on the first game, not the build line (2026-11-21)

Upstream's header makes Home's build line selectable text, so it was the page's first focus stop: with a controller, Home opened with the focus frame round
the whole line. The line is plain text on Home now (Settings › About still has the tag selectable), and the first cover takes the first focus
(`setFocusedByDefault`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 0 (the header line, already marked for the rebrand) | `buildHome`'s header goes through `dev.peanuts.ui.Library.homeHeader` | trailing `// PEANUTS: ...` |

Tests: on the AYN Thor. Upstream candidate: no (the header's look is Peanuts').

### Total play time (2026-11-21)

Each game's total play time, counted only while the game runs (started, its screen resumed, not stopped or paused, not behind the "Preparing shaders" cover, not Build's shader preparation), kept in
`files/peanuts-playtime.tsv` by `dev.peanuts.launch.PlayTime` (the format and arithmetic in `PlayLedger`, no Android class) and shown on the game's page, on the bottom screen's card of the focused game as three tiles, Total, Last run and Last played (`dev.peanuts.ui.BottomPanel`, read again at Home's resume) and in all in Settings › Library (`LibrarySettings`); after Stop, Home's toast says how long that session was.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 2 | `fpsTick` hands each tick to `PlayTime.tick`; `onDestroy` writes what is still in memory (`PlayTime.flush`) | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | the game page's More card starts with a Played row (`PlayTime.line`) once the game was played | `PEANUTS` |

Tests: `peanuts/tests/test_play_time.py`. Upstream candidate: no.
### Hogwarts Legacy 1.0.5

The release list (`peanuts/release-titles.txt`) and the README catalog row (`peanuts/games.tsv`) add the game for 0.1.7, checked on an AYN Thor (Turnip 27.0.0-R2) from a PC-built pack. The profile builds 1.0.5 only on the phone (`android_builds v327680`) and offers frame limits 20 to 60 as experimental, from the FPSLocker Warehouse rows of its exact `main` (`fps_limit_present 1`, `fps_limit_max 60`, three `fpslocker` rows). The PC builder decodes its Oodle shader archives with the ooz worker (`PC_DECODE` in `peanuts/scripts/peanuts_build.py`): a PC build of 1.0.5 split exactly the profile's 65,047 keys.

### STAR OCEAN THE SECOND STORY R 1.1.0

The release list (`peanuts/release-titles.txt`) and the README catalog row (`peanuts/games.tsv`) add the game for 0.1.7, checked on an AYN Thor (Turnip v26.2.0-R5) from a PC-built pack. The profile (`dm/games/010065301A2E0000/`, Peanuts' own) takes My Time at Sandrock's alias region (the survey's ran out of address space at boot), offers frame limits 20, 30 and 60 as opt-in (`fps_limit_present 1`; Game owned stays the default) and ships a prewarm seed of 69 keys (`vk_prewarm.bin`, allow-listed in `peanuts/upstream-unmarked.txt`).

### Warp shuffles inside a quad as quad operations (Luigi's Mansion 3 #283, 2026-11-22)

Luigi's Mansion 3 drew coloured lines along triangle edges in the flashlight's light on Turnip: its pixel shaders take derivatives with SHFL inside a quad, and
ir3 may end helper lanes before a plain shuffle reads them ([Warp shuffles inside a quad read ended helper lanes on Turnip](../docs/reference/shaders.md#warp-shuffles-inside-a-quad-read-ended-helper-lanes-on-turnip)).
The replay makes those calls quad swaps and broadcasts at pipeline time; no shader-chain file is changed, so existing packs take it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_spvpatch.c`, `vka_spvpatch.h` | 1 each | `vka_spv_quad_shfl` | `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka_shader.c` | 2 | `quad_shfl` (one span); its call in `prep_words` | `// PEANUTS begin`/`end`, `// PEANUTS:` |
| `dm/gfx/vk_android/vka.h`, `vka_dev.c` | 1 each | `V.subgroup_quad` (VK_SUBGROUP_FEATURE_QUAD_BIT) | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_VK_QUAD_SHFL` in the restart-only table | `/* PEANUTS */` |
| `dm/host/tests/t_android_spvpatch.c` | 2 | the module and its case | `// PEANUTS begin`/`end` |
| `docs/env_switches.tsv` | 1 row | `DM_VK_QUAD_SHFL` | `[PEANUTS]` |
| `docs/reference/shaders.md` | 1 section | the entry above, and its line in the generated `docs/agents/symptoms.md` | `<!-- PEANUTS -->` |

Tests: `t_android_spvpatch`; the game's 28 shuffle pixel shaders rewritten and valid under `spirv-val`; the AYN Thor with Turnip (see the game's README). Upstream candidate: yes (a general Turnip rule, not tied to the game).

### Cheats pickers out of the library pickers' request codes (2026-11-22)

`CheatsUi` asked for its cheat file, cheat zip and export with request codes 60 to 62, which `dev.peanuts.ui.LibrarySettings` uses for keys, game and update folder; `MainActivity.onActivityResult` asks `LibrarySettings` first, so Import cheat file was taken as a keys pick and the two zip pickers as folder picks. The cheats codes are now 80 to 82.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/CheatsUi.java` | 1 | `PICK_FILE`, `PICK_ZIP`, `CREATE_ZIP` = 80, 81, 82 | `// PEANUTS:` |

Tests: `peanuts/tests` (the JVM tests). Upstream candidate: yes.

### Host emulation hardening for 0.1.7 (2026-11-22)

Fixes found reviewing the 0.1.7 host changes before the release.

The user clock context is read under its lock (issue #329's follow-up), so a context of an older reading never replaces a newer one. A first version of this round also kept the steady clock from going back with the real-time clock by a per-run correction; round 54 (PR #365) does that by anchoring the real-time clock once a run instead, and the correction was taken out again: it made a step back one user clock change, which a save carried into the next run as a change forward.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_time.c` | 1 | `GetSystemClockContext` reads under its lock | `PEANUTS` |

Tests: `make GAME=<id> peanuts-time`: all pass.

The custom time's mode and offset are set once under `pthread_once`: two threads reading the user clock for the first time could see the mode before its offset. A comment on the context's guest-tick rule: after a sleep or a frozen guest clock the offset is the same, but Unity's clock (its last `GetCurrentTime` plus the guest ticks since) re-reads the time only when the context changes.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_time.c` | 2 | `user_clock_init` (from `user_clock`, under `pthread_once`); a comment on the context's guest-tick rule | `PEANUTS` |
| `dm/host/tests/t_peanuts_time.c` | 2 | case 9: eight threads' first reads with `DM_TIME_OFFSET` | `PEANUTS` in its header |

Tests: `make GAME=<id> peanuts-time`: all pass.

The hardware Opus decoder takes the plain libopus only from a game module. `guest_sym("opus_decode")` also finds the sdk's own libopus in older sdks (3.5.1, 5.5.0 export it under the plain names), so those games left the sdk's software `OpusDecoder` for a path meant for Hogwarts Legacy, whose `main` ships its own libopus. A decoder whose size or initialization fails is no longer kept in `objmap` without a state; its decode is a decode error (4), its reset does nothing and its rate and channels are 0, instead of calls on a NULL state.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_codec.c` | 6 | `popus_game` (`module_of`, not `sdk`) in `popus_on` and its log; the failed initialization frees its block; rate, channels, reset and decode of a decoder without a block | `PEANUTS` (begin/end span and per-line) |
| `dm/host/tests/t_opus_hw.c` | 4 | a plain libopus in `sdk` and in `main` (a child process each) and `module_of`'s stand-in | `PEANUTS` (begin/end span and per-line) |

Tests: `t_opus_hw` (on Linux with the peanuts tests' flags): 21 checks pass. Upstream candidate: no (the plain-libopus path is Peanuts').

The font engine's wait and take-over lines name their two threads from a buffer under `font_eng_mu` instead of two 160-byte arrays on the game thread's stack: the engine take-overs are plain `HLE_FORCE` entries and run on the guest stack, which can be 8 KB.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_fontll.c` (Peanuts' file) | 3 | `font_who` and its two uses | inside the file's `PEANUTS begin`/`end` |

Tests: `make GAME=<id> peanuts-fontll`: all pass.

The software keyboard's returned text (`text`, 3,007 bytes) is static like `init` and `msg` beside it (one keyboard at a time, the applet is modal), so the game's text-check callback, which runs on the game thread's stack below `swkbd_show`'s frame, has that much more of it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_swkbd.c` | 1 | `swkbd_show`'s `text` static | `// PEANUTS:` |

Tests: `t_swkbd` (on Linux with the peanuts tests' flags): 29 of 29 pass. Upstream candidate: yes, with the text check (#292, #354).

### Vulkan replay hardening for 0.1.7 (2026-11-22)

Fixes found in the 0.1.7 review of the Vulkan replay, one commit each.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_enc.c` | 3 | `vkCmdSetAttachmentFeedbackLoopEnableEXT` is an encoder opcode (`ENC_FNS`, a value record, its case in the encoder loop): the draw's feedback loop aspects were set by a direct driver call while the encoder thread recorded into the same command buffer. The hook is installed only where the driver has the entry point, so it stays a no-op without the extension | `/* PEANUTS */`, `// PEANUTS:` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_VK_FB_LOOP` in the restart-only table (the extensions are chosen at device creation) | `/* PEANUTS */` |
| `dm/gfx/vk_android/vka_shader.c` | 1 (in the tabpool span) | `tabpool_of`: a planned entry found in the table is copied into the thread's own copy under the lock, as a newly planned one already was; it returned a pointer into the table after unlocking, which another thread's new entry could move (`realloc`) | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_shader.c` | 1 (in the tabpool span) | `tabpool_of` makes the pool set first (`vka_tex_bindless_ready`), and an entry planned while there is still no pool set is not remembered: it was kept as left as built for the whole session when a prewarm or the preparing step read its modules before the first frame | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_spvpatch.c` | 1 (in the `vka_spv_table_pool` span) | NonUniform also on the pool element's pointer (the access chain) and the sampled image (`OpSampledImage`), not only the loaded image: each operand that reaches the pool at a non-uniform index (VUID-RuntimeSpirv-NonUniform-06274); an id the module already decorates is not decorated again | `// PEANUTS:` |
| `dm/host/tests/t_android_spvpatch.c` | 1 (in the table pool case) | the six ids of its two reads carry NonUniform, each once | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_exec.c` | 3 | `DM_VK_CHUNK_PASS`'s default is one marked line, `VKA_CHUNK_PASS_DEFAULT` (600 again since 2026-11-30, 150 from 2026-11-21): 150 was set for every game and driver on Breath of the Wild's Turnip measurement alone and ran hotter for the same frame rate, and each in-pass split stores and loads the pass's targets again, so it is kept where one edit changes it after a wider comparison; the part comments say the current defaults | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_pso.c` | 3 (in the compute warm-up and compute lane spans) | the compute warm-up (`DM_VK_CS_WARM`) on by default on Turnip only, where it was measured (it was on for every driver but Qualcomm's before 512.800); the compute lane's comment says its default of 2 threads | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_enc.c`, `vka_exec.c` | 7 (markers only) | the hunks of the query opcodes (#263: `vkCmdBeginQuery`/`vkCmdEndQuery` as encoder opcodes, `oq_rec` through the vk table) carry the marker they lacked | `// PEANUTS:` |

Tests: the `t_android_*` suite (`t_android_spvpatch` extended), NDK syntax compiles of the changed files. Upstream candidate: the encoder opcode, the table plan fixes and the NonUniform decorations yes; the defaults no.

### tex_dirty_upload tracked from first use on Android (PR #264, 2026-11-22)

`hle_nvn.c` `ft_add` write-protected every texture it registered under the `tex_dirty_upload` profile at `nvnTextureInitialize`, and `nvn_ft_poll` found the CPU's writes at each submission. On Android the faults come while the game is still filling pages it has not used yet (Tears of the Kingdom: about 102,000). Android now protects such a texture at the first use that reads its storage (a sample, or a copy source through `vka_tex_get_src`), as a tracked image (`ST_TRACK`), and the registration-time protection and the poll are left out there. The Mac path is unchanged.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` | 3 | `ft_add` does not protect on Android; `nvn_ft_poll` returns at once on Android | `// PEANUTS:` |
| `dm/gfx/vk_android/vka.h` | 1 | `vka_tex_get_src` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_exec.c` | 2 | `copy_t2t`'s source and `copy_bt`'s texture → buffer side through `vka_tex_get_src` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tex.c` | 7 | `g_first_copy_src`; `storage_mode`'s `copy_src` and `dirty_first` (a block-compressed texture still empty at its first use, and after the `ST_FILL` case any other); `first_mode` passes it; `vka_tex_get_src` | `// PEANUTS:`, `// PEANUTS begin`/`end` |

Tests: the `t_android_*` suite, NDK syntax compiles of the changed files. Upstream candidate: yes, for the Vulkan replay.

### Round 54, the steady clock anchored: one real-time reading a run, then the boot-time clock (2026-11-22, the review of PR #336, PR #365)

Round 51 (PR #336, the steady clock runs through sleep and restarts) made the steady clock the host's `CLOCK_REALTIME`. That clock steps when Android corrects the phone's clock from the network or the carrier, backwards too, and a span between two steady time points of one run could then come out negative, which a Switch never gives. As igawa6 asked in the review: the real-time clock is read once a run, at the first call, and advanced by `CLOCK_BOOTTIME`, which only goes forward and counts deep sleep (Apple: `CLOCK_MONOTONIC`, which counts sleep there). Within a run both clocks are monotonic and count sleep; across runs they carry on through the real time each run starts from, and a correction reaches the game at its next start.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_time.c` | 4 | `HOST_SLEEP_CLOCK`, `rt_anchor` and `host_rt_ns` (`pthread_once`); `user_clock_init` and `user_clock` read `host_rt_ns`; the context comment | `PEANUTS` (begin/end span and per-line) |
| `dm/host/tests/t_peanuts_time.c` | 6 | the boot-time clock among the stand-ins; case 8: the phone's clock 10 minutes back and 20 minutes forward while a run goes on | Peanuts' own file (Round 51) |
| `docs/reference/services.md` | 1 | the anchor in "The steady clock runs through sleep and restarts" | inside its `PEANUTS` span |

Tests: `make GAME=<id> peanuts-time` (Linux, gcc): 31 checks pass; the same test against the unanchored `hle_time.c` fails 3, a span of −595 s for the 5 s that passed.

Case 8 also takes the snapshot saved after the corrections to the next run, which starts an hour later on the corrected clock: offset 0, no user clock change, and the net correction counts as time that passed. 35 checks pass; against the per-run correction of the 0.1.7 hardening round 6 fail, among them a user clock change of +595 s at that next start.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/tests/t_peanuts_time.c` | 2 | case 8's next run, and its line in the header | Peanuts' own file (Round 51) |

### Uniform words read at bind time after a pass break (2026-11-22, #316)

Tears of the Kingdom's Depths caves drew chunks with another chunk's vertices for single frames: a storage buffer's address taken from a uniform buffer word was read from guest memory that did not hold the game's inline update yet once a render pass had ended between the update and the draw.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c` | 1 | `rd_cb` (bind-time uniform word reads for `vka_walk`) reads placed memory through `vka_tex_gw_read` (the copies, fills and inline updates recorded before the draw that the GPU has not done), then the open pass's deferred updates; `DM_VK_RD_GW=0` keeps the read before | `// PEANUTS begin(upstream-candidate)` / `end` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | the `DM_VK_RD_GW` rows | `[PEANUTS]` in the text / generated |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line | `<!-- PEANUTS -->` |

Tests: the `t_android_*` suite; on the AYN Thor (Turnip v26.2.0-R5), the owner's Depths cave save: per-frame cave draw count changes 906 → 11 in about 1,300 frames. Upstream candidate: yes (the replay code is upstream's).
| `dm/games/010075101EF84000/game.tsv`, `dm/games/010075101EF84000/README.md` | 1, 1 | Stray (`010075101EF84000`, base 1.0.0, SDK 17.5.6, Unreal Engine 4) profile and Android bring-up note on POCO F7 | `PEANUTS` |
| `dm/games/010075101EF84000/game.tsv`, `dm/games/010075101EF84000/patches.py`, `dm/games/010075101EF84000/README.md` | 1, new, 1 | Stray (`010075101EF84000`, base 1.0.0, SDK 17.5.6, Unreal Engine 4) 60 fps unlock (`bUseFixedFrameRate` + `fps_target 60`) and Android bring-up note on POCO F7 | `PEANUTS` |
| `dm/games/0100F9D023176000/game.tsv`, `dm/games/0100F9D023176000/README.md` | 1, 1 | Viewfinder (`0100F9D023176000`, base 1.0.0, SDK 19.3.9, Unity 2022.3.61f1 IL2CPP) 60 fps (`present_interval display`) and 16 GB alias memory profile on POCO F7 | `PEANUTS` |

### Round 25 (2026-11-19) — vbf.py LZ4 blocks

FFXII The Zodiac Age's `FFXII_TZA.vbf` (Virtuos SRYK) has the same layout as FFX's archives — 64 KB blocks, a
16-bit stored length per block, length == uncompressed size means raw — but its compressed blocks are raw LZ4
blocks, not zlib: `vbf.read` aborted with zlib's `Error -3 ... incorrect header check`. Verified on the real
archive: `lz4.block.decompress(block, uncompressed_size=n)` returned exactly n bytes for 17,206 of 17,206
sampled compressed blocks; FFX's blocks stay zlib. The reader chooses the codec from the block, not from an
exception: a block is LZ4 when `lz4_block` parses it (the format's sequences and end rules, down to the last byte and
exactly the block's uncompressed size, `None` otherwise), zlib when it is not LZ4 and starts with a zlib stream header
(RFC 1950: deflate, a window of at most 32 KB, no preset dictionary, the two bytes a multiple of 31), and invalid
otherwise (`ValueError`). `lz4_block` is the format itself in a few lines, so `vbf.py` needs no `lz4` package.
Checked against the `lz4` package: all of 13,109 sampled compressed blocks of the real archive decode identically,
and 150,000 randomly corrupted blocks agree in all but one (an offset of 0, which the library accepts and the format
forbids); 30,000 zlib blocks never parse as LZ4. The zlib path is unchanged.
`dm/gfx/tests/test_vbf.py` builds a small SRYK archive with one LZ4 block (written by hand) and one raw block, covers
`lz4_block`'s accepted and refused blocks and `zlib_header`, and compares `lz4_block` with the `lz4` package when it
is installed. Upstream candidate: yes — a general reader change for one more Virtuos compression method, no
game-specific branch.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/vbf.py` | 4 | `lz4_block` and `zlib_header` (new) and `read`: a compressed block that parses as LZ4 is decoded as LZ4, one with a zlib header as zlib, any other is invalid; the module docstring names the three block kinds | `PEANUTS(upstream-candidate)` |
| `dm/gfx/tests/test_vbf.py` | 5 | `test_lz4_compressed_and_raw_blocks`, `test_zlib_header`, `test_lz4_block`, the comparison with the `lz4` package (skipped without it), the hand-written block and the optional import | `PEANUTS(upstream-candidate)` |

### Round 25 (2026-11-19) — shader_split.py raw_shaders neighbour rule

`dm/gfx/tools/shader_split.py` takes the offline programs whose code area the game's code never
addresses. FFXII The Zodiac Age's `main` (0100EB100AB42000) has 7 control sections — 0xfc4dec, 0xfc732c,
0xfc9ab4, 0xfce4ac, 0xfd0d40, 0xfd34a4, 0xfd5e08 — whose code area lies directly before them (0x300, 0x300,
0x100, 0x300, 0x200, 0x200 and 0x200 bytes, the length each control section's +0x704 gives): no relocation
slot points at either of a pair and no adrp + add builds an address near one, so `raw_shaders` printed
`[RED] ... no code area ...; left out` for all 7 and the game then asked the host for exactly those programs
and drew black screens. The host's `DM_NVN_SHDUMP` captures of them equal the control section and the area
before it, byte for byte. Where the built-address rule finds no candidate, `raw_shaders` now takes the
neighbour that passes its stage and length checks — and only when exactly one of the two neighbours passes
them, so a control section with two neighbours that both look right stays ambiguous and is left out as
before. `dm/tools/tests/test_raw_shaders_adjacent.py` builds a synthetic image (no relocations, no adrp) and
pins the taken neighbour, the two valid neighbours, the neighbour that fails the checks, and the built-address
rule still taking the nearer area when the code builds both. Upstream candidate: yes — a general reader
change for offline shaders the code reaches by offset alone, no game-specific branch.

The same scan now also takes control sections at offsets that are not 4-byte aligned. After that first change
the split found 7 programs in main, yet the game's runtime asked the host for 7 *different* keys and only 3 of
them were in the new table. The runtime's captured programs sit at odd offsets: control 0xfca50d with its code
area (0x200 bytes) at 0xfca30d = c − n, control 0xfd1699 with its code area (0x100 bytes) at 0xfd1599 — and
`if not (c := m.start()) & 3` never looked at them, without one [RED] line to say so. An unaligned match is
collected with the same skip ranges and `known` filter as an aligned one and goes through the adjacent-neighbour
fallback only: no `code_of` table lookup and no `built`/adrp evidence, those are for aligned records. It is taken
only when exactly one neighbour passes the stage and length checks (the rule above), and it is dropped when it
lies inside the bytes of a program already taken — its control section's or its code area's, tracked in `taken` —
so no program is taken twice. An unaligned match with no valid neighbour prints nothing: that line would be
[RED] for a control section that was never one, a control magic at an odd offset being very often just bytes.
The aligned path and every aligned [RED] line are unchanged, byte for byte. Measured on the same main: 23
programs, 7 aligned (the seven above, unchanged) and 16 unaligned, and the key `shader_split.skey` computes over
a taken control section and code area includes the runtime's two captured keys 6db47b250e545e02 (control
0xfca50d) and 3933ce26c4dbd8eb (control 0xfd1699), their control and code bytes equal to the host's captures
byte for byte; the two runtime keys never captured, 59241958cbf8ccf2 and f8052db57514646c, appear as unaligned
matches at 0xfc4293 and 0xfc5b45 as expected. `test_raw_shaders_adjacent.py` covers it: an unaligned control
section with a valid code area before it is found; one with no valid neighbour is not taken and prints no [RED]
line; a second control magic inside the bytes of a taken program is not taken a second time; and the aligned
[RED] case is unchanged beside an unaligned match. Upstream candidate: yes — the same general reader change
extended to unaligned offsets, no game-specific branch.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 3 (5 in a one-line-context diff) | `raw_shaders`: the fallback candidate list for a control section with no built-address evidence, the unaligned control-section collection and its neighbour pass with the `taken` ranges (declared on a marked line), and the docstring's sentences on them | `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_raw_shaders_adjacent.py` (new) | whole file | the eight cases on a synthetic module image; a new file; the first line of its docstring carries the marker | `PEANUTS(upstream-candidate)` |

### Round 56, Users and Miis: the review's later points (2026-11-22)

igawa6's notes on Round 46 to 49 (PR #321) that were left for later, one change each; `DM_USER_IMAGES` with the other defaults came with 0.1.7 itself
(3f35b1e4). No upstream file has a hunk; the JVM tests are new files with a `PEANUTS` first line.

- The Mii editor kept its edits only in memory, so a turn of the device, a change to dark mode or the process ending in the background lost them.
  `dev.peanuts.mii.MiiEditor` keeps the Mii, the Mii as it was, the Undo steps (the newest 100) and the tab in its saved state (`dev.peanuts.mii.MiiEditState`,
  a CharInfo and a byte a field) and takes them back in `onCreate`; no `configChanges`, so a turn still lays the page out for the new width.
- A firmware without AvatarImage was read again at every cold start: `LibrarySettings.addMissingFonts` took the missing pictures' folder for a firmware read
  by an older app. A read that works now keeps what the importer takes (`PeanutsPrefs.firmwareRead`, `LibrarySettings.FIRMWARE_READ` 3: the fonts, the
  Chinese and Korean ones, MiiModel and AvatarImage), and a firmware read so is not read again for what it lacks. The files decide only for a firmware read
  before; that one is read once more, as before. The importer's scan is unchanged.
- "Always X" on the question when the app opens is the setting's Don't ask, so it also stops the question before a game from a shortcut or a frontend, while
  its line spoke only of the app opening. The behaviour stays, one setting for both questions; the switch's line, the Who's playing? row and its choices
  name both questions now (`WhoPlaysActivity`, `UsersPage`).
- `MiiGl` did not catch `OutOfMemoryError`, which on its thread would end the app, and once it could not start it stayed off until the process ended. A
  picture or the preview that runs out of memory now gives none (a head made half-way gives its textures back), and a start that failed (the Mii files
  unreadable, no EGL context, a shader refused) leaves nothing half made and is tried again once the firmware's Mii files change or 30 s later
  (`dev.peanuts.mii.MiiGlRetry`).
- `MiiLook.java` named a `MiiLookJvmTest` that was not there, and nothing tested `Yaz0`. `MiiLookJvmTest` checks the colour tables and their lookups, each
  part's colouring and the face's layout (mirrored halves, sizes and turns that follow the Mii's values, the layout scaling with the texture);
  `Yaz0JvmTest` packs its own data (literals, short, long and overlapping references) and checks the refusals by their reason: a reference before the
  start, a size past the limit (and one near 4 GiB), another magic, an input that ends early; a reference past the end stops at the size.

Peanuts' own files, no marker: in `android/app/src/main/java/dev/peanuts/`, `mii/MiiEditState.java` and `mii/MiiGlRetry.java` new, `mii/MiiEditor.java`,
`mii/MiiGl.java`, `PeanutsPrefs.java`, `ui/LibrarySettings.java`, `users/WhoPlaysActivity.java`, `users/UsersPage.java` and `users/WhoPlays.java` (texts
and comments), `users/Yaz0.java` (its comment); in `android/app/src/jvmtest/java/dev/peanuts/`, `mii/MiiEditStateJvmTest.java`,
`mii/MiiGlRetryJvmTest.java`, `mii/MiiLookJvmTest.java` and `users/Yaz0JvmTest.java` new; `peanuts/tests/test_mii_editor.py` and `test_mii_gl.py` new,
`test_users_page.py`, `test_mii_parts.py`.

Tests: `peanuts/tests/test_mii_editor.py`, `test_users_page.py`, `test_mii_gl.py`, `test_mii_parts.py`. Upstream candidate: no (Peanuts' pages).

### Round 57, the library and Import pack…: the review's later points, a card's partitions, one version's folder (2026-11-23, #280, #370)

igawa6's notes on PR #260 (Import pack… before the first build) and PR #249 (mod folders out of the scan) that were left for later, one change each, and
two library issues. One upstream path has hunks: Import pack…'s JVM test, a Peanuts file in the upstream test tree.

- `PackImport.busy()` upper-cased the title ID, `take()` and `give()` used it as given: all three go through `key()`.
- The sheet's checks ran before the system picker, not after it, so a build started while the picker was open could still have had its pack swapped. The
  picker's answer is checked again against the library as it is then (`PackImportUi.picked`), and once more on the main thread right before the import,
  where the title is taken (`PackImport.take`, which `PackImport.run` now expects) with nothing in between: `Library.startBuild` runs on the main thread too.
  A pack that came into the pack folder meanwhile, which the player was not asked about, is asked about first (`FirstImport.Pick`).
- The pick was a static field only, so when Android ended the process while the picker was open, the answer did nothing and said nothing. It is kept in
  `PeanutsPrefs.packImportPick` too, and an answer that comes before the library's first scan of the new process waits for it (`Library.scannedOnce`,
  `PackImportUi.scanned`).
- `Request.check`: the comment on `needs_confirm` is back on `reimport`'s line.
- The walk found a dump only with `base/exefs/main` or `exefs/main`: OunceCake's `base/program/0/exefs/main` was not seen, and an update-only dump was
  listed as its `updates/<version>` folder. `LibraryWalk.isDump` reads the versions where `DumpLayout.versions` does, each at its package
  (`LibraryWalk.root`, `DumpLayout.root`'s three places).
- A mod loose in the game folder with a whole `exefs/main` of its own counted as a dump. One version's folder (`exefs/` at its top) counts only with `main`,
  `main.npdm` and `sdk` (`LibraryWalk.wholeCode`): every profile's build checks `sdk`, and a code mod never brings it.
- #280: an XCI of Hyrule Warriors: Age of Calamity was missing from the library and failed at Build with "not an NCA (wrong header key?)" on its meta NCA,
  with keys that read other games. The importer read every partition of a card but `update`; `normal` (older cards) or `logo` (cards for firmware 4.0.0 and
  later) hold the meta NCA and the icon NCA a second time under the same names, and one copy that did not read as an NCA failed the whole XCI. A card's game
  is taken from its `secure` partition only; without one every partition but `update` is read, as before (`dm/peanuts/import/nx_nca.c`). Not checked
  against the reporter's file.
- #370: Breath of the Wild extracted on a PC (`exefs/` and `romfs/` at the top of its folder, updated to 1.9.0) showed as v0 with Wrong version, and Build
  refused it with "Pick the dump folder above it", which there was not. A dump folder without `updates/<version>/` takes the version its main's build is
  (`LibraryWalk.mainBuildId`, `versionOf`, the profile's build rows), and for one version's folder Prepare says to move `exefs` and `romfs` into a folder
  named `base` (`dev.peanuts.build.VersionFolder`); the build card adds no "dump the game again" to it. Upstream's Prepare is
  unchanged.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/jvmtest/java/dev/peanuts/pack/FirstImportJvmTest.java` | 24 | the import taken as the sheet takes it (`imp`), the busy mark in either case, an import nobody took, the pick and its kept text | the first line's `// PEANUTS` is now `// PEANUTS begin`, `// PEANUTS end` on the last line |

Peanuts' own files, no marker: in `android/app/src/main/java/dev/peanuts/`, `pack/PackImport.java`, `pack/FirstImport.java`, `ui/PackImportUi.java`,
`ui/CtlPort.java`, `ui/Library.java`, `ui/LibraryWalk.java`, `ui/LibraryScanner.java`, `ctl/Request.java`, `PeanutsPrefs.java`, `build/Prepare.java`,
`build/VersionFolder.java` new; `dm/peanuts/import/nx_nca.c`, `CMakeLists.txt`, `tests/xci_test.c` new; `peanuts/docs/FAQ.md`;
`peanuts/tests/test_first_import.py`, `test_library_walk.py`, `test_version_folder.py` new.

Tests: `peanuts/tests/test_first_import.py` (with `FirstImportJvmTest`), `test_library_walk.py`, `test_version_folder.py`, `test_ctl.py`; `xci_test`
(ctest; before the change six of its nine checks fail with "not an NCA (wrong header key?)"), `ncz_test` and `nup_meta_test`. On the emulator with the
test app, a made-up NSP and a made-up pack: the process ended with `am kill` while the picker was open, then the pack picked: "Pack imported" once the
library had scanned; a pack put into the pack folder while the picker was open: the question after it, Cancel keeps that pack; the game file moved away
while the picker was open: "Pack not imported … Nothing was changed." Upstream candidate: no (Peanuts' library and importer).

### Round 25, NVN1 storage-first-use (2026-11-19)

On an NVN1 host a texture whose storage the game wrote from the CPU before the texture's first sample was treated as GPU content and cleared (`zero image over data`): FINAL FANTASY XII THE ZODIAC AGE's target circles and lines sampled alpha 0.0%. `storage_sampled_content` in `dm/gfx/vk_android/vka_tex.c` now takes the storage at the first use when it holds data (the NVN2 rule's NVN1 arm) and keeps all-zero storage as before; the rule itself is a pure function in `dm/gfx/vk_android/vka_texcontent.h` with a host test. The rule holds for any NVN1 game, so it is an upstream candidate for Banana Native. Other NVN1 games have not been run after it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tex.c` | 5 | `storage_sampled_content` and its call sites | `PEANUTS(upstream-candidate)` (begin / end around the rewritten block) |
| `dm/gfx/vk_android/vka_texcontent.h` (new) | whole file | the pure first-use rule | line 1 `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_android_texcontent.c` (new) | whole file | its host test | line 1 `PEANUTS(upstream-candidate)` |
| `dm/host/tests/Makefile` | 3 | the test joins the run and the build rule | `PEANUTS(upstream-candidate)` comment before each hunk |
| `docs/reference/nvn-objects.md` | 1 | the "Switch 1: uncompressed storage the CPU wrote before a texture's first sample" entry | `<!-- PEANUTS(upstream-candidate) -->` |
### Round 62, the GPU clock floor reaches the clock on 8 Gen 2 / 8 Gen 3 (2026-11-23, GitHub issues #113 and #257)

On Adreno 740 / 750 kernels (graphics-kernel, gen7 hwsched) the power constraint `vka_dev.c` sets on Turnip's queue contexts is applied only to commands of a
context made with `KGSL_CONTEXT_PWR_CONSTRAINT` or carrying that flag, and Turnip sets neither: the log said `GPU clock floor (KGSL): 100 % (highest)` while the
GPU ran 401 to 550 of 680 MHz (AYN Thor; #113 on an 8 Gen 3: with the clock pinned by root, Turnip held 60 fps). `dm/peanuts/peanuts_gpufloor.c` makes its own
kernel context with the flag and the "highest" constraint and submits one CP_NOP to it at each replayed submission (at most every `PN_GPU_FLOOR_BEAT_MS`, 8),
which applies the floor device-wide; it lapses within the kernel's idle interval when no frames come. It runs only where vka_dev.c found the "highest only" form
of the constraint and `DM_VK_GPU_FLOOR` is above 0; `PN_GPU_FLOOR_BEAT=0` turns it off (live). On the Thor (2026-11-23) in Super Mario Odyssey's light start
screens the GPU ran 401 MHz with the beat off and 680 MHz with it on, switched live twice. The entry:
[frame-rate.md](../docs/reference/frame-rate.md#the-kgsl-clock-floor-reaches-the-clock-only-through-flagged-commands-on-host-dcvs-adreno-android).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_dev.c` | 1 | `vka_gpu_floor` calls `peanuts_gpu_floor_beat(s)` (weak) when the constraint is "highest only" and there is no queue hint | `PEANUTS` |
| `android/host/CMakeLists.txt` | 1 | compiles `dm/peanuts/peanuts_gpufloor.c` | `PEANUTS` |
| `docs/reference/frame-rate.md`, `docs/agents/symptoms.md` | 1 each | the entry above and its symptom line (`docs_symptoms.py`) | `PEANUTS begin/end`, `(PEANUTS)` in the symptom |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 2 rows each | `PN_GPU_FLOOR_BEAT`, `PN_GPU_FLOOR_BEAT_MS` | `[PEANUTS]` in the text / generated |
| `dm/games/0100000000010000/README.md` | 1 line | under "Found on this game" | `PEANUTS` in the line |

Peanuts' own files, no marker: `dm/peanuts/peanuts_gpufloor.c` (new). Upstream candidate: yes, general (`vka_dev.c`'s KGSL floor on every host-DCVS Adreno).

### Mod menu Part A: code cheats on Android (2026-11-23)

Atmosphère cheat files write main's code (a community cheat file for Pokémon Legends: Z-A: 164 of its lines). `hle_cheats.c` writes code through a writable alias of main, which Android does not have (`plat_mem_alias`), so every code cheat was turned off there ("code write without the writable alias of main"). The writes now go the way `peanuts_patches.cpp` writes a package's patches: the game's threads stopped (`hle_thread.c` `dm_guest_stop_all`), the page made writable, the words stored, the instruction cache flushed, the protection put back. A pass queues a word only when its value differs from main's (a steady code cheat costs a compare a pass, a key-conditional one a stop only when its key changes; a word one cheat of the pass puts back and a later one writes again is no write), all words of a pass go in one stop (20 ms at most; when the threads do not stop in time, later passes try again with a growing wait), a run of neighbouring words is not written while a stopped thread stands inside it, and a cheat that stops running (switched off, refused, gone from a newly loaded file) puts back the original words no other running cheat writes. Rewritten words stay refused per cheat, as on the Mac (`main.changed.tsv`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_cheats.c` | 10 | the include of `dm/peanuts/peanuts_cheats.h`; `main_rx_end` rounds to the loader's 16 KB (a 4 KB phone took its text's last 12 KB for data); `main_write_check` lets code through on Android; `mem_read` sees the pass's queued words; `cheat_write` sends main's code to `pn_code_write`; `cheats_pass` begins and ends the code pass; `load_all` notes the cheats' keys, logs the Android path instead of mapping an alias, and reads `main.changed.tsv` there too; the include of `peanuts_cheats.inc` at the end | `// PEANUTS` per line (`main_rx_end`: `PEANUTS(upstream-candidate)`) |
| `dm/peanuts/peanuts_cheats.h`, `dm/peanuts/peanuts_cheats.inc` | new | the queue, the original words and their owners, the stop, the owners following their cheats through a load | Peanuts' own files |
| `dm/host/tests/t_cheats.c` | 6 | stand-ins for the stop, the case "code cheats on Android" (both under `#if PN_CODE`); the alias and safe-mode checks hold on the Mac only | `// PEANUTS` per line, `// PEANUTS begin` / `end` |
| `dm/host/tests/Makefile` | 1 | `peanuts-cheats`: `t_cheats.c` as if for Android over `t_peanuts_cheats_plat.c` (new); `peanuts-cheats-alias`: the same with `PN_CODE=0` and a test alias of main (a memfd mapped twice), the path every other platform takes; both in `peanuts-host` | inside the `# PEANUTS begin` / `end` span |
| `docs/reference/cheats.md`, `docs/development.md` | 1 each | Android in "Writes into main's code" and in the Cheats paragraph | `<!-- PEANUTS -->` |

Tests: `make GAME=<id> peanuts-cheats` (Linux, `CLANG=gcc`): 193 checks pass, 27 of them the new case (one stop to write and none while the word holds the value, the page read + execute again, off puts the original back unless another running cheat writes the word, "Restore Code" left on before the cheat it undoes: no stop a pass, a read of a word queued earlier in the pass, ZL held and released twice: four stops, a rewritten site refused with its reason while another cheat is written, threads that do not stop: not written, then written two passes later, a thread inside a two-word cave, a cheat that dies after its write, a new file: the owners follow by key and a gone cheat's word goes back). `make GAME=<id> peanuts-cheats-alias`: upstream's 166 checks pass with `PN_CODE` 0, code written through the alias as on the Mac (the host itself builds only for Apple and Android; with `PN_CODE` 0 every hook is a constant-false branch and `peanuts_cheats.inc` holds only empty stubs). Upstream candidate: `main_rx_end`'s rounding; the rest is Android's.

### Mod menu Part B: cheat status and reload in a running game (2026-11-23)

On Part A. The launcher reads each cheat's state while the game runs and reloads the merged cheat file after an import in the game. The format is the one agreed with the loader (Part C).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/peanuts/peanuts_cheats.inc` | (Peanuts' own) | `nxhost_cheat_status`, `nxhost_cheats_reload` | Peanuts' own file |
| `android/app/src/main/java/dev/nxnative/android/Native.java` | 1 | `cheatStatus()` (UTF-8 bytes decoded, null without cheats), `cheatsReload()` | `// PEANUTS begin` / `end` |
| `android/app/src/main/cpp/nxlaunch.c` | 1 | weak forwarders `Native_cheatStatusUtf8`, `Native_cheatsReload` | `// PEANUTS begin` / `end` |
| `dm/host/tests/t_cheats.c` | (in Part A's span) | the status and the reload in the case "code cheats on Android" | inside the `// PEANUTS begin` / `end` span |

The status, polled by the in-game panel: a line per entry of the loaded file, labels too, `<key>\t<state>\t<flags>\t<reason>`: state `on`, `off`, `master`, `label`, `refused` (turned off while the game ran: a rewritten site, a write past the image, a runaway loop), `unsupported`; flags a comma list of `code` (it wrote main's code this run), `hold` (opcode 8 or C4), `wait` (a code write waits for a stop); reason empty or `<token>:<detail>`, tokens `rewritten`, `nolist`, `region`, `unsupported`, `other`, and on a running cheat `access` (failed accesses) or `wait`. No file loaded: empty, and `Native.cheatStatus` gives null. The reload reads `<build>.txt` and `<build>.enabled` again: a cheat already loaded keeps its switch by key, a new key takes `<build>.enabled`'s state, a key that is gone puts its code back at the next pass; a loaded file that cannot be read now leaves everything as it was (-1).

Tests: `make GAME=<id> peanuts-cheats`: 199 checks pass, 33 of them the case "code cheats on Android" (Part A's, and the status's lines, flags and reason tokens, a reload by key with a new key from `<build>.enabled` and section markers as labels, a file that cannot be read, no file: an empty status); `make GAME=<id> peanuts-cheats-alias`: 166, unchanged (the status and the reload exist only with `PN_CODE`). `peanuts/tests/test_cheat_status.py`: the JNI block against a stand-in host (a status longer than the first buffer, no host) and the UTF-8 decoding (a name outside the BMP, null without cheats).

### Mod menu Part C: cheats for every game, imported from zip, txt or folder (2026-11-23, SPEC-mod-menu.md Package B 1-5)

Only games whose profile had `cheats` rows had cheat rows on their page, and an import was one `.txt` kept in `<files>/cheats/<title ID>/imported/`. Now every game has the rows (`Prefs.cheatsGame`). Their Cheat files sheet works on the game's cheat sources (`dev.peanuts.mods.CheatSources`, `<files>/cheats/<title ID>/sources/`): Import cheat file… takes a `.txt` or a `.zip`, the new Import cheat folder… a folder, in the Atmosphère, Eden / Yuzu or Ryujinx layout or as a bare build file (`dev.peanuts.mods.CheatImport`, read off the UI thread by `CheatPick`); a source is switched off or removed as a whole; Export cheats… writes the sources in upstream's export format, and Import cheats… reads one as before. A start merges the sources that are on (`ModCheats.install` through `CheatSources.merge`). The reader (`dev.peanuts.mods.CheatFile`) knows groups (cheatslips' headings over end / else words, EdiZon's markers), masters, credits, titles and "Restore Code" entries, and gives each cheat a kind from its opcodes (Code, Data, Value, Not supported) and its hold buttons. Upstream's imported files become sources the first time (`CheatSources.migrate`). Part D replaces these rows with the Mods & Cheats page.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 1 | `cheatsGame` is true for every game | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/CheatsUi.java` | 1 | `rows`: the Cheat files row is `CheatsBridge.filesRow` (the sources; the sheet, its pickers and their results are there) | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/CheatsBridge.java` | new | Peanuts-owned, in upstream's package (as `ModCheats.java`): the row, the sheet, request codes 83 to 86 through `LibrarySettings.result` | Peanuts' own file |
| `android/app/src/main/java/dev/nxnative/android/ModCheats.java` | (Peanuts' own) | `install` merges through `CheatSources`, upstream's imported files moved into sources first; a mod's own toggles are told by key; `\r` in a mod's `.enabled` is dropped | Peanuts' own file |

`CheatsUi.sheet` and `documentResult`'s branches are not changed; nothing opens the old sheet now. Peanuts-owned, new: `dev.peanuts.mods.CheatFile`, `CheatImport`, `CheatSources`, `CheatPick`; one line in `dev.peanuts.ui.LibrarySettings.result`. Tests: `peanuts/tests/test_cheat_loader.py` (`CheatLoaderJvmTest`), `peanuts/tests/test_mod_cheats.py`, `dm/tools/tests/test_android_cheats.py`.

### Mod menu Part D: Mods & Cheats on a game's page (2026-11-23, SPEC-mod-menu.md Package B 6)

Part C's Cheats rows and the Game tab's Mods section become one row, "Mods & Cheats", which opens a page in place of the game's page (`dev.peanuts.mods.CheatsPage`; Back returns, L1 / R1 switch its Cheats and Mods; its top stays while the rest scrolls under it): Show in the game (the in-game Mods tab of Part E), each cheat source with its credit, masters and the Restore Code line, its cheats in their groups with a switch and their kind and hold buttons as chips, and the Mods section (`dev.peanuts.settings.ModsSection`, each mod with "Next start", "Needs a build" or "Built"). Add takes a file or a folder (`dev.peanuts.mods.CheatImportUi` over Part C's `CheatPick`): one dialog for the game's version, another version, another game, a file without a build, or nothing found; a pick with romfs or exefs goes to the mod import. On the Thor the bottom screen explains the focused row. A start now passes cheats when a source is on (`CheatsBridge.wanted`); the game's old Cheats switch is the first state of the cheats that come with the app.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 1 | `cheats` asks `CheatsBridge.wanted` | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 4 | `build`: Mods & Cheats open builds its page instead (`CheatsPage.build`); `stepTab`: L1 / R1 switch its Cheats and Mods; the Game tab's `CheatsUi.rows` line is out (a comment says what it was); the Mods section's line opens `CheatsPage.entry` instead | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/CheatsBridge.java` | (Peanuts' own, Part C) | for the page: main's code size (`main.fixups.tsv` TEXT_END), the merge with every cheat's key, the toggles, `wanted` | Peanuts' own file |

Peanuts-owned: `CheatsPage`, `CheatImportUi` (request codes 83 and 84 when it started the pick, asked before `CheatsBridge` in `LibrarySettings.result`), `PeanutsPrefs.modsTab` (Show in the game), `SectionUi` made public, `ModsSection` (`view(..., install)`, `due`, `installPicked`, `listChanged`, the chips, Peanuts icons for its tiles and the bin), one line each in `SettingsPage.onBack`, `SettingsPage.lay` and `BottomScreen.home`, three icons from `design/peanuts-native/icons` (`pi_add`, `pi_mods`, `pi_warning`). Tests: `peanuts/tests/test_cheat_loader.py` (the hooks, the page's text against UI-RULES.md), `peanuts/tests/test_mod_cheats.py`.

### Mod menu Part E: the in-game panel's Mods tab (2026-11-23, SPEC-mod-menu.md Package C)

The in-game panel gets a Mods tab between Controls and General when the game has cheats or mods, unless Settings › Controls › Mods tab is off or the game's Show in the game (Part D) hides it. The tab (`dev.peanuts.mods.ModsTab`) has the merged cheats in their groups, each with a switch and a chip from the host's status, read twice a second while the tab shows (Part B's `Native.cheatStatus`, parsed by `dev.peanuts.mods.CheatStatus`): Running, the hold buttons, Not possible here (refused or never run, why on focus and in the details), Next start. It also has search from 15 cheats on, All off, a cheat's details (Y or a long press) in the app's dialog sheet, and the game's mods with "Restart the game" after a change. A switch goes to the host at once (`Native.cheatSet`) and is kept for the next start. The panel opens on the tab shown last. General keeps upstream's cheat switches only when there is no Mods tab. Controller: A switches, Y details, X All off, L / R tabs, B closes.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/SidePanel.java` | 7 | `TAB_NAMES` and `TAB_GENERAL` not final (`ModsPanel.opening` sets them); `open`: the tabs and the tab to open on (`ModsPanel.opening`); `build`: the Mods tab (`ModsPanel.build`); `general`: `cheatRows` only without the Mods tab; `padKey`: Y and X on the Mods tab (`ModsPanel.padKey`); `tabBar`: with five tabs each as wide as its label, and the tab text fit after the bar's layout (`ModsPanel.afterLayout`): a fifth of the panel left "Performance" too wide even at the fit's 10 sp, and the posted fit ran before the bar had its width at the first opening | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/ModsPanel.java` | new | Peanuts-owned, in upstream's package (as `CheatsBridge.java`): the tabs, the tab's build, the controller's Y and X, the restart of the game after a mod change | Peanuts' own file |
| `android/app/src/main/java/dev/nxnative/android/CheatsBridge.java` | (Peanuts' own, Part C) | `status`, `reload`, `set` and `restart` for the tab (`Native` is package-private) | Peanuts' own file |

Peanuts-owned: `ModsTab`, `CheatStatus`, `PeanutsPrefs.modsTabAll` (Settings) and `panelTab` (the tab shown last, in a prefs file of its own, `peanuts_panel`, because the game's process writes it), the Mods tab row in `LibrarySettings`, `SettingsSections` and `SettingsHelp`. Tests: `peanuts/tests/test_cheat_loader.py` (the hooks, `CheatStatus` in `CheatLoaderJvmTest`, the tab's text against UI-RULES.md).

### Mod menu Part F: a number field for Value cheats (2026-11-23, SPEC-mod-menu.md Package C)

A cheat that writes one plain number into the game's data (a Value cheat of `CheatFile`; a float keeps its words, a code cheat keeps its value) gets a number field in the in-game Mods tab: − and + by touch, left / right with the controller (held, the steps grow), A or a tap types a number in the app's dialog sheet. A number that differs from the file's is yellow with the file's own beside it, and the cheat's details (Y) have Reset. The player's source files are never changed. The number is kept per game in `<files>/cheats/<title ID>/values.tsv` (`dev.peanuts.mods.CheatValues`: the merged key, the number, its place in the cheat's words and the number the file had there). While the game runs, the cheat's block of the merged file is patched and the host reads the file again (Part B's `cheatsReload`, the switches kept); a start writes the kept number where the cheat still has the original one (`CheatSources.merge`). No upstream file changes, and no new native call.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/ModCheats.java` | (Peanuts' own, Part C) | `install` merges with the kept numbers (`CheatValues.read`) | Peanuts' own file |

Peanuts-owned: `CheatValues`, `CheatSources.merge(blocks, values)`, `CheatFile.describe(cheat, value)`, `CheatStatus.line(..., number)`, the field in `ModsTab` (its `focusSearch` steps on SidePanel's left / right). Tests: `peanuts/tests/test_cheat_loader.py` (`CheatValues` in `CheatLoaderJvmTest`), `peanuts/tests/test_mod_cheats.py`.

### Round 60, saves for each user: the Saves tab works on the save of the user picked on it (2026-11-23, issue #422)

Each user has a save of their own (`Users.saveDir`: the first user's is the game's save folder, another user's is `<save>_user_<uid>` beside it; the host's `dm_account_save_dir`), but Back up saves, Restore saves, Import save and Delete save data took `Folders.save`, the first user's folder, so an import meant for a second user replaced the first user's save (#422). With two or more users, or the save of a removed user, the Saves tab now shows a card for each above its rows, starting at the user playing now; the rows work on the picked user's save and their dialogs name the user. Copy to another user gives one user's save to another (theirs is backed up first). The device save (`<save>_device`) is the game's, every user's, as on the console: another user's save is their account save alone, a backup of it has no device part, a restore into it leaves the device save as it is, and the first user's save may take another user's and keep its device save (a plain folder without one is still refused, as before). Another user's backup or restore holds the game's own save lock, which a game start takes too, and a game start finishes a stopped restore into any user's save (one it cannot finish is left as it is and noted in the log: it stops no start). A backup's manifest gets a `user <uid> <name>` line, which older readers skip; Restore saves lists the picked user's backups first and says whose each is. With one user nothing changes.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/UserSaves.java` | new | the user cards, the picked user's folder (`save`), the words (`saveOf`, `noSave`, `yours`, `forWhom`, `deleteNote`, `restoreNote`, `label`), the order of Restore saves, the zip name, `ready` (a removed user's save is not restored or imported into), `locked` (the game's lock), Copy to another user | `// PEANUTS: new file` (in this package because SaveUi, SaveStore, Users, Folders and Ui are package-private, as `ResScale`) |
| `android/app/src/main/java/dev/nxnative/android/UserSaveDirs.java` | new | the users' folders beside a save (`others`), removed users' saves (`removed`), `recoverUsers`, a name in a file name; no Android classes | `// PEANUTS: new file` |
| `android/app/src/main/java/dev/nxnative/android/SaveUi.java` | 15 | `ready` and `run` package-private (Copy to another user); `UserSaves.save` for `Folders.save` in `ready`, `backup`, `exportTo`, `confirm` and Delete save data; `UserSaves.locked` around each backup and restore; the user named in the texts; `UserSaves.changed` after each operation; Restore saves' order and lines; the zip name. `gameRunning` keeps `Folders.save`: the game's lock | `// PEANUTS` per line; Delete save data inside its `PEANUTS begin`/`end` span |
| `android/app/src/main/java/dev/nxnative/android/SaveStore.java` | 8 | `Manifest.user` / `who`, written and read as the `user` line (the name with no control characters); `Backup.user` / `who`; `backupLocked` records the user; `restore` leaves the device part out of another user's save (a backup that holds only the device save is refused there) and lets the first user's save take another user's without one (`fromUser`); a block of helpers at the end (`userOf`, `accountOnly`, `fromUser`, the names), so the class still needs no other file (`dm/tools/tests`' saves, saf and packzip tests compile it alone) | `// PEANUTS` per line; the block `PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 2 | `gameTab`'s Saves tab: `UserSaves.picker` before the rows, `UserSaves.copyRow` above Delete save data, the folder line from `UserSaves.save` and kept on the picked user's (`UserSaves.where`) | `// PEANUTS` per line |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `saveDir`: after the game's own save, `UserSaveDirs.recoverUsers(dir)` under the lock just taken; its note goes to the log. Another user's save whose restore cannot be finished is left as it is, as SaveStore leaves it, and stops no start (the game may never open it, a removed user's never); the game's own still stops it | `// PEANUTS` |
| `dm/tools/tests/test_wiki.py` | 1 | Copy to another user in `UNDOCUMENTED`, as Delete save data: Peanuts Native's row, described in `peanuts/docs/FAQ.md` | inside its `PEANUTS` span |
| `android/app/src/jvmtest/java/dev/nxnative/android/UserSavesJvmTest.java` | new | whose a folder and a backup are, the user line read back and older manifests, the folders, the device save rules, stopped restores finished, the lock | `// PEANUTS: new file` |

Tests: `peanuts/tests/test_user_saves.py` (the JVM test, then the hooks and the words from the sources; the JVM half needs a JDK and is skipped on Windows, whose `File.renameTo` does not replace a file). `dm/tools/tests/test_android_saves.py`, `test_android_saf.py`, `test_android_packzip.py` and `test_android_users.py` are unchanged; `test_wiki.py` passes.

### Round 61, a user's saves in Settings › Users (2026-11-23, issue #422, part 2 on Round 60)

Settings › Users counted a user's saves from the app's own `saves/` folder by name, and Who's playing? looked there too, so a save in a folder picked in a game's Folders was not seen. Both now ask `UserSaves`, which looks in each game's real save folder (`Folders.save`, then `Users.saveDir`). The focused user's card has **Show saves** when they have any: the games with their save and its size; one opens that game's page on its Saves tab with this user picked (Round 60's cards).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 1 | `openOn(a, g, tab)`: the game's page at a tab (upstream's `open` always starts at its first) | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/UserSaves.java` | Round 60's file | public now, with `of` (a user's saves across the library), `has`, `bytes`, `size` and `open` | its `// PEANUTS: new file` |

Peanuts' own files: `dev/peanuts/users/UsersPage.java` (`saves` from `UserSaves.of`, Show saves), `WhoPlaysActivity.java` (`hasSave` from `UserSaves.has`), `peanuts/tests/test_user_saves.py`, `peanuts/docs/FAQ.md`.

### Game page Part A: the game at the left, its areas at the right (2026-11-23, design canvas page "Spielseite", variant A)

A game's page had four tabs cut by how the code is split (Performance, Game, Saves, Storage) and, on a wide window, a rail of sections inside a tab. On a
window 600 dp wide or more (the Thor's top screen, a tablet, a phone on its side) it is now the game at the left (cover, name, version, publisher, play
time, Play) and nine areas at the right as tiles that say what is set: Graphics, Mods & Cheats, Saves, Game options, Controls, Companion, Files, Help,
Advanced. A opens an area at the right, L1 / R1 step the areas, B goes back to the tiles (on the tile it came from) and to Home, Y plays (Mods &
Cheats keeps Y for a cheat's details). Every row gets a Peanuts icon of its own. Upstream still builds every row, value, dialog and switch: the port
builds its tabs off the page and the page moves their views into the areas by title (`GameAreas`; a row it does not know goes to the area of the heading
it was built under, with its emoji).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 5 | `build`'s first line: `GamePagePort.build`; its `wide` line: `&& !GamePagePort.harvesting()`; its sections line: every section while harvesting (one build has every row); `stepTab`: `GamePagePort.step` after Mods & Cheats' line; `openOn` (Round 61's line): `GamePagePort.at(t)` | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/GamePagePort.java` | new | Peanuts-owned, in upstream's package (as `CheatsBridge.java`): the harvest of the Performance and Game tabs (and Saves, Storage when their area shows), the facts the page shows, L1 / R1, the tab `openOn` names | Peanuts' own file |

Peanuts-owned: `dev.peanuts.ui.GamePage` (the layout, the game's panel beside the page's column as Settings' sidebar, the tiles, an area's groups, the D-pad between panel and page, Y), `GameAreas` (the areas, every row's area, group and icon), `CheatsPage.area` / `leaveArea` / `tileLine` (Mods & Cheats inside the area: its bar of Cheats | Mods and Add, no Back, no top that stays), `SettingsPage.onBack` and `lay` and `BottomScreen.home` call `GamePage.onBack` / `left`, 44 icons in `android/app/src/peanuts/res/drawable` (drawn in `design/peanuts-native/icons/icons.py`). A narrower window keeps upstream's page (Part B).

Tests: `peanuts/tests/test_game_page.py` (`GameAreasJvmTest`: the areas, the rows' places and icons, the tiles' lines; the hooks; a drawable for every icon).

### Game page Part B: the same areas on a phone (2026-11-23, on Part A)

A window narrower than 600 dp (a phone held upright) gets the page in areas too: Back, the cover with the name, the version, the publisher and the
play time beside it, Play across the width, then the areas as upright tiles in two columns (icon, name, two lines of what is set). An area is a page
of its own with Back, its name and the game's under it; Back goes to the tiles. No upstream file changes: `GamePage.used` is true for every window.

Tests: `peanuts/tests/test_game_page.py` (the phone's top, the area's Back, the upright tiles).

### Game page Part C: the second screen explains the area and the row (2026-11-23, on Part B)

On a device with a second screen (the AYN Thor), that screen follows the game's page as it follows Settings (`BottomScreen.explain`): with nothing in
focus the game, its play time and what is set in its main areas; a tile its area, its line and its rows with their values; Play what it starts; a row
what it does (`GameHelp`, one line for every row the areas know), its value now and, for a switch, Off | On, which flips it on the top screen too. A
value that changes (after its dialog) updates the explanation in place. Mods & Cheats' rows keep their own explanation. While a controller is
connected the explanation ends with its keys (A, Y, B, L R), as the bottom screen's own face buttons look; without one, none
(`BottomScreen.Explain.keys`, `BottomPanel.bindKeys`). `BottomPanel.bindExplain` now ends a fade still running, which took the card back to nothing when
two explanations came within a fade. No upstream file changes.

Tests: `peanuts/tests/test_game_page.py` (`GameHelpJvmTest`; the explanation, the keys only with a controller, the fade).

## A pack made on Windows on every thread

[Packing](../docs/reference/packing.md#a-pack-made-on-windows-keeps-most-of-the-pcs-threads-idle). Upstream hunks, each `PEANUTS(upstream-candidate)`-marked; nothing changes on macOS or Linux output, and no Vulkan chain file changed:

| File | Hunk |
|---|---|
| `dm/tools/patch_nso.py` | `in_parallel` starts spawned workers where there is no fork (`in_spawned`, with the new `dm/tools/rewrite_pool.py`); the pool helpers moved before the data blocks; the data block count, the scan (`scan_piece`) and the function analysis (`analyse_fn`, `Tracked`) through `in_parallel`. Output byte-identical (Minecraft Dungeons II's three modules); the file before is `rewriter_equiv/patch_nso.py.54b9ce16465e` |
| `dm/tools/nso_code.py` | `count_undecodable` (runs of `disasm_lite`), `data_blocks(map_pieces=)`; the file before is `rewriter_equiv/nso_code.py.11ae83f31593` |
| `scripts/pack_android.py` | each module's rewrite workers by its share of the code; `windows_shader_workers()` sets `DMSH_VK_WORKER` / `DMSH_VK_WORKERS` on Windows |
| `dm/gfx/tools/vk_android_win.py` | `--pool-worker`: the Windows adaptations in each shader worker |
| `dm/tools/docs_symptoms.py` | writes LF on Windows (it wrote CR LF, every line a change) |
| `dm/tools/tests/test_rewrite_parallel.py` | the SIGTERM test skipped without `os.killpg` (POSIX only) |

`dm/gfx/tools/split_pool.py` (Peanuts-owned) passes the pipes as handles on Windows. New: `dm/tools/rewrite_pool.py`, `dm/tools/tests/test_windows_parallel.py`.

### Round 26, a Build after an update keeps the shaders and modules that come out the same (2026-11-18)

Issue #120: a Build after a game update, an added DLC or an Import again translated every shader again, because upstream's delta update keeps an older library's
entry only with a profile manifest (`vk_delta.tsv`) of the build, and no Switch 1 profile has one. The shaders step now runs `dm/peanuts/reuse/shader_reuse.py`,
which runs `vk_android_build.py` in its process with a manifest of its own (the older library's entries that come out the same, in a copy of the profile folder),
then checks a translated sample (spread over the shaders' classes) against the older library; see [INCREMENTAL-BUILD.md](docs/INCREMENTAL-BUILD.md). The same
profile inputs alone are trusted only with the profile's own `pso_pairs.tsv`: without it the split's copy pads the vertex shaders, outside the inputs digest, and
the per-shader record decides. A vertex shader is kept only when the pixel shaders paired with it that the build makes (the absences validated against
the split left out) are those of the older library: their inputs pad its outputs. No file of the Vulkan chain changes (`vk_android_build.py --digest` is the same), so `DMSH_VK_CHAIN` does not move.

The rewrite step: a module's key covers the profile's whole `patches.py` and every `build` / `fps_decouple` row, so a profile that gained a game version rewrote
`sdk` and `subsdk*` again although their build IDs had not changed. `dm/peanuts/reuse/rewrite_reuse.py` records, after each rewrite, the part of what
`patch_nso.py` reads for the module's build ID (every patch file with a table at that build ID, as `patch_nso.py` merges them from all; the build rows and
`fps_decouple` rows it reads; the rewriter's files; the module's bytes) and the SHA-256 of its `patched.bin`. A later rewrite whose key moved keeps the module when
both are the recorded ones and writes the current key. `PN_REUSE=0` in the job's `env.txt` turns both off.

Measured on an AYN Thor (ACNH 3.0.3 with its DLC, test app, 2026-11-18/19): Import again 7 min 29 s → 2 min 15 s (shaders 2 min 34 s → 20 s, 9,570 of 9,766
kept, 196 translated to check them); a profile that gained shader pairs: 9,555 kept, 211 translated, the library byte for byte the one of a build with
`PN_REUSE=0`; a profile that gained a `build` row: `sdk` and `subsdk0` kept, `main` rewritten, the kept `sdk.patched.bin` byte for byte the one a build from
nothing makes with that profile. These ran on 0.1.4, before a review's changes (the `pso_pairs.tsv` rule, the sample by class, the paired pixel shaders a build makes). On 0.1.5 with the
code as it is: a full build 7 min 31 s, Import again 2 min 13 s (9,564 kept by the record, 202 translated to check them, all the older library's byte for
byte), and the library after Import again is the full build's byte for byte.

The shaders step keeps a copy of the last library it wrote in `no_backup/reuse/<title ID>/library/v-<V>/` (`shader_reuse.py keep_library`) and adds it to
`DMSH_VK_DELTA_FROM` for itself and `vk_android_build.py`'s delta path: a game whose pack's library is gone (the build deleted, another Build folder) keeps its
shaders all the same. Only this version's copy; at most 4 GB for every game together (`PN_REUSE_KEEP_MB`), the games built longest ago going first; none that
would leave less than 2 GB free. The same library listed twice (the pack's and the copy) counts once. The rewrite's record keeps a copy of each module's files
too (`rewrite_reuse.py record`, `no_backup/reuse/<title ID>/rewrite/<module>.files/`), and a pack without the module gets it back when its part and every file
are the recorded ones (`restore`), in place of a rewrite. The full check (`shader_reuse.py full_check`, `dev.peanuts.build.ReuseCheck`, PackService `checkKept`): after a build that kept shaders, every
shader is translated again later, while the phone charges and no game runs, and compared with the library; a library that differs is replaced by the full
translation. On the Thor (ACNH, `incremental-check.py new-folder`, 2026-11-19): a Build in an empty Build folder
with the app's caches kept took 1 min 16 s (a full build 7 min 55 s), the library and the modules byte for byte the full build's; the library copy is 96 MB.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 2 | The shaders step's tool is `dm/peanuts/reuse/shader_reuse.py` (the simulated engine keeps `vk_android_build.py`, which `FakeEngine` knows); `PN_REUSE_DIR` = `no_backup/reuse/<title ID>` beside `DMSH_VK_DELTA_FROM` | `PEANUTS` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` (the rewrite on the fast cores) | 2 | `PN_REWRITE_J`: the memory plan's workers when the worker command is there, else 1; an `env.txt` `PN_REWRITE_J` stays within the plan (`capped`), as `J` does | `PEANUTS` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` (the full check) | 26 | `checking` / `checkRunning` / `afterCheck` / `checkJob` (`save` and `publish` write and send nothing of the check's done job; `onTimeout` and the 20 s kill leave it done; its end leaves it no more the service's `job`, which a client that binds later is sent); a check's start never runs a job, and one that runs nothing is answered without one (a refused `startForeground(j)` marked a job that is not done paused "refused"), under the check's own notification, and while a worker's end is still to post under the one in the foreground with nothing removed or stopped; a refused check start leaves no `job`; `onStartCommand` takes ACTION_START with `ReuseCheck.EXTRA_CHECK` for a done job whose check is due (`check`, only with no worker and no worker's end still to post, a worker running `checkKept`, not sticky), and a job's start during the check stops it and runs once it has (`afterCheck`), and a pause meanwhile is that job's (`ACTION_PAUSE`: it stopped the check instead, and the job started anyway), its file written at once and its clients and notification told at the check's end (`pausedWaiting`: with a worker alive, a paused job's notification read "Waiting" and stayed); `work()` keeps `split/` while a check is due and writes the job's path beside `check.todo` (`ReuseCheck.remember`); before the tool runs, a job or a game that came meanwhile stops the check; `step()` with `checking`: no state of the job changed (no split set pending, no failed results dropped, no shader counts reset, no step progress), `--check` before the shaders step's argv, `check.log`, the Tail under a step `check`; `checkKept` (only while no game runs and the policy does not pause, with the device's remembered Go on anyway as a job's run has it (`heatTrusted`, #93: without it a phone whose SEVERE is not real ended the check at every start); a watcher interrupts the tool when a game starts or a job waits, again every 3 s while it runs, and a game asks `requestStop` once; the split goes once nothing is due; a check this job cannot make is dropped and one that failed counts a try, `dev.peanuts.build.CheckDue`; a notification when the library was replaced); a check asked after an app update (`apkChanged`) is dropped; the tool's exit code 3 (`full_check`'s DIFFER) ends the check, no tool failure; `Tail` writes no missing-shader count for the check; `note` while checking, for the check's job only; the check's own notification (`NOTE_CHECK`: under `NOTE` it took a failed or finished build's and removed it), which a job that takes the service over cancels, from the check's start to its end's post (`checking || checkRunning`: its finally works on for seconds); a build with code mods is not the check's job | `PEANUTS`; `PEANUTS begin`/`PEANUTS end` spans |
| `android/app/build.gradle` | 1 | `tools.zip` carries `dm/peanuts/reuse/*.py` | `PEANUTS` |
| `dm/tools/patch_nso.py` | 2 | `in_parallel` forks its workers itself where `_multiprocessing` is missing (the phone's CPython): `in_forks` (pipes, pickled results put back in order, the children killed on an error; the heap frozen while they run, `gc.freeze`, so that they share it; a failed fork's pipe closed; a child's output flushed; the children follow the worker's CPUs and nice, `follow_parent_cpus`, as nxpack_worker's game-yield watch moves only the worker's own threads). The output is the same; the file before it is in `dm/tools/rewriter_equiv/patch_nso.py.54b9ce16465e` (allow-listed: a byte copy of 0.1.7's file, main at 54b9ce16, since #177's second pass and #290's allocator cuts changed the rewriter; it follows every rewriter change on the branch this lands on, and the files before it count no more). Upstream candidate: yes | `PEANUTS(upstream-candidate)` spans |
| `scripts/pack_android.py` (the rewrite on the fast cores) | 2 | `pn_rewrite_worker`: an in-process rewrite's module in `DM_SPLIT_WORKER`'s worker process with `DM_REWRITE_J` = `PN_REWRITE_J` (its forks there, not in the app's process), its log and progress as `run_in_process`, the pipe read in a thread of its own so that a stop reaches the call within half a second (it waited for the worker's next line, which `in_forks` prints only as each child is done); a stop kills its process group; the call tries it before `run_in_process`, in `rewrite` and (0.1.8) in `rewrite_variants`, whose variant rewrite goes through the worker too (a `# PEANUTS` line; a failed or killed worker is an error, never a second try in this process) | `PEANUTS`; `PEANUTS begin`/`PEANUTS end` |
| `scripts/pack_android.py` | 3 | `pn_reuse()`; in `rewrite`, a module whose key moved is kept when `rewrite_reuse.keep` finds its part of the profile, its bytes and its `patched.bin` the recorded ones, and a module the pack has none of is put back from the app's copy of its last rewrite when `rewrite_reuse.restore` finds it the same; after `rewrite`, `rewrite_reuse.record` for each module (not for a mod's cross-module layout). Without `PN_REUSE_DIR` (a computer) nothing changes | `PEANUTS` |
| `dm/gfx/tools/shader_split.py` | 5 | `pn_split()`; `pooled` takes `pn` (a `split_reuse.Context`): before the scan it puts the kept results of unchanged plain files into the ScanCache and cuts the batches so that each kept file is one of its own, after it gives the new results to be kept; `split_tables` makes the context for the file jobs and, when a file scanned to check differs from its kept result (`split_reuse.Stale`), scans the files again without it. Without `PN_REUSE_DIR` (a computer) or with `PN_REUSE=0` nothing changes | `PEANUTS` |
| `dm/tools/tests/test_split_versions.py` (new) | 1 | upstream's targeted split of one version of a multi-version profile (as Mario Kart 8 Deluxe's 4.0.0 + 4.0.1 union): the direct and the targeted scan keep the full scan's outputs byte for byte; a shader moved to a file the map does not name, one first found in another named file, or a profile without `shader_optional.tsv` takes the full scan | `PEANUTS` (the docstring) |
| `README.md` | 1 | the contributors' paragraph: incremental builds | `<!-- PEANUTS -->` |
| `dm/gfx/tools/shader_split.py` (a review's fix) | 1 | `unsized` lets a `MemoryError` or an `ImportError` through, which `scan_file` makes the file's `('unreadable', why)` for this split: it read a container that did not open as the file as it is, a result `split_reuse.py` kept, so a decoder that failed once (no memory) left the file's shaders out of every later build | `PEANUTS` |
| `dm/tools/romfs.py` | 5 (one `PEANUTS(upstream-candidate)` span) | `walk` of a `.nup` or a RomFS image goes by the image's nodes; each entry's `is_dir` was a stat of its whole path, which a `.nup` resolved from its root (a walk of ACNH's 103,400 files took about 10 s on the Thor, and the split walks three times). The same names in the same order, `topdown` and a caller's pruning as before (`peanuts/tests/test_romfs_walk.py`); 20,000 files: 2.7 s → 0.02 s on a PC. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `android/app/src/main/java/dev/nxnative/android/StorageScan.java` | 2 | Settings › Storage lists each game's build cache, `no_backup/reuse/<title ID>` (the kept shader library copy and the records of `dm/peanuts/reuse`), as its own kind, not ticked: a cache of up to 4 GB together should not be invisible, and without it the game's next build takes as long as its first. Refused while Prepare runs, as every item | `PEANUTS` |
| `android/app/src/jvmtest/java/dev/nxnative/android/StorageScanJvmTest.java` | 2 | a game's cache is listed as a build cache, a folder under `reuse/` that is not a title ID is not | `PEANUTS` |

Tests: `peanuts/tests/test_shader_reuse.py`, `peanuts/tests/test_rewrite_reuse.py`, `peanuts/tests/test_rewrite_forks.py`, `peanuts/tests/test_split_reuse.py`, `peanuts/tests/test_romfs_walk.py`, `peanuts/tests/test_reuse_check.py` (with `CheckDueJvmTest`), `peanuts/tests/test_update_found.py`, `peanuts/tests/test_build_reuse.py`, `dm/tools/tests/test_split_versions.py`, `dm/tools/tests/test_android_storage.py`. Upstream candidate: the mechanism, yes (moceure's delta needs a Mac manifest; this needs none).

### Round 31, Yaz0 in C for the shader split (2026-11-19, GitHub issue #120)

Nearly all of a Nintendo game's shaders are in Yaz0 files (`.szs`, and `.bfres` members of SARC archives), and `shader_split.py` decodes Yaz0 in a Python loop
(`yaz0`). For Mario Kart 8 Deluxe 4.0.1 that loop was nearly all of the split: the 1,359 files that hold shaders are 752 Yaz0 streams, 5.5 GB that expand to
10.7 GB. `_nxyaz0` (`dm/peanuts/pack_worker/nxyaz0.c`, new) is the same loop in C, as a module of the Python home's `lib-dynload` like `_nxaes`. `yaz0` takes
its bytes when the module is there. The module returns None for every stream the loop stops on (the stream ends early, a back-reference reaches before the
start, a size the stream cannot reach), and also for a buffer that is not one run of bytes or a size there is no memory for (a review found both raised an
error instead), and `yaz0` then runs its loop on that stream, so a damaged file names the same error as before. Without the module
(a Mac, Windows, a Python without it) nothing changes.

The module is built by `dm/peanuts/pack_worker/build.sh` into the stage (`peanuts/scripts/ondevice-stage.sh <work dir> zbic` adds it to an existing stage),
`build.gradle` refuses a stage without it, and `peanuts_build.py` builds it on Linux for its own Python (`peanuts/.build/pymod`, on the pack step's
`PYTHONPATH`; `build_pymod`, shared with `_nxaes`). The shader reader is not a shader-cache input (`dmsh_chain.py` `FILES`), so no library version moves.

Measured (a PC under Linux, Python 3.14, the 4.0.1 dump of a `.nup` without add-on RomFS, `J=2 DM_SPLIT_TARGETED=1 DM_SPLIT_DIRECT=1`):

| | Python loop | `_nxyaz0` |
|---|---|---|
| Yaz0 of the test corpus (`test_split_yaz0.py`'s streams) | 23–27 MB/s | 1,400–1,600 MB/s |
| Yaz0 of the 752 streams of the 4.0.1 shader files (10.7 GB decoded, one core) | 15 MB/s | 670 MB/s |
| the direct split of 4.0.1 (`DM_SPLIT_DIRECT=1`, the phone's path) | 374 s | 30 s |
| the full scan of 4.0.1 (6,597 files; the fallback) | 544 s (Windows, 2026-11-18) | 148 s |
| the direct split of 4.0.1 on an AYN Thor (test app, 4 workers, the 0.1.4 packer stage with `_nxyaz0`) | 8:09 (the same APK without the module, 2026-11-18) | 16 s (twice: 16.3 s, 15.5 s) |

The package and the four tables of every run are byte-identical to a full scan of the same dump in Python (Windows), and every fifth of the 752 streams, decoded
both ways, gave the same bytes; the Thor's two splits too. In the direct split, Yaz0 is now about 8 of its 30 s; the rest is reading the 7.8 GB of the 1,359 files and scanning them.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 2 | `import _nxyaz0` (None without it), and `yaz0`'s first line: the module's bytes, else the loop as before | `# PEANUTS begin`/`end`, `# PEANUTS: ...` |
| `android/app/build.gradle` | 1 | the stage must have `lib-dynload/_nxyaz0.cpython-314-aarch64-linux-android.so` (`need`) | `// PEANUTS: ...` |
| `dm/peanuts/pack_worker/nxyaz0.c`, `build.sh`; `peanuts/scripts/peanuts_build.py`; `peanuts/docs/BUILDER.md` (Peanuts-owned) | | the module, its stage build, its PC build | |
| `dm/games/0100152000022000/README.md` | 1 | the note's line on the split's Yaz0 decoding, resolved | `<!-- PEANUTS -->` |
| `dm/tools/tests/test_split_yaz0.py` (new) | 1 | the module built with this machine's compiler against the loop: a corpus of runs, repeats at every distance, text and random bytes; a size that ends inside an operation; trailing bytes; every cut of a stream and references before the start (None, and the loop's error); 3,000 random streams; a size the stream cannot reach; bytes, bytearray and memoryview; a buffer that is not one run of bytes, and a size with no memory for it (None, not an error); the hook with and without the module | `PEANUTS` docstring |

Tests: `test_split_yaz0.py` (10; 8 skipped without a C compiler or Python's headers), every `test_split_*.py` with and without the module, `peanuts/tests/test_peanuts_build.py`.

### Round 32, a worker's end and a build's earlier states (2026-11-20, issue #120 review)

Three races the review of the incremental builds (pull request #150) found in code from before it. A job's start between a worker's end (its thread gone,
so `onStartCommand`'s `isAlive` check lets it through) and that end's post (`finished`) started a new worker, which the post then took for the one that
ended: `worker = null` forgot it, its notification read "Paused" with Resume, `stopSelf()` stopped the service under it, and a start after that found no
worker and ran a second one on the same job. The post now names its worker and leaves one started since alone. In `Prepare`, a game's builds share one
`job.json`, and the packer sends a client that binds whatever job it holds: a done or failed job of an earlier run, still held, could end a build that had
made a new job at once. Such a state is now one from before the run by its `"updated"` (job.json's as the run first read it), as a resumed job's own state
already was. And Prepare's automatic Try anyway restarted on a "failed" read from `job.json` before the packer's worker had ended: the worker's last save
wrote the job over the Try anyway, a start beside a worker that runs is dropped, and the end's message came after the restart. The restart now waits for
the run's end (the message that says no worker runs, at most 30 s; otherwise the build stops with the failure and its card's Try anyway), then reads
`job.json` as the packer left it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` (a worker's end) | 2 | `work()`'s end posts `finished(self)`; `finished(Thread w)` returns when `worker != w` | `PEANUTS` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/build/Prepare.java` (`earlier`: the states from before the run, `firstRead`;
`runEnded`; `link`, `Link.service` volatile, `Link.heard`). Tests: `peanuts/tests/test_reuse_check.py` (`WorkerEnd`; `Resume`: a job the packer still
holds, Try anyway once the failed run has ended). Upstream candidate: the `PackService` part, yes (upstream's own race).

### Round 33, the review round before dev 0.1.7 (2026-11-22, issue #120)

Rebased onto dev 0.1.7 (9afb633d). Since #177 (2590f2d2) `patch_nso.py` asks for its second pass (`DM_PATCH_FRONT`, when a module's patch area does not fit
before the base) with `sys.exit({'rerun_env': ...})` only where `DM_IN_PROCESS` is set, and only `run_in_process` ran it again. The phone's rewrite goes through
`pn_rewrite_worker` first, which set neither, so `patch_nso.py` took the `os.execve` path that Android refuses for a file in the app's data, and DAVE THE DIVER
stopped at "Rewriting the game's code" again. The worker's tool now sees `DM_IN_PROCESS=1`; its boot passes a rerun on as its last line and exit code 75, and
the tool runs again with those variables in a new worker, its output appended to the same log (one that asks again for the same fails). The rewriter's
equivalent is 0.1.7's file (main at 54b9ce16, with #177 and #290). The kept copies (the library's, each module's, the split's results) go under the 4 GB cap when they are made,
`PN_REUSE=0` writes nothing for a later build, and `shader_reuse.py` and `rewrite_reuse.py` hash their own source into what they record, as `split_reuse.py`
did. A job and a full check hold a lock on the game's build caches, which Settings › Storage takes before it deletes them.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `scripts/pack_android.py` (the rewrite on the fast cores) | 2 | `REWRITE_RERUN`, `RERUN_LINE`, `REWRITE_BOOT` passes a `rerun_env` on; `pn_rewrite_worker` runs the tool with `DM_IN_PROCESS=1` and again with the variables it asked for (`_rewrite_worker_once`), inside the existing span | `# PEANUTS begin`/`end` |
| `dm/tools/rewriter_equiv/patch_nso.py.54b9ce16465e` (replaces `.eaf706b807d5`) | file | 0.1.7's rewriter (main at 54b9ce16, with #177 and #290), byte for byte: `patch_nso.py` without the forks; it follows every rewriter change on the branch this lands on | allow-listed in `peanuts/upstream-unmarked.txt` |
| `android/app/src/main/java/dev/nxnative/android/StorageScan.java` | 1 | `delete` takes `reuseLock` for a game's build caches and leaves them when it cannot; `ReuseLock`, `reuseLock` (a file lock beside the folder, `no_backup/reuse/<title ID>.lock`) | `// PEANUTS`, `// PEANUTS begin`/`end` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` (the caches in use) | 4 | `work()` and `checkKept` hold `StorageScan.reuseLock` for their run, released in their `finally` | `// PEANUTS` (`checkKept` inside its span) |
| `android/app/src/jvmtest/java/dev/nxnative/android/StorageScanJvmTest.java` | 1 | a game's build caches stay while a build holds their lock, and go once it is released; the lock file stays | `// PEANUTS`, `// PEANUTS begin`/`end` |

Peanuts' own files, no marker: `dm/peanuts/reuse/shader_reuse.py` (`room`, `cap_bytes`, `dir_size`, `SPLIT_DIR`, `RULES`), `rewrite_reuse.py` (`RULES`,
`record` with `PN_REUSE=0`, `_copy` under the cap), `split_reuse.py` (`_cap`), `peanuts/docs/INCREMENTAL-BUILD.md`, `peanuts/docs/BUILDER.md` (a build on a
computer keeps nothing). Tests: `peanuts/tests/test_rewrite_forks.py` (`Worker`: a rerun, the same asked again, only the boot asks), `test_rewrite_reuse.py`
(`Review`), `test_shader_reuse.py` (other keep rules, the split's results first), `test_split_reuse.py` (past the cap), `test_reuse_check.py`
(`CachesInUse`), `StorageScanJvmTest`. Upstream candidate: the worker's rerun, with the worker.

### Fire Emblem Engage SDK alignment backport (2026-11-24)

`dm/tools/sdk_patches.py` removes the fixed Engage SDK row so the existing node-area and 2 MiB alignment rules can apply. The SDK matches the same cuts as Banana Native `android`. The edit and the [game note](../dm/games/0100A6301214E000/README.md#memory) carry `PEANUTS` markers. The patch index is generated. Take upstream's matching behavior at the next sync.
### Animal Crossing: New Horizons at 60 fps, a frame rate that starts a variant (2026-11-24)

The frame limit list's 60 fps cap of Animal Crossing: New Horizons 3.0.3 starts a variant of its code and game data: tmouh's "ACNH 60 FPS + SpeedFix" v1.4.5
(CC BY-NC 4.0, `dm/games/01006F8002326000/speedfix60/NOTICE.md`), its main IPS converted to `VARIANT_CUTS['60']` rows with the game's original bytes and its four
changed game files to rows of changed bytes that the pack step applies to the player's own files into `<pack>/60/romfs/`. Game owned (the default) is the game as
it is. A variant labelled `<rate>fps` is the general form (`dm/games/README.md`): `Profile.fpsVariant` picks it, `Pack.variantReady` checks the pack's `variant`
row, and `GameActivity` passes `DM_PATCH_VARIANT`, `DM_PRESENT_INTERVAL=display` and the overlay first in `DM_ROMFS_OVERLAY`. A pack without a complete variant
(another game version) starts Game owned with a line in the log and a note in the in-game panel.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `scripts/pack_android.py` | 5 | `rewrite_variants(..., modded)`: a build with code mods whose mod changed a variant's module gets no variant (the cuts assert the game's bytes) instead of a failed build (only for a real exit code: a worker the system killed, a negative code, still fails the build); the variant's rewrite through `pn_rewrite_worker` on the phone, `run_in_process` only without a worker; `variant_cut_builds`, `variant_overlays` (the variant's game data from `variant_romfs` rows, `pack.tsv` `variant` rows for complete variants only); the call and the rows | `# PEANUTS`, `# PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/Profile.java` | 1 | `fpsVariant(rate)`, `hasFpsVariant()` | `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/Pack.java` | 2 | `variants` from `pack.tsv` `variant` rows, `variantReady`, `variantRomfs` (never outside the pack) | `// PEANUTS`, `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 5 | `fpsVariantAtStart`, `fpsVariantMissing`; `settingsEnv` starts the variant only when the pack holds it complete, else Game owned; `DM_PATCH_VARIANT` and display pacing for it (over an aspect variant); its overlay first in `DM_ROMFS_OVERLAY`; the panel's note when it was missing | `// PEANUTS`, `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 1 | `presentOnly` false for a game with a frame rate variant; `fpsVariant`, `FPS_VARIANT_NOTE`, `FPS_VARIANT_MISSING` | `// PEANUTS`, `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java`, `SidePanel.java` | 1 each | the Speed section's and the panel's note for such a game | `// PEANUTS` |
| `dm/games/01006F8002326000/game.tsv` | 1 | `fps_limit_present 1`, `fps_modes 60`, `variant 60 main 60fps`, `variant_romfs 60 speedfix60/romfs.tsv` | `# PEANUTS` in the block's heading |
| `dm/games/01006F8002326000/README.md`, `dm/games/README.md`, `README.md`, `android/NOTICE.md` | 1 each | the 60 fps section, the key's row, the credit and the licence paragraph | `PEANUTS` |
| `dm/games/01006F8002326000/patches.py`, `speedfix60/main.tsv`, `speedfix60/romfs.tsv` | new | `VARIANT_CUTS['60']` with the data files' SHA-256 pinned (a change to either changes the game's rewrite key), the rows | `# PEANUTS` first line |
| `dm/games/01006F8002326000/speedfix60/NOTICE.md` | new | the CC BY-NC 4.0 notice: author, source, version, what was converted | allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `docs_patches.py` after the new `patches.py` | allow-listed already |

New files, no marker needed beyond their first line: `dm/tools/romfs_rows.py`, `dm/tools/ips_rows.py`, `dm/tools/tests/test_pack_android_variants.py`,
`android/app/src/jvmtest/java/dev/nxnative/android/FpsVariantJvmTest.java`. Peanuts' own: `dev/peanuts/ui/AboutData.java` (the credit in About › Licenses).
Tests: `test_pack_android_variants.py` (rows applied and refused, the IPS conversion, `variant_overlays`, ACNH's data, notice, credits and wiring, the JVM test),
`test_android_frame_rate_games.py` (ACNH: Game owned and 60). Upstream candidate: the general mechanism, yes; the data, no (CC BY-NC 4.0 is not GPL-compatible
for upstream's own tree, which is its decision).

### Release hardening 0.1.8, host (2026-11-24)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_sf.c`, `dm/host/hle.h` | 0 (inside the service hunks of the LEGO CITY UNDERCOVER round) | `sf_session_slot`: the slot of a host session handle, so `hle_audren_svc.c` no longer repeats `SF_H0` (`0xd0000`) | `PEANUTS begin`/`end` |
| `dm/host/hle_fpslock.c` | 1 | `dm_fps_cap_get` (the frame cap `vka_dev.c` `vka_floor_period_ns` paces the GPU clock floor by, added for 0.1.8) gets the marker it lacked, on the comment line already there (hle_fpslock.c:681), so `docs/agents/game-patches.md`'s line numbers stay | `PEANUTS` |
| `dm/host/tests/Makefile` | 0 (inside the `peanuts-host` block) | `peanuts-audren-svc`: `t_peanuts_audren_svc.c` (new) | `PEANUTS begin`/`end` |

Peanuts' own files, no marker: `dm/host/hle_audren_svc.c` (each mix's depth once a frame; a 64-bit channel-count product in `wb_len`), `dm/peanuts/peanuts_audiosync.c`
(`cfg` once, under a lock: the render thread and the game's thread can both be first). Upstream candidate: with the service.

### 0.1.8 hardening: the Android Vulkan replay and the shader tools (2026-11-24)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tex.c` | 1 | `vka_tex_b2t_mirror` forgets the draws' bound state after its compute pass (`vka_dyn_invalidate`, as `nf_pass` and the NaN scan do): it is recorded between the game's dispatches, and the next dispatch with the same descriptors as the one before the copy skipped its push (`push_same`) and ran with the mirror's two storage buffers bound. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_dlss.c` `dpass`, `dm/gfx/vk_android/vka_fsr3.c` `pass` | 1 each | the same for the DLSS stand-ins' compute passes (`DM_VK_DLSS` 2 and 3, the default, and FSR 3.1 at 4; `vka_dlss_scale` too), recorded mid-submission by `vka_exec.c` `dlss_eval`: `vka_dyn_invalidate` after each dispatch. The other compute passes that push descriptors already did (`nf_pass`, the NaN scan), or run only at the submission's end (`tiled_wb_record` from `vka_tex_writeback`; the next part or submission forgets the state), or record into the present's own command buffer. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_dev.c`, `vka_perf.c` | 1 each | the active frame cap's period as the shortest is one function, `vka_cap_period_clamp`: the GPU floor's period and the ADPF target had a copy of the rule each | `PEANUTS` |
| `dm/gfx/tools/ttdat.py` | 3 | a damaged DAT is a `ValueError`: a name whose parent is past the name table (its `IndexError` ended the whole split), a chunk stream that ends inside an op and a chunk header cut short (each left a whole range of the archive's files unscanned instead of one file) | `PEANUTS` (file header) |
| `dm/gfx/tools/vk_android_upgrade.py` | 1 | `descriptor_names`: SPIR-V that is no whole number of words, or whose instruction runs past the end, is a refusal (exit 3), not an `IndexError` (exit 1). The upgraded library of a good one is unchanged | Peanuts' own file |
| `dm/tools/tests/test_split_ttdat.py`, `dm/tools/tests/test_vk_android_upgrade.py` | 1-2 each | the damaged inputs above | `PEANUTS` |

### Upstream's player pages kept in docs/: links that reach them (2026-11-24, 0.1.8 release check)

`README.md` is Peanuts Native's front page and upstream's `.github/README.md` is gone (GitHub would show it in place of the front page); upstream's two player
pages are kept as `docs/banana-native-README.md` and `docs/banana-native-README.github.md`. `dm/tools/tests/test_docs.py` (every relative link resolves) failed
on 40 links since 0.1.1: the kept copies' links were relative to the repository's top, and upstream's pages linked `.github/README.md`. The docs added for 0.1.8
also lacked markers (upstream-update.sh's hunk check).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `docs/banana-native-README.md`, `docs/banana-native-README.github.md` | links, first line | relative to `docs/`; the credits link goes to the kept README | `<!-- PEANUTS: ... -->` first line |
| `AGENTS.md` | 1 | the Player pages link goes to `docs/banana-native-README.github.md` (the file stays at 1,500 words) | `<!--PEANUTS-->` |
| `docs/guides/README.md`, `docs/nxnative.md`, `docs/players/about.md`, `docs/players/features.md`, `docs/players/history.md`, `docs/players/how-it-works.md`, `docs/players/performance.md`, `docs/players/videos.md` | 1-2 each | "Back to the main page" and the credits link go to the kept copies | `<!-- PEANUTS: ... -->` at the line's end |
| `docs/reference/nvn-objects.md`, `docs/reference/threads.md` | 1 each | the `NVNsampler` entry and the Mystery Dungeon line, added for 0.1.8 | `PEANUTS(upstream-candidate)`, `PEANUTS` |
| `docs/reference/rendering.md`, `docs/reference/services.md` | 1 each | the texture registration entry; the three Android input entries (sensor rate, six-axis history, join screen) | `<!-- PEANUTS -->`, `PEANUTS begin`/`end` |
| `dm/games/010075101EF84000/README.md`, `dm/games/0100F9D023176000/README.md` | new | Stray's and Viewfinder's notes | `<!-- PEANUTS: a Peanuts Native profile ... -->` |

### 0.1.8 release check: markers on the hunks 0.1.8 added without one (2026-11-24)

`upstream-update.sh --check`'s hunk rule, run against upstream v0.3.26 (`0fa3de18`, the last upstream merge; the public history has no merge base with
upstream/android), found hunks added for 0.1.8 with no `PEANUTS` line and no `PEANUTS begin`/`end` span. Each gets a marker at the end of a line that is
already there (a `// PEANUTS: ...` or `# PEANUTS: ...` comment, or `(PEANUTS: ...)` inside a comment the line has), so no line moves and
`docs/agents/game-patches.md`'s line numbers stay. Comments only: no code, string or docstring changes (the C and Java files compare equal with comments
stripped, the Python files have the same AST).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/` `BuildCheck.java` 1, `DumpLayout.java` 5, `MainActivity.java` 1, `PickedNup.java` 1, `PrepareText.java` 12, `Profile.java` 3, `RomfsCheck.java` 3; `android/app/src/ondevice/java/dev/nxnative/android/` `DumpCheck.java` 1, `Job.java` 9, `Ondevice.java` 15, `PackPolicy.java` 1, `PackService.java` 8; `scripts/pack_android.py` 6 (`stage` lines); `dm/gfx/tools/shader_split.py` 1 (`stage`) | as listed | the build text in the player's words (3abd89ad, dab2da1e) | `PEANUTS` |
| `android/app/src/jvmtest/java/dev/nxnative/android/` `GameListJvmTest.java` 5, `LauncherJvmTest.java` 1, `NupJvmTest.java` 1, `PrepareTextJvmTest.java` 7; `dm/tools/tests/test_android_dumpmeta.py` 2 | as listed | the tests of that text | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java`, `Prefs.java` | 1 each | frame rate caps (bc6aac5e) | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Native.java` | 1 | `unpinThreads`: thread placement undone when the game is the top app again (b734c0fb) | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Updater.java`, `dm/tools/tests/test_android_outputs.py` | 1 each | Peanuts' own words on its screens (a4f7aedc) | `PEANUTS` |
| `android/app/src/jvmtest/java/dev/peanuts/mods/CheatLoaderJvmTest.java` | new file | cheats for every game | `PEANUTS` on its first line |
| `android/app/src/jvmtest/java/dev/peanuts/overlay/FrameStatsJvmTest.java` | 1 | the stats temperature labelled TEMP (c0ae14e7) | `PEANUTS` on its first line |
| `dm/gfx/nvn/hle_nvn.c` 1, `dm/gfx/nvn/nvn_obj.h` 1, `dm/gfx/tests/t_nvn.c` 1 | as listed | the NVNsampler layout agl hashes (g0giberry, #521) | `PEANUTS` |
| `dm/gfx/nvn/hle_nvn.c` 3, `dm/gfx/tests/t_dirty_mpfail.c` 4, `dm/gfx/tests/t_dirty_race.c` 2, `dm/gfx/tests/t_nvn.c` 2, `dm/tools/tests/test_vka_write_region.py` (new) | as listed | bounded WriteTexels dirty prep and coalesced region writes (ts-miller, #403) | `PEANUTS` |
| `dm/gfx/nvn/nvn_dirty.c` 3, `dm/gfx/tests/t_dirty_mpfail.c` 5, `dm/gfx/tests/t_dirty_race.c` 2 | as listed | #403's per-range count of protected pages and its two skips removed: LEGO MARVEL Super Heroes drew its streets as noise (#618) | `PEANUTS` |
| `dm/gfx/nvn/hle_nvn.c` | 1 | `nvnCommandBufferSetScissor` / `SetDepthRange` over two lines each, in the texture storage round (540d0cd6) | `PEANUTS` |
| `dm/gfx/vk_android/vka_perf.c` | 2 | the frame cap's period for the GPU floor and the ADPF target (ts-miller, #220; one function, `vka_cap_period_clamp`, since 2a65603b) | `PEANUTS` |
| `dm/tools/tests/test_vk_floor_period.py` | new file | the frame cap in the GPU clock floor (ts-miller, #220) | `PEANUTS` on its first line |
| `dm/host/hle_movie.c` | 1 | SDK 1.3.1's `movie::Buffer` getters without const (eb7883ad) | `PEANUTS` |
| `dm/host/hle_movie.c` | 1 | SDK 4's `Decoder::C2` (base-object constructor) take-over, found on Mario Tennis Aces (upstream candidate) | `PEANUTS(upstream-candidate)` |
| `dm/gfx/tools/vk_android_upgrade.py`, `dm/tools/tests/test_vk_android_upgrade.py` | new files | the in-place shader upgrade of a 0.1.7 game's library (3163d5cc) | `PEANUTS` |
| `dm/tools/tests/test_split_redengine.py` | new file | REDengine 3's shader caches (The Witcher 3) | `PEANUTS` |
| `dm/tools/tests/test_sead_rate.py` | 1 | each profile's patches.py run with its `__file__` (ec1eb2d9) | `PEANUTS` |

Allow-listed in `peanuts/upstream-unmarked.txt` instead: `dm/games/010075101EF84000/patches.py` (Stray: its bytes are in every Stray module's rewrite key,
`scripts/pack_android.py` `rewrite_keys`, so a comment would make every Stray build convert its code again) and `dm/games/01003D100E9C6000/vk_prewarm.bin`
(The Witcher 3's prewarm seed, binary, as the other seeds).

Left as they were: the hunks the check also flags that were unmarked before 0.1.8 (0.1.7 or earlier, no 0.1.8 line in them): `android/app/build.gradle`
(`option_patch` rows), `Profile.java` (option patches), `Prefs.java` `ownRate`, `SidePanel.java`, `ProfileOptionsJvmTest.java`, `SocZonesJvmTest.java`,
`android/app/src/main/assets/licenses/frame-step-clock-MIT.txt`, eight `dm/games` READMEs, `dm/games/010015100B514000` (`FPS-LICENSE.txt`, `game.tsv`),
`dm/games/0100A6301214E000/game.tsv`, `dm/games/game.py`, `hle_nvn.c` `nvnWindowGetPresentInterval`, `vka_tex.c` (one line), `dm/host/dm.h`,
`hle_fpslock.c` `limit_raw`, `loader.c` (two lines), `dm/host/tests/t_android_smap.c`, `dm/tools/docs_patches.py`, and the tests `test_android_soc.py`,
`test_fpslocker_plan.py`, `test_game_profile.py`, `test_option_patch.py`, `test_vka_tex_registration.py`.

### OCTOPATH TRAVELER II 1.1.1, Android section of its note

`dm/games/0100A3501946E000/README.md` (Banana Native's note for the profile) gets an `## Android` section, marked `PEANUTS:`, with what a PC-built pack and eight cold-start runs on an AYN Thor (Turnip 27.0.0-R2) showed: the profile plays at 60 fps, a first launch with no pipeline cache draws Hikari's opening green (the case of the rendering note on skipped draws), the system driver loses the device after New Game, and the stalls seen. No `game.tsv` key, shader table, seed or code changed; a prewarm seed of 918 keys was left out because the contributing rules keep seeds out of commits (offered on issue #515). The release list and the catalog row are not touched here. Upstream candidate: no.

### Unreal heap: 16 bytes for every small 16-aligned block, and markers for the 0.1.9 batch (2026-11-25)

PR #551 (intermission88, GitHub issue #455) makes the host's Unreal allocator ask malloc and realloc for at least 16 bytes when a 16-byte-aligned block is smaller than that (`malloc16_size`): jemalloc, which some Android builds use instead of Scudo, keeps an 8-byte size class at 8-byte alignment, and PhysX refuses a block that is not 16-aligned. The landing review added the markers the PR lacked.

| File | Hunks | What | Marker |
|---|---|---|---|
| `dm/host/hle_uemalloc.c` | 3 | `malloc16_size` and its calls in `alloc` and `realloc_aligned` | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_ue_heap_alignment.c` | 1 | the `malloc16_size` asserts | `PEANUTS(upstream-candidate)` |
| `docs/reference/memory.md` | 1 | the section "Small Unreal allocations only 8-byte aligned by the phone's malloc (Android)" | `PEANUTS(upstream-candidate)` begin/end |
| `dm/games/0100DE501433A000/README.md` | 1 | Tetris Effect: Connected's #455 entry | `PEANUTS` |

Upstream candidate: yes, a general fix with no game-specific branch; on Scudo and on Apple's allocator nothing changes. `docs/agents/symptoms.md` is generated (allow-listed) and current.

### Socket waits are native waits (2026-11-24, issue #610)

FINAL FANTASY RESONANCE's companion never had its load plan installed on 0.1.8: all 40 tries of the stop of all threads timed out. The game's Unreal
HttpManagerThread polls its wakeup eventfd every 100 ms from boot, and `hle_net.c` waited for it in host code outside a native wait, so the stop never
found that thread in game code ([docs/reference/threads.md](../docs/reference/threads.md#socket-poll-waits-are-native-waits)).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_net.c` | 3 | `sk_sleep_ns` (new): `dm_guest_sleep_ns` inside `dm_thread_native_wait`, for `sk_idle` and the co-op mixed poll's 2 ms sleep; `efd_wait`'s `pthread_cond_timedwait` inside `dm_thread_native_wait` | `PEANUTS(upstream-candidate)`, `begin`/`end` on the new function |
| `dm/host/tests/t_net_eventfd.c` | 2 | a `dm_thread_native_wait` that counts, and two checks: an eventfd Poll that waits and a Poll with nothing to wait on both enter a native wait and leave it | `PEANUTS(upstream-candidate) begin`/`end` |
| `dm/host/tests/t_net_coop.c` | 1 | a `dm_thread_native_wait` stub (the file links `hle_net.c` without `hle_thread.c`) | `PEANUTS(upstream-candidate)` |
| `docs/reference/threads.md` | 1 | "Socket Poll waits are native waits" | `PEANUTS begin`/`end` |
| `dm/games/0100606026F12000/README.md` | 1 | its line under "Found on this game" | `PEANUTS` |

Upstream candidate: Banana Native's `hle_net.c` has the same waits.

### MVGL archives with 24-byte data entries (2026-11-26)

The Hundred Line -Last Defense Academy- (`010093C0215B4000`) keeps its shaders in Media.Vision's MVGL archives (`*.nx64.mvgl`) in the 64-bit layout of Digimon Story Time Stranger, but each data entry is 24 bytes (u64 offset, u64 length, u64 stored length), not 16. `mvgl.py` did not take these archives as the 64-bit layout (their tables do not end at the data start with 16-byte entries), so it read them as the 32-bit layout and the split found only the 179 shaders in `main`. `data_entry` now tells the two entry sizes apart by where the tables end, 16 first, so Digimon's archives read as before. The split of The Hundred Line 1.2.1 finds 7,204 shaders (7,026 from the archives).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/mvgl.py` | 3 | `wide` also takes 24-byte data entries; `data_entry` gives the entry size; `Archive` reads the entries by it | `PEANUTS begin`/`end`, `PEANUTS` |
| `peanuts/tests/test_mvgl_wide.py` | 3 | `test_reader_24`: an archive with 24-byte entries reads, and `data_entry` gives 16 for the 16-byte one | `PEANUTS begin`/`end`, `PEANUTS` (a Peanuts-owned file) |

### FANTASIAN Neo Dimension

The [experimental profile](../dm/games/01001BB01E8E2000/README.md) registers the 1.0.0 and 1.0.2 executables. Its shader indexes come from 1.0.2; their generated files are listed in `upstream-unmarked.txt`. On the 0.1.9 release list (no readiness row); the note's Android section has the contributor's Thor run (#579), marked `PEANUTS begin`/`end`.

### Bring-up of FINAL FANTASY (Pixel Remaster) (2026-11-25)

The profile folder `dm/games/01000EA014150000/` is new: `scripts/build_ipa_from_nsp.py` with `dm/games/profile_guess.py`
wrote `game.tsv` from the game's survey and `shader_split.py` wrote the seven tables beside it (1,655 programs from the
v262144 update, `split: shaders: 1655`, no `[RED]`). The eight tables are as `shader_split.py` wrote them, and
`check-profiles.sh` passes with the profile in place (186 titles checked, exit 0). The game plays on a phone (see the
game note); its memory keys in `game.tsv` were
changed after crashes, and the shader tables are as generated, so the profile stays marked provisional.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01000EA014150000/game.tsv`, `dm/games/01000EA014150000/README.md` | new files | FINAL FANTASY (Pixel Remaster) `01000EA014150000`, build `v262144` (display 1.2.0): the generated provisional profile and its notes | `# PEANUTS: new profile, provisional`, `<!-- PEANUTS: new profile, provisional -->` |

The seven generated tables (`bf_want.tsv`, `pso_manifest.tsv`, `pso_pairs.tsv`, `shader_facts.tsv`, `shader_map.tsv`,
`shader_map.tsv.conflicts.tsv`, `shader_pairs.tsv`) are allow-listed in `peanuts/upstream-unmarked.txt`: they are data
tables read row by row and stay byte-identical to what `shader_split.py` wrote.

### The Hundred Line -Last Defense Academy-, a profile for Android (2026-11-26)

A new profile for The Hundred Line -Last Defense Academy- (`010093C0215B4000`, update v589824 = 1.2.1), written from a survey of the game files and a PC shader split (7,204 shaders; the split needs the 24-byte MVGL entries of the entry above). Packed on a Windows PC and played on a Retroid Pocket Nova (Turnip T30): the story to Day 1 and the first battle at 30 fps. The profile files are all new and it has no `patches.py`. The game holds itself to 30 fps; two reviewed `fpslocker` rows (main 1.2.1 only) let the launcher's frame rate choice of 60 apply, and 30 stays the default.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010093C0215B4000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines; the note's Android text in `<!-- PEANUTS begin: Android -->` / `<!-- PEANUTS end -->`; also allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/010093C0215B4000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` (read row by row) |
| `dm/games/README.md` | 1 | the game's table row | `<!-- PEANUTS: ... -->` in the row's last cell |
| `docs/agents/game-patches.md` | regenerated | the profile in the `fps_modes 30,60` and `fps_limit 30` rows | generated by `dm/tools/docs_patches.py` |

### Code mods: Play waits for the build with mods, and the first start of a new build backs the save up (issue #514, 2026-11-26)

After an app update, a game whose code mods' build had to be made again started as the game without its mods: Pokémon Brilliant Diamond read the
Luminescent Platinum save and wrote a new one over it about 11 s after the start, before its first picture. No launch path starts the game's own pack
now while code mods are on: Home's Play asks (`ModsSection.waitText`, `ModdedBuild.waitText`) and offers Play without mods after a warning, and a
frontend or a shortcut hands the game to Home's Play. The first start of another app version, pack or save folder backs the save up first
(`SaveStore.beforeNewBuild`, a `-before-update` backup that is never deleted).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 3 | `launch`: the card as asked (`asked`); the mods hook gates the start (`modsNotReady` in place of the toasts); `withoutMods` and `modsNotReady` after `playAnyway` | `// PEANUTS:` and `PEANUTS begin` / `end` |
| `android/app/src/main/java/dev/nxnative/android/FrontendLaunch.java` | 1 | `play`: code mods without a playable build open Home with the game (`home`), whose Play asks | inside the existing `PEANUTS begin` / `end` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 2 | `start`: `beforeNewBuild` after `saveDir`; the method after `isEmpty` | `// PEANUTS:` and `PEANUTS begin` / `end` |
| `android/app/src/main/java/dev/nxnative/android/SaveStore.java` | 2 | `when`: the `-before-update` label; `BEFORE_UPDATE`, `beforeNewBuild`, `sameAsNewest` | `// PEANUTS:` and `PEANUTS begin` / `end` |
| `android/app/src/jvmtest/java/dev/nxnative/android/LauncherJvmTest.java` | 2 | `beforeNewBuild` case | `// PEANUTS:` and `PEANUTS begin` / `end` |
| `docs/guides/saves.md`, `README.md` | 1 each | the backup before a new build; Play waits for the build with mods | `<!-- PEANUTS: issue #514 -->` |

### Home's views (2026-11-26, igawa6/peanuts-native#839)

Home shows the library in one of five views (`dev.peanuts.ui.HomeViews`): Grid, Row, Compact, Carousel and Covers, chosen with a View button beside Sort
(each press the next view, its name for a moment; held: all five at once) or in Settings › App › Look › Home view (`PeanutsPrefs.homeView`). Find,
Sort, View and Build all move into the header's row of buttons; on a phone held upright they sit in a dock at the bottom (`HomeDock`: it slides away
while the page scrolls down, Find turns it into a search field above the keyboard that filters as one types, the tabs stay pinned at the top). The
tabs are words over the accent's bar, as a game's page's. Row and Carousel are one strip of covers (`HomeShelf`: keys, swipes with a fling that
settles on a game and never wraps, a tap on another cover chooses it, TalkBack scrolls it); where no bottom screen shows the chosen game's card (a
phone, a tablet, the Thor with its second screen off, a TV: `BottomScreen.twoScreens`) its play time and its buttons stand at the large cover, and
Covers names the game a controller is on in a slim bar. Each cover's state is a round mark (`CoverMarks`), a build that runs the yellow pill with
the heavy hammer (`Hammer`) and its percent, a game without a profile the NO SUPPORT tape. One upstream line:

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 line (in the Peanuts block of `buildHome`) | `trailing.addView(dev.peanuts.ui.Library.headerTools(this))` | `PEANUTS begin` / `end` |

Peanuts-owned: `HomeViews`, `HomeShelf`, `HomeDock`, `CoverMarks`, `Hammer` (new), `Library`, `BottomScreen` (`twoScreens`, the change of it draws
Home again), `LibrarySettings` (the Home view row), `SettingsSections` (App › Look), `SettingsHelp`, `CtlPort` and `dev.peanuts.ctl` (`nav view=`,
`screen.home.view` and `chosen`), `PeanutsPrefs.homeView`, the icons `view_row`, `view_carousel`, `view_covers`, `stop` (`peanuts/scripts/icons.py`).
Tests: `HomeViewsJvmTest`, `peanuts/tests/test_home_views.py`; `test_home_filters.py` finds Find, Sort and Build all in the header's tools now.

### Switch 1 only: the Switch 2 profiles removed (2026-11-26, owner)

Peanuts Native supports Switch 1 games only. The 19 Switch 2 profiles (`dm/games/04*`; none shipped in `peanuts/release-titles.txt`) and the
host gates only those games used are deleted, and `peanuts/upstream-dropped.txt` keeps them out on every sync (`upstream-update.sh`,
[UPSTREAM.md 3.8](docs/UPSTREAM.md#38-dropped-upstream-content-switch-2)). A deleted upstream file has no hunk to mark; the edits that go with
the deletions are marked:

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/04*/` (19 folders), `dm/host/android/{dkb_wide,mkw_wide,oot_wide,mtf_size,pkp_aspect}.c`, `dm/host/tests/t_{dkb_wide,mkw_wide,oot_wide,mtf_size,pkp_aspect}.c` | deleted | Switch 2 profiles and their gates | listed in `peanuts/upstream-dropped.txt` |
| `dm/host/dm.h` | 1 | `OBS_PKP_*` (28-30), `OBS_OOT_WIDE`, `OBS_DKB_WIDE`, `OBS_MKW_WIDE`, `OBS_MTF_SIZE` (31-34) removed; the numbers stay unused | `// PEANUTS:` |
| `dm/host/tests/Makefile` | 2 | the five gate tests' run lines and rules | `# PEANUTS:` |
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles, Breath of the Wild (`01007EF00011E000`) first, not upstream's readiness-row list | `# PEANUTS:` |
| `dm/tools/tests/test_android_games.py` | 2 | `nxGames` must equal `peanuts/release-titles.txt`, start with Breath of the Wild and hold no `04` title ID | `# PEANUTS` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv`, `docs/agents/game-patches.md` | regenerated | the gates' switches gone; `DM_GFX_QUALITY` and `DM_RENDER_PCT` (render_cfg profiles only) internal | allow-listed (generated) |
| `android/app/src/jvmtest/java/dev/nxnative/android/AdvancedTableJvmTest.java` | 3 | the game-only friendly row is a fixture row for a Switch 1 title ID | `// PEANUTS` span |
| `dm/tools/tests/test_docs.py`, `dm/tools/docs_gallery.py` | 3, 2 | a link, games-table row or gallery row that names a dropped path is accepted (`peanuts/scripts/dropped.py`) | `# PEANUTS` |
| `dm/tools/tests/test_cheats.py`, `test_android_cheats.py`, `test_cheat_log_check.py`, `dm/host/tests/t_cheats.c` | several | the cheat files of Ocarina of Time and Fire Emblem Fortune's Weave read from `peanuts/tests/fixtures/profiles/` (or synthetic) | `# PEANUTS` / `// PEANUTS` |
| `dm/tools/tests/test_android_recommend.py`, `test_android_res_presets.py`, `test_android_scene_res.py`, `test_scene_res.py`, `test_android_profile_options.py` | several | presets, 3D scene, scene_arg, recommend and option rows from the fixtures, or the Switch 1 profiles that have them | `# PEANUTS` |
| `dm/tools/tests/test_android_gamelist.py`, `test_android_shader_delta.py`, `test_pack_android_builds.py`, `test_android_game_settings.py` | several | a romfs_check row and the delta manifest inline; Mario Kart 8 Deluxe's optional keys; fewer option rows | `# PEANUTS` |
| `dm/tools/tests/test_nsp_dump.py`, `test_nup.py`, `test_split_boot_nro.py`, `test_split_stream.py`, `test_split_viper.py` | several | a Switch 1 profile (Breath of the Wild, Super Mario 3D World) where a profile must exist | `# PEANUTS` |
| `peanuts/upstream-unmarked.txt` | 1 row | Mario Kart World's `vk_delta.tsv` row removed with the file | Peanuts-owned |

Left as they are (upstream text, no checker needs a change): `docs/reference`, `docs/agents` (other than the generated page), `wiki/`, the
`docs/banana-native-README*` pages, `dm/games/README.md`'s notes and table rows, `android/NOTICE.md`'s sections on the removed gates, and code
comments that name a Switch 2 game. The shared Switch 2 support (NVN2, Program-n and the Switch 2 dump layout, `Edition.java`, the `Switch2/`
storage folder name, `wide_shape.h` for `aspect_plan.h`, `boot_nro.py`) stays.

### Depth and stencil state set again in each render pass (2026-11-20)

Qualcomm's driver 512.676.53 (Adreno 740) loses the depth / stencil dynamic state at a new render pass; a pass that sets none of it because it equals the last pass's draws with other depth state (Pokémon: Let's Go's lit pass after its shadow pass came out black). The replay now forgets the cached depth / stencil states at each pass begin, on every driver ([the entry](../docs/reference/rendering.md#depth-and-stencil-state-lost-at-a-new-render-pass-on-qualcomms-driver-android)).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c` | 3 | `ds_forget` and its forward declaration; called at each pass begin unless `DM_VK_DS_PASS=0` | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_VK_DS_PASS` in the live table | `PEANUTS(upstream-candidate)` |
| `docs/reference/rendering.md`, `docs/env_switches.tsv`, `docs/agents/symptoms.md` | 1 each | the entry, the switch row, the regenerated symptom index | `PEANUTS(upstream-candidate)` (a span in the reference, in the row's and the index line's text) |
| `docs/advanced_settings.tsv` | 1 | the switch's row, written by `dm/tools/advanced_switches.py --write` | none: a developer row has no free-text column for one |

Upstream candidate: yes, a general fix with no Peanuts dependency.


## Qualcomm driver before 512.800: auto-disable DM_VK_DYN_FILTER (2026-11-26)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c`, `dm/gfx/vk_android/vka_auto.h`, `dm/host/tests/t_android_auto.c` | 1, 1, 3 | Default `DM_VK_DYN_FILTER=0` when `qcom_old` (Qualcomm driver version before 512.800); fixes scrambled blocks and speckles across draws on Qualcomm 512.762.41 (Adreno 750) in OCTOPATH TRAVELER | `PEANUTS(upstream-candidate)` |
| `docs/advanced_settings.tsv` | 1 | Update `DM_VK_DYN_FILTER` default text to name Qualcomm before 512.800 | generated / allow-listed in `peanuts/upstream-unmarked.txt` |
### Sea of Stars (`01008C0016544000`): base `v0` (`1.0.45861`), update `v983040` (`3.0.60151`), and Android memory/driver profile

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01008C0016544000/game.tsv` | 3 | `build` rows for `v0` (`1.0.45861`) and `v983040` (`3.0.60151`), `package v983040`, `shader_versions v0 v983040`; Android memory layout (`mem_reserve 0x498000000`, `mem_alias 0x400000000`, `mem_stack 0x80000000`, `app_pool 0xCD500000`); `recommend` Turnip on Qualcomm `< 512.800` | `# PEANUTS:` / `# PEANUTS begin..end` |
| `dm/games/01008C0016544000/README.md` | 4 | notes for `v0` and `v983040` union shaders, Android memory/stack findings, Turnip 20+ minute verification, and Qualcomm `512.762.41` test results | `<!-- PEANUTS: -->` |
| `dm/games/README.md` | 1 | Sea of Stars table row updated to `1.0.45861 / 2.0.59001 / 3.0.60151` | `<!-- PEANUTS: ... -->` |
| `dm/games/01008C0016544000/shader_optional.tsv` (new) | whole file | 1,543 `1.0.45861 (v0) only` keys dropped in `v786432`/`v983040` | `# PEANUTS:` header |
| `dm/games/01008C0016544000/readiness.tsv` (new) | whole file | `status playable`, `ram_gib 10`, and `library_caps.py` shader capability rows | `# PEANUTS:` header |
| `android/app/gradle.properties` | 1 | add `01008C0016544000` to `nxGames` so default APKs build with Sea of Stars | `# PEANUTS:` comment |
| `dm/games/01008C0016544000/{shader_map,shader_facts,shader_pairs,pso_pairs}.tsv` | generated | `v0` + `v983040` union tables from `shader_split.py` | allow-listed in `peanuts/upstream-unmarked.txt` |

### A texture filled before its first use takes over an image with older content (2026-11-24)

SPY×ANYA: Operation Memories (`010089B01AB44000`) lost letters from text it showed for the first time, from the end of its dash tutorial on, on the AYN Thor.
Unity makes its dynamic font atlas again over the same memory, with the same size and format, and fills it with one whole `WriteTexels` before its first use.
That first use took over the old atlas's image without reading the CPU-written note (`g_cpuw`). The re-read queue's half of the first fix (images, not serials,
in `g_redo`; `redo_forget_locked`) came in with 89e2a03a; this is the takeover half. Entry: `docs/reference/nvn-objects.md`, "A texture filled before its first
use takes over an image with older content (Vulkan replay)".

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tex.c` | 2 | a forward declaration of `rw_fallback_whole_locked`; `vka_tex_get` has a taken-over image (or a level child's parent) read again from its storage, its queued region writes dropped, when the texture's serial was noted CPU-written (`cpuw_take`) | `// PEANUTS(upstream-candidate)` |
| `docs/reference/nvn-objects.md`, `docs/agents/symptoms.md` | 1 each | the entry (between `PEANUTS(upstream-candidate) begin`/`end` comments) and its generated symptom line | as said |
| `dm/games/010089B01AB44000/README.md` | 4 | the note: the letters marked resolved, its first paragraph, the system driver's silhouettes seen again, a Found on line | inside the note's `PEANUTS` file |

Run: the fix's first form (`redo_add_locked` in place of `rw_fallback_whole_locked`, on 0.1.7) on the AYN Thor with Turnip, a new save over the same route
before and after (2026-11-21): before, `Talk to Becky` read `a to ec` and the controls panel lost its new letters; after, the panel, every objective and the
dialogue to `Return home` are whole, re-uploads 25 → 70, no red line. This form (2026-11-24, AYN Thor, a new game each): Turnip Gen8 V38 and the system driver
(Adreno build 69e13475cb), through the dash tutorial to `Talk to Becky`: the panel and the objective are whole on both, and Henderson's dialogue on Turnip;
both 30 fps, no red line but the "not yet on Android" ones; re-uploads 71 (Turnip) and 57 (system). The system driver still draws the characters as
silhouettes (open in the note, not this change). Not run: other games. No shader-chain file is changed.
Upstream candidate: yes, for every game.

### Hogwarts Legacy on phones: an opt-in thermal cap that says so, fewer saves of a large pipeline cache, Handheld on a 12 GB phone (2026-11-24, rebased on 0.1.8)

Hogsmeade on a Galaxy S24 Ultra (Adreno 750, Turnip Gen8 V39, 11 GB) did not hold 30 fps and froze for seconds. In 0.1.7 the launcher did not start the game Game owned (it ran uncapped, 24-37 fps, until the phone reached a severe thermal status with the GPU held at 231 of 1,000 MHz); 0.1.8's frame limit list (`fps_limit_present` counts, bc6aac5e) fixes that, and `fps_owned_default` stays as a safety net. The thermal cap read no thermal state on Android and did not reach a frame limit held by FPSLocker rows. Each pipeline cache save of 2 or 3 new pipelines copied and wrote the whole 72 MB cache and stopped the game for 2.8 s. Docked, the low-memory killer's bursts froze it for 1.2-3 s.

Review of the first version (igawa6, 2026-11-24): the thermal cap reached every game on Android with nothing on screen to explain a 30; the save wait was a hard-coded 600 s for every game, parts-only saves included. Now the thermal cap is opt-in per game (`thermal_cap 1` → `DM_THERMAL_CAP=1`; without it Android reads no thermal status, as before), the cap status has a fifth field (held for heat) that the in-game panel and the stats page show, the hold is logged, the state is sampled at any limit (no extra 30 s after a raise), the status is read at most once a second; the save wait applies only to a cache over 32 MB with 1 to 31 new pipelines, `DM_VK_PCACHE_SAVE_BIG_S` (150 s); the Handheld default leaves out devices with a built-in gamepad.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100F7E00C70E000/game.tsv` | 1 | `fps_owned_default 1` (a safety net since 0.1.8), `thermal_cap 1` | `# PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/FrameRateCaps.java` | 1 | `limited` counts `ownedByDefault` | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Profile.java` | 2 | `thermalCap`, column 43 | `PEANUTS` |
| `android/app/build.gradle` | 1 | `thermal_cap` as `NX_PROFILES` column 43 | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 3 | `DM_THERMAL_CAP=1` for a profile's `thermal_cap`; `heldForHeat` (the cap status' fifth); the stats page's `heldForHeat` and `capNote` | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 1 | `HEAT_TEXT` | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/SidePanel.java` | 2 | `refresh`: the held-for-heat line, for the frame limit list and the cap list | `PEANUTS` |
| `dm/gfx/vk_android/vka_perf.c` | 1 | the thermal manager looked up once from any thread (`th_status`); `dm_thermal_now` on iOS's scale (severe = serious), only with `DM_THERMAL_CAP` set and not 0, read at most once a second | `PEANUTS` |
| `dm/gfx/nvn/hle_nvn.c` | 3 | `thermal_capped`: opt-in on Android, its log line names the frame limit too; `dm_thermal_capped` for the host | `PEANUTS` |
| `dm/host/hle_fpslock.c` | 1 | `limit_raw`: a limit above 30 holds 30 while the thermal cap holds, the cap asked at any limit, the hold logged; weak `dm_thermal_capped` for the host tests (`DM_TEST_THERMAL`: the test's own) | `PEANUTS` |
| `dm/host/android/input_android.c` | 2 | `nxhost_fps_cap_status`: the fifth field, held for heat | `PEANUTS` |
| `dm/host/tests/t_fpslock.c` | 4 | `thermal_check`: `limit_raw` under the thermal cap | `PEANUTS` |
| `dm/gfx/vk_android/vka_pso.c` | 4 | `vka_pso_save`: a cache over 32 MB (`g_pc_bytes`, its last read or save) with 1 to 31 new pipelines waits `DM_VK_PCACHE_SAVE_BIG_S` (or `DM_VK_PCACHE_SAVE_S` if longer); parts-only saves, slow pipelines and the saves at suspend and at the end are not held | `PEANUTS` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 2, 2 | `DM_THERMAL_CAP` on Android; `DM_VK_PCACHE_SAVE_S`'s large-cache exception, `DM_VK_PCACHE_SAVE_BIG_S` (new) | `[PEANUTS]` in the text |
| `dm/games/README.md`, `dm/tools/docs_patches.py` | 1, 1 | the `thermal_cap` key | `<!-- PEANUTS -->`, `# PEANUTS` |
| `dm/games/0100F7E00C70E000/README.md` | 1 | Frame rate: Game owned since 0.1.8, the thermal cap, the Handheld default | `<!-- PEANUTS -->` |
| `android/app/src/main/java/dev/nxnative/android/ScreenMode.java` | 3 | `PREFER_HANDHELD_LOW_RAM`, `ownMode`, `builtInPad` (Hogwarts Legacy on a phone of 12 GB or less) | Peanuts' own file |
| `android/app/src/main/java/dev/peanuts/ui/GameControls.java`, `StatsView.java` | 1, 1 | `Host.heldForHeat`; the cap pill's "30 FPS (HOT)" | Peanuts' own files |

Tests: `dm/host/tests/t_fpslock.c` (new `thermal_check`: a limit of 45, 60 or 120 holds 30 while hot, 20 and 30 stay, no limit stays 0, the cap is asked at 30 and at none, a limit raised after cooling is not held, a frame step holds 30) and `t_resolution`, built with the NDK for arm64 Android and run under qemu (the version of `limit_raw` that skipped the check at 30 or less fails `thermal_check`); the Python suite and `env_switches.py --check` with the same results as on 0.1.8 itself. On the Galaxy S24 Ultra (first version), Hogsmeade, the same scripted minute of walking: before, interval 1, 16-37 fps, two 2.8 s freezes at pipeline cache saves of 4.5 s; Game owned, docked, interval 2 at 30 fps with four 1.2-3 s freezes at low-memory-killer bursts; Game owned, handheld, two minutes at 30.0 fps, interval 2 100 %, no frame over 135 ms, thermal status 1-2. Upstream candidate: yes (the thermal state, the limit and the cache saves are upstream's code).

## Gyro rotation follows every turn (GitHub issue #811, 2026-11-26)

A half turn between the two landscape sides (ROTATION_90 <-> ROTATION_270) changes no Configuration, so `onConfigurationChanged` never refreshed `Native.motionRotation` and the phone's gyro ran inverted. `dev.peanuts.display.RotationWatch` (a `DisplayManager.DisplayListener`, registered while the game screen is resumed) and `MotionRotation` (tells the host only a change) are Peanuts' own files.

| File | Hunks | What | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 6 | the `rotationWatch` field; `hostSetup`, `onResume`, `onConfigurationChanged` go through it instead of `Native.motionRotation(getDisplay().getRotation())`; `onPause` and `onDestroy` unregister it | `PEANUTS` in each line |

Tests: `peanuts/tests/test_motion_rotation.py` (wiring, and `android/app/src/jvmtest/java/dev/peanuts/display/MotionRotationJvmTest.java` on the JVM). Upstream candidate: yes, any Android host with phone motion has the same half-turn gap.

### A heat pause holds the step where it is, and goes on only once the phone has cooled (GitHub #803, 2026-11-26, on dev-0.1.9)

FINAL FANTASY RESONANCE on an AYN Odin 3 on its charger: the build paused at SEVERE, went on about 7 s later at MODERATE, and the code step began again from 0, 74 times in 4 hours. The pause itself was the kill: `PackService.policy` interrupted the tool (exit 130) and `work()` ran the step again from its start, which costs the shaders step and the split seconds (they keep their results) and the rewrite everything. Now a heat pause interrupts only the split and the shaders step; the other steps are held where they are (the hold file, `SIGSTOP`/`SIGCONT` of the rewrite's worker group, or a wait at the next progress line in process) and go on from there. The pause goes on at LIGHT or better, or at MODERATE after 2 minutes. From the second heat pause of a run the card and the notification put Go on anyway first, with a plain note; the Peanuts build card has its own Go on anyway button. Details: `docs/reference/packing.md`, "A heat pause began the code step again from 0".

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/ondevice/java/dev/nxnative/android/PackPolicy.java` | 3 | `COOL_MS`, `HOT_AGAIN_AT`, `HOT_AGAIN`, `heatStops`; `reason` with the pause's length (the five-argument one keeps the rule without a cool-down) | `PEANUTS` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 9 | `held`, `heatSince`, `heatPauses`, `heatRecheck`; `policy` holds or interrupts by `heatStops`, counts the heat pauses, re-checks the cool-down every 15 s; `hold`, `unhold`, `holdFile`; `PN_HOLD_FILE`; no hold left before a tool, after it, or at a stop; `waitWhileAuto` marks the job running after a step that could not be held; the notification puts Go on anyway first from `HOT_AGAIN_AT` | `PEANUTS` |
| `android/app/src/ondevice/java/dev/nxnative/android/Job.java` | 3 | `heatPauses`, `hotAgain`; `statusText` and `reasonText` ("goes on from where it stopped") | `PEANUTS` |
| `scripts/pack_android.py` | 3 | `held`, `wait_while_held`; `ProgressTee(hold=True)` for the rewrite in process; `_rewrite_worker_once` stops and continues the worker's process group | `PEANUTS` |
| `android/app/src/jvmtest/java/dev/nxnative/android/PackPolicyJvmTest.java`, `dm/tools/tests/test_android_packpolicy.py` | 3, 3 | the pause's length as a sixth field, `stops <step>`; the cool-down, the steps a heat pause stops, the service's wiring, the note's words | `PEANUTS` |
| `docs/reference/packing.md`, `docs/agents/symptoms.md`, `wiki/Heat-and-Battery.md`, `wiki/Troubleshooting.md`, `wiki/First-Start-and-Prepare.md` | 1 each | the entry and its symptom line; the pause rule and Go on anyway on the card | `<!-- PEANUTS -->` |
| `android/app/src/main/java/dev/peanuts/build/Prepare.java`, `BuildPipeline.java`, `BuildService.java`, `Upstream.java`, `dev/peanuts/ui/Library.java` | | `pausedLine`, `goOn`, `HOT_AGAIN`; `heatPaused`, `goOnOffered`, `goOnAnyway`; the queue's heat wait with the cool-down; `packGoOn`; the build card's Go on anyway | Peanuts' own files |

Tests: `dm/tools/tests/test_android_packpolicy.py`, `peanuts/tests/test_heat_hold.py` (a counting stand-in tool held in a worker and in process: it does not move while held, goes on to the end, and does not start again; a stop ends a held worker).

Upstream candidate: yes, for every game (the Peanuts card and queue parts excepted).

### In-game menus: a game menu at the left, a quick menu at the right (2026-11-24, on main 0.1.8)

Upstream's one in-game panel with five text tabs becomes two menus, as a console's: everything about this session at the left, everything that tunes
the running game at the right. The game keeps running behind both.

- **The game menu** (`dev.peanuts.ingame.GameMenu`): the game's cover, name, version and how long this session has run; Back to the game, Pause the
  game, Quick menu, Back up the save (the save the game runs on, copied while it runs, without SaveStore's recovery: the game's start recovered the save,
  so a marker beside it now is the host's own swap at a Commit, which only the host finishes; the host writes a save only by that swap, and SaveStore
  checks the save and its markers before and after the copy, so a Commit in between fails the copy, which is tried again), Button mapping, Share log;
  Stop the game set apart at the bottom, asked once inline (Keep playing first). The header and Stop stay while the rows scroll on a short screen.
- **The quick menu** is upstream's SidePanel with its tabs on a rail at the left (`dev.peanuts.ingame.Rail`): Performance, Display, Cheats, Mods,
  Controls, and the menu's own settings at the bottom (upstream's General without Pause, Stop and Back to the game). Cheats and Mods are two tabs now
  (`ModsTab.fill(..., part)`), each only when the game has some. The selected tab is a peanut-brown block across the rail that slides to the next one;
  up and down on the rail switch the tab, left from a row comes back to the selected tab. Its header has Back and the tab's name. Section heads are in
  capitals in peanut tan, a slider's label has its value at the right (`PanelPolish`).
- **Opening**: Home pressed, − and + held, Back and a swipe in from the left edge open the game menu; Home held (half a second, while still down), a
  swipe in from the right edge, a long press on the on-screen controls' button and the game menu's Quick menu row open the quick menu. Home pressed
  closes either; B in the quick menu goes back to the game menu when that opened it, onto its Quick menu row. Settings › Controller › In-game panel still decides whether Home
  and − + open anything. On a device whose Home is Android's (the AYN Thor: it goes to the launcher), the controller's own Back does what Home does:
  pressed the game menu with the selection shown, held the quick menu (`InGamePanel.backKey`); in the quick menu it goes one step back, and a Back made
  from an unused B or by the edge swipe goes on to `onBackPressed` as before. A tool that watches the keys (on the Thor an accessibility service with a
  screen swap on Back held) hands Back on as Android's own: that Back opens the game menu with the selection shown too while a controller is attached.
- **Icons**: a solid set for the rail and the game menu (`drawable/pis_*.xml` from `design/peanuts-native/icons/icons.py` SOLID, colours per state in
  `values/peanuts_ingame.xml`): at rest a muted grey with a muted banana, selected peanut cream with banana yellow.
- **Motion**: in 240 ms decelerating, out 180 ms accelerating, the scrim with them; a tab's rows come up 8 dp and fade in; all on translation and alpha
  with hardware layers (`dev.peanuts.ingame.Look`).
- **Feel** (`dev.peanuts.ui.MenuFeel`): a fine tick of the motor for each step of the controller's focus, a firmer one for a choice or a tab, through
  the launcher's own haptics (`Haptics`: its gaps, the system's touch feedback, battery saver and heat); soft menu sounds made in the app (a few
  milliseconds of a sine, no files), off by default. Both in the menu's own settings: Vibrate on each step, Menu sounds.
- **Console details**: Stop the game has the power sign. A tab's own action sits in the header beside its name with the controller's button (the Cheats
  tab's "X All off", `Rail.action`) instead of a row of its own. The yellow focus frame keeps clear of a row's first letter (`PanelPolish.inset`: a
  switch or list row reaches 10 dp into the side padding, its content 10 dp in) and shows on the short choices too (one line without a single-line
  scroll, which moved the frame out of sight); no grey veil of the system's under it. The focus coming into a track of choices lands on the chosen
  one, not the nearest (`PanelPolish.chosen`); in a list of choices (Console mode, the frame rate cap) each choice takes the row's width with its
  mark and text 10 dp in, so the frame keeps clear of them too, its mark a still one of the panel's (a ring, with a yellow dot when chosen). Right from the rail goes into the rows (the first in sight), not to the header's Back. Left from any row goes back to the rail's tab. A Value cheat's
  number takes the room between its − and + (a narrow menu narrows the number, + is never cut off), and a focused cheat is kept whole on the screen
  once its line opens.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/SidePanel.java` | 8 | `TAB_CONTROLS` not final; the constructor's `InGamePanel.frame`; `tabBar`'s `InGamePanel.rail`; `showTab`'s `InGamePanel.railFocused`; `open`'s `InGamePanel.slideIn` and `close`'s `slideOut` instead of upstream's two animations; `padKey`'s back key `InGamePanel.panelBack`; `look`'s `InGamePanel.laid` | `// PEANUTS` on each line |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 7 | `comboHeld` and the combination's TOGGLE through `InGamePanel.toggle`, the combination through `InGamePanel.key`; `onCreate`'s `InGamePanel.attach`; `dispatchKeyEvent`'s `InGamePanel.menuKey`; `onGenericMotionEvent`'s `InGamePanel.menuMotion`; `onBackPressed`'s `InGamePanel.back`; `runSave()` | `// PEANUTS` / `/* PEANUTS */` on each line |
| `android/app/src/main/java/dev/nxnative/android/SaveStore.java` | 3 | `backupLocked`'s recovery apart from its copy (`copyLocked`), and `backupRunning`: the copy of the running game's save without the recovery, refused while a marker of the host's swap is beside the save (before the copy and after its second scan); a copy that does not match the save while it changed is a changed save | the block `PEANUTS begin`/`end`; `// PEANUTS` per line |
| `android/app/src/main/java/dev/nxnative/android/InGamePanel.java` | new | Peanuts-owned, in upstream's package (as `ModsPanel.java`): the two menus, the keys, the backup while the game runs | Peanuts' own file |
| `android/app/src/main/java/dev/nxnative/android/ModsPanel.java` | (Peanuts' own, Part E) | the quick menu's tabs: Cheats and Mods apart, before Controls | Peanuts' own file |

Peanuts-owned: `dev.peanuts.ingame` (`GameMenu`, `Rail`, `Look`), `dev.peanuts.ui.MenuFeel`, `drawable/pis_*.xml`, `values/peanuts_ingame.xml`, the halves
of `ModsTab` and its header action, the heads, valued sliders and row insets of `PanelPolish`. Tests: `peanuts/tests/test_ingame_menus.py` (the hooks, the rail's order, the rows, the text against UI-RULES.md, the
icons against icons.py), `peanuts/tests/test_cheat_loader.py` (Part E's hooks in their new place).

### In-game menus as one menu: at the right over the game, or on the bottom screen with the game in full view on top (2026-11-24, on the in-game menus; two menus stay the default)

The player picks the layout once: Home's list asks at the app's start until one is picked (`dev.peanuts.ui.LayoutChoice`; Later asks once more at the
next start, then no more; a new player is asked at the start after the one with the first start's setup), with a picture of each (`drawable/pil_layout_*.xml`): Two menus (the game menu at the left,
the quick menu at the right; kept until one is picked), One menu at the right, and on a device with a second screen (the AYN Thor) Bottom screen (one
menu there), where the focus starts there. The menu's own settings change it later (Layout). `PeanutsPrefs.menuLayout` keeps both with when, the newer counts. One menu is a second
quick menu whose rail starts with Game (the game menu's rows, `dev.peanuts.ingame.GameRows`) above the quick menu's tabs; Home pressed, − and + held and
Back open it on Game, Home held (or the controller's Back held) on the tab shown last, L and R step over Game and the tabs, B closes it. On Game
its own header (the cover, the name, the version, this session's time) is the top, as in the game menu, without the tabs' header over it.

**At the right** (`InGamePanel.openRight`): over the game as the quick menu is, sliding in from the right edge. The swipe in from the right edge and the
on-screen controls' button open it (one hook at the top of `SidePanel.open`, `InGamePanel.instead`); the left edge is the game's.

**On the bottom screen** (`InGamePanel.openBottom`; without a second display now, the one at the right opens instead): the game stays in full view on
top, dimmed a little as behind the other menus (it runs on, but is not being played; a touch there closes the menu): a grey sheet slides up from the bottom edge (280 ms, decelerating) over what the screen shows (the game's live stats, a companion, Android's
launcher), its rail starting with Game (the game menu's rows, `dev.peanuts.ingame.GameRows`) above the quick menu's tabs. Home held opens it on the tab
shown last; on the stats page a faint grip (it moves with the pixel shifter) and a swipe up from the bottom edge open it on Game. L and R step over Game
and the tabs, B closes it (220 ms back down) and the screen is given back: its window (`dev.peanuts.ingame.BottomScreen`, a presentation that never takes
the input focus, so the controller stays with the game, whose keys go to the menu) goes when it has slid down, and at once when the game leaves the
screen. A touch sets a value directly, and the top screen shows its effect while the finger moves. Swipes on the top screen still open the menus there.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/SidePanel.java` | 2 | `rows()`: one menu builds the same rows; `open()`: `InGamePanel.instead` (with one menu at the right, what opens the quick menu opens that one) | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/InGamePanel.java` | (Peanuts' own) | the one menu at the right and on the bottom screen, their keys and stick, their slide, Layout in General | Peanuts' own file |

Peanuts-owned: `dev.peanuts.ingame.BottomScreen`, `GameRows`, `BottomMenu` (the grip and the edge), `Rail`'s Game, `PeanutsPrefs.menuLayout`,
`dev.peanuts.ui.LayoutChoice` and its line in `Library.fill`, `drawable/pil_layout_*.xml`, the grip on `GameScreen`'s Now playing page,
`Companion.second`, one line each in `dev.peanuts.ui.StatsView` (the grip) and `GameScreen` (the edge). Tests: `peanuts/tests/test_ingame_menus.py`.

### Quick menu button: a button of your own opens the in-game quick menu at once (2026-11-24, on the in-game menus; none set by default)

On a device whose Home belongs to Android (the AYN Thor: Home goes to the launcher and closes the game, Back opens the game menu) no button opened the
quick menu at once. Settings › Controls › Controller › Quick menu button takes one: the player presses it (`dev.peanuts.ui.QuickButton`). The app's start
asks nothing about it. A button games use (A, B, X, Y, the shoulders,
the sticks' presses, the D-pad, + and −) gets a warning first: while it opens the quick menu, the game no longer gets it. Home stays the game menu's
and, held, the quick menu's; Android's own buttons and the volume are refused. In a game the button opens the quick menu (with one menu: on the tab
shown last) and closes whichever menu is open; a button the menus move with keeps that job while one is open. The game menu's Quick menu row names it.
Kept in "peanuts" (`PeanutsPrefs.quickKey`), which the launcher writes and the game's process reads at its start.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `dispatchKeyEvent`: `InGamePanel.quickKey` after the controller's Back, before the combination | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/InGamePanel.java` | (Peanuts' own) | `quickKey`; the Quick menu row's value | Peanuts' own file |

Peanuts-owned: `dev.peanuts.ui.QuickButton`, its row in `LibrarySettings`, `SettingsSections` and `SettingsHelp`, `PeanutsPrefs.quickKey`. Tests: `peanuts/tests/test_ingame_menus.py` (QuickMenuButton).

### In-game menus: the review's fixes (2026-11-26, for 0.1.9)

The review of #678, #679 and #680, fixed on the merged branch before it landed in 0.1.9.

- **Back under the cover**: `InGamePanel.backKey` takes no Back down while the Preparing shaders cover shows (GameActivity passes `prewarmCover != null`),
  during a shader preparation boot (`ShaderCapture.active`) or while the controller applet's join screen is up (the host's state, as `CtrlScreen` reads it),
  so `onBackPressed` handles them before the menus as before: nothing under the cover, a preparation cancelled, the join screen cancelled.
- **Back up the save once at a time**: the row is ignored while a backup runs (`backingUp`, UI thread); two at once took the same name and temp folder.
- **A screen made again** while the game runs (GameActivity recreated): `attach` starts with `reset()`, the bottom screen's window first, every view and
  row the last screen made, the keys' state; a backup still running is left to end. The old screen's lifecycle callbacks act only while it is the current one.
- **The bottom screen's edge** (`BottomMenu.edgeRoot`, the root of `dev.peanuts.ui.GameScreen` while the layout is Bottom screen): watches the touches on
  their way and takes a gesture only once it is the swipe up, so a tap in the bottom 28 dp reaches the page (the strip over it took every touch).
- **The left edge's strip** reads the layout (two prefs files and the displays) only after a display was added, removed or changed, the screen's size
  changed or Layout was picked in the menu, not on each global layout (about twice a second).
- **The game menu's width** follows the screen's size (`GameMenu.width`). **The layout question** counts as asked once it shows, and takes no press in its
  first 600 ms (an A on its way to Home's list picked the focused card).
- **The bottom screen's focus frame** (the Thor run): keys drive that menu out of touch mode in SidePanel's eyes (`keyDriven`: opened with the controller, or a key since the last touch; `BottomScreen` reports a touch), so the first D-pad press moves; and its focus listeners (SidePanel's frame, the rail's, the ticks) follow it from window to window (`Look.focusListener`), so its frame shows on every opening.
- **Text**: Settings' help of Controller: in-game panel and Mods tab (the switch is under Settings › App since #827), the Mods tab rows of the game page and of Library settings, the Quick menu button's
  warning, the game page's Cheats row (`cheats_on`, overridden in `values/peanuts_ingame.xml`) and FirstImport's running line name the two menus;
  `wiki/Side-Panel-In-Game.md` (now The in-game menus), `wiki/Settings-Controls.md`, `wiki/Cheats.md` and `docs/guides/saves.md` describe them.
- **Tests**: `PanelPolish` keeps its inset rows in a weak set instead of a tag keyed by `R.id.pn_inset` (dropped), so `test_android_hud` compiles it
  alone again; `test_android_padpanel` finds the combination in `InGamePanel.key`. `peanuts/tests/test_ingame_menus.py` (ReviewFixes) checks each fix.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | (the backKey hook's line) | `InGamePanel.backKey(this, e, prewarmCover != null)` | `// PEANUTS` |
| `dm/tools/tests/test_android_padpanel.py` | 2 | the combination through `InGamePanel.key`; SidePanel's focus listener through `Look.focusListener` | `# PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/SidePanel.java` | 1 | `isInTouchMode` overridden: out of touch mode while `InGamePanel.keyDriven` (the bottom screen's menu driven by keys; Android refuses to leave touch mode on a display whose window has no focus, so the frame was missing after the first opening and the first D-pad press only found a focus) | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/SidePanel.java` | 1 | its focus frame's listener through `dev.peanuts.ingame.Look.focusListener` (kept from window to window: the bottom screen's menu joins a new window at each opening, and a listener added before the first window stayed with that window only) | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | `padPanelLabel`: by touch, the left edge for the game menu, the right edge for the quick menu (the Thor run found the old text) | `// PEANUTS` |

## Android 12 (API 31/32): the app installs and runs, games need Android 13 (2026-11-26, on dev-0.1.9)

The owner asked for Android 12 support for the app only, with no change on Android 13 and newer. minSdk is 31 in the normal build (`-PnxMinSdk=32` or `33` raises it; targetSdk unchanged). Every API 32+ call has an `if (Build.VERSION.SDK_INT >= 33) { the call as before } else { fallback }` guard, so Android 13 and newer run the same calls as before. Lint at minSdk 31 found 18 NewApi and 9 InlinedApi before, 0 and 0 after. Taken from Banana Native v0.3.41 (d54b922e, not yet in this tree): the `-PnxMinSdk` switch (default 31 here, 33 there), `Streams` (here public, and from API 33 it makes the platform call itself), the Rumble, Updater, PackService and Ondevice guards, and its `test_android_api31.py` source scan. Not taken: its lowered Readiness row (here the `android.sdk 33` row stays, so starting a game on Android 12 shows the readiness notice with an Android 12 note), the Languages guard (Peanuts has no `LocaleManager`), and the pack-stage scripts' android31 target (they make the shipped stage's binaries; the stage-019 libraries import nothing newer than API 24 symbol versions and resolve against the NDK's API 31 libraries, which `test_stage_libs_api31` checks with `PN_STAGE` set).

| File | Hunks | What | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 2 | `nxMinSdk` (31..33, default 31); `minSdk nxMinSdk` | `PEANUTS begin/end`, `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Streams.java` | new | `readAll`, `readUpTo`, `readInto`: the platform call from API 33, a loop below | `PEANUTS` in the class comment |
| `AdvancedSettings.java`, `DriverFetch.java`, `DriverZip.java`, `FixOffer.java`, `PackCheck.java`, `PackZip.java`, `GameActivity.java` (fonts) | 1 each (2 in AdvancedSettings and the fonts) | `readAllBytes()` through `Streams.readAll` | `PEANUTS` in each line |
| `Updater.java` | 4 | `readNBytes` through `Streams.readUpTo`; the typed `getParcelableExtra` from API 33; the installer receiver through `InternalBroadcast`; `confirmIntent` below API 33 | `PEANUTS`, `PEANUTS begin/end` |
| `android/app/src/main/AndroidManifest.xml` | 1 | the `INTERNAL_BROADCAST` signature permission, declared and requested | `PEANUTS begin/end` |
| `Rumble.java` | 2 | `VibrationAttributes` and `vibrate(effect, attrs)` from API 33, `vibrate(effect)` below | `PEANUTS`, `PEANUTS begin/end` |
| `Readiness.java` | 2 | the `android.sdk` row's reason (shown only when it fails); `failed(checks, fact)` | `PEANUTS` |
| `GameActivity.java` (start-up notice) | 2 | below API 33 with the `android.sdk` row failed, `android12Note` in place of the generic tail | `PEANUTS`, `PEANUTS begin/end` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java`, `Ondevice.java` | 1 each | the battery receiver through `InternalBroadcast`; no notification permission request below 33 | `PEANUTS` |
| `dm/tools/tests/test_android_driverzip.py`, `test_android_packzip.py`, `test_android_saf.py` | 1 each | `Streams.java` in the javac sources | `PEANUTS` |
| `dm/tools/tests/test_android_api31.py` | new | the source scan, the receivers (all through `InternalBroadcast`, its signature permission, the senders' package), `Streams`' Android 12 paths on the JVM, the lint gate (0 NewApi/InlinedApi, needs the Android SDK, `PN_SKIP_LINT=1` skips), the stage libraries (with `PN_STAGE`) | `PEANUTS` in the docstring |
| `README.md` | 1 | What you need: Android 12 (experimental) | `<!-- PEANUTS -->` |
| `dev/peanuts/ui/AboutPage.java`, `DriverActivity.java`, `Haptics.java`, `BottomScreen.java`, `Library.java`, `dev/peanuts/mii/MiiImport.java`, `users/WhoPlaysActivity.java`, `ctl/GameLink.java`, `build/BuildService.java`, `InternalBroadcast.java` (new) | | the same guards | Peanuts' own files |

Receivers: from API 33 `RECEIVER_NOT_EXPORTED` as before. Android 12 has no such flag and the plain 2-argument call would take broadcasts from any app, so there `dev.peanuts.InternalBroadcast.register` uses the 4-argument call with `${applicationId}.permission.INTERNAL_BROADCAST`, a signature-level permission the manifest declares and requests (its own name per application ID, so peanutsdev and the release do not clash). The senders are this app (Companion, AppScreens, Ctl, all with the package set), the system (battery: the system passes every permission check) and the installer's PendingIntent (explicit to this package, sent as this app). Below API 33 the updater also starts the installer's Intent only when it is `CONFIRM_INSTALL`, not aimed at this app and without URI grants (`Updater.confirmIntent`). `peanuts/scripts/check-min-api.py` reads the dex without the guards, so it stays a check at API 33 (`nothing newer than API 33`); the lint gate is the Android 12 check.

Tests: `dm/tools/tests/test_android_api31.py`; the javac tests that compile `Streams` callers (`test_android_driverzip.py`, `test_android_packzip.py`, `test_android_saf.py`, `peanuts/tests/test_first_import.py`, `test_mii_import.py`, `test_mii_editor.py`).

Upstream candidate: the `Streams` guard (the platform call kept from API 33) and the Peanuts-side guards, if upstream lowers minSdk.

### Trails in the Sky 1st Chapter: segment GPU timestamps (2026-11-26)

The game's dynamic resolution reads the GPU time between its frame's timestamp reports, which span submissions; with one time per submission (the default)
it held the scene at 800x450 of its 1600x900 targets. The profile key `gpu_timestamps segment` (upstream's, as Breath of the Wild uses it) fixes it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `docs/reference/frame-rate.md` | 2 | "GPU timestamps per submission segment": the opposite symptom (a dynamic resolution held at its minimum) and the game under Found on | `<!-- PEANUTS(upstream-candidate): ... -->` |
| `docs/agents/game-patches.md`, `docs/agents/symptoms.md` | generated | `dm/tools/docs_patches.py`, `dm/tools/docs_symptoms.py` | (generated) |

Peanuts' own files, no marker: `dm/games/01002C9022770000/game.tsv` (the key, with a `# PEANUTS:` comment) and its note. Upstream candidate: the reference
entry's new symptom; the key itself is this Peanuts-only profile's.

| `dm/games/01008C0016544000/{shader_map,shader_facts,shader_pairs,pso_pairs}.tsv` | generated | `v0` + `v983040` union tables from `shader_split.py` | allow-listed in `peanuts/upstream-unmarked.txt` |

Added `01008C0016544000` (`Sea of Stars`, `0.1.9`, `Alliance-Sky`) to `peanuts/release-titles.txt` and `peanuts/games.tsv` after 20+ minutes of verified 60 fps Turnip play on OnePlus 13R (`v983040`).

### Crisis Core –Final Fantasy VII– Reunion

The [base-game profile](../dm/games/01004BC0166CC000/README.md) registers an Android bring-up target. Its generated shader tables remain unmodified. The matching-bank test cleared the first station encounter; it did not test later progression. Landed for 0.1.9 (#578) with no readiness row, and on the 0.1.9 release list as a bring-up (in `nxGames` through `peanuts/release-titles.txt`); the first run washes out white with an empty pipeline cache on both Turnip builds (a skipped draw the game keeps), and the stock driver does not get past the title.

### NieR:Automata: a profile key for the pool-join cap (2026-11-26)

GitHub issues #394, #651: buffers in the game's 1.3 GiB pool lie across two placed parts that join to 288 to 368 MiB, past the replay's 256 MiB
`DM_VK_PLACE_JOIN_MB` default, so they were not joined and their draws skipped. A player's run with `DM_VK_PLACE_JOIN_MB=512` (6 GB phone): no "not joined"
line (4 before), 24 joins, the largest 192 MiB in 123 ms. The owner chose a profile key over a larger default for every game (a join holds the joined bytes
twice for a moment). game.tsv had no generic host-env default, so `place_join_mb` is a new scalar key, wired like the low-RAM keys but on every device.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/game.py` | 2 | `place_join_mb` checked (0 = not set, or 64 to 2048 MiB), `#define DM_GAME_PLACE_JOIN_MB` | `PEANUTS` |
| `dm/gfx/vk_android/vka_mem.c` | 1 | `join_cap()`: the profile's value as the default of `DM_VK_PLACE_JOIN_MB` (256 without it); the env line still wins | `PEANUTS` |
| `dm/games/README.md` | 1 | the key's row | `<!-- PEANUTS -->` |
| `docs/reference/memory.md` | 2 | "A range given to the GPU across two placed parts of a pool": the cap's profile default, NieR:Automata | `<!-- PEANUTS: ... -->` |
| `docs/env_switches.tsv` | 1 | `DM_VK_PLACE_JOIN_MB`: or the profile's `place_join_mb` | `[PEANUTS]` |
| `dm/tools/docs_patches.py` | 1 | the key's binding entry (`game` → `host`) | `PEANUTS` |
| `dm/games/010056B015FE8000/*`, `dm/games/0100B8E016F76000/*` | 2 each | `place_join_mb 512` (`# PEANUTS:` comment), the notes' rows and Found on | `PEANUTS` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Peanuts' own files: `dm/peanuts/profile/` (`PLACE_JOIN_MB` scalar, `place_join_mb` u32 after `low_ram_app_pool_mb`: the runtime profile schema changes,
so every title's profile.bin is regenerated with the APK, as for any new key), `peanuts/tests/test_place_join_mb.py` (the range, every real profile's macro,
the generic profile field, `join_cap` cut from vka_mem.c with the profile at 0 and 512 and the player's line set and unset). No rewrite key or shader input
changes: `place_join_mb` is not a build row (`pack_android.py build_rows`), and `vka_mem.c` does not feed `DMSH_VK_CHAIN`. Upstream candidate: the key, if
upstream wants a per-game join cap.

### Texture pool range and option groups (2026-11-28, #859, buinghia98)

Two of #859's seven commits; its ResolveDepthBuffer, fps-variant and log-panel commits land on their own, and its even frame pacing and `audio_follow`
are not taken. `tex_pool_range` (`DM_NVN_TEXPOOL_RANGE`): each texture pool takes at most that many IDs of the host's texture table, so the three
1,048,576-entry pools Ys X: Nordics uses in turn fit below the 2^20 IDs Vulkan's set 1 addresses (16384 there). Without the key nothing changes: a
registration takes base + ID with no line (the pick dropped every ID past 2^20 and added red lines for every game with large pools, which would have
undone dev's direct binds, 387973248). With it the limit is the pool's own, also in a reused finalized range, and the frame replayer's pools
(`nvn_dpool_base_set`) have none. `option_group <name> <label> <description>` with `group=<name>` on restart options: Game settings shows them as one
single-choice row, the in-game panel as radio buttons; a start takes one member at most. The profile line's column 44 (after `thermal_cap`); in the
options field `group=` is a `<key>=<value>` token from the 8th field on, written only when set, so options without a group keep their seven fields.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` | 3 | `texpool_range`, `texpool_init`, `texpool_reg_id` and the per-slot limits; `nvnTexturePoolInitialize` / `RegisterTexture` / `RegisterImage` through them; `bind_handles` (macOS): a red line for a bound ID past 20 bits, with the key only | `PEANUTS` |
| `dm/games/game.py` | 4 | `tex_pool_range` (0 or a multiple of 256 up to 1048576, `DM_GAME_TEX_POOL_RANGE`); `option_group` rows and `group=`: two to 15 restart members without `implies=`, 16 groups at most, shared option words within a group | `PEANUTS` |
| `dm/games/README.md` | 3 | the `tex_pool_range`, `option` and `option_group` rows, the options encoding | `PEANUTS:` (allow-listed table) |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | `DM_NVN_TEXPOOL_RANGE` | `[PEANUTS]` (allow-listed) |
| `dm/tools/docs_patches.py` | 1 | the `tex_pool_range` binding entry (`game` → `host`) | `PEANUTS` |
| `android/app/build.gradle` | 3 | `optionsOf` writes `group=`; `optionGroupsOf`; column 44 | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Profile.java` | 6 | `Option.group`, `OptionGroup`, `parseOptionGroups`, `groupMembers`, `groupChoice`, `shownGroups`; `parseOptions` reads `<key>=<value>` tokens; `buildOptionsEnv` one member at most; column 44 | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java`, `Prefs.java`, `SidePanel.java` | 2, 1, 4 | the group row and its dialog, `Prefs.gameOptionGroup`, the panel's radio buttons (`ID_OPT_GROUP` 6000) | `PEANUTS` |
| `android/app/src/jvmtest/.../ProfileOptionsJvmTest.java`, `dm/tools/tests/test_game_profile.py`, `test_android_profile_options.py` | 1, 1, 2 | group cases, columns 43 and 44, unknown tokens ignored | `PEANUTS` |

New: `dm/tools/tests/test_nvn_texpool_range.py`. Peanuts' own files: `dm/peanuts/profile/` (`TEX_POOL_RANGE` scalar, `tex_pool_range` u64 as the
layout's last field: the runtime profile schema changes, 0x5783cffc / 12208 bytes to 0x673dc538 / 12216, so every title's profile.bin is regenerated
with the APK, as for any new key). No rewrite key or shader input changes. Upstream candidate: option groups; the texture pool range only until the host
numbers pools by the IDs they use. Merging hold-895 (`nvn_dpool.h` small pools) meets this in `hle_nvn.c`'s texture pool Initialize / Register lines.

### Xenoblade Chronicles: Definitive Edition: `core_preempt lock`, `fps_limit 30` (2026-11-28, #641, #642, tapionallanaire)

About one boot in four crashed 1-4 s into `nnMain` on a corrupt heap: the game takes two threads of one core never to run at the same moment, as on Horizon.
`core_preempt lock` (`DM_CORE_LOCK`): a guest thread whose affinity is one core holds that core's lock (a first-come ticket lock) while it runs guest code,
gives it up at each SVC entry and native HLE wait, and takes it again at the SVC exit; a waiter of higher priority preempts the holder in guest code (SIGURG);
threads that may run on several cores run free. For the first 20 s only (`DM_CORE_LOCK_SECS`): held for good it cost 2-3 hitches of 70-100 ms in 5 min.
AYN Thor, Turnip v27.0.0-R1: 0 of 60 boots crashed. Only a profile with `core_preempt lock` (or `DM_CORE_LOCK=1`) takes the lock; `core_preempt on` / `off`
keep their meaning (`DM_GAME_CORE_PREEMPT` 1 / 0, now 2 for `lock`). Limits, in a comment at the wait loop: a holder that blocks in host code without
`dm_thread_native_wait` keeps its core's waiters waiting (no known path), and after a native wait the thread runs without the lock until its next SVC exit.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_thread.c` | 12 | `thr_t.preempt_req`, `thr_t.clk`; the per-core ticket locks, `core_lock_on` / `core_lock_take` / `core_lock_give`, the SIGURG preemption handler; taken at thread start and SVC exit, given up at SVC entry, native wait entry and `dm_thread_mark_host`; `DM_PREEMPT`'s default is `DM_GAME_CORE_PREEMPT == 1` | `PEANUTS` in each hunk |
| `dm/games/game.py` | 2 | `core_preempt` accepts `lock`; `DM_GAME_CORE_PREEMPT 2` for it | `PEANUTS` |
| `dm/games/README.md` | 1 | the `core_preempt` row: `lock` | `PEANUTS:` (allow-listed table) |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | `DM_CORE_LOCK`, `DM_CORE_LOCK_SECS`, `DM_CORE_SLICE_US` | `[PEANUTS]` (allow-listed) |
| `dm/tools/docs_patches.py` | 1 | the `core_preempt lock` binding entry (`game` → `host`) | `PEANUTS` |
| `dm/games/0100FF500E34A000/game.tsv` | 1 | `fps_limit 30`, `core_preempt lock` | `# PEANUTS:` |
| `dm/games/0100FF500E34A000/README.md` | 1 | the Android section: frame pacing, the boot crash, the Colony 9 roads (fixed by the `Road fix` option, #640), open items (black save thumbnails) | `<!-- PEANUTS begin/end -->` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

No rewrite key or shader input changes. Every other game is unchanged: with `core_preempt` off (the default) `core_lock_on` is false and each hook returns at once.
Upstream candidate: the lock, if upstream wants Horizon's one-thread-a-core rule for a game; a cheaper lock could make it every game's default.

### MT Framework ARC v7 archives with 64-byte paths (2026-11-28, #653, aldotms89)

Resident Evil 6's ARC v7 archives keep 0x50-byte entries (a 64-byte path); The Great Ace Attorney Chronicles' 447 keep 0x90-byte ones (a 128-byte path), and
no dump of it is here to split again. So its archives keep the reading they had: a consistent 0x90 table (printable, non-empty paths, entries in order and inside
the file) is taken at once, and any other 0x90 table is decoded the old way first (entries out of order or overlapping, as before); only an archive that reading
cannot decode (a struct, zlib or length error, each of which stopped the split before) is read as 0x50, and only if that table is consistent. SPK records are
yielded one at a time, so `mtarc_shaders` adds them to its list without a second list of the package.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 1 | `mtarc_members`: the strict table check at either width, the old 0x90 reading, the 0x50 fallback; `mtspk_shaders` yields | `PEANUTS(upstream-candidate) begin`/`end` |
| `dm/tools/tests/test_split_targeted.py` | 2 | `MtFramework`: both widths, malformed 0x50 tables refused, a 0x90 table out of order or overlapping still read | `PEANUTS(upstream-candidate)` |
| `docs/reference/shaders.md` | 1 | ARC v7 archives with short paths | `<!-- PEANUTS(upstream-candidate) -->` |
| `docs/agents/symptoms.md` | generated | `dm/tools/docs_symptoms.py` | (generated) |

No rewrite key or shader input changes (`shader_split.py` is not hashed into a library's stamp). Upstream candidate: yes.

### Scheduled offset jump tables through x18 (2026-11-28, #654, aldotms89)

Resident Evil 6's `main+0x7a352c` stopped the rewrite (`AssertionError: jump table 7a352c`): the compiler scheduled other instructions between the unsigned
guard (`cmp; …; b.hi`), the signed offset load and `br x18`, beyond the older resolvers' lookback. `jump_scheduled_offsets`, the last resolver, follows the
reaching definitions back from `br x18`, proves the index, the table (read-only, in bounds) and every destination (inside the unwind function), and
refuses a dispatch any branch enters past its setup; `analyse_fn` returns its dispatches as an eighth result, and after the workers' results are merged no
resolved table and no direct branch anywhere may enter one.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/patch_nso.py` | 5 | `jump_scheduled_offsets`; `scheduled_bounds` (FDE ranges, read once); the resolver called last in `analyse_fn`, its dispatches returned and merged; the check after the merge and the summary line (only when a dispatch is found) | `PEANUTS(upstream-candidate)` on each hunk |
| `dm/tools/tests/test_jump_copies.py` | 4 | `ScheduledOffsets` (the resolver); `ScheduledOffsetsRewrite` (the rewriter on a synthetic NRO with 1 and 2 workers; a branch of another function into the dispatch stops it) | `PEANUTS(upstream-candidate)` |
| `dm/tools/rewriter_equiv/patch_nso.py.d98ba837b4c1` | file | dev 0.1.10's rewriter (d98ba837), byte for byte | allow-listed in `peanuts/upstream-unmarked.txt` |
| `peanuts/tests/test_rewrite_forks.py` | 1 | `Wiring`: e13378e6's file is the first file of `CHAIN` (the files before later rewriter changes of the same output) without in_forks, and each has the current in_forks | Peanuts-owned test |
| `docs/reference/rewriter.md` | 1 | Offset jump tables with a distant unsigned guard | `<!-- PEANUTS(upstream-candidate) -->` |
| `docs/agents/symptoms.md` | generated | `dm/tools/docs_symptoms.py` | (generated) |

Rewrite key: `patch_nso.py` changes, and the file before it is kept as `rewriter_equiv/patch_nso.py.d98ba837b4c1` after a rewrite census (11 games, 13
builds, 39 modules byte-identical; the commit lists them), so existing packs stay up to date. Upstream candidate: yes.

### The table base between the check and the load in `check_before_copy` (2026-11-28, #863, Sed-El)

Crash Bandicoot N. Sane Trilogy puts the table base (`adrp rb, #page; add rb, rb, #imm`) between the `b.hi` and the `ldrsw` of a jump table whose index is
copied before the check. `check_before_copy`, tried only after every other form has failed, steps back over those two forms only (no other write of `rb`,
`add x9, x9, x10` for one) to the `cmp; b.hi`, and follows the writers back from the `cmp`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/patch_nso.py` | 2 | `check_before_copy(…, rb)`: the table base steps; `jump_offsets` passes `rb` | `PEANUTS(upstream-candidate) begin`/`end` on the body, a `PEANUTS(upstream-candidate)` comment on the call |
| `dm/tools/tests/test_jump_copies.py` | 1 | the table base between the check and the load; other writes of `rb` refused | `PEANUTS(upstream-candidate)` |
| `dm/tools/rewriter_equiv/patch_nso.py.aa0f78aee5ab` | file | the rewriter after #654 (aa0f78ae), byte for byte | allow-listed in `peanuts/upstream-unmarked.txt` |
| `peanuts/tests/test_rewrite_forks.py` | 1 | `Wiring.CHAIN`: the file after #654 | Peanuts-owned test |

Rewrite key: `patch_nso.py` changes, and the file before it is kept as `rewriter_equiv/patch_nso.py.aa0f78aee5ab` after a rewrite census (11 games, 13
builds, 39 modules byte-identical; the commit lists them), so existing packs stay up to date. Upstream candidate: yes.

### 0.1.10 release list: Mega Man 11 offers 60 only (2026-11-30)

Mega Man 11 runs fixed frames, so a 30 fps cap ran it slow on an AYN Thor with Turnip 27.0.0-R2 (2026-11-30). Its Peanuts-only profile now offers
Game owned and 60 only (`fps_modes 60`, `fps_limit 60`), and its build kit has a second history row. The pinned row follows from the test's harness.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | Mega Man 11's pinned caps: Game owned and 60 | `# PEANUTS:` comment line above the row |

### 0.1.10 release list: Mega Man 11 to Hades, twelve games (2026-11-30)

The owner put twelve games on the release list after their runs on an AYN Thor with Turnip 27.0.0-R2 (2026-11-30): Mega Man 11, Ori and the Will of the
Wisps, Europa, No More Heroes 3, Master Detective Archives: RAIN CODE, Captain Tsubasa: Rise of New Champions, Mina the Hollower, One Piece Odyssey Deluxe
Edition, The Binding of Isaac: Afterbirth+, AI: THE SOMNIUM FILES - nirvanA Initiative, DRAGON QUEST XI S and Hades. Captain Tsubasa's profile has no
display version, so its Game update cell is `1048576`; the others stay empty. No readiness rows are added. Nine of the notes belong to Peanuts-only
profiles, so only the three upstream notes are listed.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (126) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the twelve games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/0100713016CCC000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/01006C300E9F0000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/0100535012974000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |

### 0.1.10 release list: Hollow Knight and Hollow Knight: Silksong (2026-11-30)

The owner put Hollow Knight (#1125, rossmessing) and Hollow Knight: Silksong (#1150, rossmessing) on the release list once their frame rate caps
were timed on an AYN Thor (2026-11-30). Both have a display version, so the Game update cell stays empty. No readiness rows are added.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (114) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the two games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/0100633007D48000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/010013C00E930000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |

### 0.1.10 release list: SHIN MEGAMI TENSEI V: Vengeance (2026-11-30)

The owner put SHIN MEGAMI TENSEI V: Vengeance on the release list after its run on an AYN Thor with Turnip (2026-11-30; the run is in its note). It has a
display version, so the Game update cell stays empty. No readiness row is added.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (112) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the game's pinned caps, from its `game.tsv` frame rows | `# PEANUTS:` comment line above the row |
| `dm/games/010069C01AB82000/README.md` | 1 | the Thor run, on the release list | `<!-- PEANUTS -->` on each line |

### 0.1.10 release list: Bayonetta, Bayonetta 2 and Dead Cells (2026-11-30)

The owner put three profiles with Android records on the release list (2026-11-30): Bayonetta (#904, codetz7), Bayonetta 2 (#1016, codetz7) and
Dead Cells (#1056, rossmessing). All three have a display version, so the Game update cell stays empty. No readiness rows are added. ANIMAL WELL
(#1080) stays off the list for now: a `.nup` of it cannot be started (no RomFS; its note's Open item).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (111) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the three games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/010076F0049A2000/README.md` | 1 | on the release list | inside `PEANUTS begin`/`end` |
| `dm/games/01007960049A0000/README.md` | 1 | on the release list | inside `PEANUTS begin`/`end` |
| `dm/games/0100646009FBE000/README.md` | 1 | on the release list | inside `PEANUTS begin`/`end` |

### 0.1.10 release list: Kirby Star Allies, Bayonetta 3 and Xenoblade Chronicles: Definitive Edition (2026-11-29)

The owner put three profiles that landed for 0.1.10 on the release list ("add all three"): Kirby Star Allies (#566, intermission88), Bayonetta 3 (#846,
codetz7) and Xenoblade Chronicles: Definitive Edition (#641 and #642, tapionallanaire). All three have a display version, so the Game update cell stays
empty. No readiness rows are added.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (108) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the three games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/01007E3006DDA000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/01004A4010FEA000/README.md` | 1 | on the release list (was "Source only: not on the release list") | inside `PEANUTS begin`/`end` |
| `dm/games/0100FF500E34A000/README.md` | 1 | on the release list | inside `PEANUTS begin`/`end` |

### 0.1.10 release list: NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS (EU and US releases), Mega Man Star Force Legacy Collection and Untitled Goose Game (2026-11-29)

The owner put four profiles that landed for 0.1.10 on the release list ("add all four to release list too"): NARUTO X BORUTO Ultimate Ninja STORM
CONNECTIONS, its European release (#853, tapionallanaire) and its US release (Peanuts' own copy of that profile, in #853's landing), Mega Man Star Force
Legacy Collection (#884, ddagent) and Untitled Goose Game (#908, Alliance-Sky). The US release's `games.tsv` name is "... (US release)", as the Asian NieR
row is, so the catalog, the README and the issue forms do not show one name twice; its profile name is unchanged. No readiness row is added; Untitled Goose
Game keeps the `readiness.tsv` it came with (`status playable`, `ram_gib` and the shader feature rows).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (105) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the four games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/01005A20190A6000/README.md` | 1 | on the release list, with the US release (was "Not on the release list") | `<!-- PEANUTS: ... -->` |
| `dm/games/0100D2D0190A4000/README.md` | 1 | on the release list; booted unattended only | `<!-- PEANUTS: ... -->` |
| `dm/games/0100C99024EDE000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/010082400BCC6000/README.md` | 1 | on the release list, the readiness rows kept | `<!-- PEANUTS: ... -->` |

### 0.1.10 release list: Resident Evil 6, Ōkami HD, MotoGP 25, Bluey: The Videogame, DRAGON BALL FIGHTERZ and Crash Bandicoot N. Sane Trilogy (2026-11-29)

The owner put six profiles that landed for 0.1.10 on the release list without a further device run ("release list ok no need check"): Resident Evil 6
(#655, aldotms89), Ōkami HD (#986, darth0n3), MotoGP 25 (#841 and #1060, ridhanwara), Bluey: The Videogame (#1046, Filip722), DRAGON BALL FIGHTERZ (#530,
dnyan007) and Crash Bandicoot N. Sane Trilogy (#623, Sed-El). No readiness row is added; none of the six has a `readiness.tsv`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (101) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the six games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/01002A000CD48000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/0100276009872000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/01006C7021024000/README.md` | 2 | on the release list; the 12 GB run its Open asks for is still welcome (Open bullet reworded) | `<!-- PEANUTS: ... -->` |
| `dm/games/01008C2019598000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/0100A250097F0000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/0100D1B006744000/README.md` | 2 | on the release list; the 12 GB run its Open asks for is still welcome (Open bullet reworded) | `<!-- PEANUTS: ... -->` |

### 0.1.10 release list: THE HOUSE OF THE DEAD: Remake and 2: Remake, and Trails through Daybreak II (2026-11-28)

The owner put three profiles that landed for 0.1.10 on the release list: THE HOUSE OF THE DEAD: Remake (#790) and THE HOUSE OF THE DEAD 2: Remake (#792),
Sed-El, and Trails through Daybreak II (#581, tapionallanaire). No readiness row is added; Trails through Daybreak II keeps the `readiness.tsv` it came with
(`status bring-up` and its feature rows).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (95) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the three games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/010088401495E000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/01007A3024D10000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/0100F6701FED4000/README.md` | 1 | on the release list, the readiness rows kept | `<!-- PEANUTS: ... -->` |

### 0.1.10 release list: Cult of the Lamb, Super Smash Bros. Ultimate and OCTOPATH TRAVELER II (2026-11-28)

The owner put three more profiles that landed in 0.1.9 on the release list: Cult of the Lamb (#718, bryan-era24) and Super Smash Bros. Ultimate (#719,
bryan-era24), whose release-list commits were held back when they landed, and OCTOPATH TRAVELER II (#548, zelkibuilds, its Thor results). No readiness
row is added: the release titles need none. The cycle after 0.1.9 is 0.1.10 (owner, 2026-11-28), so the Xenoblade rows below say 0.1.10 too.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (92) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the three games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/01002E7016C46000/README.md` | 1 | Android section: on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/01006A800016E000/README.md` | 1 | Android section: on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/0100A3501946E000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |

### 0.1.10 release list: Xenoblade Chronicles 2 and 3 (2026-11-27)

The owner put Xenoblade Chronicles 2 and Xenoblade Chronicles 3 on the release list. Both profiles came with the upstream import; their Android runs on an
AYN Thor landed in 0.1.9 (#645 for 2, the test record; #639 for 3, the launcher's NACP language) but they were not added to the list then. No readiness
row is added: the release titles need none.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (89) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the two games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/0100E95004038000/README.md` | 1 | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/010074F013262000/README.md` | 1 | Android section (#639), on the release list | `PEANUTS begin`/`end` |

### 0.1.9 release list: eleven more games (2026-11-27)

The owner put eleven profiles that landed for 0.1.9 on the release list: One Piece: Pirate Warriors 4 (#714), FINAL FANTASY XII THE ZODIAC AGE
(#776), FINAL FANTASY (Pixel Remaster) (#802), Battle Brothers (#747), The Hundred Line -Last Defense Academy- (#752), DRAGON QUEST VII Reimagined (#575),
Sea of Stars (#659), FANTASIAN Neo Dimension (#579), CRISIS CORE –FINAL FANTASY VII– REUNION (#578), Batman: Arkham Knight (#657) and OCTOPATH TRAVELER
(#767). No readiness row is added: the release titles need none (`test_android_games.py` compares `nxGames` with the list, not with readiness rows).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (87), Breath of the Wild first | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the eleven games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/0100A9D01C446000/README.md` | 1 | Android: not run on a phone yet, on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/010057D006492000/README.md` | 1 | Android: the contributor's OnePlus 13R results (#767), on the release list | `PEANUTS begin`/`end` |
| `dm/games/0100ACD0163D0000/README.md` | 1 | Android: on the release list, Turnip only | `<!-- PEANUTS -->` |
| `dm/games/01004BC0166CC000/README.md`, `dm/games/01001BB01E8E2000/README.md` | 2 each | on the release list; FANTASIAN's Android section (#579) | `<!-- PEANUTS: ... -->`, `PEANUTS begin`/`end` |

Peanuts' own files, no marker: `peanuts/release-titles.txt`, `peanuts/games.tsv`, `peanuts/games.json`, `android/app/src/peanuts/res/raw/peanuts_games.json`,
`peanuts/docs/README.github.md`; `README.md`'s table and the issue forms are generated (`games_catalog.py`, `issue_forms.py`).

### BuildConfig.NX_PROFILES as one literal per game (2026-11-27)

At 87 games the launcher's profile table (`BuildConfig.NX_PROFILES`, about 71.7 KB) passed javac's 65,535-byte limit for one constant string, and the APK
did not compile (`Profile.java: error: constant string too long`). `build.gradle` now writes it as `String.join("\n", new String[] {...})` with one literal
per game (about 0.8 KB each), joined when BuildConfig loads. The value is the same; it is no longer a compile-time constant, which nothing needs.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 1 | `NX_PROFILES`: one literal per game, joined at class load | `// PEANUTS:` |

Upstream candidate: yes, for any build with enough games to reach the limit.

### Smooth Experience and Developer view (2026-11-26, issue #322)

Smooth Experience (Settings › App › Extras, off by default; its parts right under it while it is on) gives a start and play without logs and notices: the
game's cover and a breathing peanut in place of the log's lines until the first frame (`dev.peanuts.ui.StartCover`, GONE then), no "Preparing graphics"
notice (#322, its duplicate #389) and no skipped-draws notice; each hidden notice still goes to the log. The overlay keeps its own switches. Developer
view (Settings › Developer) shows the testers' toasts and the in-game menu's tool words as before; off, the toasts only testers need go to the log only
(a toast a player needs still shows) and the menu says the same in plain words (`dev.peanuts.smooth.PlayerWords`). It is on for an app installed before this version and off for a new install
(`DevView.installedBefore`, decided once).
`peanuts/tests/test_smooth_experience.py` lists every line.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 9 | `start`: `StartCover.add`; `tail`: `StartCover.tail` and its next look; `dispatchKeyEvent`: the failure card's pad; the "Preparing graphics" block and `skipShow`: the log line instead of the notice; the start's tester toasts with Developer view only (`DevView.startToast`: a switch nothing reads; environment lines not taken) | `// PEANUTS:` (the "Preparing graphics" lines inside its `PEANUTS begin` / `end`) |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | the ignored adb command's toast with Developer view only | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/SidePanel.java` | 4 | the two "DM_CTL is off" notes, the cap line and the frame generation state (`DevView.panel`, `DevView.frameGen`) | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/Lsfg.java` | 2 | "Not in this build" and the mode line through `DevView.panel` | `// PEANUTS:` / `/* PEANUTS */` |

### Round 65, the rewrite beside the split and the shaders (2026-11-28, issue #120)

The shaders step needs the split only; the pack step is the first that needs the rewritten code. On a phone with the memory for both (14 GB and more), the
rewrite step now runs in a process of its own while the split and the shaders run, and the pack step waits for it ([INCREMENTAL-BUILD.md](docs/INCREMENTAL-BUILD.md#the-rewrite-beside-the-split-and-the-shaders)).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 5 | the job loop: `nextStep` (past a rewrite that runs beside, never to the pack), `joinBeside` before the pack, `fail == BESIDE` goes on; `step()`: the rewrite started beside when `RewriteBesidePlan.allowed`; `stopBeside` in `work()`'s `finally`; `stopLeftover` before the loop; the fields and helpers | `// PEANUTS:` and `PEANUTS begin` / `end` |
| `android/app/src/ondevice/java/dev/nxnative/android/RewriteBeside.java`, `RewriteBesidePlan.java` (new) | - | the process (start, wait, stop, a leftover's end) and the decision and command (pure Java) | Peanuts' own files |
| `android/app/src/jvmtest/java/dev/nxnative/android/RewriteBesidePlanJvmTest.java`, `dm/tools/tests/test_android_rewrite_beside.py` (new) | - | the decision, the command and PackService's wiring | Peanuts' own files |

### Round 64, a damaged game file is found at the import, and a split that meets one says so (2026-11-24, GitHub issue #561)

Pokémon Legends: Z-A 2.0.2 on a phone stopped at "Finding the shaders" with `struct.error: unpack_from requires a buffer of at least 8725344222 bytes`
(`shader_split.py` `fb_field`, from `trpfs_jobs`), and the card offered Retry, which failed the same way every time. The update's `data.trpfs` had its right
size, its index near the end garbled: the update dump was damaged. The importer had never compared a plain NCA's bytes with anything (an NCZ's are rebuilt and
hashed whole), so the damage went into the `.nup` and came out later as a raw error. Now:

- The importer checks every plain NCA it writes from against the NCA's own hash layers (`dm/peanuts/import/nx_verify.c`, Peanuts' own): the fs header against
  its SHA-256 in the NCA header, a RomFS's IVFC levels and an ExeFS's hash table from the master hash down when the NCA is opened, and the data blocks as the
  writer reads them (`nx_sec_read_raw`; a patch's levels through the patched image, its base's bytes against the base's own levels). The CNMT's size and the
  NCA header's size of each content NCA are checked too; a container that ends before its last file keeps `nx_nca.c`'s message of #697. A mismatch stops the
  import before the `.nup` is complete (`<file>: the update v393216 is damaged: …`), which `dev.peanuts.build.Compressed.failure` turns into the player's words
  beside #697's cut-off file (one sentence shape: "<file> is damaged, so <game> was not imported. …"), with the game's sheet and no Retry
  (`BuildListener.FILE_DAMAGED`).
- Hashing the raw NCA whole against its CNMT SHA-256, as an NCZ is, was the other way: it reads every byte a second time (at a microSD card's speed minutes
  for Z-A's 15 GB). The hash layers cost only the hashing of bytes the writer reads anyway, spread over its worker threads.
- A `.nup` imported before this check still reaches the split. The FlatBuffers readers there check every offset against the file (`fb_u`, `fb_array`); an index
  that points outside its own file ends the split with `[RED] /<file>: the game file is damaged: …`, and `PrepareText.toolStopped` gives it `FIX_NONE` and the
  cause `game_file_damaged`, which `dev.peanuts.build.Prepare` turns into `FILE_DAMAGED`: no Retry.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 11 | `FbOutside`, `fb_u`, `fb_array`, `damaged` (one `PEANUTS begin/end` block); `fb_field`, `fb_vec`, `fb_refs`, `fb_root` through them; `trpfs_jobs`' two index reads in `try` with `damaged`; `trinity_shaders`' reads checked, its call in `scan_file` in `try` | `PEANUTS` per hunk |
| `android/app/src/main/java/dev/nxnative/android/PrepareText.java` | 2 | `CAUSE_DAMAGED` (public: `dev.peanuts.build.Prepare` reads it), `DAMAGED`; `toolStopped`'s case for the split's line | `PEANUTS`, `PEANUTS begin/end` |
| `android/app/src/jvmtest/java/dev/nxnative/android/PrepareTextJvmTest.java` | 1 | the damaged file's card: no Retry, its cause, the file in the player's words | inside the `PEANUTS begin/end` block |

Peanuts' own files, no marker: `dm/peanuts/import/nx_verify.c` (new), `nx_internal.h`, `nx_nca.c`, `nximport.c`, `nximport_cli.c` (`check` reads a plain
NCA through the check too), `CMakeLists.txt`, `HOOKS.md`, `tests/nsp_fixture.h` (the fixture's NCAs carry real hash layers and fs header hashes now),
`tests/verify_test.c` (new); `android/app/src/main/java/dev/peanuts/build/Compressed.java`, `Prepare.java`; `peanuts/tests/test_damaged_game_files.py` (new),
`test_compressed.py` (the damaged cases beside #697's cut-off ones), `test_nup_icon.py` (its build of `nup_meta_test` takes `nx_verify.c`).
The host's copy of `nx_nca.c` never sets a check (`nx_verify.c` is not in `android/host/CMakeLists.txt`'s `NSP_C`). Upstream candidate: the split's bounds
checks (general: any FlatBuffers index); the rest is Peanuts' importer.

Follow-up (2026-11-28, before 0.1.10): a good The Legend of Zelda: Echoes of Wisdom base was refused ("hash level 5 of its RomFS does not match its
checksum"). Its RomFS is compressed, and its IVFC levels are sized for the decompressed data (8.0 GB: level 5 has 958 blocks of 16 KiB), while they hold the
hashes of the data as stored (5.4 GB: 350,822 blocks, whose hashes fill 686 of level 5's blocks). The other 272 blocks are zeros, and level 4 holds zeros for
them, not their hashes; the console never reads them. `nx_verify.c` checked every block of every hash level; now only the blocks that hold hashes the next
level uses (the data level's check was already right: the stored bytes match level 5). `tests/nsp_fixture.h` can size the IVFC levels for more than the data
(`fx_ivfc_slack`), and `verify_test.c` imports such an LZ4 base and its update (the unfixed check refuses them with Echoes of Wisdom's message) and still
refuses a byte flipped in its stored data or in a used level 5 block. Peanuts' own files, no marker.
## NVN BGR5A1 on Android (2026-11-26)

NVN_FORMAT_BGR5A1 (0x97) had no Vulkan format; NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS samples one such texture. Found while taking over the draft igawa6/peanuts-native#637 (codetz7).

| File | Hunks | What | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tex.c` | 1 | NVN BGR5A1 (0x97) → `VK_FORMAT_A1R5G5B5_UNORM_PACK16` in `fmt_ent_of` | `PEANUTS` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1, 1 | the entry "A material's body invisible or black: NVN_FORMAT_BGR5A1 had no Vulkan format", and its line in the generated index | `PEANUTS` / generated |
## NVN games with an OpenGL UI on Android (2026-11-26)

NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS draws its UI with OpenGL through EGL into a texture NVN samples. Taken over from the draft igawa6/peanuts-native#637 (codetz7) and split by scope.

| File | Hunks | What | Marker |
|---|---|---|---|
| `dm/host/hle_bigstack.c` | 3 | the big-stack entry copies the caller's first two stack slots (a 9th and 10th integer argument: `glTexImage2D`) onto the host stack (codetz7's change), and its comments say so. Every game: any big-stack wrapper of a function with stack-passed arguments | `PEANUTS` |
| `dm/host/hle.h` | 1 | `HLE_FORCE_BIG`'s comment: two stack slots carried over | `PEANUTS` |
| `dm/host/tests/t_bigstack.c` | 4 | a ten-argument take-over through the switch and on the direct path; the call helpers use `PLAT_ASM_SYM` (ELF too) | `PEANUTS` |
| `docs/reference/memory.md` | 1 | "Host calls on small guest stacks": the two stack slots | `PEANUTS` |
| `dm/gfx/nvn/hle_nvn.c`, `dm/gfx/nvn/nvn_obj.h` | 7, 2 | GL interop entry points: `nvnTextureBuilderSetGLTextureName` / `GetGLTextureName` (the texture takes the GL texture's description, no storage; bound to its serial at `TextureInitialize`, released at `Finalize`), `nvnSyncInitializeFromFencedGLSync` (a sync fenced by a GL layer handle, `fenced` 3, waited for in `QueueWaitSync` and `SyncWait`), `nvnSyncCreateGLSync`; weak GL layer functions whose defaults refuse with a red line. Every game, inert unless called. Upstream candidate: yes | `PEANUTS begin` / `PEANUTS` |
| `dm/gfx/vk_android/vka_gl.c` | new file | EGL and the called GL functions forwarded to the system's OpenGL ES (big host stack, host FPCR); the GL side of the interop: AHardwareBuffer-backed GL textures that take the game's texture name, EGL fences (GL to NVN), the layer's own GLsyncs waited for on the CPU (NVN to GL). Inert until a game calls `eglGetDisplay` | `PEANUTS` |
| `dm/gfx/vk_android/vka_glattr.h`, `dm/host/tests/t_android_glattr.c` | new files | what the GL layer changes in the game's EGL API and attribute lists, and its test | `PEANUTS` |
| `dm/host/tests/Makefile` | 2 | `t_android_glattr` | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c`, `vka.h` | 3, 3 | `img_create_gl`: the image of an NVN texture made from a GL texture is its AHardwareBuffer, imported (dedicated memory, GPU-owned, no clear or upload at its first use); `vka_img.gl_ahb`, `vka_dev.gl_ahb`, `vka_gl_ahb` | `PEANUTS` / `PEANUTS begin` |
| `dm/gfx/vk_android/vka_dev.c` | 2 | `VK_ANDROID_external_memory_android_hardware_buffer` and `VK_EXT_queue_family_foreign` when the game imports EGL and the driver has them (one log line); room for 28 device extensions | `PEANUTS` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1, 1 | the entry "An NVN game whose UI draws with OpenGL through EGL (Android)", and its line in the generated index | `PEANUTS` / generated |

Landing review fixes (same files, same markers): `fwd_of` keeps its own copy of each forwarded name (a game may build the names in a buffer it reuses) and refuses the ES functions with more than two stack-passed arguments, which the plain stub cannot carry (`fwd_wide`: `glTexSubImage3D`, `glCompressedTexSubImage3D`, `glCopyImageSubData` and their extension names, from the NDK's `gl32.h` / `gl2ext.h`), with a red line; the plain stubs set the host's FPCR around the call as the wrappers do (`vka_gl_fwd_entry`, `vka_gl_fwd_fp`: the driver can compile variants in instanced draws, dispatches and `glProgramBinary`); `eglMakeCurrent` destroys the previous configuration's 1x1 pbuffer and forgets pbuffers made before an `eglTerminate`; `eglDestroyContext` forgets the context's framebuffer attachments; `tex_desc` keeps an error the game had pending for the game's next `glGetError`; `nvn_gl_tex_release` returns at once until a GL texture was ever bound (other games never take the layer's lock in `TextureFinalize`). Known gap, written in `vka_tex.c` `img_create_gl` and the rendering entry: `VK_EXT_queue_family_foreign` is enabled but no ownership transfer from `VK_QUEUE_FAMILY_FOREIGN_EXT` is recorded.

## Wrappers for the GL functions with more than two stack-passed arguments (2026-11-28)

NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS asks `eglGetProcAddress` for `glTexSubImage3D` and `glCompressedTexSubImage3D` (AYN Thor log), which the plain forward refused (a null pointer: a null call if the game calls them). Android GL layer only; no change to `dm/host/hle_bigstack.c`.

| File | Hunks | What | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_gl.c` | 6 | `WIDESTUB` / `WIDE`: a stub on the caller's stack hands `dm_bigstack_enter`, as its first carried stack slot, the address of the caller's stack-passed arguments; the C wrapper takes x0-x7 and that address and reads the rest from the game's stack (AAPCS64 8-byte slots), on the big host stack with the host's FPCR. Wrapped: `glTexSubImage3D`, `glCompressedTexSubImage3D`, `glCopyImageSubData` and `glTexSubImage3DOES`, `glCompressedTexSubImage3DOES`, `glCopyImageSubDataEXT`, `glCopyImageSubDataOES` (`glCopyImageSubData*` maps a texture shared with NVN to the layer's own name, as `glBindTexture` does; a renderbuffer's name stays). `eglGetProcAddress` gives a wrapped name only when the system has it; the refusal table moves to `vka_glattr.h` | `PEANUTS` / `PEANUTS begin` |
| `dm/gfx/vk_android/vka_glattr.h`, `dm/host/tests/t_android_glattr.c` | 1, 1 | `vkg_wide_wrapped` / `vkg_wide_refused` (still refused: `glCopyImageSubDataNV`, `glTexSubImage3DNV`, `glCompressedTexSubImage3DNV`, `glExtGetTexSubImageQCOM`, `glClearTexSubImageEXT`, `glGetPerfCounterInfoINTEL`), and checks of both lists | `PEANUTS begin` |
| `docs/reference/rendering.md` | 1 | the entry "An NVN game whose UI draws with OpenGL through EGL (Android)": the plain-forward limit and the wrapped names | `PEANUTS` |

### Round 66, the spin wait search and the x18 scan decode each word once (2026-11-28)

With one worker (the phone's rewrite) a large `main` spent most of its rewrite in the spin wait search and the x18 scan: Super Mario Bros. Wonder's `main`
57 s on a PC, of which spin 28 s and x18 13.5 s, and 5 to 6 minutes on a phone. The spin search kept its decoded words for one head only, so each of about
200,000 heads decoded its neighbours' words again (1.77 million detailed capstone decodes), and the x18 scan decoded every word to find the few that name x18.
Now:

- What the spin search reads of a word is decoded once per process into two arrays of 16-bit indices (`spin_word`, `spin_rw_at`; two bytes a text word
  each, no capstone objects kept), most words without details (`spin_word_lite`), the rest with them. `spin_lock` and `spin_rmw` decode their later words only
  where the bits allow their sequence, `spin_quick` runs once per head from a 13-bit class table (`SPIN_QK`), `prune` walks the edges backward, and a spin
  job is a run of neighbouring heads.
- The x18 scan decodes only the words with a register field of 17 or 18 (`X18_F`); the instruction scan (`SCAN_TOPS`) and `acquire_lock_sites` (`LDXR_B`)
  look only at the words whose bytes can match. `PHASES` has the shares measured again.
- The output is byte-identical (Wonder's `main` and `sdk`, Animal Crossing's and Mario Kart 8 Deluxe's `main`, one, four and eight workers, SHA-256 of
  every file but `build_src.sha256`). One worker: Wonder `main` 55 to 29 s, Animal Crossing `main` 94 to 52 s; four: 23 to 14 s and 37 to 22 s. Peak
  memory the same. docs/reference/rewriter.md "One decode per word in the spin wait search and the x18 scan".

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/patch_nso.py` | 15 | `PHASES`; `LDXR_B`, `acquire_lock_sites`; `X18_F`, `x18_words` (one `PEANUTS begin/end` block); `SCAN_TOPS`, `x18_sorted`, `scan_piece`; `spin_rn`, `spin_rw`; `spin_word` and its helpers (one `PEANUTS begin/end` block); `spin_lock`; `spin_quick_class`, `SPIN_QK`, `spin_quick`; `spin_region` (the quick check once, `spin_dec` kept for the next heads, the instructions of a region's single words); `spin_region1` (`spin_word`'s values, `prune`, `spin_rw_at`); `spin_heads_with_region`, `find_spin_regions` (runs of heads) | `PEANUTS(upstream-candidate)` per hunk |
| `dm/tools/tests/test_spin_waits.py`, `test_acquire_lock.py` | 5 | the new helpers and tables compiled with the search; `WordValues`: `spin_word_lite`'s values are the detailed decode's | `PEANUTS(upstream-candidate)` |
| `dm/tools/rewriter_equiv/patch_nso.py.d98ba837b4c1` (new) | file | the rewriter before this round (d98ba837), byte for byte: packs made with it count as up to date | allow-listed in `peanuts/upstream-unmarked.txt` |

The generated index `docs/agents/symptoms.md` (`dm/tools/docs_symptoms.py`) has the new entry. Peanuts' own files, no marker: `peanuts/tests/test_rewrite_forks.py` (`patch_nso.py.e13378e630c8` is now `patch_nso.py.d98ba837b4c1` without `in_forks`;
both stay until a rewriter change whose output differs), `peanuts/upstream-unmarked.txt`. Upstream candidate: yes, the whole `patch_nso.py` change.
### Round 67, the shaders step's SPIR-V post-passes in C, the same libraries (2026-11-28)

`vk_android_build.py` `finish` ran `vk_android_spv.py`'s ~50 passes in Python on every translated module: parsing it into lists, about nine re-indexes a
shader, `promote_locals`, `value_uses`, `retype_outputs` and the words packed back through a generator. On a PC that was most of the shaders step that holds
the GIL; on the phone, the step's Python half. `libdmsh_spvn` (`dm/gfx/tools/vk_android_spv_native/spvn.c`, Peanuts' own) is that module and those passes
transliterated to C, loaded by `vk_android_spvn.py` through `ctypes`: each module is parsed once, every common pass runs in C, and its words come back once a
stored variant. What it does not have (HMMA lowering, the GlobalToStorage raw helpers' rewrites, the viewport mask, a dynamic sample offset, per-primitive
inputs, any shape the Python raises on) raises `Fallback`, and `finish` makes that shader with the Python. `DMSH_VK_SPVN=0` turns it off; without a library (no
C compiler on a PC, an older stage) the Python runs. Both write the same bytes: full builds of Yoshi's Crafted World (23,497 shaders), Hyrule Warriors: Age of Calamity (40,729) and Trails in the Sky 1st
Chapter (6,602 of 6,605, the package lacks 3) give `dmsh_vk.lib`, `index.json` and `_vk_build.json` byte for byte as before (and with `DMSH_VK_SPVN=0`), so the
version stays `c1eff1d2d8c1` (`vk_android_same.tsv` row `8d875f5b323f`). Crafted World on Linux: 5 min 01 s → 1 min 29 s at `J=8`, 10 min 46 s → 6 min 53 s at
`J=1`; the numbers and what stays in Python: `android/SHADERS.md`, Native post-passes. The phone's library builds with the NDK but has not run on a phone yet.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/vk_android_build.py` | 19 | `import vk_android_spvn`; `VK_FILES` += the library's two sources (they make modules, so they are in the tools digest); `finish` → `finish_with(S, …)` with the library's module first, the Python on `Fallback`; `S.` for the passes in `finish_with`, `ps_variants`, `facts_of`, `drv_reads`; `m_atomic`, `m_writes`, `tess_modes_set` for the library's module; the header text names the files; the summary's `post-passes:` line | `# PEANUTS` per hunk, `PEANUTS begin`/`end` around `finish` |
| `dm/gfx/tools/vk_android_spv.py` | 1 | `has_spec_id` (the mesh module's GL depth check, out of `finish`) | `# PEANUTS:` |
| `dm/gfx/tools/vk_android_same.tsv` | 1 | `8d875f5b323f` → `c1eff1d2d8c1` after the full builds below | (a TSV row: the evidence column) |
| `dm/gfx/nvn/dmsh_chain_vk.h` | 1 | regenerated: the comment names the new files; `DMSH_VK_CHAIN` stays `c1eff1d2d8c1`, `DMSH_VK_ABI` stays `288a138fa7d1` | generated |
| `android/app/build.gradle` | 4 | the stage's `lib/libdmsh_spvn.so` into the APK's jniLibs (`need`, `nxPackJni`), `nxPackSpvnCheck` (the library carries this tree's `spvn.c` SHA-256), `spvn.c` into `tools.zip` (the phone computes the digest) | `// PEANUTS` per hunk |
| `android/ondevice/build.sh` | 2 | `zbic` builds `libdmsh_spvn.so` with the NDK, as `libcra.so` | `# PEANUTS begin`/`end`, `# PEANUTS:` |
| `android/SHADERS.md` | 2 | Native post-passes (2026-11-28); Versions names the files | `<!-- PEANUTS -->` |

Peanuts' own files, no marker: `dm/gfx/tools/vk_android_spv_native/spvn.c`, `build.sh`, `dm/gfx/tools/vk_android_spvn.py` (new), `dm/tools/tests/test_vk_android_spvn.py`
(new: every step of `finish` on 12 real modules of three games and a synthetic one, native against Python, byte for byte; the fallbacks; `DMSH_VK_SPVN=0`; a library
of other sources refused), `peanuts/tests/fixtures/spvn/*.spv` (76 KB). Upstream candidate: yes (the same libraries, any machine), with the library's build in
upstream's stage script.
### Round 68, the spin wait search in C, the same output (2026-11-28, issue #120)

After Round 66 the spin wait search was still the largest phase of a large `main`'s rewrite with one worker, which is how the phone rewrites (and on an AYN
Thor the rewrite is the build's critical path): Super Mario Bros. Wonder's `main` 18 of 29 s, in capstone's Python wrapper and the Python search over about
200,000 heads. `libdmsh_rwspin` (`dm/tools/rwspin_native/rwspin.c`, Peanuts' own) answers for each head whether `spin_region` finds a region: `spin_quick`,
`spin_region` and `spin_region1` transliterated, the words decoded from their bits for the classes that give capstone's values, `spin_rmw` and `spin_lock`
decided where their words have checked encodings, anything else asked from `patch_nso.py` through a `ctypes` callback. The regions of the heads that have one
are built by `spin_region` in Python as before. `DM_REWRITE_NATIVE=0` turns it off; without a library (no C compiler on a PC, an older stage) the Python
search runs. `patch_nso.py` names `rwspin.c`'s SHA-256 (`RWSPIN_SHA`) and refuses a library of other sources, so a change to `rwspin.c` changes the rewrite
key through `patch_nso.py` (no new `REWRITER` file, which the launcher's `RewriteKey` would also need).

- The output is byte-identical: Wonder's `main` and `sdk`, Animal Crossing's and Mario Kart 8 Deluxe's `main`, with the library and with
  `DM_REWRITE_NATIVE=0`, one, four and eight workers and through `in_forks`. The decoder matches capstone on every text word of those modules it decodes
  (96-97 %) and on 12 million random words; `spin_rmw` / `spin_lock` at every address the C decides and on 6 million generated lock-sequence words.
- One worker: Wonder `main` 27 to 12 s, Animal Crossing `main` 55 to 22 s, Mario Kart 8 Deluxe `main` 6.6 to 2.6 s (four: 11 to 7, 20 to 13, 3.1 to 1.9 s);
  the spin phase of Wonder's `main` 18 s to 0.7 s. Peak memory the same. `PHASES` measured again. docs/reference/rewriter.md "The spin wait search in C".

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/patch_nso.py` | 5 | `PHASES`; `RWSPIN_SHA`, `spin_native_lib`, `spin_native_ask`, `spin_native` and helpers (one `PEANUTS begin/end` block); `spin_heads_with_region` (the library first); `find_spin_regions` (the state made before the workers fork, freed after) | `PEANUTS(upstream-candidate)` per hunk |
| `android/app/build.gradle` | 4 | the stage's `lib/libdmsh_rwspin.so` into the APK's jniLibs (`need`, `nxPackJni`), `nxPackRwspinCheck` (the library carries this tree's `rwspin.c` SHA-256), `rwspin.c` into `tools.zip` | `// PEANUTS` per hunk |
| `android/ondevice/build.sh` | 2 | `zbic` builds `libdmsh_rwspin.so` with the NDK, as `libdmsh_spvn.so` | `# PEANUTS begin`/`end`, `# PEANUTS:` |
| `docs/reference/rewriter.md`, `docs/reference/packing.md` | 2 | "The spin wait search in C"; the new `PHASES` shares | `<!-- PEANUTS(upstream-candidate) -->`, in the entry Round 66 changed |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 4 | `DM_REWRITE_NATIVE`, `DM_REWRITE_NATIVE_CACHE` | `[PEANUTS]` |
| `dm/tools/rewriter_equiv/patch_nso.py.5b7e6a2af704` (new) | file | the rewriter before this round (5b7e6a2a), byte for byte: packs made with it count as up to date | allow-listed in `peanuts/upstream-unmarked.txt` |

The generated index `docs/agents/symptoms.md` has the new entry. Peanuts' own files, no marker: `dm/tools/rwspin_native/rwspin.c`, `build.sh` (new),
`dm/tools/tests/test_rwspin.py` (new: the decoder against capstone on generated words, `spin_rmw` / `spin_lock` on generated lock sequences, the same heads
with a region on generated loops, `RWSPIN_SHA`), `peanuts/tests/test_rewrite_forks.py` (the third equivalent), `peanuts/upstream-unmarked.txt`. Upstream
candidate: yes, with the library's build in upstream's stage script.

### Round 69, the phone's split decodes Oodle with ooz and no longer waits for the rewrite (2026-11-28, issue #120)

Since Round 65 the rewrite runs beside the split, and the split waits for it where the game's own Oodle decoder needs the rewritten modules: FINAL FANTASY
RESONANCE on an AYN Thor waited 264 s of its 291 s. The APK now carries the PC builder's ooz worker as a library, `libunoodle.so` (dm/third_party/ooz, `build.sh
<output>.so`), which the split loads in a worker process of `DM_UE_HOST`'s command (`nxpack_worker` under the linker: no file of the app's storage is executed)
and asks over the same pipe protocol, for Trinity packs, GFPAK entries and Unreal archives alike. Its output is written only when the split's tables are the
profile's; otherwise, or when the split stops while ooz was in use, the split runs again with the game's own decoder (which waits for the rewrite as before)
and remembers that for the title (`PN_REUSE_DIR/ooz.refused`). New `dm/gfx/tools/ooz_split.py` holds the choice, the markers and the memory. The PC builder,
which has no game decoder to fall back to, writes the split as before and `pack_android.py ooz_split_checked` still decides. dm/third_party/ooz/README.md "On
the phone"; peanuts/docs/INCREMENTAL-BUILD.md.

- Checked on x86-64 Linux, OCTOPATH TRAVELER 0 1.0.5 from its `.nsp` files: the recorded job's 10,596 Mermaid streams decode byte for byte to the game
  decoder's output with the program and with the library; the targeted split with either has the profile's tables (their rows byte for byte) and the same
  package. A stand-in ooz that changes one byte in every 50th stream: the split falls back to a stand-in game decoder and its tables are the profile's again;
  the next split goes to the game decoder at once. The arm64 library is built (NDK 28.2) but not yet run on a phone.
- `build.sh` gains `-fno-strict-overflow` (the same line as PR #889: Leviathan on clang) and the library form; both forms carry `unoodle_source=<SHA-256 of
  the sources>`, which `nxPackUnoodleCheck` checks.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 7 | `oodle_ask` takes `ooz_split.argv()` (and marks its use), `oodle_red` names the worker, `scan_digest` keys `DM_SPLIT_DECODER`; `main` split into `main` (the ooz split, `ooz_check`, the rerun), `oodle_close`, `save` and `split_once` (the former body); the targeted scan raises `OozDiffers` instead of a full scan with ooz | `PEANUTS begin/end`, `# PEANUTS` per hunk |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 1 | `DM_OODLE_OOZ_LIB=libunoodle.so` when the APK has it | `// PEANUTS begin`/`end` |
| `android/app/build.gradle` | 4 | `lib/libunoodle.so` into jniLibs (`need`, `nxPackJni`), `nxPackUnoodleCheck` | `// PEANUTS` per hunk |
| `android/ondevice/build.sh` | 2 | `zbic` builds `libunoodle.so` with the NDK's clang++ | `# PEANUTS begin`/`end`, `# PEANUTS:` |
| `android/NOTICE.md` | 1 | the library's licence | `<!-- PEANUTS -->` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 8 | `DM_OODLE_OOZ_LIB`, `DM_OODLE_OOZ_USED`, `DM_SPLIT_DECODER`, `DM_SPLIT_DECODER_OFF` | `[PEANUTS]` |

Peanuts' own files, no marker: `dm/gfx/tools/ooz_split.py` (new), `dm/gfx/tools/ue_ondevice.py` (`OozWorker` takes the command; the decoded archives' stamp
names ooz), `dm/third_party/ooz/` (`build.sh`, `unoodle.cpp`, `README.md`), `dm/third_party/README.md`, `dm/tools/tests/test_ooz_split.py` (new: the worker's
command, no wait on the ooz path, the markers, the fallback and its memory, the PC path, the phone's wiring), `peanuts/tests/test_unoodle.py` (the library form
through the same tests, the source digest), `peanuts/docs/INCREMENTAL-BUILD.md`. Upstream candidate: no (upstream has no ooz).

### Round 71, a game is built from its page, and a Builds page follows every build (2026-11-28)

The game's sheet, a dialog of up to ten rows, is gone. A game without a build opens its page at a new area, Build: the base, the update and the DLC as
cards (with whether this app version knows the update), the destination, the space needed against the space free there, the companion and the time this
device took for builds like it, and one yellow button where Play sits (Build, or Add to queue with its place). Build anyway, Import again and Import pack are
quiet ways, each with its reason. A built game's page has the same area with Rebuild and an update found beside its .nup. The Builds page shows in Home's place:
Now (the build that runs, its steps with their times, why the queue waits, Pause, Stop; the queue with Build next, Move up, Move down, Remove) and History
(the builds that ended, why one stopped and what helps). Home's Building tab keeps the covers and a short build card that opens it; so do the bottom screen's
A and the build notifications.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 3 | `build()`: the Builds page in Home's place while it is open; `fromIntent`: a build notification's extra opens it; `gameTab`: Peanuts' Build again row goes (the Build area is the place) | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/PrepareText.java` | 1 | `addonNotImported`: "Import again on the game page" where it said the game's sheet | inside its `// PEANUTS begin`/`end` |
| `android/app/src/jvmtest/java/dev/nxnative/android/PrepareTextJvmTest.java` | 1 | the same words | inside its `// PEANUTS begin`/`end` |

Peanuts' own files: `dev.peanuts.ui` (`GameSheet` drawn into the page's Build area, `BuildsPage` and `BuildSteps` new, `GamePage` and `GameAreas` with the
area, `Library`, `BottomPanel`, `BottomScreen`, `SettingsPage`, `CtlPort`, `GameHelp`, `Upstream`), `dev.peanuts.build` (`BuildHistory` and `BuildTime` new,
`BuildPipeline` keeps the history and times the steps, `BuildQueue` reorders, `BuildService` opens the Builds page from its notifications, `ModBuildPipeline`,
`Prepare` one line, `BuildRequest`), `dev.peanuts.ctl.Ctl` (the page in the status file, `nav to=builds`, `nav to=game` for a game without a build), `peanuts/docs/CONTROL.md`, the issue forms (Rebuild where they said Build again), `dev.nxnative.android.GamePagePort` (the page of a
game without a build, Home and Settings for the Builds page), the JVM tests `BuildHistoryJvmTest` (new) and `BuildQueueJvmTest`, `peanuts/tests/test_builds_page.py`
(new). Upstream candidate: no.

## Themes (2026-11-28)

Settings › App › Look › Theme: Classic (the app's look, unchanged and the default), Black, Aurora, Contours, Horizon and Paper change the background and
the colours of every screen outside a game, on both screens. The colours change underneath upstream's code: Banana's 15 `bn_*` colours are theme colour
lists in the Peanuts overlay, so `Ui`, `PUi` and `MainActivity` read them as before (the PUi drift check is unaffected). The backgrounds come in through
`BananaBackgroundView`, so all nine places that show the peanut field show the theme's.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/BananaBackgroundView.java` | 3 | `onDraw`'s first line `Backdrop.draw`, `running()`'s `&& Backdrop.moves(this)`, `popAt`'s first line `Backdrop.taps` (since Winter `taps(this, x, y)`, the tap's place for its snow) | `// PEANUTS` at each line's end |
| `android/app/src/main/AndroidManifest.xml` | 2 | the `ThemePage` activity line; one block of three `ThemeStart` providers (launcher, `:game`, `:readiness`) | `<!-- PEANUTS ... -->` |
| `android/app/src/main/java/dev/nxnative/android/PadFocus.java` | 1 | `watch()` adds its focus watcher through `dev.peanuts.ui.FocusFrame.watch`, which takes off the one an earlier activity left on the same window. Choosing a theme makes Home again (`Activity.recreate`) and Android keeps the window, so the decor held two watchers; each put back the foreground it found, the second found the first one's frame, and every view the focus passed kept a white frame (found on the Thor). Android's dark mode switch makes Home again too, likely the same way (not checked) | trailing `// PEANUTS: ...` |

## Themes, part 2, and a game's own pictures (2026-11-29)

Game art, Custom, Monochrome, Liquid frost and Iridescent beside the themes above, and Game options › Pictures (`dev.peanuts.ui.GamePictures`): a cover
the player chooses takes the place of `files/icons/<title ID>.png`, which every place that shows a cover reads. One place also reads the game's own
icon from its files and puts it over that file's picture when it arrives later; it keeps the player's.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/InGamePanel.java` | 1 | the game menu's cover from `GameMeta` only when the player chose none (`GamePictures.ownCover`) | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/BananaBackgroundView.java` | 1 | `popAt`'s `Backdrop.taps(this)` becomes `Backdrop.taps(this, x, y)`: in Winter a tap shakes a puff of snow loose where it was | trailing `// PEANUTS: ...` |

Winter, a limited theme: not on the Theme page until a file handed out on Discord unlocks it (Theme › Import, `dev.peanuts.ui.ThemeUnlock`, made by
`peanuts/scripts/theme_unlock.py`; the app holds only the code's SHA-256). Its background, start ring, progress bar and mark are its own (`Winter`).

### Round 70, the Frontend folder: built games show up in frontends such as Cocoon (2026-11-24, GitHub issue #475)

Settings › Library › Add folder › Frontend: a folder the player picks, where the app keeps one small entry per game that is ready to play,
`<game name> [<title ID>].nutshell` (`dev.peanuts.launch.FrontendFolder`, the names and texts in `FrontendEntry`). A frontend lists the entries as games on its next
rescan and starts one through the launch alias with the extra `game` (its path) or its URI. The app writes an entry once a build has made the game ready to
play, removes it when the game leaves Home and renames it when the game's name changes; it only ever changes the files whose text carries its own marker.
Starting an entry is the title ID's launch, so it behaves as a home screen shortcut: a ready game starts at once, anything else opens Home with the game.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/FrontendLaunch.java` | 1 | `onCreate`: when the intent carries no `title_id`, `FrontendFolder.titleIdOf(this, i)` gives the title ID of an entry (null for anything else) | trailing `// PEANUTS: ...` |

The rest is Peanuts' own: the folder is a kind of Library › Folders' folder list, `FolderKinds.FRONTEND` (request 74, one folder, its line, sheet and Turn off;
`LibrarySettings.result` asks `FolderKinds.ofRequest` before its own range, and `FolderKind.Hooks.accessNeed` gives the All files access line), its place in
`SettingsSections` and its explanation in `SettingsHelp`, `PeanutsPrefs.frontendDir`, and the calls that bring the folder up to date in `Library` (Home drawn,
a scan) and `BuildService` (a build done). Home's list is upstream's `Game` list, read by reflection; the folder follows every save of it through its
preferences (`games`).

Tests: `peanuts/tests/test_frontend_folder.py` (`FrontendEntryJvmTest`, the hook's place, the upstream names it reads, the places that run it).
Upstream candidate: no (it serves Peanuts' own library and Settings).

## Qualcomm driver before 512.800: auto-disable DM_VK_PUSH_DESC (2026-11-27)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_pso.c` | 1 | Gate `L->push` on `VKA_ENV("DM_VK_PUSH_DESC", !V.qcom_old)` for draw/compute pipeline layouts | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_auto.h` | 1 | Add `DM_VK_PUSH_DESC=0` auto rule when `qcom_old` is set | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_android_auto.c` | 3 | Check `DM_VK_PUSH_DESC` is `0` for `qcom_old` and unset for Turnip and Qualcomm 512.800+ | `PEANUTS(upstream-candidate)` |

Qualcomm driver 512.762.41 (Adreno 750, OnePlus 13R) mis-handles `vkCmdPushDescriptorSetKHR` UBO updates inside an open render pass when `DM_VK_UB_DEFER=1` swaps UBO bindings to `vka_scratch` shadows, causing disappearing terrain/geometry and flickering in *Untitled Goose Game* (`010082400BCC6000`) and overworld whiteout in *Sea of Stars* (`01008C0016544000`, #888). Disabling `DM_VK_UB_DEFER` fixes it at ~3x render-pass cost (67-114 passes/frame), whereas disabling `L->push` via `DM_VK_PUSH_DESC=0` fixes rendering completely while keeping `DM_VK_UB_DEFER=1` (~18-24 passes/frame, locked 60 fps) and leaving internal B2T mirroring push descriptors active.

Upstream candidate: yes, a general fix with no Peanuts dependency.

### #907 as a profile key: push_desc_qcom_old (2026-11-28)

The section above turned push descriptors off for draw and compute layouts on every Qualcomm driver before 512.800. A Thor A/B on the stock `512.676` driver
(Adreno 740) then measured the cost for a game that does not need it: Breath of the Wild drew the same picture with about 45 % more replay CPU (24.4 against
16.7 ms a frame). The owner chose a profile key: `push_desc_qcom_old off` (`DM_GAME_PUSH_DESC_QCOM_OLD_OFF`) in the two games the change fixes. The rule above
and its `t_android_auto.c` checks are replaced by the rows below; a profile without the key gets the layouts it got before #907 on every driver.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_pso.c` | 1 | `layout_slow`: `DM_VK_PUSH_DESC` defaults to 0 only when `DM_GAME_PUSH_DESC_QCOM_OLD_OFF && V.qcom_old`, else 1; the env line still wins | `PEANUTS` |
| `dm/gfx/vk_android/vka_auto.h` | 2 | `prof_push_desc_off` input; the `DM_VK_PUSH_DESC=0` rule needs it as well as `qcom_old` (the unconditional rule removed) | `PEANUTS` |
| `dm/gfx/vk_android/vka_dev.c` | 1 | `auto_log`: `.prof_push_desc_off = DM_GAME_PUSH_DESC_QCOM_OLD_OFF` | `PEANUTS` |
| `dm/host/tests/t_android_auto.c` | 6 | the unconditional checks back to dev's; the key on Turnip, Qualcomm 512.800+ and another driver adds no rule (counts unchanged), old Qualcomm only with the key, its line | `PEANUTS` |
| `dm/games/game.py` | 2 | `push_desc_qcom_old` checked (`on` / `off`, default `on`), `#define DM_GAME_PUSH_DESC_QCOM_OLD_OFF` | `PEANUTS` |
| `dm/games/README.md` | 1 | the key's row | `<!-- PEANUTS -->` |
| `dm/tools/docs_patches.py` | 1 | the key's binding entry (`game` → `host`) | `PEANUTS` |
| `docs/reference/rendering.md` | 1 | the #907 entry: Fix per profile, "Why not for every game" (the measured CPU cost) | inside the `PEANUTS(upstream-candidate)` block |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | `DM_VK_PUSH_DESC`: default per profile | `[PEANUTS]` / Peanuts' row |
| `android/README.md` | 1 | the per-driver defaults list: `DM_VK_PUSH_DESC=0` for profiles with the key | `<!-- PEANUTS: #907 -->` |
| `dm/games/010082400BCC6000/*` | 3 | `push_desc_qcom_old off`; README and readiness.tsv: the profile turns push descriptors off on Qualcomm `< 512.800` (no longer "use Turnip until #907 lands") | Peanuts' own profile |
| `dm/games/01008C0016544000/*` | 3 | `push_desc_qcom_old off` (`# PEANUTS:` comment); README: the table row and a Testing line (#907's report, not yet checked on a device by us); the `recommend` row stays | `PEANUTS` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Peanuts' own files: `dm/peanuts/profile/` (`PUSH_DESC_QCOM_OLD_OFF` scalar, `push_desc_qcom_old_off` u32 after `place_join_mb`: the runtime profile schema
changes, so every title's profile.bin is regenerated with the APK; the struct size stays 12216 bytes, the new field takes alignment padding before
`render_cfg`), `peanuts/tests/test_push_desc_qcom_old.py` (the values, every real profile's macro, the generic profile field, the `layout_slow` line cut from
vka_pso.c against the pre-#907 expression over every driver state with the key unset, and the `vka_auto.h` rule agreeing with it). No rewrite key or shader
input changes: `vka_pso.c` layouts do not feed `DMSH_VK_CHAIN`. Upstream candidate: the switch and the key, if upstream wants a per-game choice.

## Draws that write no colour on Qualcomm's Vulkan driver (2026-11-27)

Qualcomm's own driver gives a draw that writes no colour channel wrong pixel shader inputs; NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS draws its effects in 32x32 cells there. Found while taking over the draft igawa6/peanuts-native#637 (codetz7).

| File | Hunks | What | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_pso.c`, `vka_auto.h` | 3, 1 | `DM_VK_DEPTH_ONLY_BLEND` (`pstate_fill`): on Qualcomm's own driver before 512.800 (`V.qcom_old`) a pipeline that writes no colour channel writes its fixed-point targets that its pixel shader writes through blend ZERO, ONE, because the driver gives such a draw wrong pixel shader inputs (format features queried only for such a pipeline; only unsigned normalized and sRGB targets whose output is of the float class); `gpl_link` keys the fragment output library on the edited blend state (`P->cb`), not `k->att`; its `[auto]` rule | `PEANUTS` |
| `dm/gfx/vk_android/vka_zonly.h`, `dm/host/tests/t_android_zonly.c` | new files | which colour targets that rule writes, and its test | `PEANUTS` |
| `dm/host/tests/Makefile`, `dm/host/tests/t_android_auto.c` | 1, 6 | `t_android_zonly`; the `DM_VK_DEPTH_ONLY_BLEND` rule in the automatic defaults' test (on with Qualcomm before 512.800, off with 512.800 or later and Turnip; old Qualcomm counts 5 rules without `push_desc_qcom_old off` and 6 with it) | `PEANUTS` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_VK_DEPTH_ONLY_BLEND` in `g_restart` (read at pipeline creation) | `PEANUTS` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1, 1 | the `DM_VK_DEPTH_ONLY_BLEND` rows | rows |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1, 1 | the entry "Effects in 32x32 cells on Qualcomm's driver: a draw that writes no colour gets wrong pixel shader inputs", and its line in the generated index | `PEANUTS` / generated |

Taken from #850 without #845 (`DM_VK_DYN_PASS`, not landed: `ds_forget` and `DM_VK_DYN_FILTER=0` on Qualcomm before 512.800 cover it). The rule is on only before 512.800 (only 512.676 was measured). The prewarm list's keys (`vka_gkey`, `vka_pwlist.h`) are unchanged, so existing lists and seeds still match. Held for a Thor A/B before landing.

## NARUTO X BORUTO Ultimate Ninja STORM CONNECTIONS, EU and US profiles for 1.70 (2026-11-28, #853)

Two profiles of the game that the OpenGL UI and no-colour draw sections above were made for: the EU release (`01005A20190A6000`, tapionallanaire's #853) and the US release (`0100D2D0190A4000`). The US 1.70 `main` has the EU 1.70's build ID, so the US folder is the EU profile with its own title ID, as for the other releases with a profile of their own (13 Sentinels, Unicorn Overlord, NieR:Automata): `game.tsv` and the generated tables copied, no table shared by reference. Neither profile is on the release list.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01005A20190A6000/game.tsv`, `README.md` | new | the EU profile and its note (Odin 2, Turnip and Qualcomm's driver) | `PEANUTS` in the first lines |
| `dm/games/0100D2D0190A4000/game.tsv`, `README.md` | new | the US profile and its note (AYN Thor, Turnip) | `PEANUTS` in the first lines |
| `dm/games/01005A20190A6000/shader_map.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `shader_files.tsv`, and the same four in `dm/games/0100D2D0190A4000/` | new | the generated tables (the US ones copies of the EU ones) | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/README.md` | 2 | the two table rows | `<!-- PEANUTS: ... -->` in the row's last cell |
| `docs/reference/rendering.md` | 3 | the Found on lines of the BGR5A1, no-colour draw and OpenGL UI entries link the EU profile | `<!-- PEANUTS -->` at the line's end |

### The shader split reads NVN shaders inside PH3 archives (2026-11-28)

The shader reader is not a shader-cache input (`dmsh_chain.py` `FILES`, `vk_android_build.py` `VK_FILES`), so no library version moves. It runs only on a file that starts with `PH3ARCV\0`, which no profile on `dev` reads.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 2 | `p3a_shaders` and its branch in `scan_file_in`: a PH3 archive (version 1200) is read by its member index, and only the members named `*.nvn` are decoded (stored, LZ4, zstd, or zstd with the archive's dictionary) and scanned for GLSLC outputs; the other members are not read. Every size and offset is checked against the file before it is read, and a named shader that fails is an unreadable file. Trails beyond the Horizon 1.0.6 went from 18 shaders (those in `main`) to 10,320. Test: `test_split_p3a.py`. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_split_p3a.py` | new | an LZ4 member with one GLSLC output is found under its member name; a truncated member makes the file unreadable | `PEANUTS` |

## `fpslocker` row kind `vsync_index_u32` (2026-11-28)

Kirby Star Allies paces itself by an index of whole vsyncs (`[main+0x54c5b0]+0`, a table at `main+0x3b5ac8` of 1 to 6 vsyncs a frame). Its FPSLocker Warehouse config
for build `D55608916FA56C18` writes 60 / fps - 1 there, which no existing row kind expresses. The new kind `vsync_index_u32` writes that index for the whole divisors
of 60 the host's caps reach (60, 30, 20, 15; no factors, parameters 0). The launcher's own check of the row kinds in `android/app/build.gradle` takes it too: without
it no APK with a profile that uses the kind builds (`fpsLockerOf` throws). `fps_modes` is unchanged: the profile offers 20, 30 and 60. The profile that uses the kind
comes in a pull request of its own.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/fpslocker_rows.h` | 4 | row kind `vsync_index_u32` (60 / fps - 1, whole vsync divisors only, no factors) | `PEANUTS` |
| `android/app/build.gradle` | 1 | `fpsLockerOf` accepts the kind | `PEANUTS` |
| `dm/games/README.md` | 1 | the kind in the `fpslocker` key's text | `PEANUTS` |
| `dm/tools/tests/test_fpslocker_rows.py` | 1 | the kind's values and refused parameters | `PEANUTS` |

## Recommend `pso_async` (Background pipelines) per game or driver (2026-11-28)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/recommend.py` | 1 | Accept `pso_async` (`on` / `off`) in `recommend` rows | `PEANUTS(upstream-candidate)` |
| `android/app/build.gradle` | 1 | Accept `pso_async` (`on` / `off`) in `recommendOf` | `PEANUTS(upstream-candidate)` |
| `android/app/src/main/java/dev/nxnative/android/Recommend.java` | 3 | Add `PSO_ASYNC` setting, `vk_pso_async` pref key, and `"Background pipelines"` label | `PEANUTS(upstream-candidate)` |
| `android/app/src/main/java/dev/nxnative/android/Prefs.java` | 2 | Include `PSO_ASYNC` in `recStates` and default `psoAsync()` to the recommendation | `PEANUTS(upstream-candidate)` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 1 | Track Background pipelines row in `recRows` and refresh recommendation tags on toggle | `PEANUTS(upstream-candidate)` |
| `android/app/src/jvmtest/java/dev/nxnative/android/RecommendJvmTest.java` | 1 | Test `pso_async` parsing, label, and `prefKeys` | `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_android_recommend.py` | 4 | Verify `PSO_ASYNC` wiring across `Prefs`, `GameSettings`, `recommend.py`, and refusals | `PEANUTS(upstream-candidate)` |
| `dm/games/README.md` | 1 | Document `pso_async` in Recommended settings table | `PEANUTS(upstream-candidate)` |
| `android/README.md` | 1 | List Background pipelines among recommended settings | `PEANUTS(upstream-candidate)` |

Allows game profiles (such as UE4 titles affected by skipped-draw exposure washout on cold start or Qualcomm drivers before `512.800` where `DM_VK_PREWARM=0` is forced) to recommend `pso_async=off` (`DM_VK_PSO_ASYNC=0`) per game or per driver while still letting players override it in Game settings.

Upstream candidate: yes, general launcher `recommend` support with no Peanuts dependency.

## Stage-scoped barriers and switch-only mode for DM_VK_LRZ_TOUCH (2026-11-29)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 1 | Add `mode` parameter to `vka_lrz_touch` | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c` | 1 | Replace full `vka_barrier()` calls in `lrz_copy` with stage-scoped `vka_barrier_stages()`, and add switch-only mode `1` vs every-load mode `2` | `PEANUTS` |
| `dm/gfx/vk_android/vka_draw.c` | 1 | Pass `DM_VK_LRZ_TOUCH` mode (default `0`) to `vka_lrz_touch` | `PEANUTS` |
| `docs/env_switches.tsv` | 1 | Document `0` / `1` / `2` modes and stage-scoped barriers for `DM_VK_LRZ_TOUCH` | `[PEANUTS]` |
| `docs/advanced_settings.tsv` | 1 | Move `DM_VK_LRZ_TOUCH` row from `Input` to `Graphics` | allow-listed |
| `docs/reference/rendering.md` | 1 | Stale LRZ bins across depth-buffer switches entry | `PEANUTS` |
| `docs/agents/symptoms.md` | 1 | Generated symptom bullet | allow-listed |

Keeps `DM_VK_LRZ_TOUCH` default `0` globally while reducing per-frame barrier overhead (`+10` vs `+302` barriers/frame) for games that opt in.
### Primitive restart only on strip and fan topologies (2026-11-29)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c` | 1 | Gate `vkCmdSetPrimitiveRestartEnable` on strip/fan topologies (`LINE_STRIP`, `TRIANGLE_STRIP`, `TRIANGLE_FAN`, and `_WITH_ADJACENCY`) | `PEANUTS` |
| `docs/reference/rendering.md` | 1 | Primitive restart on non-strip/non-fan topologies entry | `PEANUTS` |
| `docs/agents/symptoms.md` | 1 | Generated symptom bullet | allow-listed |

Prevents `primitive restart index 0xffff is not the all-ones index` `[RED]` diagnostics when NVN primitive restart state remains enabled across `TRIANGLE_LIST` draws.

### Unfenced nvnSyncWait returns ALREADY_SIGNALED (2026-11-29)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` | 1 | Return `NVN_SYNC_WAIT_RESULT_ALREADY_SIGNALED` when `!o->fenced` in `nvnSyncWait` (matching `nvnQueueWaitSync`) | `PEANUTS(upstream-candidate)` |
| `dm/gfx/tests/t_nvn.c` | 1 | Update unfenced `nvnSyncWait` expectation to `0` (`ALREADY_SIGNALED`) | `PEANUTS(upstream-candidate)` |
| `docs/reference/nvn-objects.md` | 1 | Unfenced `nvnSyncWait` entry | `PEANUTS` |
| `docs/agents/symptoms.md` | 1 | Generated symptom bullet | allow-listed |

Upstream candidate: yes (general NVN semantics, checked in `dm/gfx/tests/t_nvn.c`).

### Single-lane subgroup capability strip & GS input array reuse (2026-11-29)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_spvpatch.c` | 5 | Strip unused `GroupNonUniform*` capabilities and dead rewritten subgroup built-in variable/decorations/`OpEntryPoint` IDs in `vka_spv_subgroup_single`; reuse existing `SCInput` per-vertex arrays by `Location` in `vka_spv_gs_link` | `PEANUTS` |
| `dm/host/tests/t_android_spvpatch.c` | 1 | Unit tests for `GroupNonUniform*` capability stripping, `SubgroupId` preservation, and `vka_spv_gs_link` input reuse (validated with `spirv-val`) | `PEANUTS` |
| `docs/reference/shaders.md` | 1 | Single-lane subgroup rewrite and GS input reuse entry | `PEANUTS` |
| `docs/agents/symptoms.md` | 1 | Generated symptom bullet | allow-listed |

Fixes SPIR-V validation on geometry shaders rewritten for single-lane subgroups on Qualcomm (`subgroupSupportedStages=0x30`) and prevents duplicate `Location` `Input` variables in `vka_spv_gs_link`.
### Cross-format compute storage image alias copy (2026-11-28)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 2 | Include `vka_csalias.h`; declare `vka_tex_csa_probe` and `vka_tex_alias_copy` | `PEANUTS` |
| `dm/gfx/vk_android/vka_csalias.h` | new | Pure-C alias detection (`vka_csa_find`) and per-dispatch disjoint scratch cache slot helpers (`vka_csa_slot_find`, `vka_csa_slot_pick`) | `PEANUTS` |
| `dm/gfx/vk_android/vka_draw.c` | 5 | `g_csa` overrides, `cs_img_alias_prep` (default off via `DM_VK_CS_IMG_ALIAS`), and storage binding override in `stage_writes` | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c` | 2 | Shared `dim_view_fmt_ovr` helper (`id_view` + `vka_tex_alias_copy`), `vka_tex_csa_probe`, and `vka_tex_alias_copy` scratch cache | `PEANUTS` |
| `dm/host/tests/Makefile` | 2 | Build and run `t_android_csalias` | `PEANUTS` |
| `dm/host/tests/t_android_csalias.c` | new | Unit tests for `vka_csa_find` and scratch slot selection/eviction | `PEANUTS` |
| `docs/env_switches.tsv` | 1 | `DM_VK_CS_IMG_ALIAS` (`[PEANUTS]`) | `[PEANUTS]` |
| `docs/advanced_settings.tsv` | 1 | `DM_VK_CS_IMG_ALIAS` developer row | allow-listed |
| `docs/reference/rendering.md` | 1 | Cross-format in-place compute storage image aliasing entry | `PEANUTS` |
| `docs/agents/symptoms.md` | 1 | Generated symptom bullet | allow-listed |

Opt-in (`DM_VK_CS_IMG_ALIAS=1`, default `0`) copy of read-only compute storage images that alias a written storage image of the same subresource through a different view format or numeric class, avoiding Adreno's in-place 8x4 wave/tile read-write hazard.

### `.nup` reads of 2 GiB or more on macOS (2026-11-29)

macOS's `pread` refuses one read of 2 GiB or more (`EINVAL`), and Python's `os.pread` passes the size on as it is. A whole-file read of a `.nup` entry that
large (`romfs.py`'s `readinto` asks for what is left of the entry) failed on a Mac: the shader split's scan of TRIANGLE STRATEGY's 6.3 GB pak gave
`[RED] Newera/Content/Paks/Newera-Switch.pak: OSError: [Errno 22] Invalid argument (its shaders are left out)`. On macOS `nup.pread` now reads in pieces of
1 GiB, as the Windows fallback beside it does; Linux and Android keep `os.pread` itself.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/nup.py` | 1 | `pread` on macOS: `os.pread` in pieces of 1 GiB above 1 GiB | `# PEANUTS(upstream-candidate):` |

Upstream candidate: yes.

### The frame rate cap read only once the game is loaded (2026-11-29)

The launcher's screens ask the host for the frame rate cap (`Native.fpsCapStatus`) from the moment the game's activity opens, before `nxhost_main` has
loaded the title's runtime profile or seen `DM_FPS_TARGET`. `dm_fps_target` keeps the first answer it gives, so that first call kept 0 (Game owned): a
game whose profile sets `fps_target` started at its own rate instead (TRIANGLE STRATEGY at 30 fps, its profile's 60 only after picking 60 in the panel), and the
host's line still named the profile as the source. Found with a one-off log in `dm_fps_target`: the first read was on the activity's main thread, 72 ms before
`nxhost_main` started, with an empty profile ID. The status now reads the cap only once `main` is loaded, as it already does for the rates; before that it
answers 0 as it did, without keeping it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/android/input_android.c` | 1 | `nxhost_fps_cap_status`: `dm_fps_target` only once `main` is loaded | `// PEANUTS:` |

Upstream candidate: yes (a launcher cap passed in `DM_FPS_TARGET` is lost the same way when the status is asked before the host starts).

## Reuse attachment checks within a Vulkan draw

| Upstream file | Marked change | Marker |
| --- | --- | --- |
| `dm/gfx/vk_android/vka_draw.c` | Reuse the target comparison when deciding whether to keep an open pass and reuse the depth scan while the same pass stays open | `PEANUTS(upstream-candidate)` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md`, `dm/games/01007EF00011E000/README.md` | Reference entry, generated symptom index and device measurements | `PEANUTS` |

### Descriptor memo invalidation scoped to the removed mapping (2026-11-29)

The recording thread's texture memos (`vka_tex_id_view_rec`, `vka_tex_id_in_pass_rec`, `vka_tex_img_samp_rec`) expired all at once on every texture mapping
removed and every reference dropped, through one shared generation (`g_tgen`). A removal of one serial now advances only the epoch of its bucket
(`vksm_del_scoped`, 256 buckets), each memo entry carries the stamp of its serial's bucket, and a dropped reference advances `g_tgen` only when it was the
image's last. On an AYN Thor (Breath of the Wild 1.9.0, Turnip 27.0.0-R2, 60 fps cap) replay CPU went from 11.83 to 11.33 ms a frame, generation misses from
about 710 to 39 a frame.

Landing review fixes: the frequent bumps had hidden three places that change what a memo entry names without one. `img_rebase` swaps a sparse image's
`VkImage` and views in place and destroys the old views after the submission (`vka_after(img_destroy)`), so a memo hit could hand out a destroyed
`VkImageView`; the `vmin` change in `sparse_refresh` moves where the views start; and `vka_tex_drop_pool` evicts nothing when every image of the pool is held,
while a memo hit skips `treg_dead`. Each now advances `g_tgen` (the pool once per call). The other in-place swaps (zero-shared memory of its own, a soft
texture made whole, the storage upgrade) already did; views are destroyed only in `img_destroy`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_smap.h` | 2 | `vksm_del_scoped`, bucket epochs and stamps | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_tex.c` | 12 | bucket stamps in the memos; `g_tgen` only on an image's last reference, an image's removal, an in-place swap of its image or views, a `vmin` change, a finalized pool | `PEANUTS(upstream-candidate)` / `PEANUTS` |
| `dm/host/tests/t_android_smap.c` | 1 | bucket, collision and unrelated-alias cases | `PEANUTS(upstream-candidate)` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md`, `dm/games/01007EF00011E000/README.md` | 1 each | the entry and its links | `PEANUTS(upstream-candidate)` |

Upstream candidate: yes (the memo and the latent holes are upstream's).

### Sized storage buffers' stores count for buffer textures (2026-11-27)

Round 10's pending GPU writes counted only stores through storage texel buffers. A storage buffer bound with a size of its own (`vka_res.size != 0`) is a real range:
its stores are now kept the same way (`vka_tbuf_sb_tb` in `vka_tbuf.h`, `DM_VK_SB_GW`, live), so while the work storing into it is not done a buffer texture
over it is read through the copy the GPU makes (image bindings) or in place (texel buffers). Unsized storage buffers, marked over the device's whole storage range, still
do not count. Hyrule Warriors: Age of Calamity's clustered lighting stores its light list (a 4 MB buffer texture read through an image binding) from a dispatch of the same
submission; read as the row image of the CPU's bytes it held leftover memory in the save menu's first frame, and the GPU timed out at 60 fps on an AYN Thor with Turnip
(on dev 7 of 12 menu entries before, 0 of 12 after). `DM_VK_SB_GW=0` is the behaviour before.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tbuf.h` | 2 | the header comment; `vka_tbuf_sb_tb` | `// PEANUTS` (Peanuts-owned file) |
| `dm/gfx/vk_android/vka_draw.c` | 2 | `bind_sets`: a sized storage buffer's stores through `vka_tex_gw_tbuf`; `tbuf_img_ask`: the `tbuf gw: texture ID` line, once for each of 16 storage addresses | `// PEANUTS:` |
| `dm/host/tests/t_android_tbuf.c` | 1 | `vka_tbuf_sb_tb` and the light list's sequence | Peanuts-owned file |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 row each | `DM_VK_SB_GW` | generated tables, rows by hand |
| `dm/games/01002B00111A2000/README.md` | 1 | the note's Android section | `PEANUTS` |

### Sized storage buffers' stores per profile: sb_gw (2026-11-29)

Landing review of the section above: the size check is true for nearly every storage buffer (an NVN storage buffer bind carries the game's own size; only an
address read from a uniform buffer is unsized), so with `DM_VK_SB_GW` on by default every game that stores into a storage buffer kept the pending-write list
busy (the `g_gw_tb == 0` fast path of `vka_tex_gw_tbuf_pending`, asked for every read-only texel buffer and buffer texture lookup) and moved buffer textures
inside such buffers off the CPU's copy. It becomes a profile key, as `push_desc_qcom_old` did: `sb_gw` (`on` / `off`, the default). game.py emits
`DM_GAME_SB_GW`, the generic host's runtime profile carries it (a u32 appended after `avc_low_latency`, in the struct's tail padding: the layout stays 12224
bytes), and `stage_writes` takes it as `DM_VK_SB_GW`'s default; the env line still wins both ways (set = it, unset or empty = the profile). Hyrule Warriors:
Age of Calamity's `game.tsv` sets it. The hang counts in the note and the `vka_tbuf.h` comment are the PR's own `dev` row (7 of 12 without, 0 of 12 with).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c` | 1 | `stage_writes`: `DM_VK_SB_GW`'s default is `DM_GAME_SB_GW` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tbuf.h` | 2 | the header comment (per profile, dev's counts); `vka_tbuf_sb_tb`'s comment | `// PEANUTS` (Peanuts-owned file) |
| `dm/games/game.py` | 2 | `sb_gw` (on / off) and `DM_GAME_SB_GW` | `# PEANUTS` |
| `dm/peanuts/profile/gen_runtime_profile.py`, `profile_rt.h`, `game_profile_generic.h` | 3, 1, 1 | `SB_GW` scalar, `sb_gw` u32 appended to the layout | `PEANUTS` |
| `dm/peanuts/profile/test/dump_const.c`, `dump_runtime.c` | 1, 1 | `sb_gw` | `PEANUTS` |
| `dm/games/01002B00111A2000/game.tsv`, `README.md` | 1, 1 | `sb_gw on`; the note's bullet names the key and dev's counts | `PEANUTS` |
| `dm/games/README.md` | 1 | the key's row | `<!-- PEANUTS -->` |
| `dm/tools/docs_patches.py`, `docs/agents/game-patches.md` | 1, 2 | the key's binding; regenerated | `# PEANUTS` / generated |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 row each | `DM_VK_SB_GW`: default the profile (`profile_key` `sb_gw`) | generated tables, rows by hand |
| `peanuts/tests/test_sb_gw.py` | new file | game.py values, every real profile (only Age of Calamity 1), the runtime profile field, the `stage_writes` line over sizes, profile and env | Peanuts-owned file |

Upstream candidate: no (a per-game switch until a Thor A/B shows it costs nothing on the games that read buffer textures).

### Hyrule Warriors: Age of Calamity: updates step by the time they take (2026-11-25)

At the 60 cap the Thor ran 54 to 59 updates a second, and the frame step's fixed 1/60 s a step put the game behind real time (0.94 to 0.99), with real-time cutscenes behind their voice lines. The two KIDS frame task stubs step by the measured time of each update instead, at most the Switch's 1/30 s.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01002B00111A2000/patches.py` | 1 | `frame_step`: the clock stub measures the update's ticks (vsyncs capped at 2, state +8 / +0xc); the task stub sets the block's float fps and the device frame rate from them | `PEANUTS` |
| `dm/games/01002B00111A2000/README.md` | 1 | the note's Android section | `PEANUTS` |
| `dm/tools/tests/test_aoc_fps.py` | new file | both stubs run on ARM64 (unicorn) | `PEANUTS` |

### Hyrule Warriors: Age of Calamity: the cutscene timeline steps once a 1/30 s tick (2026-11-26)

Real-time cutscenes ran at twice their speed at the 60 cap: the scene's timeline update advances the timeline's frame once a call, once an update. The clock stub counts 1/30 s ticks of game time, the frame task decides once an update whether the frame steps, and the advance (`main+0x857d7c`) adds that flag; the scripts still run every update.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01002B00111A2000/patches.py` | 3 | `frame_step`: the clock stub's tick count (state +0x18 / +0x1c); the frame task's step flag (+0x14 / +0x15); the frame advance and frames-left stubs at `main+0x857d7c` and `main+0x857da0` | `PEANUTS` |
| `dm/games/01002B00111A2000/README.md` | 1 | the note's Android section | `PEANUTS` |
| `dm/tools/tests/test_aoc_fps.py` | 1 | the tick count, the step flag and the frame advance run on ARM64 | `PEANUTS` |
| `dm/games/01002B00111A2000/game.tsv`, `README.md` | 1, 1 | the stubs' vsync counter (+0x30) now follows wall time, so the 0.99 / 1.00 speed readings predate the measured step and the host's speed line is no check; the note's Open check is a cutscene's subtitle and voice timing and a walk check (landing fix-up) | `PEANUTS` |

### Hyrule Warriors: Age of Calamity: the interface frame counter counts the update's 1/60 s frames (2026-11-26)

The map's and the HUD's blinking icons ran at twice their speed at the 60 cap: their animations' frames come from an interface counter that added 2 an update. It adds the update's 1/60 s frames (`main+0xf87894`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01002B00111A2000/patches.py` | 1 | `frame_step`: the interface frame counter stub at `main+0xf87894` | `PEANUTS` |
| `dm/games/01002B00111A2000/README.md` | 1 | the note's Android section | `PEANUTS` |
| `dm/tools/tests/test_aoc_fps.py` | 1 | the interface frame counter runs on ARM64 | `PEANUTS` |

### SDK 20.5.15 HLE: 2-arg InitializeGesture and per-user IsSaveDataExisting log (2026-11-27)

Hooks the two-argument SDK 20.5.15 `nn::hid::InitializeGesture(int width, int height)` overload (called by the SDK's 0-arg form with 1280 and 720, which otherwise calls `sm::Initialize` and aborts with Result `0xe15` on Mega Man Star Force Legacy Collection; other sizes are ignored since `gesture_fill` works in 1280x720) and adds a `LOG` line to the per-user `nn::fs::IsSaveDataExisting(const Uid&)` hook matching the `ApplicationId` overload.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_hid.c` | 1 | `HLE_FORCE` for `_ZN2nn3hid17InitializeGestureEii` (`width`, `height` ignored; `gesture_fill` works in 1280x720) | `// PEANUTS:` |
| `dm/host/hle_fs.c` | 1 | log per-user `IsSaveDataExisting` result | `// PEANUTS begin` / `end` |

Upstream candidate: yes (`hle_hid.c`, `hle_fs.c`).

### OCTOPATH TRAVELER: 30/40/45/60 fps through FPSLocker Warehouse's `t.MaxFPS` row (2026-11-29, #886, Alliance-Sky)

The rewriter's search (`dm/tools/ue_cvar.py`) does not find 1.0.5's `t.MaxFPS`, so the game ran its own 30 fps on Android. FPSLocker Warehouse's entry for
this build (`67DACC049CEEE858`) has it at `[MAIN, 0x50B5698, 0]`: a `target_f32` row with present pacing and the frame limit list, default 60 (owner's
decision, 2026-11-29), 30 at the lowest (20 was not measured). Landed on the contributor's OnePlus 13R results (Turnip and Qualcomm `512.762.41`, medians
only) without an AYN Thor run; game speed per cap was not measured and is in the note's Open.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010057D006492000/game.tsv` | 1 | `present_interval display`, `fps_limit 60`, `fps_limit_min 30`, `fps_limit_max 60`, `fpslocker 67dacc049ceee8585b1583336c565b43 target_f32 0x50b5698 2 0` | `# PEANUTS begin/end` |
| `dm/games/010057D006492000/README.md` | 3 | the intro's frame rate (30 on the Switch, the Android caps); the Android bullet with the contributor's results (game speed looked normal, not measured); Open: the Warehouse row instead of `ue_cvar.py`, game speed not measured, 40/45 on a 60 Hz panel, no 20, no Qualcomm 30 fps line | `<!-- PEANUTS -->` |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the pin row: `limit`, `own,60,45,40,30` at 60, 90 and 120 Hz, no fps_target default | `# PEANUTS:` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

No host, rewriter or shader change. Only this build's `main` takes the row. A player with no pick goes from the game's 30 to 60; a saved pick moves to the
frame limit list once (`Prefs.migrateFpsCap`), and a saved 20 or 15 becomes 30. The main screen's frame rate cap no longer applies to this game, as for
every `fps_limit` game (the profile's limit comes first in `Prefs.paceCap`): a player with 30 on the main screen and no pick of the game's own also goes to 60.

### Sea of Stars: 30/40/45/60 fps, 90 and 120 on displays that show them (2026-11-29, #937, Alliance-Sky)

Present pacing and the frame limit list for a game that should step by elapsed time (Unity 2021.3.25f1): `present_interval display`, `fps_limit 60` (the
default, the game's own rate; owner's decision, 2026-11-29), `fps_limit_min 30`, `fps_limit_max 120`. Landed on the contributor's OnePlus 13R results
(Turnip and Qualcomm `512.762.41` with `DM_VK_PUSH_DESC=0`, medians and p95) without an AYN Thor run. Game speed per cap, 90, and the launcher's own 120 pick
were not measured: the note's Open names them. The note no longer says the game needs no frame-rate key, and its Open no longer says Qualcomm `512.762.41`
breaks from boot without naming `push_desc_qcom_old off`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01008C0016544000/game.tsv` | 1 | `present_interval display`, `fps_limit 60`, `fps_limit_min 30`, `fps_limit_max 120` | `# PEANUTS begin/end` |
| `dm/games/01008C0016544000/README.md` | 6 | the keys' row; the `recommend` row's Qualcomm `512.762.41` failure dated to the 11-25 runs; "needs no frame-rate key" for the game's own 60 only; the Android frame rate bullet and the test runs (game speed not measured); Open: Qualcomm `512.762.41` with `push_desc_qcom_old off`, the frame rate items | `<!-- PEANUTS -->` |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the pin row: `limit`, `own,60,45,40,30` / `own,90,60,45,40,30` / `own,120,90,60,45,40,30`, no fps_target default, `high` | `# PEANUTS:` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

No host, rewriter or shader change. A player with no pick keeps 60; a saved pick moves to the frame limit list once (`Prefs.migrateFpsCap`), and a saved 20
or 15 becomes 30. The main screen's frame rate cap no longer applies: on the fps_target list Sea of Stars honoured it (`FrameRateCaps.targetDefault`), on
the frame limit list the profile's `fps_limit` comes first (`Prefs.paceCap`), so a player with 30 on the main screen and no pick of the game's own now gets 60.

### NVN virtual-pool GPU/CPU buffer support and targeted cross-pool segment joins (2026-11-27)

RE Engine titles on SDK 20 (Mega Man Star Force Legacy Collection) place buffers, UBOs, texel buffers, indirect draw arguments, and raw global-memory pointers inside NVN virtual pools backed by 4 MiB physical pools. Extending `vka_gpu_addr` / `vka_gpu_addr_run` across Vulkan GPU buffer sites, adding `vka_cpu_read_gpu` for CPU-side reads through virtual-pool mappings, mapping already-placed virtual-pool runs into `gmem_map` via a linear merge (`nvn_sparse_runs` + `vkp_merge_chunks` + `vka_gmem_gen()`), and queueing targeted cross-pool segment joins (`rjoin_queue` + `vkp_rjoin_plan` + segment-generation-keyed refusal cache, supporting `join_alias`) fixes missing 3D geometry and unplaced-buffer skips without enlarging the global coalescer or eagerly placing texture-only pools.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` | 4 | lock-free `g_vp_count` / `nvn_sparse_has`; `vpool_drop` bumps `g_vp_gen`; `nvn_sparse_run` & `nvn_sparse_runs` clipped to `min(v->len, v->size)` | `// PEANUTS` / `// PEANUTS begin` / `end` |
| `dm/gfx/vk_android/vka.h` | 1 | declare `vka_cpu_read_gpu`, `vka_gmem_gen_t`, `vka_gmem_gen_eq`, `vka_gmem_gen` | `// PEANUTS:` / `// PEANUTS begin` / `end` |
| `dm/gfx/vk_android/vka_place.h` | 1 | `vkp_rjoin_neg_t` / `vkp_rjoin_neg_hit` / `vkp_rjoin_neg_put`, `vkp_rjoin_plan`, and `vkp_merge_chunks` | `// PEANUTS begin` / `end` |
| `dm/gfx/vk_android/vka_mem.c` | 6 | keep `vka_mem_gen` segment-only and add `vka_gmem_gen`; `vka_gpu_addr_run` places sparse buffers & queues `rjoin_queue` (pre-checked + refusal cache); `vka_cpu_read_gpu`; `vka_mem_chunks` lists already-placed runs and merges linearly; `vka_mem_join_due` drains `g_rjoin` with `join` / `join_alias` and records refusals | `// PEANUTS` / `// PEANUTS begin` / `end` |
| `dm/gfx/vk_android/vka_draw.c` | 19 | use `vka_gmem_gen()` for `gmem_map`, `VBC`, and instanced runs (`tbuf_view` stays on `vka_mem_gen()`); cap indirect virtual-pool `ibuf` probe in `ub_hazard` to `UB.q`; use `vka_gpu_addr` / `vka_gpu_addr_run` / `vka_cpu_read_gpu` for UBOs, inline updates, deferred texture handles, texel buffers, and indirect draws/dispatches | `// PEANUTS:` / `// PEANUTS begin` / `end` |
| `dm/gfx/vk_android/vka_exec.c` | 6 | use `vka_gpu_addr` / `vka_gpu_addr_run` for buffer copies/fills/updates, buffer-texture copies, and indirect mesh draws | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tex.c` | 2 | `vka_tex_gw_read` reads virtual-pool bytes via `vka_cpu_read_gpu` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tbuf.c` | 2 | `vka_tbuf_view` and `vka_tbuf_refresh` resolve virtual-pool texel buffers | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tf.c` | 2 | `vka_tf_flush` and `vka_tf_state` resolve virtual-pool transform-feedback buffers | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_memu_draw.inc` | 1 | `vka_memu_batch` resolves virtual-pool indirect mesh draw records | `// PEANUTS:` |

Peanuts' own files, no marker: `peanuts/tests/test_virtual_pool_buffers.py` (new).
Upstream candidate: yes, for any NVN title placing GPU buffers or raw global-memory pointers in virtual pools.

Landing fix-up (2026-11-29), inside the same marked blocks:

| File | Change | Marker |
|---|---|---|
| `dm/gfx/vk_android/vka_mem.c` | `vka_mem_chunks`: the overflow warning fires again for games without virtual pools (dev's `n < g_nsg`, read under the lock), and also when `nvn_sparse_runs` fills its 4096-run cap | inside `// PEANUTS begin` / `end` |
| `dm/gfx/nvn/hle_nvn.c` | `vpool_drop` moves `g_vp_gen` only for a sparse pool (mode 2): a pool dropped in mode 0 never had page-table leaves, and the Mac renderer reads `nvn_sparse_gen() != 0` as "a sparse mapping exists" | inside `// PEANUTS begin` / `end` |

### Mega Man Star Force Legacy Collection (0100C99024EDE000) game profile (2026-11-27)

Adds the Android game profile and generated shader tables for Mega Man Star Force Legacy Collection (1.0.1, `v65536`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100C99024EDE000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for Mega Man Star Force Legacy Collection (`1.0.1`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |

Upstream candidate: yes (the game profile).

Landing fix-up (2026-11-29), Peanuts-only files: the note's save paragraph gives the NACP finding (`StartupUserAccount` Required, no host change), the note gains Status, Tested on and Open and its Qualcomm driver line says what that run showed, and `zip_store` drops `.metallib` (Android does not read it).

## Gamepad stick anti-deadzone (2026-11-28, #1055)

Radial anti-deadzone (`DM_PAD_ANTI_DEADZONE=<r>` or `<l>,<r>`, default `0`, clamped to `0..0.9`) mapping stick deflections past `DM_PAD_DEADZONE` onto `[anti_dz, 1]`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/android/input_android.c` | 2 | `anti_deadzone()` parses `DM_PAD_ANTI_DEADZONE` and `publish_pad()` passes it to `nxin_pad_out_ex` | `PEANUTS(upstream-candidate)` |
| `dm/host/android/input_map.c`, `dm/host/android/input_map.h` | 1, 1 | `nxin_stick_ex` and `nxin_pad_out_ex`; `nxin_stick` and `nxin_pad_out` call them with `0` | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_android_input.c` | 2 | `t_anti_dz` test cases (inside `dz`, just past `dz`, full tilt) | `PEANUTS(upstream-candidate)` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1, 1 | `DM_PAD_ANTI_DEADZONE` rows | `[PEANUTS]` / Peanuts' row |

Upstream candidate: yes (default off: `nxin_stick` and `nxin_pad_out` give the same output as before, and the switch is read once like `DM_PAD_DEADZONE`).

## nn::pdm play statistics without a user (2026-11-28)

PICROSS S4 to S9 (SDK 13.3.2, Unity 2019.4) ask at boot how much the earlier PICROSS S games were played, with the `QueryApplicationPlayStatistics` overload that takes no user. The host answered only the overload with a user, so the SDK's own code ran on a null pdm session and crashed (`QueryApplicationPlayStatistics+0xb4`, `sdk+0x387124` on S4 1.4.2). The new hook answers as the existing one does: every game asked about was never played. It returns the number of entries written, as that overload does.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_offline.c` | 1 | `nn::pdm::QueryApplicationPlayStatistics(ApplicationPlayStatistics*, const ApplicationId*, int)`: zeroed entries for each id, returns their count | `PEANUTS` in its comment |
| `docs/reference/services.md` | 1 | an Also line under Account, friends, play data and Nintendo Account calls: the overload, the PICROSS crash and the hook | `<!-- PEANUTS -->` at the line's end |

## A game's own FATAL text no longer keeps the log over the picture (2026-11-28)

`GameActivity.tail` kept the last log lines over the game for the whole run once the log's tail contained `FATAL` anywhere. Games' own log output reaches
the log as `[game] <text>` (`hle_sdk16.c`), and Dead Cells (`0100646009FBE000`) prints `FATAL : Could not read save file.` on every first start, before it
makes its save: on the Retroid Pocket Flip 2 (Turnip T30) and the AYN Odin 2 (its Qualcomm driver) the log stayed over the picture for that whole run, and went away from the
second start on. A `FATAL` now counts only on a line that is not the game's; a crash report (`CRASH sig=`) always counts.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/LogDigest.java` | 1 | `runFailed(String, boolean)` (new): the test, line by line, skipping the first line when the tail starts inside one | `PEANUTS(upstream-candidate) begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `tail` calls `LogDigest.runFailed` (cut when its 2 KB window does not start at the log's start) | `PEANUTS(upstream-candidate)` |
| `android/app/src/jvmtest/java/dev/nxnative/android/LogDigestJvmTest.java` | 1 | the `failed` and `failed-cut` commands | `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_android_logdigest.py` | 1 | `test_game_fatal_text_is_not_a_failure`: a game's FATAL line, the host's `[dm] FATAL`, the packer's `FATAL open`, a crash report, a game's line cut before its `[game] ` | `PEANUTS(upstream-candidate) begin`/`end` |

Upstream candidate: Banana Native's `GameActivity.tail` has the same test.

### A program's shader keys kept by its serial (2026-11-29, #914, skirnefta)

A program's per-stage shader keys are kept by the program's serial, which a copy of the `NVNprogram` carries, instead of by the object's address, so a game that copies
its program objects after `nvnProgramSetShaders` and draws with the copies finds the keys made at `SetShaders`. The record's owner (the object `SetShaders` ran on) alone
drops it at `Finalize` or a new `SetShaders`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/hle_nvn.c` | 5 | `pk_get` / `pk_drop` by serial (`nvn_pk_id`), the record's owner, the old serial's record dropped at `SetShaders` | `PEANUTS(upstream-candidate)` |
| `dm/gfx/nvn/nvn_progkeys.h`, `dm/host/tests/t_nvn_progkeys.c` (new) | 1, 1 | the table's rules and their test | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/Makefile` | 2 | the `t_nvn_progkeys` rule and its `run` line | `PEANUTS(upstream-candidate)` |
| `docs/reference/nvn-objects.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line | `PEANUTS(upstream-candidate)` |

Upstream candidate: yes (the side table is upstream's; every game).

### `nv12-colorspace`: a movie player's YUV to RGB matrix (2026-11-28)

Kirby Star Allies' opening movie drew black while its sound played. The game's movie player reads `nv12-colorspace` from the decoder's output format and indexes
its YUV to RGB matrices by it (1 BT.601 limited, 2 BT.601 full, 3 BT.709 limited, 4 BT.709 full); the host never set the key, `FindInt32` left 0 and the player took
its default matrix, all zeros. `md_format` now sets the key as the SDK's own decoder chooses it: from the colour space the H.264 SPS's VUI declares (`movie_vui.h` through
`mavc_colour`; libvpx's picture for VP9), BT.709 only when matrix, primaries and transfer all say so, BT.601 limited when the stream declares nothing, whatever its size.
[Reference](../docs/reference/movies.md#nv12-colorspace-a-players-yuv-to-rgb-matrix). Upstream candidate: yes (general: only adds a key every player may read).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_movie.c` | 6 | `md_colorspace` and the `nv12-colorspace` key in `md_format`; the decoder's declared colour space kept from libvpx and the Android H.264 decoder, cleared at `Configure` | `PEANUTS(upstream-candidate)` / `PEANUTS` |
| `dm/host/hle_movie_avc.h`, `dm/host/hle_movie_avc.c`, `dm/host/plat/movie_avc_android.c` | 1 each | `mavc_colour`: the SPS's colour space (`movie_vui.h`) | `PEANUTS(upstream-candidate)` |
| `dm/host/movie_vui.h`, `dm/host/tests/t_movie_vui.c` | new | the SPS VUI reader and its test | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/Makefile` | 1 | `t_movie_vui` | `PEANUTS(upstream-candidate)` |
| `docs/reference/movies.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line | `PEANUTS begin(upstream-candidate)`/`end`, generated |

## A mod's copy of a frame rate variant's file merged into the variant's (2026-11-25, PR #685)

A files mod that ships one of a frame rate variant's game files did nothing at that rate: the variant's overlay goes first in `DM_ROMFS_OVERLAY` and hid the
mod's whole file (Animal Crossing: New Horizons at 60 fps, ACNH Combined's River Hopping in `Pack/StaticParam.pack`). The pack step now keeps the originals the
variant was made from in `<pack>/<variant>/romfs-orig`, and at a start `dev.peanuts.mods.VariantMerge` (Peanuts' own, new) merges each enabled mod's copy into a
copy of the variant's file, three ways against the original; the merged files go first in the overlay. Reference: `docs/reference/packing.md`, "A frame rate
variant's game data hides a mod's copy of the same file (Android)".

| File | Hunks | Change | Marker |
|---|---|---|---|
| `scripts/pack_android.py` | 2 | `variant_overlays`: the originals into `<variant>/romfs-orig`, removed with the overlay when a variant is not offered | inside the variants' `PEANUTS` block |
| `dm/tools/romfs_rows.py` | 1 | `make(..., orig_out)`: each original written beside the results | `# PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/Pack.java` | 1 | `variantOriginals` | inside `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | the variant's start: `VariantMerge.merge`, its notes, the merged folder first | `// PEANUTS:` |
| `android/app/src/jvmtest/java/dev/nxnative/android/FpsVariantJvmTest.java`, `dm/tools/tests/test_pack_android_variants.py` | 1, 4 | `variantOriginals`; the originals, the wiring, `VariantMergeJvm` | `PEANUTS` |
| `docs/reference/packing.md`, `docs/agents/symptoms.md`, `dm/games/01006F8002326000/README.md` | 1, generated, 2 | the entry, its symptom line, the note's Mods line and General host changes line | `PEANUTS` / generated |

Peanuts' own: `dev/peanuts/mods/VariantMerge.java` (new), `ModRuntime.romfsDirs`, `VariantMergeJvmTest.java`. Upstream candidate: the mechanism could be;
it needs upstream's mod manager first.

## A texture handle split over two uniform words (2026-11-27, #950)

A shader that reads a texture's handle as the OR of a texture word and a sampler word in two uniform buffers, with the words the other way round from the order the
translator names them, read texture 0 and dropped the binding (FINAL FANTASY XII THE ZODIAC AGE: dark scenes, missing party health bars). `vka_walk` ORs the two words
only when the texture word has no texture field, the case dev drops; any other pair, two full handles of the masked form included, is read as before (landing fix-up 2026-11-29).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_bind.c` (`vka_walk`), `dm/host/tests/t_android_shlib.c` | 1, 7 | a TEX_UBO texture with a SAMP_UBO sampler whose texture word has no texture field is the OR of both words; the test's reversed, standard, both-sampler-fields, two-full-handles, SAMP_RAW and NOSLOT cases; `test_walk_split_ubo_handle`, World War Z's words in both orders (from #663) | `// PEANUTS(upstream-candidate)` |
| `docs/reference/shaders.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line | inside `<!-- PEANUTS begin -->` / generated |

Upstream candidate: yes (host only; a pair dev reads already is read the same).

### Git tests leave the real repository alone under an inherited GIT_DIR (2026-11-29)

A test that makes its own repository ran `git config user.name` in it. Under a GIT_DIR or GIT_WORK_TREE inherited from a hook or a tool, that wrote the
test identity into the real repository's config. Every git call of the test now drops the GIT_* variables and takes the identity per call.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/tools/tests/test_pr_risk.py` | 3 | `import os` and `GIT_ENV`; `test_git_range_and_exit_codes` uses it, no `git config` | `# PEANUTS` |

Peanuts' own files, no marker: `peanuts/tests/test_check_publish.py`, `peanuts/tests/test_upstream_check.py`, `peanuts/tests/test_git_env.py` (new).

Upstream candidate: yes (the test is upstream's).

### A type-2 handle's texture from its c2 word alone (2026-11-29, #772, Eduard-Golub)

For handle type 2 (SeparateSamplerId) the texture half of a binding is taken from the first word (in c2) alone; the second word, the sampler ID's word in the game's own
uniform buffer, landed on a combined texture row whenever its byte offset was 0x20 + 8 r. A Vulkan chain change (`DMSH_VK_CHAIN` 64c452c06378, ABI unchanged).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/vk_android_build.py` | 2 | `type2_texture`; `classify` takes it for type-2 bindings | `PEANUTS(upstream-candidate)` |
| `dm/gfx/nvn/dmsh_chain_vk.h` | 1 | regenerated (`vk_android_build.py --header`) | allow-listed (`peanuts/upstream-unmarked.txt`) |
| `dm/tools/tests/test_vk_android_type2_sampler.py` | 2 | `test_texture_half` | `PEANUTS(upstream-candidate)` |
| `docs/reference/shaders.md` | 1 | the type-2 entry's "Also" line | `PEANUTS(upstream-candidate)` |

Upstream candidate: yes (the reflection is upstream's).

### Round 65, one Trinity file the decoder refuses costs that file, not its range (2026-11-28, GitHub issue #462)

Pokémon Violet 4.0.0 on a phone stopped at "Finding the shaders" on one 284517 → 1729136 byte stream of `arc/data.trpfs`. `trinity_shaders` read a range of packs
(up to thousands of files) and `oodle()` ended the whole range on the first refused stream. Now a stream the decoder refuses (answer 0, the host goes on) leaves
out that file only, with a line naming its pack, file hash, place in the file and a hash of its bytes, and scan_file returns the `('unreadable', why, count)` tuple
that `ue_packages` returns; a host that is gone still ends the range. The phone's comparison with the profile's map decides as before.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 2 | `trinity_shaders` per-file decode failure; `scan_file_in` returns its tuple | `# PEANUTS` / `PEANUTS begin/end` |

Peanuts' own file, no marker: `peanuts/tests/test_trinity_decode_isolation.py` (new).
## Build kits: a release APK downloads each game's tables when it builds the game (2026-11-29)

A release APK (`-PnxKits=remote`) carries no game's tables: each game's build kit, what a bundled APK carries for it at the same paths, comes from the app's own
releases when the game is built, checked by SHA-256 (`peanuts/docs/BUILD-KITS.md`). Every other build stays `bundled`, as before.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 5 | `nxKits` and its checks; `NX_KITS`; the releases' signing key (`nxKitsKey`, `NX_KITS_KEY`); a remote `tools.zip` takes each game's `game.tsv` only; the `nxKits` task (no `.py` in a kit) and the manifest a remote APK carries | `// PEANUTS:`, `// PEANUTS begin`/`end` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 1 | before the job's steps: `Kits.place` (remote only) | `// PEANUTS:` |
| `android/app/src/main/AndroidManifest.xml` | 2 | the `KitsAhead` job service; `ACCESS_NETWORK_STATE` (the job waits for Wi-Fi, a metered network asks first) | `<!-- PEANUTS -->` |
| `android/app/src/main/java/dev/nxnative/android/Profile.java` | 2 | `all()` parses `kitIndex(...)`: a fix release's game index rows of the APK's games (`Kits.index`, by name); a result `parse` cannot take falls back to the APK's table | `// PEANUTS:`, `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/NxApp.java` | 1 | `Kits.attach(this)` in every process | `// PEANUTS:` |

Peanuts' own: `dev/peanuts/build/Kits.java`, `KitsAhead.java`, `dev/peanuts/ui/KitsUi.java`, `KitImportUi.java` (new); `BuildService` (the kit first,
Build all's kits in one go, the kit's play files kept in the pack), `Prepare` and `RuntimeShaders` (`Kits.tables`; a newer kit makes a pack not current),
`GenericProfile` (the pack's kit files), `ModBuildService`, `Library` (the card's Try again and Use a kit file, the cover's fix question), `LibrarySettings`,
`SettingsSections`, `SettingsHelp`, `PeanutsPrefs`; `peanuts/scripts/release-kits.sh` (new), `peanuts_build.py` (`<pack>/kit/pairs.bin`); tests
`peanuts/tests/test_kits.py`, `KitsJvmTest.java` (new). Upstream candidate: no (it depends on Peanuts' releases).


## CTGP Deluxe as a mod port, and mods for a 32-bit version (2026-11-29, #1135, davdxpx)

A mod whose code is made for a 32-bit version of a game installed as a code mod and then failed at the build with mods. The importer now refuses it with that reason, unless the game's profile has a port for it (`dm/games/<title ID>/mod_ports/*.tsv`, `dev.peanuts.mods.ModPort`): rows that move, leave out and take the game's own files, and change texts and pictures in the game's own archives. Mario Kart 8 Deluxe's port installs CTGP Deluxe 1.1.1 (made for 3.0.3) on 4.0.1.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameFilesBridge.java` (new) | whole file | a file of the game's own RomFS (dump folder or .nup) for dev.peanuts.mods, as CheatsBridge | `PEANUTS:` in its class comment |
| `dm/games/0100152000022000/mod_ports/ctgpdx.tsv` (new) | whole file | the CTGP Deluxe port: paths and text labels only | `# PEANUTS:` header |
| `dm/games/0100152000022000/README.md` | 1 | the CTGP Deluxe section | `<!-- PEANUTS begin`/`end -->` |

Peanuts-owned, no marker needed: `dev.peanuts.mods.ModPort`, `Sarc`, `Msbt`, `Bntx`, `ModImporter`, `ModImportUi`, `dev.peanuts.settings.ModsSection`, `peanuts/tests/test_mod_importer.py`, `test_mod_hardening.py`, `peanuts/docs/FAQ.md`.

## Mods for a game's add-on content (2026-11-28, #633)

A mod made for an add-on (its files in a folder named after the add-on's title ID, as Fire Emblem: Three Houses' outfit mods for `010055D009F79002`) was installed as files of the game itself and laid over the game's RomFS, and the game crashed at its start. The importer now takes such a folder (the "load" layout's wrapper or `atmosphere/contents/<add-on ID>/`) as files for that add-on (`<mod>/aoc/<index>/romfs`), the launcher passes them as `DM_AOC_OVERLAY_<index>`, and the add-on's mount reads them first, as the game's `rom` reads `DM_ROMFS_OVERLAY`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_fs.c` | 1 | `MountAddOnContent` attaches `DM_AOC_OVERLAY_<index>` to the mount it made | `// PEANUTS begin`/`end` |
| `dm/host/tests/t_fs.c` | 1 | add-on 1 reads its mod's file first, and its own without the switch | `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `start()` adds `ModRuntime.addOnOverlayEnv`'s lines after the mods' `DM_ROMFS_OVERLAY` | trailing `// PEANUTS: ...` |
| `docs/env_switches.tsv` | 1 | the `DM_AOC_OVERLAY_<n>` row | `[PEANUTS]` in the row |

Peanuts-owned, no marker needed: `dev.peanuts.mods.ModImporter`, `ModStore`, `ModRuntime`, `dev.peanuts.settings.ModsSection` (the row says "DLC 2 files"), `peanuts/tests/test_mod_importer.py`, `peanuts/docs/FAQ.md`. Not run: the host test (the host builds for Apple platforms and Android arm64 only) and a device run with a real add-on mod.

## SD card files and plugins of mods with code (2026-11-29, #331)

Cobalt for Fire Emblem Engage is one exlaunch module (its hooks: the hook modules' change, #1101) that reads its mods from `sd:/engage/mods`, writes `sd:/engage/config` and loads the plugins among those mods with `nn::ro`. The host had no SD card (`MountSdCardForDebug` was answered by the SDK's own code) and found only the NROs the game's NRRs list, rewritten at the build. A mod's folders beside `atmosphere/` are now its SD card files (`<mod>/sdcard/`), the card is the game's `sdcard` folder with the mods' files read first (`DM_SDCARD`, `DM_SDCARD_OVERLAY`), and the build with mods rewrites the `.nro` files among a mod's SD card files and in its `romfs/skyline/plugins` (`--mod-nro`), listed in the pack's `nro.tsv` by SHA-256, as the game's own.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_fs.c` | 3 | `mount_rom_ex`: `rom` 2 is the SD card and takes `DM_SDCARD_OVERLAY`; `MountSdCard` and `MountSdCardForDebug` mount `DM_SDCARD`, with the mods' folders made in it | trailing `// PEANUTS: ...`, `// PEANUTS begin`/`end` |
| `scripts/pack_android.py` | 5 | `--mod-nro`; `mod_nros`; `place_nros` appends the mods' rows; the rewrite step and `--keep-code` take the mods' NROs | `# PEANUTS begin`/`end`, trailing `# PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `start()` adds `ModRuntime.sdcardEnv`'s lines after the add-on ones | trailing `// PEANUTS: ...` |
| `docs/env_switches.tsv` | 1 | the `DM_SDCARD` and `DM_SDCARD_OVERLAY` rows | `[PEANUTS]` in the rows |
| `docs/advanced_settings.tsv` | 1 | their internal rows | none (a table without a comment column) |

Peanuts-owned, no marker needed: `dev.peanuts.mods.ModImporter` (the folders beside `atmosphere/`, or a zip of nothing else), `ModStore` (`sdcard()`, `nros()`), `ModRuntime.sdcardEnv`, `dev.peanuts.build.ModBuild` and `ModdedBuild` (`Plan.nros`, `--mod-nro`), `dev.peanuts.settings.ModsSection` (**SD card files**), `peanuts/tests/test_mod_importer.py`, `test_modded_build.py`, `test_mod_nros.py`, `peanuts/docs/FAQ.md`. Not run: Cobalt on a device (no Fire Emblem Engage dump here) and the host tests (the host builds for Apple platforms and Android arm64 only).

## Dead Cells on Android: the game note, Fast Prepare and zip_store (2026-11-28)

The profile (`0100646009FBE000`, 1.25.0) from Banana Native, run on a Retroid Pocket Flip 2 (Turnip; its Qualcomm driver fails readiness) and an AYN Odin 2 (Qualcomm and Turnip). No `readiness.tsv` and no release-list rows: the maintainer adds those after their own device runs (`peanuts/docs/CONTRIBUTING.md`, "A new-game pull request").

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100646009FBE000/README.md` | 1 | "Tested on Android" (with frame rate, memory and Fast Prepare); the Mac's unconfirmed kill marked resolved on Android; two Open items for Android | `PEANUTS begin`/`end`, `<!-- PEANUTS -->` |
| `dm/games/0100646009FBE000/game.tsv` | 1 | `zip_store .pak` (was `.pak:.metallib`): Android reads no `.metallib` | `# PEANUTS:` on the line above |
| `dm/games/0100646009FBE000/shader_files.tsv` | new | written by a full `shader_split.py` run with `DM_SPLIT_FILES`: `res1.pak` | `# PEANUTS:` on its second line (build and version) |

### EA BIG4 archives in the shader split, and SDK 3.4's longer compute control section (2026-11-29)

`shader_split.py` reads EA's BIG4 archives by their table and only the members named `.big` or `.fxo`, through EASF and chunkzip, down to the GLSLC outputs of NXSHADER effects (FIFA 18: 330 shaders from `datax.big`). The Trails in the Sky rule for a compute output with a longer control section in its section header also takes one whose real code starts with a scheduling word (FIFA 18's `sh_irradiance_prefilter.cs`, SDK 3.4). [Reference](../docs/reference/shaders.md#nxshader-effects-in-ea-big4-archives-behind-easf-and-chunkzip).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/eabig.py` | new | BIG4 tables, chunkzip / chunzstd, EASF (the key found in `main`'s code, never stored) | Peanuts' own file (`# PEANUTS:` header) |
| `dm/gfx/tools/shader_split.py` | 4 | `ea_big_shaders` / `ea_blob` and the `BIG4` case in `scan_file_in`; `DM_SPLIT_MAINS` in `main()`; `sched_word` and the widened Trails rule in `glslc_shaders` | `PEANUTS begin`/`end`, `PEANUTS`, `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_split_eabig.py` (new), `dm/tools/tests/test_unity_text_glslc.py` | new, 1 | the BIG4 / chunkzip test; the compute layout test's scheduling-word case | `PEANUTS` |
| `docs/reference/shaders.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line | `<!-- PEANUTS -->` / generated |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1, 1 | `DM_SPLIT_MAINS` rows (internal: `shader_split.py` sets it) | `[PEANUTS]` / Peanuts' row |

Upstream candidate: yes (the reader is general; the widened rule changes only outputs whose rule-read code area begins inside the header's control section).

## Xenoblade Chronicles: Definitive Edition: raw uint views of packed formats, behind a profile option (2026-11-29, #640, tapionallanaire)

Colony 9's roads read the game's A2B10G10R10 targets as uint shader images. `class_twin` gave packed 4-byte formats no integer twin (the images read as unbound), and with the twin
Turnip on a7xx kept UBWC on the image, so the R32_UINT view read compressed blocks. The fix, as #640 proposed it: R32_UINT / R32_SINT twins for packed formats, and images whose format
list holds a view of another texel layout made with `VK_IMAGE_COMPRESSION_DISABLED_EXT` (VK_EXT_image_compression_control). Narrowed so that every other game is unchanged: all of it,
the twins, the uncompressed images and the device extension, is behind `DM_VK_UBWC_RAWVIEW` (default 0, restart), which this game's profile turns on with an `option` and `recommend any`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_tex.c` | 4 | `rawview_on()`; `class_twin` rows for packed 4-byte formats; the format list's `VkImageCompressionControlEXT` (`rawv`) | `PEANUTS` |
| `dm/gfx/vk_android/vka_dev.c` | 3 | the `VK_EXT_image_compression_control` extension and feature, only with `DM_VK_UBWC_RAWVIEW=1` | `PEANUTS` |
| `dm/gfx/vk_android/vka.h` | 1 | `V.comp_ctl` | `PEANUTS` |
| `dm/gfx/vk_android/vka_ctl.c` | 1 | `DM_VK_UBWC_RAWVIEW` in the restart-only table | `PEANUTS` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1, 1 | the `DM_VK_UBWC_RAWVIEW` row | `[PEANUTS]` / Peanuts' row |

Upstream candidate: no (Peanuts' Vulkan replay).

### Profile key `image_raw32`: raw R32 views for integer shader images over 4-byte textures (2026-11-29)

With `image_raw32 on`, an integer-class storage image over a colour texture of 4-byte texels of another class is viewed as `R32_UINT` / `R32_SINT`, the texel's raw bits, as a raw surface access (`SULD.D` / `SUST.D .B32`) takes it on the Switch, instead of the same-size view of the shader's class (`class_twin`), which returns only the red byte. Off by default; FIFA 18 (#98) is the first game to set it. [Reference](../docs/reference/shaders.md#raw-32-bit-loads-of-integer-storage-images-over-4-byte-textures-of-another-class).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_raw32.h`, `dm/host/tests/t_android_raw32.c` | new | `raw32_class` and its test | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c` | 2 | the include; `id_view` takes `raw32_class` (`DM_VK_RAW32` overrides the profile) | `PEANUTS` |
| `dm/gfx/vk_android/vka_draw.c` | 1 | `DM_VK_RT_LOG`'s vertex-word line leaves room for a whole vertex (it overflowed at a 48-byte stride) | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/Makefile` | 2 | the `t_android_raw32` rule and its `run` line | `PEANUTS` |
| `dm/games/game.py`, `dm/peanuts/profile/` (`profile_rt.h`, `gen_runtime_profile.py`, `game_profile_generic.h`, `test/dump_const.c`, `test/dump_runtime.c`) | 2, 1 each | `DM_GAME_IMAGE_RAW32`; the runtime profile's `image_raw32` field (appended: the schema changes) | `PEANUTS` |
| `dm/tools/docs_patches.py` | 1 | the key's binding | `PEANUTS` |
| `dm/games/README.md`, `docs/reference/shaders.md`, `docs/agents/symptoms.md`, `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | the key's row, the entry and its symptom line, `DM_VK_RAW32` rows | `<!-- PEANUTS -->` / `[PEANUTS]` / generated |

Upstream candidate: yes, off by default (the profile mechanism is Peanuts' runtime profile; the rule itself is host-only).

### Save commits keep the save folder itself (#485, PR #732; 2026-11-26)

Android's `plat_rename_swap` no longer exchanges the save folder with `<id>.new` (`RENAME_EXCHANGE` gave it a new inode, and a sync tool watching it lost every commit):
every commit brings the folder to the new version in place under the roll-forward journal that shared storage already used. After review: a failure after the journal
marker returns -2 and keeps `<id>.new` (or `.work.re`) for the roll-forward, which the next commit or mount runs; stage 2 gives each folder the new version's mode and
attributes; save sync's pull copies the local save to its backup first and stages the cloud's save as `<id>.new`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/plat/plat_android.c` | 4 | no `RENAME_EXCHANGE`; `swap_dir_meta`; stage 2 sets folders' mode and attributes; `plat_rename_swap` returns -2 after its marker | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/host/plat/plat.h` | 1 | the `plat_rename_swap` / `plat_swap_recover` contract on Apple and Android | `PEANUTS begin`/`end` |
| `dm/host/hle_fs.c` | 5 | a commit finishes a pending journal first and refuses while one stays; -2 keeps `.new` / `.re`; a mount drops a stopped reclone's journal; a mount whose recovery leaves a marker keeps `.new` and mounts the save read-only (landing fix-up 2026-11-29) | `PEANUTS` |
| `dm/host/save_sync.c` | 1 | `pull` on Android: backup copy, `<id>.new` staging, -2 kept; refused while a marker stays after recovery (landing fix-up 2026-11-29) | `PEANUTS begin`/`end` |
| `dm/tools/tests/test_android_saves.py` | 3 | `swap_code` keeps `plat_rename_swap`; the harness stubs `swap_dir_meta` and exits 2 on -2; `HostSwap`'s three tests | `PEANUTS`, `PEANUTS begin`/`end` |
| `docs/reference/services.md`, `docs/agents/symptoms.md` (generated) | 1 each | the entry "Commits keep the Android save folder itself" | `PEANUTS begin`/`end`, `(PEANUTS, Android)` |
| `android/PORTING.md`, `dm/games/01006BB00C6F0000/README.md` | 1 each | the `plat_rename_swap` row; the game note's line | `<!-- PEANUTS -->` |

### Save commits copy only what changed (#571, PR #733; 2026-11-26)

On Android a commit copies into `<id>.new` only the files that changed since the save, with a `.dm-keep` list of everything the new version holds, and stage 1 removes
from the save only what that list lacks; a mount brings `.work` up to the save in place instead of copying it again. A file is replaced by unlink and rename, so the
media provider no longer restores the old date on shared storage. A folder whose mode or attributes changed goes into the copy, and folders made for a changed file
carry their attributes. The Mac keeps its copy-on-write clone and swap.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/plat/plat_android.c` | 11 | `plat_clone_changed`, `plat_update_tree`; `.dm-keep` in stage 1; stage 2 replaces a file or folder of the other kind; `copy_file`'s `times` | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/host/plat/plat.h`, `dm/host/plat/plat_apple.h` | 1 each | the two functions; on the Mac a full clone and no update | `PEANUTS begin`/`end` |
| `dm/host/hle_fs.c` | 2 | a commit copies what changed; a mount updates `.work` | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/SaveStore.java` | 6 | the launcher's journal reads `.dm-keep` and replaces as stage 2 does | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/tools/tests/test_android_saves.py` | 3 | the delta scenarios, checked on both sides; `HostDelta`: folder attributes and mode with real xattrs | `PEANUTS`, `PEANUTS begin`/`end` |

### `DM_MEM_FILEBACK_RAM_GB` default threshold (9 GiB)

| File | Hunks | Purpose | Marker |
| :--- | :--- | :--- | :--- |
| `dm/gfx/vk_android/vka_mem.c` | 2 | `fb_kinds()`: lower default `DM_MEM_FILEBACK_RAM_GB` threshold from `11` to `9` GiB so 12 GB Android phones (`MemTotal` ~10.95 GiB after OS/firmware reservations) do not auto-enable file-backed shader pools | `// PEANUTS` |
| `docs/env_switches.tsv` | 2 | update `DM_MEM_FILEBACK` and `DM_MEM_FILEBACK_RAM_GB` rows from `11` to `9` GiB | `[PEANUTS]` (allow-listed) |
| `docs/reference/memory.md` | 1 | the `DM_MEM_FILEBACK` entry's Open line: the shader kind's default follows the RAM rule (9 GiB) | inline `PEANUTS:` |

### SHIN MEGAMI TENSEI V: Vengeance (010069C01AB82000): the Android status note (2026-11-30)

The PC builder decodes the game's Oodle pak shaders with the `unoodle` worker (`PC_DECODE`, Peanuts-only `peanuts/scripts/peanuts_build.py`): a PC build of 1.0.3 split exactly the profile's 19,746 keys. The game note gains an Android section with the PC build's evidence and what a phone run still has to measure. The profile's `game.tsv` and tables are unchanged.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010069C01AB82000/README.md` | 1 | section "Android (Peanuts Native)" | `<!-- PEANUTS -->` |

Upstream candidate: no (Peanuts' Android status).

## Hollow Knight on Android: the game note, Fast Prepare and zip_store (2026-11-29)

The profile (`0100633007D48000`, 1.5.12620) from Banana Native, run on a Retroid Pocket Flip 2 (Turnip) and an AYN Odin 2 (Qualcomm and Turnip). No `readiness.tsv` and no release-list rows: the maintainer adds those after their own device runs (`peanuts/docs/CONTRIBUTING.md`, "A new-game pull request").

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100633007D48000/README.md` | 2 | "Tested on Android" (with frame rate, memory and Fast Prepare); the Mac's sound and input item marked checked on Android; an Open item for Android | `PEANUTS begin`/`end`, `<!-- PEANUTS -->` |
| `dm/games/0100633007D48000/game.tsv` | 1 | `zip_store .dat:.mp4:.resource:.ress` (was with `:.metallib`): Android reads no `.metallib` | `# PEANUTS:` on the line above |
| `dm/games/0100633007D48000/shader_files.tsv` | new | written by a full `shader_split.py` run with `DM_SPLIT_FILES`: 12 RomFS files | `# PEANUTS:` on its second line (build and version) |

## Hollow Knight: Silksong on Android: the game note, push_desc_qcom_old, Fast Prepare and zip_store (2026-11-29)

The profile (`010013C00E930000`, 1.0.30000) from Banana Native, run on a Retroid Pocket Flip 2 (Turnip) and an AYN Odin 2 (Qualcomm and Turnip). No `readiness.tsv` and no release-list rows: the maintainer adds those after their own device runs (`peanuts/docs/CONTRIBUTING.md`, "A new-game pull request").

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010013C00E930000/README.md` | 3 | a "What it needs" row for `push_desc_qcom_old off`; "Tested on Android" (with the push-descriptor runs, frame rate, memory and Fast Prepare); the Mac's geometry-shader item noted for Android; an Open item for Android | `PEANUTS begin`/`end`, `<!-- PEANUTS -->` |
| `dm/games/010013C00E930000/game.tsv` | 2 | `zip_store .assets:.bin:.bundle:.dat:.mp4:.ress` (was with `:.metallib`): Android reads no `.metallib`; `push_desc_qcom_old off` in a new Rendering section: lighting artefacts on Qualcomm's driver before 512.800 | `# PEANUTS:` on the line above each |
| `dm/games/010013C00E930000/shader_files.tsv` | new | written by a full `shader_split.py` run with `DM_SPLIT_FILES`: 20 RomFS files | `# PEANUTS:` on its second line (build and version) |

## A program with no vertex shader leaves the vertex stage bound (2026-11-30)

Captain Tsubasa: Rise of New Champions (Tamsoft, SDK 9.3.0) drew nothing on Android: nn::gfx binds its one-stage programs (a vertex-only and a pixel-only one per BNSH, made without separation) with all graphics stage bits (0x1f), and the replay gave the vertex stage to the pixel program. On Maxwell the vertex stage cannot be disabled, so the vertex shader bound before stays: `vka_state_op` now leaves it when the new program is known to have no vertex shader (docs/reference/rendering.md, "A program with no vertex shader leaves the vertex stage bound"). Every game; programs with a vertex shader bind as before.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_draw.c` | 4 | include `vka_bindprog.h`; `prog_ps` (the serial cache lookup, taken out of `resolve`) with a forward declaration; `OP_BIND_PROGRAM` replaces the stages of `vka_bindprog_mask` | `PEANUTS` on each hunk |
| `dm/gfx/vk_android/vka_bindprog.h` | new | `vka_bindprog_mask`: the graphics stages a bind replaces | `PEANUTS` header |
| `dm/host/tests/t_android_bindprog.c` | new | the mask cases and the Tsubasa / Dread bind sequences | `PEANUTS` header |
| `dm/host/tests/Makefile` | 2 | `t_android_bindprog` in `run` | `# PEANUTS:` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1 each | the section and its symptom line | docs |

Not in the shader chain: no library rebuild. Upstream candidate: yes (a replay semantics fix for any nn::gfx game with one-stage shaders made without separation).

### Shader members of Yacht Club Games' YCD containers in the shader split (2026-11-30)

`shader_split.py` reads a file that starts with `YCD\0` by its member table (a `.pak.yc`; a YCD container with no member table goes on to the other readers): the `.vert.bin` / `.frag.bin` members are taken whole as `{control length, code length, control section, code area}` shaders, the `shaders/shader.db` member gives the vertex / pixel pairs, and every other member is scanned as a loose file (Mina the Hollower: 110 shaders, 120 pairs from `shaders.pak.yc`). [Reference](../docs/reference/shaders.md#shader-members-of-yacht-club-games-ycd-containers).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/ycd.py` | new | YCD headers, `.pak.yc` member tables, shader members, `shader.db` programs | Peanuts' own file (`# PEANUTS:` header) |
| `dm/gfx/tools/shader_split.py` | 3 | the YCD source line in the header; `ycd_pak_table` / `ycd_shaders`; the `YCD\0` case in `scan_file_in` | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/tools/tests/test_split_ycd.py` | new | the member table, shader members and `shader.db` pairs, and a YCD file with no member table, on synthetic files | `PEANUTS` |
| `docs/reference/shaders.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line | `<!-- PEANUTS -->` / generated |

Upstream candidate: yes (the reader is general; only files that start with `YCD\0` and parse as a member table change).

### Unreal pak version 9 (frozen index) in the shader split (2026-11-30)

One Piece Odyssey Deluxe Edition (UE 4.25) ships version 9 paks (`PakFile_Version_FrozenIndex`): the footer has one more byte than version 8, `bIndexIsFrozen`, between the SHA-1 and the compression names (magic 0xcd from the end), and all three of its paks have the index frozen (a memory image of `FPakFile`, UTF-16 names). `uepak.py` read only 4, 7, 8 and 11, and `unreal_paks` swallowed the footer error, so the split reported `shaders: 0` with no `[RED]`. With this change the split reads the two shader code archives in `pakchunk0` (36,338 shaders).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/uepak.py` | 8 | version 9 footer (`magic_back` 0xcd, `footer` names one byte later); `frozen()` and `frozen_index()` (the frozen index, layout as CUE4Parse reads it, every pointer and count checked); `Pak` reads a frozen index; `inline_shaders` returns False for a v9 pak whose index names `.ushaderbytecode`, None for one with no `.uexp`; `job(pak_decode=)` for archives the pak compressed with the game's codec (LZ5); `unreal_paks` prints `[RED]` for a file with the pak magic in its last 0x100 bytes whose footer is not read (`magic_near_end`) | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/gfx/tools/ue_ondevice.py` | 1 | `decode` passes a lazy `pak_decode` to `uepak.job`: the game host (or the `DM_OODLE_OOZ` worker) starts on the first such block only; a clear ValueError without a decoder | `PEANUTS` |
| `dm/tools/tests/test_uepak_v9.py` | new | synthetic v9 paks, legacy and frozen index, stored / Zlib / stub-LZ5 entries, a v2 archive with LZ4 shaders: footer, frozen flag, `Pak.read`, `job` + `finish`, `ue_ondevice.decode` with a stub `DM_OODLE_OOZ` worker, the no-decoder error, movie paks, a damaged image, the new `[RED]` | `PEANUTS:` in the docstring |

Not in the shader chain (`VK_FILES`): no library rebuild. Upstream candidate: yes (a reader gap any UE 4.25 title with a frozen index has).

### On-device Build of an all-run-time-shader profile (The Binding of Isaac: Afterbirth+, 2026-11-30)

The app's Build stopped at the first pass for a profile whose every shader is a GLSLC run-time capture (`emptySplit`, then the empty selection, then `vk_android_delta.py package_keys`), before Build's capture boot could run. Such a profile is now told from its map (`RuntimeShaderMap.allRuntime`: every `.bin` row `/glslc_capture/`, at least one; only `010021C000B6A000` among the shipped profiles): its empty first split passes, every key is validated absent (`missingRuntime`, unchanged), the first library is empty, the capture boot collects the shaders and the second pass builds the full library, which `BuildService.stepRuntimeShaders` still requires complete. FE3H's mixed path and every other game's are unchanged; an empty split of any other game is still refused.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/peanuts/build/RuntimeShaderMap.java` | 1 | `allRuntime(File)` | `PEANUTS begin`/`end` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 3 | `emptySplit` passes an all-run-time profile; the empty-selection stop skips its validated first pass; `allRuntime(Job)` helper | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/gfx/tools/vk_android_delta.py`, `dm/gfx/tools/vk_android_build.py`, `dm/gfx/tools/vk_android_same.tsv` | 1 each | `package_keys` runtime keys; see "Shader-chain exceptions" | `PEANUTS begin`/`end`, `# PEANUTS:`; the `.tsv` row allow-listed |
| `peanuts/tests/test_runtime_shader_map.py`, `dm/tools/tests/test_android_shader_delta.py` | 1-2 each | `test_all_runtime_profiles`, `test_all_runtime_first_pass` | `PEANUTS`, `PEANUTS begin`/`end` |
| `docs/reference/shaders.md`, `peanuts/docs/CONTRIBUTING.md` | 1 each | the first pass of an all-run-time profile | `**PEANUTS:**` |

Upstream candidate: yes, with the phone's run-time shader capture.

### Mega Man 11 (0100B0C0086B0000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for Mega Man 11 (1.0.1, `v65536`), Capcom's MT Framework on SDK 4.5.0. Packed on the PC, played on an AYN Thor (Turnip 27.0.0-R2).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100B0C0086B0000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for Mega Man 11 (`1.0.1`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |

Frame rate: no caps, only Game owned (MT Framework runs fixed frames; a 30 cap ran it slow on the AYN Thor, Turnip 27.0.0-R2, 2026-11-30); the reason is a comment block at the end of `game.tsv`.

### Ori and the Will of the Wisps (01008DD013200000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for Ori and the Will of the Wisps (1.2.1, `v196608`), Unity 2018.4.24f1 on SDK 9.4.0. Packed on the PC, played on an AYN Thor (Turnip 27.0.0-R2). Uses #914's program keys by serial.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01008DD013200000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for Ori and the Will of the Wisps (`1.2.1`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: `present_interval display`, caps 30 to 120 fps (`fps_limit 60`, `fps_limit_max 120`, `fps_limit_min 30`). 30 to 120 kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30); 20 ran slow.

### Europa (0100C8E01DD16000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for Europa (1.4.0, `v262144`), Unreal Engine 4.26 / 4.27 on SDK 17.5.3. Packed on the PC (split with the ooz worker, `DM_OODLE_OOZ`), played on an AYN Thor (Turnip 27.0.0-R2) with `recommend any pso_async=off`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100C8E01DD16000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for Europa (`1.4.0`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: `fps_target 60`, `present_interval display`, caps 20 to 120 fps and the two FPSLocker Warehouse rows for 1.4.0 (`t.MaxFPS`, `r.VSync`). Every cap kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30).

### No More Heroes 3 (01007C600EB42000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for No More Heroes 3 (1.1.1, `v262144`), Unreal Engine 4.26 / 4.27 on SDK 10.4.1. Provisional: packed on the PC (Unreal shader code archives, LZ4, decoded by the split with `DM_UE_DECODE`), played on an AYN Thor (Turnip 27.0.0-R2) through the prologue with `recommend any pso_async=off`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01007C600EB42000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for No More Heroes 3 (`1.1.1`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: `fps_target 60`, `present_interval display`, caps 20 to 120 fps and two reviewed rows of our own for 1.1.1 (`t.MaxFPS`, `r.VSync`; the Warehouse has no config for this game). Every cap kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30).

### Master Detective Archives: RAIN CODE (0100149019460000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for Master Detective Archives: RAIN CODE (1.4.0, `v458752`), Unreal Engine 4 (IoStore) on SDK 14.3.0. Provisional: packed on the PC (shaders inline in the cooked IoStore packages, Oodle, decoded by the split with the ooz worker), played on an AYN Thor (Turnip 27.0.0-R2) through the prologue with `recommend any pso_async=off`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100149019460000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for Master Detective Archives: RAIN CODE (`1.4.0`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: `fps_target 60`, `present_interval display`, caps 20 to 120 fps and the two FPSLocker Warehouse rows for 1.4.0 (`t.MaxFPS`, `r.VSync`). Every cap kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30).

### Captain Tsubasa: Rise of New Champions (0100EAE010560000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for Captain Tsubasa: Rise of New Champions (update `v1048576`), Tamsoft's in-house engine on SDK 9.3.0. Provisional: packed on the PC (523 plain NVN shaders in `tam_sys/Shader`, read by the split directly), played on an AYN Thor (Turnip 27.0.0-R2) with the host fix for programs with no vertex shader.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100EAE010560000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for Captain Tsubasa: Rise of New Champions (`v1048576`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: `fps_limit 60` (caps up to 60, the game keeps its own present interval). 60 kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30); 20 and 30 not measured.

### Mina the Hollower (0100DCD01F306000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for Mina the Hollower (1.0.0, `v0`), Yacht Club Games' engine on SDK 21.4.3. Provisional: packed on the PC through the YCD reader. It plays on the AYN Thor into the prologue with a 32 GB alias region: SDK 21 keeps the 1 GB node area, and the game takes 16 GB + 2 × 4 GB of address regions.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100DCD01F306000/` (new: `game.tsv`, `README.md`, shader tables, `shader_files.tsv`) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for Mina the Hollower (`1.0.0`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/reference/memory.md` | 1 | Mina the Hollower in the SDK 21 node-area entry | `<!-- PEANUTS -->` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: `present_interval display`, caps 30 to 60 fps (`fps_limit 60`, `fps_limit_min 30`). 30 and 60 kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30); 20 ran at about 2/3.

### One Piece Odyssey Deluxe Edition (0100D9601A994000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for One Piece Odyssey Deluxe Edition (1.0.0, `v0`), Unreal Engine 4.25 on SDK 15.3.0. Provisional: packed on the PC (36,338 shaders from the two shader code archives in pakchunk0, read with the version 9 frozen-index reader of #1176; no LZ5 needed), played on an AYN Thor (Turnip 27.0.0-R2) to free control in the first area.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100D9601A994000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for One Piece Odyssey Deluxe Edition (`1.0.0`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: `fps_target 60`, `present_interval display`, caps 20 to 120 fps and three rows from the FPSLocker Warehouse config for 1.0.0, with its `t.MaxFPS` and `r.VSync` addresses swapped back (checked on the device). Every cap kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30).

Upstream candidate: yes (the game profile).

### AI: THE SOMNIUM FILES - nirvanA Initiative (0100713016CCC000) memory layout for Android (2026-11-30)

With the host's map limit, the profile's 1 GB pool ran out right after the opening movies of a new game on Android (MapPhysicalMemory refused at 0.94 GB mapped, then SIGSEGV at `main+0x986548`). Advance Wars 1+2: Re-Boot Camp's layout (16 GB alias region, retail pool) fixed it; 1.26 GB mapped into the first investigation. AYN Thor, Turnip 27.0.0-R2.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100713016CCC000/game.tsv` | 2 | `mem_reserve 0x428000000`, `mem_alias 0x400000000`, `app_pool 0xCD500000` (were `0x140000000`, `0x118000000`, `0x40000000`); the frame rate block at the end (`fps_modes 60`, `fps_limit 60`) | `# PEANUTS:` on the lines above |
| `dm/games/0100713016CCC000/README.md` | 3 | the layout's row in the table, a Memory bullet (the crash, the fix, what was measured) and a Rendering bullet (Android frame rate: 60 only) | `PEANUTS`, `<!-- PEANUTS -->` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Frame rate: only 60 and Game owned are offered (`fps_modes 60`, 60 by default). On the AYN Thor (Turnip 27.0.0-R2, 2026-11-30) the camera turn scaled with the frame rate: about 1/3, 1/2 and 2 times the 60 fps turn at 20, 30 and 120.

Upstream candidate: no (Android address space only; the frame rate rows are Android launcher keys).

### DRAGON QUEST XI S (01006C300E9F0000) frame rate caps on Android (2026-11-30)

Caps from 20 to 120 fps on Android with the six FPSLocker Warehouse rows for 1.0.4: `t.MaxFPS` follows the cap, `r.VSync` off, and the four dynamic-resolution time budgets scale with the cap. `fps_target 60` stays. Every cap kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30); the field stayed GPU-bound at 48-49 fps at caps of 60 and above.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01006C300E9F0000/game.tsv` | 1 | `present_interval display`, `fps_limit 60`, `fps_limit_max 120` and six `fpslocker` rows at the end | `# PEANUTS:` on the lines above |
| `dm/games/01006C300E9F0000/README.md` | 1 | a Frame rate bullet: the Android caps, the rows and the Thor results | `<!-- PEANUTS -->` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |

Upstream candidate: no (Android launcher keys and build-bound rows).

### The Binding of Isaac: Afterbirth+ (010021C000B6A000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for The Binding of Isaac: Afterbirth+ (1.7.9b, `v524288`, with the Repentance DLC), Nicalis' KAGE engine on SDK 13.3.5. The game compiles all its shaders at run time with GLSLC; the tables come from a device capture (`DM_GLSLC_CAPTURE`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010021C000B6A000/` (new: `game.tsv`, `README.md`, shader tables) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for The Binding of Isaac: Afterbirth+ (`1.7.9b`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | generated | `dm/tools/docs_patches.py` | (generated) |
| `dm/tools/tests/test_android_stats_cap.py` | 1 | `010021C000B6A000` in `OWNED_BEFORE`: it joins the 60 fps default (`fps_limit_present 1`, no `fps_limit`) | `# PEANUTS:` |

Frame rate: `fps_limit_present 1`, `fps_modes 20,30,60`. With Repentance, 20, 30 and 60 kept game speed on the AYN Thor (Turnip 27.0.0-R2, 2026-11-30); 45 ran about 1.5 times fast.

Upstream candidate: yes (the game profile).

## shader_split: KTGL LINKDATA with its index inside (`.lnk`) (2026-11-29)

The split's reader of KTGL LINKDATA archives that carry their index inside (`data_NN.lnk`), needed by DEAD OR ALIVE Xtreme 3 Scarlet's profile (#941). The shader reader is not a shader-cache input (`dmsh_chain.py` `FILES`), so no library version moves.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/shader_split.py` | 3 | `lnk_entries`, `kt_lnk`, `linkdata_entries` and their use in `linkdata_jobs` / `linkdata_shaders`, plus a header line: LINKDATA archives that carry their index inside (`data_NN.lnk`), whose compressed entries are 0x10-aligned chunks of a `u32` (`0x8000 |` zlib length, or plain length) and its bytes. `linkdata_entries` tries the index beside the archive first (`linkdata_index`: Three Houses' `DATA0.bin`, Pokopia's `LI_*.IDX`; the same tuples as before) and reads the index inside a `.lnk` only when there is none; both callers take its entries. The game's split went from 23 shaders to 544. Checked on all 7,873 compressed entries of the game's update and add-on archives. Upstream candidate: yes | `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_split_linkdata.py` | new | synthetic `.lnk` (compressed and plain chunks, cut, broken zlib, size mismatch) and a `DATA0.bin` / `DATA1.bin` pair, through `linkdata_jobs` and `linkdata_shaders`; it passes on the reader before and after the change | `PEANUTS` |
| `docs/reference/shaders.md`, `docs/agents/01-extract.md` | 1 each | the `.lnk` form under SPKG packages in KTGL LINKDATA, and beside Three Houses' LINKDATA | `PEANUTS` |
## Broforce on Android: a new profile (2026-11-30)

A new profile, `dm/games/010060A00B53C000/` (1.1.3167, v327680), made from the NSP script's provisional one and run on an AYN Odin 2 (Qualcomm and Turnip). Banana Native and nxnative have no profile for it. No `readiness.tsv` and no release-list rows: the maintainer adds those after their own device runs (`peanuts/docs/CONTRIBUTING.md`, "A new-game pull request").

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010060A00B53C000/game.tsv`, `README.md` | new | the profile (provisional, with `mem_used 0x5a00000`) and the note | `# PEANUTS:` in the header and above the line set by hand; `<!-- PEANUTS -->` first in the note |
| `dm/games/010060A00B53C000/shader_files.tsv` | new | written by a full `shader_split.py` run with `DM_SPLIT_FILES`: 15 RomFS files | `# PEANUTS:` on its second line (build and version) |
| `dm/games/010060A00B53C000/` generated tables (`shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`) | new | as the NSP script and `shader_split.py` wrote them | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/README.md` | 1 | the game's row | `<!-- PEANUTS -->` in its last cell |

Upstream candidate: could be (Banana Native has no profile for Broforce; it was not run on the Mac).
### Shader images viewed in the format the shader declares (2026-11-29)

Kirby Star Allies' fire, ice and freeze marks drew black: the decal shaders load the G-buffer through images declared `r32ui` / `rg32ui`, and the replay viewed them in the texture's own channels. `vka_imgdecl.h` reads each set-0 shader image's declared format; such a binding is viewed in it when the texel size matches. Off on Qualcomm's driver (`VK_DRIVER_ID_QUALCOMM_PROPRIETARY`, `DM_VK_IMG_DECL`): without UBWC its G-buffer draws in vertical strips (cause open, docs/reference/rendering.md).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_imgdecl.h` | new | the declared-format reader | `// PEANUTS:` |
| `dm/gfx/vk_android/vka.h`, `vka_draw.c`, `vka_shader.c`, `vka_tex.c`, `vka_ctl.c` | several | the view in the declared format, the Qualcomm gate, the log line with the count of shaders that declare a format (file-scope counter and `vka_shader_imgdecl_count`), the `ctl stats` line with the exact total, the fallback to the texture's own view when the declared one cannot be made | `// PEANUTS` |
| `dm/gfx/vk_android/vka_auto.h` | 1 | the `[auto]` rule: `DM_VK_IMG_DECL=0` on Qualcomm's driver | `(PEANUTS)` |
| `dm/host/tests/t_android_auto.c`, `Makefile`; `t_android_imgdecl.c` (new) | 3 | the rule counts on Qualcomm's driver; the scan's test | `// PEANUTS` / `# PEANUTS` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | the `DM_VK_IMG_DECL` rows | generated rows |

Upstream candidate: yes.

## BALL x PIT on Android: update 1.308, the game note, Fast Prepare, zip_store and pad_layout (2026-11-29)

The profile (`010086A022444000`) from Banana Native, made on the Mac for 1.293; 1.308 (v524288) added, its tables remade, and run on an AYN Odin 2 (Turnip and Qualcomm). No `readiness.tsv` and no release-list rows: the maintainer adds those after their own device runs (`peanuts/docs/CONTRIBUTING.md`, "A new-game pull request").

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010086A022444000/game.tsv` | 2 | a `build` row for 1.308 (only `main` changed), `package` and `shader_versions` v524288; `zip_store` without `:.metallib`; the 1.308 shader count; no `pad_layout` (Android reads neither) | `# PEANUTS:` on the line above each |
| `dm/games/010086A022444000/README.md` | 2 | the header's 1.308 pointer; "Tested on Android" (1.308, the runs, the Qualcomm block artefacts, frame rate, memory and Fast Prepare); an Open section | `<!-- PEANUTS -->`, `PEANUTS begin`/`end` |
| `dm/games/010086A022444000/shader_files.tsv` | new | written by a full `shader_split.py` run with `DM_SPLIT_FILES`: 20 RomFS files | `# PEANUTS:` on its second line (build and version) |
| `dm/games/010086A022444000/shader_map.tsv`, `shader_facts.tsv`, `shader_pairs.tsv` | whole | remade by `shader_split.py` from 1.308: 45,595 shaders (1.293: 38,099) | `peanuts/upstream-unmarked.txt` |
| `dm/games/README.md` | 1 | BALL x PIT's version 1.293 → 1.308 | `<!-- PEANUTS -->` in the row's last cell |

## Pepper Grinder on Android: a new profile (2026-11-29)

A new profile, `dm/games/0100B98019068000/` (1.0.4, v262144), made from the NSP script's provisional one and run on an AYN Odin 2 (Qualcomm and Turnip). Banana Native and nxnative have no profile for it. No `readiness.tsv` and no release-list rows: the maintainer adds those after their own device runs (`peanuts/docs/CONTRIBUTING.md`, "A new-game pull request").

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100B98019068000/game.tsv`, `README.md` | new | the profile (provisional, with `shader_groups /Assets.dat=assets` and `mem_used 0x54f4000`) and the note | `# PEANUTS:` in the header and above each line set by hand; `<!-- PEANUTS -->` first in the note |
| `dm/games/0100B98019068000/shader_files.tsv` | new | written by a full `shader_split.py` run with `DM_SPLIT_FILES`: `Assets.dat` | `# PEANUTS:` on its second line (build and version) |
| `dm/games/0100B98019068000/` generated tables (`shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`) | new | as the NSP script and `shader_split.py` wrote them | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/README.md` | 1 | the game's row | `<!-- PEANUTS -->` in its last cell |
| `docs/agents/game-patches.md` | 2 | regenerated by `dm/tools/docs_patches.py`: Pepper Grinder 1.0.4 among the games of `sdk` `12f16103…`, and that row's game count | generated (`docs_patches.py`) |

Upstream candidate: could be (Banana Native has no profile for Pepper Grinder; it was not run on the Mac).

## Companions without a second screen: a TV either way, and the in-game menu (2026-11-29, #1013)

A game's companion only loaded on a device with a second screen of its own: elsewhere its Second screen was Off by default and the build did not even install it.
Now it installs and loads on every device. A second screen shows it as before; while Play on the TV has the game on a TV, the device's own screen shows it instead
of going black, as #774 asks (its AYN Odin 2 kept Home in front of the companion with Second screen On: not reproduced here); Settings › Screens has a switch, Companion on a TV, which keeps the game on the device and puts the companion on a TV or monitor (#1087;
Play on the TV comes first); on a device with one screen the in-game menu has a Companion row that opens the page over the game until Back or B. The game runs on behind it:
the companion runtime only ticks while the game does (`dm/peanuts/peanuts.c` `rt_thread`), so a page over a paused game would stand still.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 0 | the `Companion.env` hook's comment: Off is no longer the default without a second display | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/InGamePanel.java` | 3 | `attach`: the Companion row after Pause when `Companion.inMenu`; its field; `reset` clears it | `// PEANUTS` |

Peanuts' own: `dev.peanuts.Companion` (`companionDisplay`, `inMenu`, `notHere`, `openHere`), `CompanionDialog` (new), `PeanutsPrefs` (`tvCompanion`, `installCompanion`'s
default), `settings.CompanionSection` (the default and the row's text), `ui.LibrarySettings` (the switch), `ui.SettingsSections`,
`ui.SettingsHelp`.
Tests: `peanuts/tests/test_tv_screens.py`, `peanuts/tests/test_ingame_menus.py`. Upstream candidate: no (it is Peanuts' companion).

## The companion beside the game on one screen, with a controller (2026-11-29, #1013)

On a device without a second screen of its own, while a controller is connected, the game and its companion share the screen: the game's surface and its
touch layer take the game's area, the companion's page the rest of the window in a SurfaceView of its own (so a new frame of the page does not make the
game's window draw again). Side by side or stacked, whichever leaves both bigger (`BesideLayout.auto`); Arrange screens in the in-game menu moves and
resizes the two and keeps the arrangement per game and screen shape. Without a controller the touch controls need the whole screen, so the game keeps it,
as on #1134. Settings › Screens › Companion beside the game turns it off. The runtime's `@screen.mode` stays "physical": the page is drawn and its touches
are mapped as on the second screen.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 3 | `onCreate` after the touch layer: `CompanionBeside.attach(this, root, surface, controls)`; `padConnected` and `onInputDeviceRemoved` beside `controls.setGamepad`: `CompanionBeside.gamepad(this, connected)` | trailing `// PEANUTS: ...` |
| `android/app/src/main/java/dev/nxnative/android/InGamePanel.java` | 2 | `attach`: the Arrange screens row after Companion; its field and `reset` | `// PEANUTS` |

Peanuts' own: `dev.peanuts.CompanionBeside`, `BesideLayout`, `ArrangeScreens` (new), `CompanionPage` (`PageSurface`, the page in the game's own window, the
count of pages that show), `Companion` (`besideFree`, the calls that tell `CompanionBeside`), `PeanutsPrefs` (`beside`; `besideLayout` in a file of its own, `peanuts_beside`, which only the game process writes), `ui.LibrarySettings`,
`ui.SettingsSections`, `ui.SettingsHelp`. Tests: `peanuts/tests/test_companion_beside.py` (`BesideLayoutJvmTest`), `peanuts/tests/test_ingame_menus.py`.
Upstream candidate: no (it is Peanuts' companion).

## The shaders a files mod brings (2026-11-29)

A files mod with models of its own brings shaders the game's library lacks, and the host left their draws out. Each mod with files now gets a library of those
shaders beside its files (`dm/peanuts/mods/mod_shaders.py`: `shader_split.py`'s scan of the mod's files, the game's keys left out, `vk_android_build.py` on the
rest), made by the packer after the install and before a start, and the host searches it after the game's. [Shaders a mod brings](../android/SHADERS.md#shaders-a-mod-brings).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_shader.c` | 6 | `mod_libs_load` / `lib_find` (one span) and its call in `lib_load`; `vka_shader_by_key`, `vka_shader_lib_has`, `vka_shaders_by_keys` and `vka_prog_shaders` look a key up through `lib_find` | `// PEANUTS begin`/`end`, `// PEANUTS:` |
| `android/app/src/ondevice/java/dev/nxnative/android/PackService.java` | 3 | `MSG_MOD_SHADERS*`; their cases in `handle`; `modShaders` / `modShadersDone` (one span) | `/** PEANUTS: */`, `// PEANUTS:`, `// PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | `launch` goes on through `launchModShaders` (in the upgrade's span) | `PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | the `DM_VK_SHLIB_MODS` line after the mods' `DM_ROMFS_OVERLAY` | `// PEANUTS:` |
| `android/app/build.gradle` | 1 | `dm/peanuts/mods/*.py` into `tools.zip` | `// PEANUTS:` |
| `android/SHADERS.md`, `docs/reference/shaders.md`, `docs/agents/symptoms.md`, `dm/games/0100152000022000/README.md` | 1 each | the section, the entry, its symptom line, the game note's line | `<!-- PEANUTS -->` spans / generated |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1, 1 | the `DM_VK_SHLIB_MODS` row (internal: the launcher sets it) | `[PEANUTS]` / Peanuts' row |

Peanuts' own files: `dm/peanuts/mods/mod_shaders.py`, `dev.peanuts.mods.ModShaders`, `dev.peanuts.build.ModShadersUi`, `ModRuntime.shadersTodo` / `shadersEnv`,
the install's question in `ModsSection.importDone`, `peanuts/tests/test_mod_shaders.py`, `test_mod_shaders_java.py`, `ModShadersJvmTest`.

Upstream candidate: no (Peanuts' mods).

### amiibo: a virtual stand the app places amiibo on (2026-11-24, GitHub issue #582, Part A: engine and store)
### amiibo: a virtual stand the app places amiibo on (2026-11-24, GitHub issue #582, Part A: engine and store; opt-in since 2026-11-26)

Games read amiibo through `nn::nfp`, which upstream's `hle_sdk16.c` takes over with one NFC device that never finds a tag. The take-over sits above
the SDK's NFC service and above the figures' encryption, so a game asks for plain TagInfo, ModelInfo, CommonInfo, RegisterInfo and application area
bytes: a virtual tag needs no amiibo keys. `dm/peanuts/peanuts_amiibo.c` takes over the same nfc and nfp symbols, only in a game the player turned
amiibo on for (2026-11-26, igawa6's review of #711: an opt-in, not a replacement for every game). Settings › Users › amiibo (off by default) and the
game's own amiibo switch in its Game options (`dev.peanuts.amiibo.AmiiboSwitch`) start the game with `PN_AMIIBO=1`; the loader's `force_lookup` asks
`peanuts_amiibo_force` before its own table, which answers only then. Its take-overs sit in a table of their own (the section `pnamiibo`, as
`HLE_FORCE` builds `swforce`), so `hle_sdk16.c`'s block stays unchanged and every other game gets it as before. With amiibo on:
the app places an amiibo (`Bridge.amiiboPlace`, the amiibo's ID, the tag's UID, the nickname, the player's Mii as owner, the dates and the games' data it
keeps), the activate event is signalled, the game mounts and reads it, its writes (Flush, Create and Recreate of its area) go to the amiibo's folder from a
helper thread, and a second after the game unmounted it the tag leaves the stand on its own (the deactivate event), as Breath of the Wild expects. An
amiibo placed in advance is found 0.3 s after the game's next search. Areas are kept per access ID, so one amiibo serves every game. `nn::nfc::IsNfcEnabled`
answers on now (upstream's open note: nfp and nfc agree). The amiibo settings applets end at once (already registered, nothing to erase or restore).
`Bridge.amiiboStatus` tells the app whether the game searches and what lies on the stand. The app's side, `dev.peanuts.amiibo`: AmiiboAPI's table
(MIT) offline (`peanuts/scripts/amiibo-db.py` makes `android/app/src/peanuts/res/raw/amiibo_db.tsv`), the player's own amiibo (`files/amiibo/own`), imports
of .bin files, folders and ZIP packs (ID and UID only, no keys), pictures loaded on demand, and the adb control's `game do=amiibo`. The pictures are
downloaded from AmiiboAPI's images on GitHub only once the player turns them on, and only while amiibo is on in Settings or for a game
(`AmiiboSwitch.picturesOn`; the pictures off by default, 2026-11-26 and 2026-11-28: igawa6's review of #711, strictly opt-in; Part B has the row);
otherwise nothing is downloaded and Peanuts' own card stands in. A download that gets no answer at all pauses every download for five minutes
(igawa6's review of #711, 2026-11-29: a slow or captive network). See `peanuts/docs/AMIIBO.md`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/loader.c` | 1 | `force_lookup`: `peanuts_amiibo_force(name)` first, under `#ifdef PN_AMIIBO` (NULL unless the game started with `PN_AMIIBO=1`) | `// PEANUTS:` |
| `android/host/CMakeLists.txt` | 3 | `dm/peanuts/peanuts_amiibo.c` in `HOST_C`; `PN_AMIIBO` in both kinds of host's definitions (on the marked lines of `DM_NSP_DIRECT`) | `# PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `settingsEnv`: `AmiiboSwitch.env` after `Companion.env` | `// PEANUTS:` |
| `android/app/src/main/java/dev/nxnative/android/GameSettings.java` | 1 | Game options: the game's amiibo switch after Time of day, above Mods & Cheats, for a game that uses amiibo (`AmiiboSwitch.offered`) | `// PEANUTS:` |
| `android/NOTICE.md` | 1 | AmiiboAPI's table (MIT) and its pictures (once turned on) | `<!-- PEANUTS -->` |
| `dm/tools/tests/test_wiki.py` | 1 | amiibo (the game's switch) in `UNDOCUMENTED`: Peanuts Native's row, described in `peanuts/docs/AMIIBO.md` | inside its `PEANUTS` span |
| `docs/agents/game-patches.md` | 1 | generated again (`dm/tools/docs_patches.py`): two of `loader.c`'s line numbers move with the hook | generated, allow-listed |

Peanuts-owned: `dm/peanuts/peanuts_amiibo.c`, `dev.peanuts.amiibo` (`AmiiboDb`, `AmiiboBin`, `AmiiboStore`, `AmiiboTag`, `AmiiboImport`, `AmiiboFiles`,
`AmiiboStand`, `AmiiboSwitch`, `AmiiboPictures`), `Bridge.amiibo*`, AmiiboAPI's line in `AboutData`, Settings' amiibo row (`LibrarySettings`, `SettingsSections`,
`SettingsHelp`; `SettingsPage` hands Users' amiibo group to `UsersPage`, which draws it under the users) and the game's (`GameAreas`, `GameHelp`), the `amiibo` action of `dev.peanuts.ctl.GameLive` and `GameLink`, `peanuts/scripts/amiibo-db.py`,
`amiibo_db.tsv`. Tests: `peanuts/tests/test_amiibo_host.py` (the stand in C with made-up IDs, off without `PN_AMIIBO=1`, and that its symbols are
the upstream block's, which stays whole),
`peanuts/tests/test_amiibo.py` (`AmiiboJvmTest`: the table, dumps made in the test, imports, the store, the host's description; no keys or dumps in the
repository; `AmiiboPicturesJvmTest`: no connection and no cache folder while the pictures or amiibo are off), `peanuts/tests/test_ctl.py`. `upstream-update.sh --check` counts `android/app/src/jvmtest/java/dev/peanuts/` (the JVM tests of
Peanuts' own classes) as Peanuts-owned.

### amiibo Part B: a game's amiibo on its page (2026-11-24, GitHub issue #582, on Part A)

A game that uses amiibo (AmiiboAPI's table lists it, or it was seen initializing nfp) gets an amiibo tile after Controls. Its area
(`dev.peanuts.amiibo.AmiiboPage`): the game's amiibo switch (`AmiiboSwitch`, the same as the one in its Game options; 2026-11-26), the player's own amiibo
that fit the game (the last placed in it first), then every amiibo that fits it, as square pictures with their names; a search over all of them (name, series, game series); Import of .bin files or ZIP packs, or a folder (the system's picker,
`LibrarySettings.result`, codes 87 and 88). An amiibo opens its page in the area: the picture, series and type, what it does in this game, the game's data on
it with Reset game data (that game's area only), where it came from and how often it was placed, the other games that use it, and Remove from yours. B goes
back from the page or the search to the pictures (`GamePage.onBack`). Pictures load when the area shows them (`AmiiboPictures`), once the player has
turned them on: Settings › Users › amiibo pictures (`LibrarySettings`, `SettingsSections`, `SettingsHelp`), off by default, says that turning it on
downloads them from AmiiboAPI on GitHub (raw.githubusercontent.com) (2026-11-26 and 2026-11-28, igawa6's review of #711 and #712: strictly opt-in), and
only while amiibo is on (`AmiiboSwitch.picturesOn`). Peanuts' own card (the stand icon, `pi_amiibo`) stands in until then, while they are off, offline, or when
there is none. The tile says "Off for this game" while amiibo is off for it. No upstream file changes.

Peanuts-owned: `AmiiboPage`, `GameAreas.AMIIBO`, its lines in `GamePage` and `LibrarySettings`, `pi_amiibo` (`peanuts/scripts/icons.py`). Tests:
`peanuts/tests/test_amiibo.py` (Page: the wiring, the switch, the pictures' row, pictures only on demand, the words),
`peanuts/tests/test_settings_search.py` ("mii" finds both amiibo rows), `peanuts/tests/test_game_page.py` (`GameAreasJvmTest`: the ten areas).

### amiibo Part C: the game asks, the player places (2026-11-24, GitHub issue #582, on Part B and the in-game menus)

In a game amiibo is on for (Part A's switch) and that uses amiibo the quick menu has an amiibo tab (between Mods and Controls, the new solid icon `pis_amiibo`: the stand, its waves, the figure
as the kernel). It shows what the stand has, a search, the player's own amiibo that fit and every one that fits, and "When a game looks for an amiibo":
Suggest one of mine (the default), Only light up this tab, Place my last one at once (`PeanutsPrefs.amiiboWhen`). While the game looks, the tab's rail item
lights up with a slowly breathing banana ring (`Rail.lit`). After 0.4 s of looking, once per search, a small card slides in at the bottom of the game's
screen (`AmiiboCard`): one of the player's own (or the last placed in this game) with A Place and B Not now, a short row when several fit (the last placed
first, left and right pick), or Choose an amiibo, which opens the quick menu on the amiibo tab. The quick menu never opens unasked. While the card shows it
has the controller; B closes it and the game goes on looking. A placed amiibo comes with a short show (`dev.peanuts.ui.AmiiboShow`,
about 2.3 s, any button skips it): the stand's ring pulses, the About peanut (PeanutArt) drops onto it, one firm haptic tick, the peanut cracks and
the amiibo's picture (Peanuts' own card offline or for none) rises out of the kernel, then stands with the line "On the stand"
and the amiibo's name; the game gets the tag at the crack. With the pictures off there is no show: the game gets the tag at once (no picture to rise out of the peanut). No title names the app beside amiibo (2026-11-26, igawa6's review of #713: it read like a joint
product). One picked from the list becomes the player's own copy (with its data for each
game). Placed from the tab while the game does not look, it is ready for the game's next search, and the show plays when the game takes it.

The stand is watched only while the game has its amiibo library open (2026-11-26, igawa6's review of #713: a game without amiibo pays nothing).
`AmiiboWatch.attach` starts nothing in a game amiibo is off for. In one it is on for, a thread sleeps in the host (`nxhost_peanuts_amiibo_wait_lib`,
`Bridge.amiiboWaitLib`: woken by nfp's Initialize and Finalize, 30 s at most), and the 150 ms reads of the stand run only while the library is open and
the game is in front.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/ModsPanel.java` | 5 | the amiibo tab in `opening`'s names; `openOn` around the tab to open on; its `build` line; `host()` for it; `padKey`: the controller's X (Take off) on the amiibo tab | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/InGamePanel.java` | 3 | `AmiiboWatch.attach` in `attach`; `AmiiboWatch.key` first in `backKey` and `menuKey` (the in-game menus shipped in 0.1.9, so these are marked) | `// PEANUTS` |

Peanuts-owned: `AmiiboTab`, `AmiiboCard`, `AmiiboWatch`, `dev.peanuts.ui.AmiiboShow`, `Rail.lit` and its `amiibo` icon, `PeanutsPrefs.amiiboWhen`,
`pis_amiibo.xml` (design icons.py, SOLID). Tests: `peanuts/tests/test_amiibo.py` (InGame: the tab's and the watch's wiring with their markers, the watch only while
the library is open, the menu never opens unasked, 0.4 s and once per search, Suggest by default, the show without a title beside amiibo, the words),
`peanuts/tests/test_amiibo_host.py` (the wait).

### Smoother next start: what a game's runs used is made before the next start (2026-11-24, the Peanuts tab's contract `dev.peanuts.shaders.ShaderWatch`; off by default)

The host already learns while a game runs: every pipeline it makes goes into the game's prewarm list (`vk_pipelines.keys`), and the next start makes the
list ahead. On Qualcomm's driver before 512.800 (the AYN Thor's own, 512.676) that is off by default, because the driver keeps about 6 MB outside the process
for each pipeline and the whole list made ahead ran games out of memory; every start there made its pipelines again while it played and skipped their draws
meanwhile (2,300-2,700 draws in each of eight runs of Tomodachi Life: Living the Dream with the pipeline cache warm). The Peanuts tab's switch, Learn shaders
while playing, turns on for one game (`PN_SHADERWATCH=1`, `dev.peanuts.shaders.HostWatch.env`): each run keeps the list's records it used, made while it
played or made ahead and then used, in a file of the game and the driver beside the list (`<list>.<driver tag or system>.hot`, `dm/peanuts/peanuts_swhot.h`:
hashes and the runs since each was used, at most 4,096 entries and 64 KB, an entry unused for 8 runs dropped). The next start makes those first and waits for
them before the game starts, behind Preparing shaders; the rest of the list follows in the background where the driver prewarms it, and where it does not only
those are made, by two threads that stop when less than `DM_VK_PREWARM_MEM_MB` is available. A record a game update or another shader library no longer has,
or another driver's, matches nothing and ages out. Transform feedback capture pipelines, which the list never holds (their variant's modules carry the layout
the game's program declares while it runs), are kept apart with that layout (`<list>.<driver>.tf`, `dm/peanuts/peanuts_swtf.h`, at most 64, aged out with the
`.hot` file) and made first too (`vka_tf_learned`); a draw's first use checks this run's layout. Off, nothing of it is read or written, and an explicit `DM_VK_PREWARM=0` still turns every prewarm off. The
tab's numbers come from the list (`vka_pso_watch`, `Bridge.shaderWatch`); turning the switch while the game runs takes effect at once for what this run keeps
(`Bridge.shaderWatchLearn`). [Pipelines made again while playing at every start (Android)](../docs/reference/rendering.md#pipelines-made-again-while-playing-at-every-start-android).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_pso.c` | 3 blocks, a span in `pw_start`, one-line hooks | the `sw_*` block (after `pw_mark_bad`, with `sw_tf_*`), `vka_pso_watch` and `sw_tf_make` (before `pw_main`); the includes of `peanuts_swhot.h` and `peanuts_swtf.h`; the declarations; `sw_path` and `sw_load` in `pc_open_once`, the list read flag after `pw_start`; `sw_save` in `save_now`; `g_sw_dirty` in `vka_pso_save`'s early return; `vka_pso_prepare_launch` enters the startup phase for learning on too (no seed needed; on Qualcomm's driver before 512.800 too) and waits for those records only (`sw_wait_hot`); `nxhost_prewarm_progress` counts them; `pw_note` notes the record this run made, and hands a capture variant's pipeline to `sw_tf_note`; `pw_main` counts the records done (`sw_step`; the start's progress only while the start waits for the threads, `g_pw_counting`, so `pp_prepare`'s count after it is its own), stops every thread below the memory floor where the driver does not prewarm before the old wait for memory (which it skips there: it waited for a thread that had stopped), and hands the record it makes to the entry (`t_sw_h`), and takes the capture pipelines first (`sw_tf_make`); `pw_start` orders every record before the cap (`sw_order`), two threads where the driver does not prewarm, joinable while the start waits; `gfx_obtain` and `cs_obtain` note a first use of an entry made ahead (`sw_used`, one field test) and keep the record in a new entry; `gval.swh` | `PEANUTS`; a `PEANUTS begin`/`PEANUTS end` block |
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 1 | `settingsEnv`: `HostWatch.env` after `Companion.env` | `// PEANUTS` |
| `android/host/CMakeLists.txt` | 1 | `dm/peanuts/peanuts_shaderwatch.c` in the host | `# PEANUTS` |
| `dm/host/tests/Makefile` | 1 | `peanuts-swhot`, `peanuts-swtf` (in the Peanuts block) | inside `# PEANUTS begin` / `end` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line | `<!-- PEANUTS: an entry of this fork. -->`; generated |
| `dm/games/0100F43008C44000/README.md` | 1 | the Found on this game line | `PEANUTS` |

Peanuts-owned: `dev.peanuts.shaders.HostWatch`, `HostCounts`, `dev.peanuts.Bridge.shaderWatch` / `shaderWatchLearn`, `dm/peanuts/peanuts_shaderwatch.c`,
`dm/peanuts/peanuts_swhot.h`, `dm/peanuts/peanuts_swtf.h`, `dm/gfx/vk_android/vka_tf.c` and `vka_tf.h` (Peanuts' transform feedback: `vka_tf_learned`,
`vka_tf_layout_of`, `vka_tf_is_variant`, the first-draw check `learned_holds` through `peanuts_swtf.h` `pn_swtf_holds`), the Found on line of `dm/games/010051F0207B2000/README.md`. Tests:
`peanuts/tests/test_shader_watch.py` (with `HostCountsJvmTest`, `dm/host/tests/t_peanuts_swhot.c` and `t_peanuts_swtf.c`).

## Peanuts Local, host side (2026-11-30)

Local wireless between devices on the same network through the co-op module upstream's host is already wired for (`dm/host/hle_coop.c`, `android/host/CMakeLists.txt`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/host/CMakeLists.txt`, `dm/host/tests/Makefile` | 1, 1 | the co-op module's default folder (CMake's `NX_COOP_VENDOR_DIR`, the host tests' `COOP_DIR`): `dm/peanuts/coop`, Peanuts Co-op (its README: the files, how the host and Peanuts Local use it, the protocol, the passphrase hash); a build tree configured with an earlier default takes it | `PEANUTS` |
| `dm/host/tests/Makefile`, `dm/host/tests/t_coop_sec_hash.c` (new) | 2 | `coop-sec-hash` in `run` where the module is: same passphrase with other leftovers hashes the same, another passphrase, mode or length does not, zero leftovers and sizes over 64 as before | `PEANUTS`, `begin`/`end` |
| `dm/host/hle_net.c` | 3 | H6: the socket error code in Linux numbers, as Horizon's bsd service numbers them (`SK_ENETDOWN` 100, `SK_EAGAIN` 11; they were FreeBSD's 50 and 35, Linux's ENOCSI and EDEADLK); `dm_sk_seterr` also sets the game's C errno, as the eventfds do | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_offline.c` | 1 | H6: its `SK_ENETDOWN` 100 | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_coop.c`, `dm/host/hle_coop.h` | 1, 2 | H6: `dm_coop_ret` turns the module's FreeBSD numbers into Linux's (`bsd_to_linux`, 35..65) | `PEANUTS(upstream-candidate)` (`begin`/`end` in `hle_coop.c`) |
| `dm/host/tests/t_net_coop.c`, `dm/host/tests/t_net_eventfd.c` | 3, 1 | H6: an empty receive reports 11 as the socket code and the C errno, a send without a destination 89 (the module's 39); both constants checked | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_net.c`, `dm/host/hle_offline.c` | 5, 2 | H6 only with a co-op node (#1222): without one every game keeps FreeBSD's `ENETDOWN` 50 and `EAGAIN` 35 as before (`SK_ENETDOWN_OFF`, `SK_EAGAIN_OFF`, `sk_enetdown()` through `dm_coop_node_made`, which never makes the node; the C errno stays 11), until a separate change tested for regressions | `PEANUTS` (`begin`/`end` in `hle_net.c`) |
| `dm/host/tests/t_net_coop.c`, `dm/host/tests/t_net_eventfd.c`, `docs/reference/services.md` | 2, 2, 1 | the no-node expectations back to 50 and 35 (and GetLastErrno's 50); the Linux numbers checked with a node; H6's entry says so | `PEANUTS` |
| `dm/host/hle_offline.c`, `dm/host/hle_misc.c` | 1, 1 | H7: the seven `nn::err` Show stand-ins (`ShowError` with an ErrorCode, an ErrorResultVariant and a Result, the two version-mismatch errors, `ShowApplicationError`, `ShowNetworkServiceError`) as `HLE_FORCE_BIG`: MK8D shows its errors from a 4 KiB thread stack, and the log line overflowed it | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_net_coop.c` | 1 | H7: `HLE_FORCE_BIG` as a plain function too, where it includes `hle_offline.c` | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_friends.c`, `dm/host/hle_offline.c`, `dm/host/hle_coop.h` | 2, 1, 1 | H8: while a co-op node exists, `GetPlayHistoryRegistrationKey` makes a local key (type 0x101, the bool, a UUID from the Uid and `DM_UID`, zero HMAC; Ryujinx's layout) and both `AddPlayHistory` overloads succeed; without a node both fail as before. `coop_env_uid` stands in as 0 without the module | `PEANUTS(upstream-candidate)` (`begin`/`end` in `hle_friends.c`) |
| `dm/host/tests/t_net_coop.c` | 3 | H8: includes `hle_friends.c`; the key's layout, a UUID per player ID and user, the invalid Uid refused, no key and no AddPlayHistory without a node | `PEANUTS(upstream-candidate)` |
| `dm/host/hle_coop.c` | 1 | H2: `c_mods` returns the launcher's mods fingerprint, `DM_COOP_MODS=<16 hex>` (0 when missing or not 16 hex digits); it was always 0 | `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_net_coop.c` | 1 | H2: missing, valid, zero and six malformed values | `PEANUTS(upstream-candidate)` `begin`/`end` |
| `android/host/CMakeLists.txt` | 1 | compiles `dm/peanuts/peanuts_local.c` (the room's lines and the host's kick for `Bridge.localRoom` / `localKick`; read under the node's lock without `coop_ldn_network_info`'s "read by the game" mark, which would release a held ACCEPT) | `PEANUTS` |
| `dm/host/tests/Makefile`, `dm/host/tests/t_peanuts_local.c` (new) | 1 | `peanuts-local` in `run` where the module is: names, UTF-16, no node, a host and a station on 127.0.0.1, the mark left alone, the kick and its refusals | `PEANUTS begin`/`end`, `PEANUTS` |
| `docs/reference/services.md`, `docs/agents/symptoms.md` | 4, 3 | entries for H6 ("Socket error numbers are Linux's"), H7 ("Error applet stand-ins on a small guest stack"), H8 ("The play history key in local play"); the LDN entry's Dependency line names the vendored module; the symptom index regenerated (`docs_symptoms.py`) | `<!-- PEANUTS(upstream-candidate) -->`, `<!-- PEANUTS -->`; `symptoms.md` generated (allow-listed) |
| `dm/host/hle_coop.c` | 2 | the co-op log lines without the devices' own network addresses: `c_log` writes the line in pieces as `LOG` does and puts `<lan>` for each address `pn_local_ipv4_at` (`dm/peanuts/peanuts_local.h`) finds (not loopback, not the room's 169.254, not 0.0.0.0); run logs are shared on issues. No buffer of its own on a guest thread's stack | `PEANUTS`, `begin`/`end` |
| `android/app/src/main/cpp/nxlaunch.c` | 3 | the start lines in the run log (`[nxlaunch] env`) through `log_env`, with `<lan>` for each address `pn_local_ipv4_at` finds: a Peanuts Local join starts with `DM_COOP=join:<address>:<port>`; `peanuts_local.h` included for it | `PEANUTS`, `begin`/`end` |
| `wiki/Multiplayer.md` | 1 | Peanuts Local's section before Link Play's (what it is, the buttons, the tested game, a link to `peanuts/docs/multiplayer/local/README.md`) (no heading over the Link Play part: Pokémon Pokopia is a Switch 2 game, #1226) | `<!-- PEANUTS -->` |
| `wiki/Side-Panel-In-Game.md` | 1 | the quick menu's Players tab | `<!-- PEANUTS -->` |
| `dm/host/hle_coop.c`, `dm/host/hle_coop.h` | 3, 2 | `dm_coop_node_made()`: the node if the host made it, never making it, for `dm/peanuts/peanuts_local.c` (the app may read the room before the start's environment holds `DM_COOP`; `dm_coop_node()`'s `pthread_once` would then leave the run without a node) | `PEANUTS` |
| `dm/host/hle_net.c`, `dm/host/hle_offline.c`, `dm/host/hle_coop.h`, `dm/host/tests/t_net_coop.c` | 5, 7, 2, 1 | what games ask of Peanuts Co-op beyond the first set: `Connect` and `GetPeerName` on a co-op datagram socket (both overloads and the C names; the default destination, and only its datagrams are received), `Ioctl` (both overloads, new: `FIONREAD`, the next datagram's size, which Unreal Engine's socket layer asks before it reads, and `FIONBIO`; offline as every cut socket call), `ScanPrivate`, `CreateNetworkPrivate` and `ConnectPrivate` (a session the stations know in advance) and `AddAcceptFilterEntry` (BlackList / WhiteList) to the module, which answered them as cut; `nnsocketShutdown` succeeds on a co-op socket, as `nn::socket::Shutdown` does; `hle_coop.h`'s stand-ins for a host built without it; `t_net_coop.c`: Connect without an address on a virtual socket is EINVAL now | `PEANUTS`, `begin`/`end` |
| `dm/host/hle_coop.c`, `dm/host/hle_coop.h` | 3, 1 | the co-op log keeps a red line red (`[RED]` first, as every red line), `c_state` logs nothing (the module logs its state changes), and `dm_coop_trace` logs a call when its answer changes, at most 16 times (a game asks GetState every frame, and its answer changes several times a second while it looks for rooms: one call used up the 400 lines before the calls that matter) | `PEANUTS`, `begin`/`end` |
| `dm/host/hle_net.c`, `dm/host/hle_offline.c`, `dm/host/hle_coop.h`, `dm/host/tests/t_net_coop.c` | 1, 1, 1, 2 | nifm's local network mode: `SetLocalNetworkMode` is kept, and with a co-op node a request in local mode settles as available (`IsNetworkAvailable`), as a console's local communication request does without an access point; offline and outside local mode unavailable as before; `t_net_coop.c` checks both | `PEANUTS`, `begin`/`end` |
| `dm/tools/tests/test_android_hud.py` | 1 | the android.jar compile of `Bridge.java` takes `dev/peanuts/local/RoomState.java` along (`Bridge.localRoomSafe` parses with it) | `PEANUTS` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 5, 5 | the switches Peanuts Co-op reads that the tables did not list (the scan covers `dm/peanuts`): `DM_COOP_JOIN`, `DM_COOP_RELAY` and `DM_COOP_TCP` (tier `developer`, as `DM_COOP_INTERNET`), `DM_COOP_DISCOVERY` and `DM_UID` (tier `internal`, "set by Play together") | `[PEANUTS]` in the env rows and in the reason of the internal rows |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1, 1 | `DM_COOP_MODS` (the host's `c_mods`, H2; tier `internal`, "set by Play together") | `[PEANUTS]` in the row and in the reason |
| `docs/advanced_settings.tsv` | 2 | `DM_COOP_INTERNET` and `DM_COOP_RELAY` tier `internal` ("LAN-only build: needs COOP_INTERNET_PLAY"): Peanuts Co-op ignores both unless built with `COOP_INTERNET_PLAY` (#1221) | `[PEANUTS]` in the reason |
| `dm/games/0100152000022000/README.md` | 1 | "Found on this game": the three entries above, with the race between two devices | `<!-- PEANUTS -->` |
| `android/NOTICE.md` | 1 | Peanuts Co-op's licence | `<!-- PEANUTS -->` |

Upstream candidates: H6 (socket error numbers), H7 (error applet stack), H8 (play history key) and H2 (`DM_COOP_MODS`) are general fixes for Banana Native's host.

### Peanuts Local: rooms nearby (2026-11-30)

The room beacon (`dev.peanuts.local.RoomBeacon`, the host's `:game` process) and the rooms list (`RoomBrowser`, the launcher) find rooms through NsdManager.
On Android 12, and on Android 13 before T extensions 7, apps must hold a Wi-Fi multicast lock themselves to receive mDNS (NsdManager reference, "Wi-Fi
Multicast Lock"); both take one there while they run.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/AndroidManifest.xml` | 1 line | `CHANGE_WIFI_MULTICAST_STATE` (a normal permission, granted at install) | trailing `<!-- PEANUTS: ... -->` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/local/` (`RoomTxt.java`, `RoomCompat.java`, `RoomBrowser.java`, `RoomBeacon.java`,
`RoomsView.java`), their JVM tests in `android/app/src/jvmtest/java/dev/peanuts/local/`, `peanuts/tests/test_local_rooms.py`.

Upstream candidate: no (Peanuts Local).

## Peanuts Local: the start lines of Play together (2026-11-30)

A start from Play together (`dev.peanuts.local`, CONTRACT C1 of the Peanuts Local design) passes the co-op module its lines in place of Link Play's:
`DM_COOP=auto` or `join:<a.b.c.d>:<port>`, `DM_COOP_DISCOVERY=0`, `DM_UID` (the player ID), `DM_COOP_MODS` (the mods value), `DM_COOP_INTERNET=0`,
`DM_COOP_ROOM=`. The launcher arms the start in a file in its own storage (`LocalStart.arm`); the game's process takes it before
`start()` sets anything up, deletes it and reads the mods' files in the background (a RomFS mod may be gigabytes; on the UI thread Android says the app
isn't responding). The mods value is known only once the start has installed its cheats and chosen its variant, so a second line puts it in just before the
player's lines join the environment; the player's typed lines still win. A start that is not Local gets exactly the lines it got before.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 5 | `start()`: after the readiness check `LocalStart.hold` waits while a Local start's mods are read in the background; the Link Play line goes through `LocalStart.lines`; `LocalStart.complete` before `env.addAll(user)`; the two pause-on-return checks (`attach`, `onStart`): not in a local room (`LocalStart.active`), where waiting for a tap would cost the connection | trailing `// PEANUTS: ...` |

`DM_COOP_MODS` is read by the host's `c_mods` (`hle_coop.c`, H2 above). Peanuts-owned, no marker needed: `dev.peanuts.local.LocalStart`, `ArmedStart`, `PlayerId`, `ModsFingerprint`, `RoomCode` (new),
`dev.peanuts.ui.GamePage` (Play clears an armed start); tests `peanuts/tests/test_local_start.py`, `ArmedStartJvmTest.java` (new). Upstream candidate: no.

### Peanuts Local: which games get Play together, from the profile (2026-12-01, #1225)

The per-game facts of `dev.peanuts.local.LdnGames` (Hogwarts Legacy left out, Mario Kart 8 Deluxe Tested and its words) were title IDs in the app's
code; they are the profile key `local_play` now, the same way as `link_play`: game.tsv row, `build.gradle` column, `Profile` field, read by reflection.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 2 | `localPlayOf` (game.tsv `local_play`: its fields after the key, ' ' between them) and the profile line's column 45 after option groups | `PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/Profile.java` | 2 | `localPlay` and its parse from column 45 | `PEANUTS` |
| `dm/games/0100152000022000/game.tsv` | 1 | `local_play tested Mario Kart\|Wireless Play\|race` | `# PEANUTS begin`/`end` |
| `dm/games/README.md` | 1 | the `local_play` key's row | `PEANUTS:` in the row |
| `dm/tools/tests/test_android_profile_options.py` | 1 | the profile line's last columns: `optionGroupsOf(g), localPlayOf(g)` | `PEANUTS` |

Peanuts-owned, no marker needed: `LdnGames.java`, `dm/games/0100F7E00C70E000/game.tsv` (`local_play 0`), `LdnGamesJvmTest.java`, `LocalTextJvmTest.java`,
`peanuts/tests/test_local_ldn_games.py`.

### Background pipelines: a small layered target waits for its pipeline (2026-11-26, GitHub issue #578)

Every game with `DM_VK_PSO_ASYNC` on (the launcher's default). Round 10's rule (`vka_psosync.h` `vkps_why`) gets a missing pipeline on the frame path for a draw
into a target of at most 64x64; a layered target (more than one layer: a cube map or an array) now counts as small up to 128x128 a layer. Crisis Core Reunion's
first run drew its station white for the whole session: its capture cubes (two 128x128x6 RGBA16F, drawn once at the level load) were skipped while their
pipelines were made and stayed undefined. 2D targets keep the 64 limit. Verified on the AYN Thor (Turnip R1 and R2, cold).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_psosync.h` | Peanuts-owned | `VKPS_LAYERED_PX`, `vkps_draw.layers`, the layered limit in `vkps_why`, the header comment | (Peanuts-owned file) |
| `dm/gfx/vk_android/vka_draw.c` | 1 | `draw_body`: the pass's layers (`R.layers`) go into `vkps_draw`; the comment names the layered limit | inside Round 10's `// PEANUTS begin`/`end` |
| `dm/host/tests/t_android_psosync.c` | Peanuts-owned | the layered cases and their edges | (Peanuts-owned file) |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1 entry, generated | "A capture cube map skipped for its pipeline stayed undefined: the scene white for the session (Android)"; Round 10's entry points to it | `PEANUTS` in the Symptom text (the index copies it) |

Upstream candidate: yes, with Round 10.

### Vulkan replay optimizations and profile key `tbuf_copy` (2026-11-30)

Eliminates multi-second scratch-memory freezes and cuts CPU/GPU overhead in dense UE4 scenes on Android Vulkan (`vka_*`): expands texel-buffer caches (`g_tbc[1024]`, `g_tbv[2048]`) with `vka_tex_id_tbuf_rec`, adds opt-in profile key `tbuf_copy` (`on`/`off`, default `on`), adds lock-free GPU-write filtering (`gw_filt`), batched UBO handle-table reads (`vka_tabpool_ids`), per-submission premake memo (`vka_tex_id_premake_rec`), and subregion dirty-rect BC alias sync (`bc_rect` / `bc_ent`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka.h` | 1 | declarations for `vka_tex_id_premake_rec`, `vka_tex_id_tbuf_rec`, `vka_tex_gw_has`, `vka_tex_gw_overlay`, `vka_img_written_rect*`, `vka_img_color_written_nobc*`, `vka_tex_bc_sync_queue_rect`/`full` | `// PEANUTS:` |
| `dm/gfx/vk_android/vka_tex.c` | 12 | lock-free `g_gwseq_atom`/`g_ngw_atom` mirrors and 64 KiB chunk bloom filter (`gw_filt`) with wide-range overflow fallback; `vka_tex_id_premake_rec`; `vka_tex_id_tbuf_rec`; dirty-rect BC alias sync (`bc_rect` / `bc_ent`, up to 8 rects with full fallback) | `// PEANUTS:` / `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka_bind.c` | 1 | batched 64-handle UBO reads in `vka_tabpool_ids()` with per-element `ubo_word` fallback | `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka_draw.c` | 10 | `rd_cb` uses `vka_tex_gw_has` + single read + `vka_tex_gw_overlay`; open-addressed `g_tbc[1024]` and `g_tbv[2048]`; `tbuf_view` honors `tbuf_copy` (`DM_GAME_TBUF_COPY_OFF`) and `vka_tex_id_tbuf_rec`; `make_images` uses `vka_tex_id_premake_rec`; render-pass dirty write box (`R.bc_full`/`R.bc_x0..y1`) for BC alias sync | `// PEANUTS:` / `// PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka_exec.c` | 1 | `copy_t2t` queues destination subrect via `vka_img_written_rect` | `// PEANUTS:` |
| `dm/games/game.py`, `dm/peanuts/profile/` (`profile_rt.h`, `gen_runtime_profile.py`, `game_profile_generic.h`, `test/dump_const.c`, `test/dump_runtime.c`) | 2, 1 each | `tbuf_copy` (`on`/`off`, default `on`) -> `DM_GAME_TBUF_COPY_OFF`, `tbuf_copy_off` appended to `dm_game_profile_t` | `# PEANUTS` / `// PEANUTS` |
| `dm/tools/docs_patches.py`, `dm/games/README.md`, `docs/reference/rendering.md`, `docs/agents/symptoms.md`, `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | `tbuf_copy` docs, rendering entry, symptom index, `DM_VK_TBUF_COPY` rows | `# PEANUTS` / `<!-- PEANUTS -->` / `[PEANUTS]` / generated |

Upstream candidate: yes (all four Vulkan replay optimizations are general; `tbuf_copy` is opt-in per profile and defaults to `on`).

### Hogwarts Legacy (`0100F7E00C70E000`): set `tbuf_copy off` and note Hogsmeade 60 fps fix (2026-11-30)

Sets `tbuf_copy off` for Hogwarts Legacy (`0100F7E00C70E000`, update `1.0.5` / `v327680`) and records the ROG Phone 9 FE Hogsmeade 60 fps before/after measurements. Depends on the `vka_*` / `tbuf_copy` PR.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100F7E00C70E000/game.tsv` | 1 | `tbuf_copy off` | `# PEANUTS:` |
| `dm/games/0100F7E00C70E000/README.md` | 1 | Hogsmeade 60 fps performance fix and measurements | `<!-- PEANUTS -->` |

Upstream candidate: yes (per-game profile opt-in).

### UE 4.20 FMallocBinned3 layout and NVN empty-pool command-segment reuse (2026-11-30)

Adds the Unreal Engine 4.20 `FMallocBinned3` vtable layout (`GetDescriptiveName` at slot 17, without `TryMalloc` / `TryRealloc`) in `hle_uemalloc.c` and `ue_malloc.py`, and reuses originless empty-pool NVN command segments (`!org_lo && !org_hi`) once they are more than 8 frames old in `hle_nvn.c` (`hostseg_take`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_uemalloc.c`, `dm/tools/ue_malloc.py` | 2, 1 | `UE4_20` vtable layout (slot 17) | `PEANUTS(upstream-candidate)` |
| `dm/gfx/nvn/hle_nvn.c` | 1 | `hostseg_take` reuses originless segments older than 8 frames | `PEANUTS` |

Upstream candidate: yes (general UE 4.20 allocator layout and NVN host-segment reuse).

### Profile key `sparse_plain_all`: track uncompressed SPARSE plain-pool textures and mirror 2D_ARRAY / SPARSE plain mip copies (2026-11-30)

With `sparse_plain_all on` (off by default; `DM_VK_SPARSE_PLAIN_ALL` overrides), `vka_tex.c` extends `DM_VK_SPARSE_PLAIN_TRACK` to uncompressed non-`IMAGE`, non-`COMPRESSIBLE` `SPARSE` textures in CPU-accessible plain pools (`storage_mode`) and mirrors `NVN_TEXTURE_TARGET_2D_ARRAY` layers and `SPARSE` plain-pool destinations in `mirror_mip_storage` / `vka_tex_mirror_mip` without requiring `tex_flush_upload`. Off by default so every existing game keeps block-compressed-only tracking and 2D-only mip mirroring. Borderlands 3 Ultimate Edition (`01009970122E4000`, #1110) is the first profile to set it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_sparse_plain.h`, `dm/host/tests/t_android_sparse_plain.c` | new | `sparse_plain_track_format`, `sparse_plain_mirror_target`, `sparse_plain_mirror_dst` and unit test | `PEANUTS` |
| `dm/gfx/vk_android/vka_tex.c` | 3 | include `vka_sparse_plain.h`; gate uncompressed `SPARSE` tracking and `2D_ARRAY` / `SPARSE` plain mip mirroring behind `DM_VK_SPARSE_PLAIN_ALL` / `DM_GAME_SPARSE_PLAIN_ALL` | `PEANUTS` / `PEANUTS(upstream-candidate)` |
| `dm/host/tests/Makefile` | 2 | `t_android_sparse_plain` rule and `run` entry | `PEANUTS` |
| `dm/games/game.py`, `dm/peanuts/profile/` (`profile_rt.h`, `gen_runtime_profile.py`, `game_profile_generic.h`, `test/dump_const.c`, `test/dump_runtime.c`) | 2, 1 each | `DM_GAME_SPARSE_PLAIN_ALL`; `sparse_plain_all` appended to `dm_game_profile_t` (schema changes) | `PEANUTS` |
| `dm/tools/docs_patches.py` | 1 | `sparse_plain_all` binding | `PEANUTS` |
| `dm/games/README.md`, `docs/reference/rendering.md`, `docs/agents/symptoms.md`, `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1 each | key row, rendering reference entry, symptom line, `DM_VK_SPARSE_PLAIN_ALL` rows | `<!-- PEANUTS -->` / `[PEANUTS]` / generated |

Upstream candidate: yes, off by default (the profile mechanism is Peanuts' runtime profile; the rule itself is host-only).

### Unreal PAK v6 compact entries, UE 4.20 inline Oodle LSLG shaders, and targeted pak member scan (2026-11-30)

Adds PAK version 6 compact 18-byte entry parsing (no SHA-1, fixed 64 KiB Oodle blocks) and `.ushaderbytecode` index detection in `uepak.py`, plus UE 4.20 inline `{u64 raw_size, u32 comp_size, Oodle}` `LSLG` scanning, ooz guard-page worker recovery (`oodle_close`), non-shader extension filtering (`UE_LEGACY_SKIP_EXTS`), and targeted legacy pak member filtering (`ue_map_entries`) in `shader_split.py`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/uepak.py` | 3 | PAK v6 compact entry reader, serialized entry header size, `.ushaderbytecode` check in `inline_shaders` | `PEANUTS(upstream-candidate)` |
| `dm/gfx/tools/shader_split.py` | 5 | `oodle_close` worker recovery, `UE_LEGACY_SKIP_EXTS`, `ue_map_entries`, `ue_inline_shaders`, targeted `ue_legacy_jobs` | `PEANUTS(upstream-candidate)` |
| `dm/tools/tests/test_uepak_v7.py` | 1 | `test_pak_v6_compact_entries` | `PEANUTS` |

Upstream candidate: yes (general UE 4.20 / PAK v6 shader split support).

### 0.1.10 release list: ten more games (2026-12-01)

The owner put ten more games on the release list (2026-12-01): Metroid Prime Remastered (#924, raptaml), GrimGrimoire OnceMore (#1155, ydorb-design),
Broforce (#1242, rossmessing), Mario & Luigi: Brothership (#755, aaron4567891-prog), BALL x PIT (#1178, rossmessing), Dispatch (#1220, delusional-png),
Donkey Kong Country Returns HD (#999, aaron4567891-prog), FINAL FANTASY RESONANCE (Asian release) (#1117, joonhyuk), Pepper Grinder (#1154, rossmessing) and
Mighty Morphin Power Rangers: Rita's Rewind (#1209, Filip722). All of them play on Turnip; nine have no frame rate rows and offer the default caps. ANIMAL WELL
stays off (a `.nup` with an empty RomFS cannot start). No readiness rows are added.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (136) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the ten games' pinned caps, from their `game.tsv` frame rows | `# PEANUTS:` comment line above the rows |
| `dm/games/<title ID>/README.md` (ten) | 1 each | on the release list | `<!-- PEANUTS: ... -->` |

### Paper Mario: The Thousand-Year Door (0100ECD018EBE000) on Android

| File | Change | Marker |
|---|---|---|
| `dm/games/0100ECD018EBE000/game.tsv` | Limit the Android menu to the 30 and 60 fps targets of the existing frame-step patch | `# PEANUTS:` |
| `dm/games/0100ECD018EBE000/README.md` | Android play and frame-pacing evidence for 1.0.1 | `<!-- PEANUTS -->` |
| `dm/games/0100ECD018EBE000/shader_files.tsv` | Generated Fast Prepare inventory | allow-listed |
| `docs/agents/game-patches.md` | Regenerated profile index | generated |

### TRIANGLE STRATEGY 1.1.1 on Android: its caps, push descriptors on old Qualcomm drivers, and an Android section of its note (2026-11-29)

TRIANGLE STRATEGY (`0100CC80140F8000`) keeps Banana Native's profile and shader tables. Runs on an AYN Thor (Adreno 740): Turnip 27.0.0-R2 from an empty
pipeline cache through the first battle (19 minutes, 60 fps), every offered cap measured, and Qualcomm's 512.676.53 driver with and without push descriptors.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100CC80140F8000/game.tsv` | 1 | `fps_modes 20,30,60` (45 and 40 are not whole vsyncs of `rhi.SyncInterval` and were not held) and `push_desc_qcom_old off` (a SIGSEGV in Qualcomm 512.676's descriptor writes in 5 of 5 runs with push descriptors, none in 11.5 minutes without) | `# PEANUTS:` |
| `dm/games/0100CC80140F8000/README.md` | 1 | an `## Android` section: Tested on, Frame rate, Open (the white opening map of a cold start, the Qualcomm crash, the Qualcomm driver's missing sprites and trees) | `PEANUTS:` in its first line |
| `dm/games/0100CC80140F8000/shader_files.tsv` | new | the split's file list (header only: the shaders come from `/ue_shaders/`) | `peanuts/upstream-unmarked.txt` |
| `docs/agents/game-patches.md` | 2 | regenerated by `dm/tools/docs_patches.py` | generated |

### DEAD OR ALIVE Xtreme 3 Scarlet (01009CC00C97C000) game profile (2026-11-30)

Adds the Android game profile and generated shader tables for DEAD OR ALIVE Xtreme 3 Scarlet, the free-to-play edition (update 1.0.6, `v393216`), Koei Tecmo's KTGL engine on SDK 6.4.2. Its shader tables need the split's `.lnk` reader (#1244); 7 of its shaders are run-time GLSLC compiles captured on the phone (`DM_GLSLC_CAPTURE`).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/01009CC00C97C000/` (new: `game.tsv`, `README.md`, shader tables, `shader_files.tsv`) + its row in `dm/games/README.md` | 1 | Peanuts-only profile for DEAD OR ALIVE Xtreme 3 Scarlet (`1.0.6`) | marked (`game.tsv`, `README.md`, row); generated tables allow-listed in `peanuts/upstream-unmarked.txt` |

Upstream candidate: yes (the game profile).

## PICROSS S2: provisional profile for 1.5.3 (2026-11-28)
## PICROSS S: provisional profile for 1.6.2 (2026-11-28)
## PICROSS S3: provisional profile for 1.5.3 (2026-11-28)
## PICROSS S GENESIS & Master System edition: provisional profile for 1.1.0 (2026-11-28)

Jupiter's PICROSS game on Unity 2019.4 IL2CPP and NVN. The profile was first made with nx2android's experimental port, its shader tables written again by this tree's `shader_split.py`, and the game run on an AYN Thor MAX through its first two puzzles.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100C9600A88E000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/0100C9600A88E000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
## PICROSS S5: provisional profile for 1.3.2 (2026-11-28)
## PICROSS S8: provisional profile for 1.0.0 (2026-11-28)
## PICROSS S4: provisional profile for 1.4.2 (2026-11-28)
## PICROSS S6: provisional profile for 1.3.0 (2026-11-28)
## PICROSS S7: provisional profile for 1.2.0 (2026-11-28)
## PICROSS S9: provisional profile for 1.0.0 (2026-11-28)

Jupiter's PICROSS game on Unity 2019.4 IL2CPP and NVN. The profile was first made with nx2android's experimental port, its shader tables written again by this tree's `shader_split.py`, and the game run on an AYN Thor MAX through its first two puzzles with the `pdm` hook for the play statistics without a user.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100AC30133EC000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/0100AC30133EC000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/01002CE017D26000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/01002CE017D26000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/0100BA0003EEA000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/0100BA0003EEA000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/0100C250115DC000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/0100C250115DC000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/010025901432A000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/010025901432A000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/README.md` | 1 | the table row | `<!-- PEANUTS: ... -->` in the row's last cell |

### 0.1.10 release list: ten more games, Paper Mario to PICROSS (2026-12-01)

The owner put ten more games on the release list (2026-12-01), on Tier A or Tier B evidence: Paper Mario: The Thousand-Year Door (#1271, Filip722), TRIANGLE STRATEGY
(#1153, zelkibuilds), DEAD OR ALIVE Xtreme 3 Scarlet (#941, marojiro), K-Pop Rising - Dream to Shine (#1227, Filip722) and PICROSS S2, S5, S8, S, S4 and S6 (#1066, #1069, #1072,
#1065, #1068, #1070, zeedif). No readiness rows are added. TRIANGLE STRATEGY and K-Pop Rising get `recommend driver.id=8 driver=18`, since their notes report Qualcomm's own driver
drawing them wrong.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (146) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the ten games' pinned caps, from the module's own harness | `# PEANUTS:` comment line above the rows |
| `dm/games/<title ID>/README.md` (ten) | 1 each | on the release list | `<!-- PEANUTS: ... -->` |
| `dm/games/0100CC80140F8000/game.tsv`, `dm/games/0100C9302832C000/game.tsv` | 1 each | `recommend driver.id=8 driver=18` | `# PEANUTS:` |

| `dm/games/010079200D330000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/010079200D330000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/01009B2016104000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/01009B2016104000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/010021A0197BA000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/010021A0197BA000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/010089701567A000/game.tsv`, `README.md` | new | the profile and its note | `PEANUTS` in the first lines |
| `dm/games/010089701567A000/shader_map.tsv`, `shader_map.tsv.conflicts.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `pso_pairs.tsv`, `pso_manifest.tsv`, `bf_want.tsv`, `shader_files.tsv` | new | the generated tables | allow-listed in `peanuts/upstream-unmarked.txt` |
| `dm/games/README.md` | 1 | the table row | `<!-- PEANUTS: ... -->` in the row's last cell |

### 0.1.10 release list: five more games, PICROSS S3 to ASTLIBRA Revision (2026-12-01)

The owner put five more games on the release list (2026-12-01), on Tier A evidence: PICROSS S3 (#1067), PICROSS S7 (#1071), PICROSS S9 (#1073) and PICROSS S GENESIS & Master System edition (#1074), all zeedif, and ASTLIBRA Revision (#896, ydorb-design). No readiness rows are added and no `recommend` rows (no note reports a Qualcomm draw or crash problem).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/gradle.properties` | 1 | `nxGames` = the release titles (151) | `# PEANUTS:` comment line above the row |
| `dm/tools/tests/test_android_frame_rate_games.py` | 1 | the five games' pinned caps, from the module's own harness | `# PEANUTS:` comment line above the rows |
| `dm/games/<title ID>/README.md` (five) | 1 each | on the release list | `<!-- PEANUTS: ... -->` |
### Mod kits: a mod port as a signed, versioned kit (2026-12-01, davdxpx)

A mod port's recipe came only with an app release. It is a mod kit now (`peanuts/docs/BUILD-KITS.md`, "Mod kits"): it comes when the mod is added, from the `kits` release, signed, after the player's yes, or with a bundled APK. A mod an earlier app added as it is can be converted where it lies, and Play offers it. The recipe is no longer in `tools.zip` or the game's build kit, where a change of it asked for a rebuild.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 7 | `nxModKits` (default true) and the key in a bundled APK too; `NX_MOD_KITS`; `mod_ports` out of `tools.zip` and the build kits; `nxModKitsAssets` (`assets/kits/mods/`, a remote APK the list alone) | `// PEANUTS` |
| `android/app/src/main/java/dev/nxnative/android/MainActivity.java` | 1 | `modsNotReady`: a mod its mod kit converts is offered that (`ModsSection.convertAsk`) in place of the wait for a build that cannot be made | inside its `// PEANUTS begin`/`end` |
| `android/app/src/jvmtest/java/dev/peanuts/build/ModKitsJvmTest.java`, `mods/PortInstallJvmTest.java` (new) | whole files | tests | `// PEANUTS begin`/`end` |

Peanuts-owned, no marker needed: `dev.peanuts.build.ModKits`, `Kits`, `KitsAhead`, `dev.peanuts.mods.PortInstall`, `ModPort`, `ModImporter`, `ModImportUi`, `ModRuntime`, `ModStore`, `dev.peanuts.settings.ModsSection`, `dev.peanuts.ui.ModKitUi`, `ModKitGet`, `KitsUi`, `KitImportUi`, `LibrarySettings`, `SettingsSections`, `SettingsHelp`, `dev.peanuts.mods.CheatImportUi`, `peanuts/scripts/kits.py`, `release-kits.sh`, `peanuts/kits/mods/`, `peanuts/tests/test_mod_kits.py`, `test_settings_sections.py`.

### Kit versions: every build kit's versions, what each changed and who made it (2026-12-02, davdxpx)

A build kit had a counting number and one sentence. It has versions now as a mod kit has (`peanuts/docs/BUILD-KITS.md`, "The versions"): `peanuts/kits/games/<title ID>.tsv`, newest first, each change with its kind, its sentence and its authors, worked out from the pull requests. `peanuts/kits/history.tsv` is gone.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/build.gradle` | 5 | `nxKits`: a game's version is the newest of its notes; the baked history comes from `kits.py history` | inside the build kits' `// PEANUTS begin`/`end` |
| `android/app/src/jvmtest/java/dev/peanuts/build/KitsJvmTest.java`, `ModKitsJvmTest.java` | in place | versions in place of revs, the notes | inside their `// PEANUTS begin`/`end` |

Peanuts-owned, no marker needed: `dev.peanuts.build.KitNotes` (new), `Kits`, `ModKits`, `dev.peanuts.ui.KitsUi`, `ModKitUi`, `Library`, `peanuts/scripts/kits.py`, `release-kits.sh`, `peanuts/kits/games/`.

### Frame generation: generated frames wait for their game frame's fence at the present (2026-11-25, AYN Thor test build)

`present_main` queued each generated frame with `gi.fence = 0`, so `present_one` skipped the CPU pre-wait (`DM_VK_PRESENT_PREWAIT`) and the copy's
timeline wait for it: with host-signalled timelines (`DM_VK_TL_HOST`) the driver could hold a generated frame's copy back while Android already showed the
image (black bands on the AYN Thor, gone with `DM_VK_TL_HOST=0`). `DM_LSFG_GEN_PREWAIT` (live, default 1) gives each generated frame the game frame's fence;
`0` keeps fence 0. Generated frames keep ticket 0, so `pres_note`, `g_pq_done`, the `DM_VK_TEST_HANG` ticket and the screenshot (`!it->src`) are
unchanged; the fence is one `vka_fence_queued()` took, so the `tl_queued` clamp does not apply to it.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_present.c` | 1 | `present_main`: `gi.fence = it.fence` while `DM_LSFG_GEN_PREWAIT` is non-zero (`VKA_ENV`, read once per game frame that generated) | `// PEANUTS` |
| `docs/env_switches.tsv` | 1 row | `DM_LSFG_GEN_PREWAIT` | `[PEANUTS]` |
| `docs/advanced_settings.tsv` | 1 row | `DM_LSFG_GEN_PREWAIT`, tier `developer` (as `advanced_switches.py` writes it) | generated table, in `peanuts/upstream-unmarked.txt` |
### vk_android: unplace() sparse copy-back and single-pass read (2026-11-30)

`unplace()` in `dm/gfx/vk_android/vka_mem.c` previously scanned each placed-memory page word-by-word, re-read non-zero pages a second time into the temporary buffer, and then `memcpy`'d the entire `n`-byte range back into fresh anonymous memory, faulting in every zero page. Staging each 4 KiB page on the stack once while recording a non-zero page bitmap and copying only non-zero pages back skips zero-page anonymous faults (52-65% skipped on Sea of Stars, cutting pure give-back stall time by 40.9-55.9% and minor faults by 61.5-63.3% across Turnip T30 and Qualcomm 512.762.41).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_mem.c` | 3 | stage each page once into `pg[512]` with a non-zero bitmap, copy only non-zero pages back to `dst`, and log sparse give-back stats | `// PEANUTS` / `// PEANUTS begin`/`end` |

Upstream candidate: yes (general `unplace()` give-back speedup for every game).
## Touch screen states fill every entry asked for (2026-11-30)

`GetTouchScreenStates` fills every entry the game asks for (at most 16) from the last 16 reads, newest first, instead of entry 0 only. Brotato read 16 entries whatever the count and spun on stale stack bytes after its logos. [Reference](../docs/reference/services.md#touch-screen-states-fill-every-entry-asked-for).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_touch.c` | 1 | `touch_history`: the ring of the last 16 reads | `PEANUTS begin`/`end` |
| `dm/host/hle_hid.c` | 2 | `touch_states` calls `touch_history`; the `GetTouchScreenStates` overloads call `touch_states` | `PEANUTS` |
| `dm/host/tests/t_touch_hist.c`, `dm/host/tests/Makefile` | new, 2 | the unit test; its rule and a marked `run:` prerequisite line | `PEANUTS` |
| `docs/reference/services.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line (generated) | `<!-- PEANUTS -->` |

Upstream candidate: yes (a host fix true for every game).

### Play with other apps' sound (2026-11-27, PR #819)

With a game running, other apps' sound stopped: a video in picture-in-picture or music paused when the game started (its `AUDIOFOCUS_GAIN` request), and
when that app played again it took the focus back and the game's focus listener silenced the game (`Native.audioInterrupt`). Settings › App › Extras ›
**Play with other apps' sound** (`PeanutsPrefs.mixAudio`, off by default, read at the game's start) asks for no focus, so the game plays beside them; no
focus loss reaches it for a phone call then either, so the audio mode stands in (`AudioManager.OnModeChangedListener`, API 31): ringing, in call, call
screening and call redirect interrupt the sound, normal mode ends it, and the return to the game follows the mode as it is then. A voice chat
(`MODE_IN_COMMUNICATION`) plays beside the game, as media does. Off, the focus request and its handling are upstream's, unchanged (the request asked for
again on the return after a permanent loss).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `android/app/src/main/java/dev/nxnative/android/GameActivity.java` | 4 | the `audioMode` field; `onDestroy` removes the mode listener; `hostSetup`: the mode listener with the setting on, upstream's focus request in the `else`; `onStart`: the sound follows the mode on the return | `// PEANUTS:`, `PEANUTS begin`/`end` |
| `android/app/src/main/java/dev/nxnative/android/AudioFocus.java` | 3 | the class comment's last lines; the `MODE_*` values; `interrupts(mode)` | `PEANUTS:`, `PEANUTS begin`/`end` |
| `android/app/src/jvmtest/java/dev/nxnative/android/AudioFocusJvmTest.java` | 1 | which audio modes interrupt | `PEANUTS begin`/`end` |
| `dm/tools/tests/test_android_audiofocus.py` | 3 | the setting's wiring both ways and its default; the `MODE_*` values against `android.jar` | `# PEANUTS`, `# PEANUTS begin`/`end` |
| `android/README.md` | 1 | `nxhost_audio_interrupt` with the setting on | `<!-- PEANUTS: #819 -->` |

Peanuts' own files, no marker: `android/app/src/main/java/dev/peanuts/PeanutsPrefs.java` (`mixAudio`), `ui/LibrarySettings.java` (the row),
`ui/SettingsSections.java` (its place under Extras, the App section's line), `ui/SettingsHelp.java` (its explanation), `jvmtest/.../SettingsSectionsJvmTest.java`,
`peanuts/scripts/icons.py` and `android/app/src/peanuts/res/drawable/pi_audio.xml` (its icon), `peanuts/tests/test_smooth_experience.py` (Extras' rows).

### H.264 movie pictures without a packet of their own, and the avc_reorder bound (2026-11-30)

Metroid Prime Remastered's title menu movie (1600x900, 60 fps H.264, Main, level 4.2, one P then three B pictures, no VUI `bitstream_restriction`) juddered on
Android: 24 new pictures a second by screen recording (Eden on the same phone 58). Two causes, each hiding the other. `md_pump` handed out at most one picture a
packet, so the pictures MediaCodec gave late at a stream's start stayed queued behind its packets for the whole stream; and without a `bitstream_restriction`
c2.qti.avc.decoder keeps the level's whole DPB (6 pictures, 100 ms) before its first output. The pump now takes, with no packet waiting, a picture the decoder
already has for each free slot (general; VideoToolbox's take keeps its reorder depth, so Apple hands out nothing new). The bound is a profile key, `avc_reorder`
(`0` off, to `16`), as `avc_low_latency` is: game.py emits `DM_GAME_AVC_REORDER`, the generic host's runtime profile carries it (a u32 appended after
`sparse_plain_all`), and `open_codec` gives MediaCodec the SPS rewritten with that `max_num_reorder_frames` (`avc_sps_with_reorder`). Metroid sets 1 (its packets'
times reorder by one picture). Thor, Turnip and the system driver: 58.6 new pictures a second, none out of order.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_movie.c` | 1 | `md_pump`: with no packet waiting, a picture the decoder has for each free slot; the decoder's count of them in its destroyed line | `// PEANUTS begin (upstream-candidate)` / `// PEANUTS(upstream-candidate)` |
| `dm/host/android/av_android.h` | 1 | `avc_sps_with_reorder` (with a bit writer) | `// PEANUTS(upstream-candidate)` |
| `dm/host/plat/movie_avc_android.c` | 3 | `DM_GAME_AVC_REORDER` default, `reorder` field, the csd's SPS with the bound, its log line | `PEANUTS` / `PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_android_av.c` | 1 | synthetic SPS pairs, libx264 and HRD SPS left alone, the limits | `// PEANUTS(upstream-candidate)` |
| `dm/host/tests/t_movie_avc.c` | 2 | `ahead`: pictures past the reorder depth leave with no packet waiting, none after end of stream (VideoToolbox; not yet run) | `// PEANUTS(upstream-candidate)` |
| `dm/games/game.py` | 2 | `avc_reorder` (0 to 16) and `DM_GAME_AVC_REORDER` | `# PEANUTS` |
| `dm/peanuts/profile/gen_runtime_profile.py`, `profile_rt.h`, `game_profile_generic.h` | 3, 1, 1 | `AVC_REORDER` scalar, `avc_reorder` u32 appended to the layout | `PEANUTS` |
| `dm/peanuts/profile/test/dump_const.c`, `dump_runtime.c` | 1, 1 | `avc_reorder` | `PEANUTS` |
| `dm/games/010012101468C000/game.tsv`, `README.md` | 1, 3 | `avc_reorder 1`; a Movies section, the Found-on bullet, the Open line | `PEANUTS` |
| `dm/games/README.md` | 1 | the key's row | `PEANUTS:` in the row |
| `docs/reference/movies.md` | 1 | the entry (symptom, cause, fix, check, found on) | `<!-- PEANUTS begin (upstream-candidate) -->` |
| `dm/tools/docs_patches.py`, `docs/agents/game-patches.md`, `docs/agents/symptoms.md` | 1, generated, generated | the key's binding; regenerated | `# PEANUTS` / generated |

Upstream candidate: yes (the pump change for every game; the SPS bound per profile until a host measures each stream's reordering).

### Persona 4 Golden: Android results in its note (2026-12-01)

Recorded Android test results for Persona 4 Golden (`010062B01525C000`, update 1.0.2 / `v131072`) on OnePlus 13R (`CPH2691`, Qualcomm `512.762.41` and Turnip Mr Purple T30 `PurpleVK 26.3.0-devel`); upstream `game.tsv` is unchanged.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/010062B01525C000/README.md` | 1 | Android test results section | `PEANUTS begin`/`end` |

## Shader packages in Blobfish's .hvp archives in the shader split (2026-11-30)

`shader_split.py` reads a file that starts like an `.hvp` by its entry table (a file whose table does not fit goes on to the other readers). Stored and LZO1X entries are decoded and checked. The `{code length, control length, code area, control section}` records of the SERZ shader packages (`.zfx`) are taken, with vertex i paired with pixel i, and every other entry is scanned as a loose file. Brotato: 24 shaders from `boot.hvp`, which `main` does not have. [Reference](../docs/reference/shaders.md#shader-packages-in-blobfishs-hvp-archives).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/tools/hvp.py` | new | `.hvp` entry tables and directories, stored and LZO1X entries | Peanuts' own file (`# PEANUTS:` header) |
| `dm/gfx/tools/shader_split.py` | 4 | the HVP source line in the header; `hvp_table` / `zfx_shaders` / `hvp_shaders`; the `.hvp` case in `scan_file_in`; `Blobfish ZFX` (`#ZFX#` labels) among the sources `shader_map.tsv`'s header names | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/tools/tests/test_split_hvp.py` | new | the LZO1X decoder, the entry table, the `.zfx` records and their `#ZFX#var` labels and pairs, and a file that only starts like an `.hvp`, on synthetic files | `PEANUTS` |
| `docs/reference/shaders.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line (generated) | `<!-- PEANUTS -->` |

Upstream candidate: yes (a reader in the split, used by Brotato's profile).

## The window presents by the origin it was initialized under (2026-11-30)

The window captures the device's origin in `nvnWindowInitialize`, and both hosts' presents flip by it instead of by the device's current origin: on Android the present, raw screenshots and the frame digest, on the Mac the present and raw screenshots. Brotato initializes its window under the lower-left origin, then sets upper-left, and presented upside down. [Reference](../docs/reference/rendering.md#the-window-presents-by-the-origin-it-was-initialized-under).

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/nvn/nvn_obj.h` | 1 | `win_t.origin_ll` | `PEANUTS` |
| `dm/gfx/nvn/hle_nvn.c` | 2 | captured in `nvnWindowInitialize`, handed to the present in `nvnQueuePresentTexture` | `PEANUTS` |
| `dm/gfx/nvn/nvn_mtl.h`, `nvn_mtl.m` | 1, 4 | `mtl_set_present_origin_lower_left` declared for both hosts; on the Mac `present_origin_ll`, which the two present flips and the raw-screenshot flip use | `PEANUTS`, `PEANUTS begin`/`end` |
| `dm/gfx/vk_android/vka_exec.c`, `vka.h` | 1 each | `mtl_set_present_origin_lower_left`, `vka_present_origin_ll` | `PEANUTS begin`/`end`, `PEANUTS` |
| `dm/gfx/vk_android/vka_present.c`, `vka_ctl.c`, `vka_capture.c` | 4, 1, 1 | the present, raw screenshot and digest flips use `vka_present_origin_ll` | `PEANUTS` |
| `docs/reference/rendering.md`, `docs/agents/symptoms.md` | 1 each | the entry and its symptom line (generated) | `<!-- PEANUTS -->` |

Upstream candidate: yes (a host fix true for every game that initializes its window under one origin and presents under another).

### ArbitrateLock's spin before its wait (2026-11-28, GitHub issue #392)

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/hle_thread.c` | 4 | `thr_t.spin_skip` and `spin_skip_ns`; `lock_spin`, `lock_owner`, `lock_owner_runs`, `cpu_relax`, the `[lockspin]` counters and `peanuts_lock_spin_ns` / `peanuts_lock_spin_skip_ns` (weak, `PN_LOCK_SPIN`, off by default, at most 200) before `svc_thread_impl`, its call at the top of ArbitrateLock and the sleep counter there | `PEANUTS begin` / `end`, `PEANUTS` |
| `dm/host/tests/t_lockspin.c`, `dm/host/tests/t_peanuts_lockspin_host.c`, `dm/host/tests/Makefile` | new files, 2 | the spin's test, on the Mac and in `peanuts-host` | `PEANUTS` |
| `docs/reference/threads.md`, `dm/games/0100C49025D3E000/README.md`, `android/TESTING.md` | 1 each | the entry, FC 27's open stutter, the switch | `PEANUTS` |

### Opt-in depth feedback keep-pass without VK_EXT_attachment_feedback_loop_layout (DM_VK_DLOOP_KEEP) (2026-12-01)

Adds opt-in `DM_VK_DLOOP_KEEP=1` (live, default `0`) so drivers lacking `VK_EXT_attachment_feedback_loop_layout` (e.g., Qualcomm `V@0800.72`) can keep a render pass open across simultaneous depth read+write draws (`vka_dloop_action`) when a game profile opts in, instead of splitting into 1-draw passes via `R.dread`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/gfx/vk_android/vka_dloop.h` | new | `vka_dloop_action` pure helper | `PEANUTS(upstream-candidate)` |
| `dm/gfx/vk_android/vka_draw.c` | 4 | include `vka_dloop.h`, `dloop_keep_note`, both `draw_body` sites | `PEANUTS` |
| `dm/host/tests/t_android_dloop.c` | new | 16-case truth table + default/read-only assertions | `PEANUTS:` |
| `dm/host/tests/Makefile` | 2 | `t_android_dloop` list + ASan/UBSan run rule | `PEANUTS:` |
| `docs/env_switches.tsv`, `docs/advanced_settings.tsv` | 1, 1 | `DM_VK_DLOOP_KEEP` rows | `[PEANUTS]` |
| `docs/reference/rendering.md` | 1 | `DM_VK_DLOOP_KEEP` fix + Odin 3 Qualcomm `nxreplay` A/B numbers | `<!-- PEANUTS -->` (under existing entry) |

Upstream candidate: yes (every-game switch, off by default).

### Mario + Rabbids Kingdom Battle 1.9.589692, Android section of its note (2026-12-01)

`dm/games/010067300059A000/README.md` (Banana Native's note for the profile) gets a `PEANUTS begin`/`end` `## Android` section and a `PEANUTS` bullet under `## Open` recording AYN Odin2 Portal runs on both Turnip v30 (whitebelyash branch, ~23 min / 41,405 frames native plus an earlier ~5 min Lossless Scaling check) and Qualcomm's system driver (~12 min / 21,764 frames) with a macOS-built pack (`v589824` + DLCs 1–4): stable 30 fps, peak 2,666 MiB footprint / 986 MiB GPU on Turnip, clean on Turnip, minor hair/flag artifacts on the system driver. No `game.tsv` key, `patches.py` cut, shader table, seed or code changed. The release list and catalog row are not touched here. Upstream candidate: no.

### The Mac host links without Peanuts' audio pacing (2026-11-29)

`hle_audren.c` refers weakly to `pn_audio_follow` (`dm/peanuts/peanuts_audiosync.c`), which the Mac host does not build. Apple's linker refuses an
undefined weak reference, so `make dmhost` failed and `scripts/build_ipa_from_nsp.py --platform mac` could not boot a game. The link now lets it stay
undefined, as it does `_vka_env_gen`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/host/Makefile` | 1 | `-Wl,-U,_pn_audio_follow` | `# PEANUTS:` |

### The Mac boot step builds libdav1d (2026-11-29)

`build_mac_host` built libvpx before reading `make -n`'s link line for `dmhost`, but not libdav1d, which that line also links; on a clean tree the boot
step failed on a missing `gen/dav1d/libdav1d.a`.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `scripts/build_ipa_from_nsp.py` | 1 | `gen/dav1d/libdav1d.a` in the first `make` | `# PEANUTS(upstream-candidate):` |

Upstream candidate: yes.
## Hades II: the 1.0 update v655360 (2026-12-01)

Hades II (`0100A00019DE0000`) came from upstream with its base game v0 only. The 1.0 update (v655360, 1.0.141667) keeps 55 of v0's 88 shaders and adds none, so the union tables are v0's as they are.

| File | Hunks | Change | Marker |
|---|---|---|---|
| `dm/games/0100A00019DE0000/game.tsv` | 2 | `build v655360 1.0.141667`, `package v655360`, `shader_versions v0 v655360`; time-based frame rate rows `present_interval display`, `fps_limit 60`, `fps_limit_max 120` | `# PEANUTS:` |
| `dm/games/0100A00019DE0000/shader_optional.tsv` (new) | whole file | the 33 `0.0.126424 (v0) only` keys the update dropped | `# PEANUTS:` header |
| `dm/games/0100A00019DE0000/README.md` | 1 | the builds table, the update's shaders, the Android run and the frame rate | `<!-- PEANUTS: -->` |
| `docs/agents/game-patches.md` | generated | Hades II's frame rate rows in the index (`dm/tools/docs_patches.py`) | generated page |

Upstream candidate: yes (a profile row and a data file).
