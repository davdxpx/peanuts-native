# Persona 5 Royal, Asian release (`01004B10157F2000`)

Asian-release profile derived from the supported western 1.0.2 profile (`01005CA01580E000`). Asian update 1.0.2 was built on a Pocket S2. Its RomFS layout and the sources of the archive shader keys were checked against that same dump.

Update 1.0.2 (`v65536`) over the base game, SDK 13.3.2. Atlus GFD / Needle on NVN, with CRI middleware. Modules `main`, `subsdk0` (NintendoSDK_movie) and `sdk`.

**Status:** Android startup was tested on the Pocket S2. An independent Android run reached the casino on both Qualcomm and Turnip. See the device results below.

## What it needs

| Setting | Where | Why |
|---|---|---|
| `mem_reserve 0x100000000`, `mem_alias 0x10000000`, `mem_stack 0x10000000`, `app_pool 0xCD500000` | [`game.tsv`](game.tsv) | the NPDM declares no system resource; the game sets a heap in the existing 4 GB layout |
| `mem_used 0x4c00000` | `game.tsv` | the rewritten modules require 76 MB, exceeding the default 64 MB deducted from the pool |

## Rendering

<!-- PEANUTS: the Android HD resolution option was removed (owner 2026-11-26) -->

The [western profile](../01005CA01580E000/README.md#rendering) documents the shared linear render-target sizing and alpha-only casino clears. The Asian runs below cover startup and the opening casino, with battle HUD behavior still open for this release.

## Files and builds

- The verified Asian update has `CPK/ALL_ASIA.CPK`, `CPK/PATCH1.CPK`, and `app_config/region_asia.txt` (`ASIA`). Its main content archive has 74,113 entries. The pack uses `CPK/PATCH1.CPK` as the RomFS presence marker. Apple packaging checks that path before processing resources.
- The release includes Korean, Traditional Chinese and Simplified Chinese. Fixed addresses refer to `main` build `d4b150b29a931cd381e2a30318fc299f`.

## Shaders

- The Pocket S2 full split found 30,646 keys: 29,526 pixel, 1,114 vertex and 6 compute, with 3,342 single-stage cover pairs. The original targeted scan fell back to a full scan because the inherited paths named `ALL_USEU.CPK`.
- A read-back of the nine shader-bearing GSC entries from `ALL_ASIA.CPK` matched all 30,418 archive rows by stage, key and descriptor offset. The other 228 keys come from `main`. The [targeted shader split](../../../android/SHADERS.md#targeted-split) now uses the verified Asian archive in [shader_files.tsv](shader_files.tsv). Package, index, stage, key and pairing data are unchanged.

## Testing and running

### Android device validation

- **AYANEO Pocket S2 (Snapdragon G3 Gen 3 / Adreno 750, 8 GB, Android 14), 2026-12-05:** Peanuts Native 0.1.11 Usagi test build, Asian update 1.0.2 (`v65536`), Turnip T30 26.3.0.
- The on-device build completed and the Simplified Chinese startup reached the Thieves' Union network prompt. The recorded session reached 8,100 frames at 59.9 displayed FPS, with 0 failed graphics or compute pipelines and a 2,687 MiB process footprint in the final 300-frame window.
- The run retained the known `SetRenderEnableConditional` fallback (the host draws unconditionally); no visual failure matching it was identified in this route. The Pocket S2 run used Turnip.

[Independent validation by Xue-Chaos](https://github.com/igawa6/peanuts-native/pull/1897#issuecomment-7443435213): Motorola XT2611-1 (Snapdragon SM8845 / Adreno 829, 16 GB, Android 16, 60.11 Hz), Traditional Chinese, matching 1.0.2 build. The pack and full shader library were built on a PC, with RomFS read directly from the release XCI.

| Driver | Coverage | Displayed FPS | Frame pacing |
|---|---|---|---|
| Qualcomm system (driver ID 8, `0x8034a02b`) | Boot and opening casino, about one minute | 60.1 | 300 of 300 presents, zero dropped, p99 16.64 ms |
| Turnip T30 (PurpleVK 26.3.0-devel, driver ID 18, Vulkan 1.4.359) | Opening casino, about four minutes | 60.1 | 300 of 300 presents, zero dropped, p99 16.71 to 16.78 ms |

Both runs completed without a crash. The match included all 30,646 package, index, stage and key rows, plus the shader facts and pairs.

## Found on this game

- [Linear render-target storage without the LINEAR flag](../../../docs/reference/nvn-objects.md#linear-render-target-storage-without-the-linear-flag): sizing, row pitch and deswizzle eligibility must all recognize `LINEAR_RENDER_TARGET` independently.
- [Needle shader containers in main and GFD archives](../../../docs/reference/shaders.md#needle-shader-containers-in-main-and-gfd-archives): descriptor-based extraction of NVN control/code sections.

- [Texture clears with partial channel masks or regions](../../../docs/reference/rendering.md#texture-clears-with-partial-channel-masks-or-regions): a load/store draw applies the requested write mask and rectangle.

## Open

- Apple packaging and runtime validation for the Asian release. The Mac and IPA results in the linked western profile are for that release.
- Android validation on the current release runtime and shader chain, plus longer gameplay, battles and save/load on both drivers.
- `SetRenderEnableConditional` still reports that the host draws unconditionally. The tested startup showed no associated visual failure.
- End-to-end validation of the corrected targeted split and the experimental Fill and frame-rate options.

### Android FPSLocker method

Persona 5 Royal uses the reviewed Warehouse fade-step helper in a separate RX page and checked branches, replacing the legacy host engine-limit writer. Targets above 60 remain experimental; correct startup does not establish every animation or game sequence.

The launcher defaults to 60 and offers Game owned as a separate choice. Switching to or from Game owned requires restarting. Code plans require the exact main build and expected instruction words, validate every replacement before writing, and leave pack files unchanged. Other platform patch preparation retains its existing method. See the Thor continuation report for bounded Turnip validation.

<!-- PEANUTS begin: picture shapes -->
## Picture shapes (Android)

**Untested.** Game settings › Display offers **Fill the screen** on 1.0.2 through 2 `aspect_plan` rows that nobody has seen on a device (`aspect_plan_untested 1`, and the Fill choice says so). They are every place this build's main has the packed 1920x1080 sizes in code and the 16/9 float words, from a scan of the code on 2026-11-21 with each expected word read on the pack; no community patch stands behind them. With Fill the 3D view may follow the screen, the HUD and menus may not, or the game may draw wrongly or not start. Fit and Stretch are unchanged. Open: every screen, at any shape.

<!-- PEANUTS end -->
