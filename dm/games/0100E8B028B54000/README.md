# Trails in the Sky 2nd Chapter, Asian release (`0100E8B028B54000`)

Asian-release profile for update 1.0.3a (`v327680`), Nintendo SDK 21.4.4, ARM64 and NVN. It is derived from the international 1.0.3 profile ([`01007A2027548000`](../01007A2027548000/README.md)); the Asian release uses its own title ID and module builds. The checked-in shader tables were discovered from the Asian release by the on-device builder.

The registered modules are `main` (`7e1de35b…`), `subsdk0` (`fc537f…`, Nintendo's movie module) and `sdk` (`148394…`). The profile keeps the international release's memory layout and shared host behavior, while registering the Asian build and its own shader-bearing files.

## Android device validation

- **AYANEO Pocket S2 (Snapdragon G3 Gen 3 / Adreno 750, 8 GB, Android 14), 2026-12-05:** Peanuts Native 0.1.11 Usagi test build, Asian update 1.0.3a (`v327680`), Turnip T30 26.3.0.
- The on-device build completed and entered the game. The runtime recorded 1,800 frames at 60.0 displayed FPS, with 0 failed graphics or compute pipelines and an 839 MiB process footprint in the final 300-frame window.
- Readiness reported only the missing `Status on Android` documentation row, not a build or runtime failure. A declared-format fallback was logged on the tested route with no matching visual failure observed. The system GPU driver, longer story progression and save/load on Android remain unchecked.

## Open

- Longer Android gameplay, saving/loading and the system GPU driver are untested.
- The Asian profile has not been tested on iPhone or Mac.
