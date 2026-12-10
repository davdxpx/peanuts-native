# Good Job! (0100B0500FE4E000)

## Status

Switch 1 base 1.0.0 prepared and ran on Android. The tested route collected the
uniform, took the lift to Finance, entered Room 101, opened powered doors,
dragged the projector, and moved furniture and carried objects through the
offices. The projector job was not completed. The logged play window from
resuming control at the reception lift was 30:17, including brief scripted input
gaps and one in-game level restart. It excludes the earlier unattended gap.

- Game owned: 343 SurfaceFlinger intervals, median 33.343 ms, p99 33.360 ms,
  maximum 33.364 ms. The job clock advanced 13 seconds over 13.25 s wall time.
- Experimental 60 fps display pacing: after a restart, Room 101 delivered
  683 intervals at median 16.669 ms, p99 16.674 ms, maximum 16.676 ms. The job
  clock advanced 14 seconds over 13.13 s wall time. The whole-second HUD makes
  both readings consistent with 1x speed. Movement and chair interaction were
  exercised. This short run did not establish sustained 60 fps, so the profile
  defaults to 30. Game owned remains available.

## Tested on

AYN Thor, Snapdragon QCS8550 / Adreno 740, 12 GB class, Android 13,
Turnip 27.0.0-R2. Android Prepare and the PC full and targeted splits matched
the 8,701-key profile byte for byte. The targeted split read 58 of 203 RomFS
files. The complete desktop pack validated 9,409 Vulkan modules. The highest
sampled PSS was 1,525,071 KiB in the native run. The opening alias allocation
was 3.14 GB and reached +3.21 GB within the 64 GB virtual address region. This is
virtual address space, not resident memory.

A smoke from an empty isolated save reached the reception uniform objective.
The scripted movements changed the player position on camera and the host
recorded at least 3,900 frames by the 138-second checkpoint.

## Builds

- 1.0.0 (v0), main 951d09eece122a479e355a3da8c85e9b.

## Open

The 60 fps replay used isolated display-pacing overrides. Its in-app setting on
the current default runtime still needs a check. Qualcomm, local co-op, audio
listening, later jobs, and a longer 60 fps playtest were not tested.
