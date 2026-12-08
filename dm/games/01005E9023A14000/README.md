# Atelier Ryza 2: Lost Legends & the Secret Fairy DX (Asia) (01005E9023A14000)

## Status

The tested Android pack reached the Simplified Chinese opening story in both automated runs. The smoke window measured 59.3 to 59.2 FPS and p95 frame time 17.89 to 18.18 ms, with zero missing shaders. One manual run logged a primitive-restart fallback without a matching visual glitch.

## Tested on

- AYANEO Pocket S2 (Snapdragon G3 Gen 3, Adreno 750, 8 GB, Android 14), Peanuts Native Usagi dev build 4c14974a27ef, Turnip T30 26.3.0. Two runs of the [Android smoke route](smoke.tsv) started from an isolated test save.

## Builds

| Update | Package | Main NSO build ID |
|---|---|---|
| 1.1.0 | v65536 | f068840af53733324308ce7e0c4c29ce |

The Asian main differs from the international release. The movie module, SDK and RomFS layout match the international profile.

The full split took 30.43 s and the targeted split took 4.29 s (444 of 22,609 input files). The four generated shader and PSO tables matched byte-for-byte, with 1,390 shader keys.

## Open

- The system Vulkan driver, longer Android gameplay, combat, save/load and Apple platforms remain unchecked for this release. The 30 FPS setting and play beyond the opening were not measured on Android.
