# Ori and the Will of the Wisps (`01008DD013200000`)

<!-- PEANUTS: Peanuts-only profile (Banana Native has none for this title) -->

Moon Studios' *Ori and the Will of the Wisps* (Unity 2018.4.24f1 IL2CPP, Wwise; SDK `9.4.0`, NVN). `subsdk0` is the movie module.

## Status

Provisional (2026-11-30). Packed on the PC from update 1.2.1: all three modules rewritten, all 52,638 shaders translated and valid for `spirv-val`.

Played on an AYN Thor (Adreno 740, Turnip 27.0.0-R2), 2026-11-30, about 8 minutes: the title, Start Game, a save slot, Normal mode, the opening scene, then Ori in play from the log into Swallow's Nest and on through the forest. The first cold start prepares 26,600 programs in 138 s before the game starts; a relaunch reads the pipeline cache and starts without a prepare. Audio (the game's own AudioOut) at 48 kHz with 2 underruns at the start only, no crash. Frame rate: 59.3 fps at the log and the title, **36-45 fps in the Swallow's Nest forest** (about 900 draws a frame): the Vulkan replay's CPU recording takes about 26 ms a frame while the GPU is busy 8.8 ms, so the host is the limit there, not the profile. The profile offers frame rate caps from 30 to 120 fps (see [Frame rate](#frame-rate)). On the release list from 0.1.10 (`release/release-titles.txt`, so in the default APK), with no readiness row. <!-- PEANUTS: on the 0.1.10 release list -->

## Frame rate

Unity steps the game by the time that passed (a fixed loop plus delta time; this `main` has the 120 fps path of the Xbox Series build). The profile paces the display (`present_interval display`) and offers caps from 30 to 120 fps, 60 by default, 90 and 120 experimental. A 30 cap steadies the forest, where the Thor holds 36-45 fps.

Measured on the AYN Thor (Snapdragon 8 Gen 2), Android 13, Turnip 27.0.0-R2, 2026-11-30, in a new game with a short walk from the start on the log. Rendered fps: 20.0 at 20, 29.9 at 30, 59.3 at 60, 90-119 at 120; 40, 45 and 90 were not run. Game speed held at 30, 60 and 120: Ori walked the same distance. At 20 Ori walked about half the distance, so 20 is not offered (`fps_limit_min 30`). Loading follows the frame rate: from launch to the title took about 5 times as long at 30 and 7 times at 20. The panel ran at 118.5 to 120 Hz, so 90 and 120 were shown.

## Builds

| Version | Display | `main` | `subsdk0` | `sdk` |
|---|---|---|---|---|
| `v196608` | `1.2.1` | `11c33c7c2dbd3c5491841f67495c7ee8` | `8bdabfabc6964cd9e55b7079659f51f1` | `014256a5d58180219805a7d05fba02e4` |

The base game (`v0`) is not listed: the update is the package build.

## Shaders

52,638 stage shaders: Unity `Shader` and `ComputeShader` objects in the 308 `Data/data_*.unity3d` UnityFS files (17,892 of them in `data_0.unity3d`), read by `unityfs.py` with the files' own type trees, plus 5 of the player's GLSLC outputs in `main`. By stage: 26,358 vertex, 26,232 pixel, 25 compute (Unity's `Internal-Skinning` / `Internal-BlendShape`, `TiledLightsCulling`, the game's `MeshTrail` and `ImageComparison`), 11 geometry, 6 hull and 6 domain (tessellation: the patch pipelines of tessellated draws on Vulkan). Unity 2018.4 keeps one stage per blob entry, so the vertex stages are paired by `unity_pass_pairs` (`pso_pairs.tsv`). The Vulkan library is 439.3 MB (1,458.3 MB of SPIR-V before compression).

The game copies its `NVNprogram` objects after `nvnProgramSetShaders` and draws with the copies; the program's shader keys are kept by serial since #914 (`peanuts-docs/reference/nvn-objects.md`), which this game needs.

## Rewrite census

From the `v196608` (`1.2.1`) survey:

- `main`: 19,735,602 instructions (198 undecodable), 14,835 `x18` uses.
- `sdk`: 1,377,571 instructions (273 undecodable), 11,183 `x18` uses, 61 `svc`, 60 `mrs tpidrro_el0`, 32 `mrs cntpct_el0`, 3 `msr tpidr_el0`, 2 `mrs tpidr_el0`.
- `subsdk0`: 895,350 instructions (314 undecodable), 10,201 `x18` uses.

## Memory

The survey's guess, as the other Unity 2017.4 games without virtual address memory (Cuphead, Return of the Obra Dinn): the NPDM declares no system resource and `main` sets a heap of the pool − used memory, so the 4 GB block (`mem_reserve 0x100000000`, `mem_alias 0x10000000`, `mem_stack 0x10000000`). The rewritten modules are 161 MB (`main` 133.2 MB, `sdk` 20.1, `subsdk0` 7.9), so `mem_used 0x9d6c000` (157.4 MB, `profile_guess.mem_used`: the image without the patch area's bss, plus 4 MB); with the default 64 MB `SetHeapSize` would fail. On the AYN Thor the layout works: a 3.05 GB heap in the 3.25 GB region, footprint peak 4.1 GB, no refused map.

## Open

- The frame rate in the forest (36-45 fps): the replay's CPU recording per draw (about 29 us), a host matter.
- Not tested: saves (no save point reached in the prologue), movie playback (`subsdk0`), whether the prologue used a tessellated draw, Qualcomm's system driver, a 10-minute session.
- Game owned runs uncapped with display pacing (`present_interval display`) rather than at the game's own rate: here 87-119 fps.
- Companion: none.
