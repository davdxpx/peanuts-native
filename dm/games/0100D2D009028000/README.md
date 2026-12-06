# INSIDE (`0100D2D009028000`)

Base 1.0.0 (v0) and update 1.0.3 (v196608); the shader tables are built against 1.0.3. SDK 3.5.2. Unity (IL2CPP), NVN graphics. Modules `main`, `subsdk0` and `sdk`.

## Status

Boots and plays on Android with a Turnip driver: two runs from a new save into player control, about 8 and 9 minutes each (2026-12-05). No shader was missing from the library in any run. The Qualcomm system driver draws coloured blocks and lost the GPU after about 80 s (below).

- **Frame rate.** The game asks for present interval 2 itself (`WindowInitialize ... interval 2`), so it runs at 30 fps on a 60 Hz panel, and the profile sets no frame-rate key: the game keeps its own pacing ([FPS-METHODS.md](../../../peanuts/docs/FPS-METHODS.md), method J). In the 9-minute run at that pacing: 36 frame-rate readings, median 30.0 fps; frame time median 33.3 ms, the slowest 300-frame window's p95 51.3 ms; 45 of 15,888 frames dropped, 18 of them in the window up to frame 600, after the first level load. Game speed was not measured.
- **60 fps is not offered.** A run with `DM_PRESENT_INTERVAL=display` (interval 1) reached 60 fps (median 59.9, readings 44.2 to 63.1), but dropped 2,007 of 25,906 frames, with p95 up to 51.2 ms per 300-frame window. Whether the game steps by elapsed time at 60 was not measured, so no cap is offered.
- **Load.** Both runs have one frame of about 4.9 s at 14 to 19 s (a load: over 5 s of CPU time across the game's threads and about 134,000 page faults).
- **Memory.** The footprint peaked at 1,992 MiB. The memory keys were not measured.
- **Smoke route.** `smoke.tsv` plays back a recording (`DM_REC`) of a run from a new save through the title and the opening into player control. It must reach frame 17,100 by 585 s of a 600 s run.
- **Heat.** Thermal status 2 in every run (the phone slowed its CPU or GPU).

## Tested on

- vivo V2404: Snapdragon 7 Gen 3 (Adreno 720), 7.1 GiB of RAM reported, Android 16.
- Drivers: Turnip 27.0.0-R2 (Mesa 27.0.0-devel, git-2648b2059f, Vulkan 1.4.367) for both gameplay runs; the Qualcomm system driver (Vulkan 1.3.128, version `0x802a4001`, built 2025-11-28) for one run.
- An app built from source (host commit not recorded, shader chain `cdcf140b1558`), with the game's update 1.0.3 imported as a `.nup`. Build ID from the log: `AC413CB004FE9940` (1.0.3).
- **System driver:** coloured blocks over the fog and the light shafts (two screenshots on the pull request), then a GPU hang at frame 2,108, about 78 s in (`vk: GPU hang: a submission returned -4`), under the same thermal status 2. Whether heat played a part is not known.

## Builds

| Version | `main` | `subsdk0` | `sdk` |
|---|---|---|---|
| 1.0.0 (`v0`) | `257ff7eddedd1e46a72518fabe401eda` | `3db21e02d97a3ffaaae2ee0053a1bfb0` | `2c478941dc5a7fb745c31b92bc1f7ddf` |
| 1.0.3 (`v196608`) | `ac413cb004fe9940b127b59fbb2c65d8` | `3db21e02d97a3ffaaae2ee0053a1bfb0` | `2c478941dc5a7fb745c31b92bc1f7ddf` |

Only 1.0.3 was run.

## Shaders

- The shaders come from the game's files: Unity's shader data in the RomFS (`/Data/`) and in `main`. `shader_map.tsv` has 2,250 keys over both builds (1,151 vertex, 1,087 pixel, 12 compute); 4 are in 1.0.0 only (`shader_optional.tsv`). The tester's split of 1.0.3 found 2,246, all translated by its log, with 12 compute facts, one variation pair and 1,142 pipeline pairs.
- `shader_files.tsv` names the five RomFS files the full split found shaders in, so a phone's Prepare reads only those.
- `pso_manifest.tsv` has no rows: no Mac recording was made. A Turnip run's `vk_pipelines.keys` is attached to the pull request for the prewarm seed.

## Open

- No targeted split (`DM_SPLIT_TARGETED=1`) compared with the full split yet.
- Game speed not measured, at 30 or 60 fps.
- The base build 1.0.0 was not run.
- The Qualcomm system driver: the coloured blocks and the GPU hang are not looked into.
- Memory layout not measured.
- Not run on the AYN Thor or on another Android phone, on the Mac or on an iPhone.
- No dual-screen companion.
