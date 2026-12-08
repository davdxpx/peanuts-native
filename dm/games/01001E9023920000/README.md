# Trails in the Sky 1st Chapter (Asia) (01001E9023920000)

## Status

Both automated Android runs reached the opening dialogue at 60 FPS. The 95th-percentile frame time was 17.13 to 17.17 ms with zero missing shaders. One earlier run logged a declared-format fallback without a matching visual failure.

## Tested on

- AYANEO Pocket S2 (Snapdragon G3 Gen 3, Adreno 750, 8 GB, Android 14), Peanuts Native Usagi dev build 4c14974a27ef, Turnip T30 26.3.0. Two runs of the [Android smoke route](smoke.tsv) started from an isolated test save.
- [Independent iPhone playtest](https://github.com/seedds/nxnative/issues/877#issuecomment-7338341052) and [independent Mac playtest](https://github.com/seedds/nxnative/pull/176) used the same Asian build with the upstream runtime.

## Builds

| Update | Package | Main NSO build ID |
|---|---|---|
| 1.0.6.1 | v393216 | 6656ba1b5b8ac30af10728f8b257a24c |

The Android build applied the exact-build SORA allocator cut in patches.tsv. It replaces fmov d0,#10.0 with fmov d0,#2.75 at main+0x5746f4 after checking the expected word. The localized RomFS includes movie_sc and the Korean and Chinese asset groups. The Asian main differs from the international build.

## Open

- Longer Android gameplay, save/load, the system Vulkan driver, the base game and later Asian updates remain unchecked.
