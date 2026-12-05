# INSIDE (`0100D2D009028000`)

## Status

Initial Android bring-up profile. Limited gameplay was observed; this is not an end-to-end playthrough or a claim of locked frame pacing.

## Tested on

- Device: vivo V2404, Qualcomm SM7550, Adreno 720, Android 16.
- Custom driver for the gameplay captures: Turnip 27.0.0-R2-Oneui (Mesa 27.0.0-devel, Vulkan 1.4.367).
- Game build: INSIDE 1.0.3 (`v196608`); launcher build shown in the logs: `sadnative-1.0.0`.
- Readiness checks passed for the listed Android/Vulkan features on the Turnip driver.

## Gameplay logs (2026-12-05)

Both original gameplay logs were reviewed. These are measurements from separate runs, not proof of uninterrupted frame pacing.

- **60 Hz / interval-1 run:** `0100D2D009028000-20261205-110558.log`. The log records `DM_FPS_LIMIT=60` and `DM_PRESENT_INTERVAL=display`. Across 33 FPS summary samples, the median was 59.9 FPS (range 44.2-63.1). Five-second pace samples ranged from 16.8 to 60.2 FPS (median 58.6). The 300-frame timing windows report p95 frame times as high as 51.19 ms and a maximum frame time of 4,916.65 ms. Some windows report substantial dropped frames (up to 84 in a 300-frame window); later windows return to approximately 59-60 FPS, including windows with no drops. This shows that 60 FPS was reached, but not maintained throughout the run.
- **30 FPS / game interval-2 run:** `0100D2D009028000-20261205-111622.log`. The launcher cap remained at its 60 FPS default; the game selected present interval 2 on a 60 Hz display, producing a 30 FPS cadence. Across 36 FPS summary samples, the median was 30.0 FPS (range 0.6-33.6); five-second pace samples ranged from 6.0 to 30.5 FPS (median 30.0). The 300-frame timing windows report p95 frame times as high as 51.29 ms and a maximum frame time of 4,905.34 ms. The window ending at frame 600 reports 18 dropped frames. Later windows are mostly around 30 FPS, with occasional long-frame spikes.
- These results do not establish a locked 30 or 60 FPS experience. The second run is a game-selected interval-2 run, not an explicit launcher 30 FPS cap test.

## System-driver screenshots and crash (2026-12-05)

Two screenshots (`1000360173.jpg` and `1000360174.jpg`) show widespread multicolour rendering corruption in INSIDE while using the Qualcomm system Adreno Vulkan driver (the on-screen overlay identifies the Qualcomm driver). These are separate from the Turnip gameplay captures above.

The separate system-driver crash log is `0100D2D009028000-20261205-113043.log` (inside `0.zip`). It identifies the Vivo V2404 / Adreno 720 and the Qualcomm system Adreno Vulkan driver (Vulkan 1.3.128). The log's verdict is a driver loss: at frame 2108, a Vulkan submission returned `-4` (device lost) and fence 2110 was not reached. The log also records thermal status 2 and CPU caps before the GPU hang. That thermal warning is relevant context, but the log does not establish whether heat contributed to the hang. The system-driver run did crash; it is not described as a successful gameplay run.

The original gameplay logs, crash log and screenshots are retained as separate evidence files for the PR discussion rather than added as binary files to the source tree.

## Builds

Initial Android bring-up for base 1.0.0 (`v0`) and update 1.0.3 (`v196608`). Unity IL2CPP; SDK 3.5.2.

| Version | `main` | `subsdk0` | `sdk` |
|---|---|---|---|
| 1.0.0 (`v0`) | `257ff7eddedd1e46a72518fabe401eda` | `3db21e02d97a3ffaaae2ee0053a1bfb0` | `2c478941dc5a7fb745c31b92bc1f7ddf` |
| 1.0.3 (`v196608`) | `ac413cb004fe9940b127b59fbb2c65d8` | `3db21e02d97a3ffaaae2ee0053a1bfb0` | `2c478941dc5a7fb745c31b92bc1f7ddf` |

## Shader evidence

The supplied profile data records 2,250 distinct shader keys across the two registered builds (1,151 vertex, 1,087 pixel, 12 compute). Four keys are base-build-only. The update 1.0.3 targeted split found 2,246 shaders (1,149 vertex, 1,085 pixel, 12 compute). The Android translation log reports 2,246/2,246 translated and Vulkan 1.3 validation passed; it records 12 compute facts, one BNSH variation pair and 1,142 supplemental PSO pairs.

The committed profile includes `shader_map.tsv`, `pso_pairs.tsv`, `shader_facts.tsv`, `shader_pairs.tsv`, `shader_optional.tsv`, the empty `shader_map.tsv.conflicts.tsv` and `bf_want.tsv` tables, and `pso_manifest.tsv`. The prewarm manifest currently contains only its required header: no Mac `DM_PSO_RECORD` run has been made, so no render-pipeline seed rows are claimed. The attached Android Vulkan `.keys` capture is separate from that Mac PSO manifest. `shader_files.tsv` is optional and was not generated because a full-split file inventory was not supplied.

A Turnip pipeline-key list was captured locally (`vk_pipelines.keys`, NXVKPW2 format, 307,584 bytes) and attached to the pull request discussion as `INSIDE-vk_pipelines-capture.zip`. The compiled cache/library is intentionally excluded.

## Open

- The profile still exposes only the reviewed 30 FPS choice. The new 60 FPS evidence shows 60 FPS can be reached, but not sustained throughout the run; this is not enough to claim 60 FPS support as stable.
- Other Android devices have not been tested.
- Mac/iOS have not been tested.
- The requested gameplay/crash logs and system-driver screenshots still need to be uploaded as PR discussion attachments; their evidence is summarized above.
- The requested upstream commands `python3 peanuts/scripts/pr_ready.py --base upstream/dev` and `sh peanuts/scripts/check-publish.sh upstream/dev` have not yet been run in a complete checkout.
