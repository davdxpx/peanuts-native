# The profile rules

`python3 scripts/pr_ready.py` checks each rule below and says how to fix what it finds. The Game rules check
(`.github/workflows/game-lane.yml`) runs it on every pull request that touches a game. A new profile (no `game.tsv` at the merge-base)
meets every rule; a changed profile meets the rules of what the change touches.

| Rule | Held to |
|---|---|
| No engine change in the same pull request: every file that is not the game's own (`games/<title ID>/`, `kits/games/<title ID>.tsv`, rows of `release/game-ids-allowlist.tsv` or `release/aspect-tested.tsv` when every changed row names only this game, and the `OPTION_LEDGER` / `PATCH_LEDGER` entries in `packer/docs_patches.py` for this game's option rows and `BINDING` entries, with constants only those entries read), not docs (`.md`, the generated `peanuts-docs/agents/game-patches.md` too) and not a test goes in its own pull request first. Any other change to `docs_patches.py` is an engine change. A new shader split reader keyed on its own file magic (its own `packer/formats/ssr_<name>.py` and its line in `shader_readers.py`) may stay beside its profile, with a warning. A maintainer's migration has it as a note ([Migrations](../../CONTRIBUTING.md#migrations)) | every profile change |
| `game.tsv`: keys a tool reads and no iOS-only one, a display version on every `build` row, a `recommend` row under a comment naming its note section or `peanuts-docs/reference` page | a new profile; the rows a change adds |
| `package` is the highest `build` | a new profile; a change to `game.tsv` |
| `name`, `build`, `package` and `shader_note` rows | a new profile |
| Frame-rate rows (`fps_limit`, `fps_target`, `fps_modes`, `fps_limit_present`, `fps_steps`, `fpslocker`) come with measured frame times in the note | a new profile; a change that adds one |
| Tables as the tools wrote them: a `#` header line, never empty, LF line endings | every table a change touches |
| `shader_files.tsv` ([Fast Prepare](new-game-pr.md#fast-prepare-targeted-shader-split)), unless every shader is captured at run time | a new profile |
| A smoke route, `smoke.tsv` ([below](#the-smoke-route)) | a new profile; a changed route |
| The note: Status, Tested on, Builds and Open, each saying what was run, and Status agreeing with Open | a new profile; a changed note (a missing section is a warning there) |
| The games table row line in its note, `<!-- games table row: sdk=<SDK> \| engine=<engine> -->` (`scripts/games_table.py` writes the table; the pull request does not edit it) | a new profile |
| A Switch 1 title ID, and no other game's files in the same pull request | a new profile |
| A change to what a release game's build kit carries comes with the kit's next version ([below](#the-kit-notes-of-a-change)) | a change to a release game |
| No `vk_prewarm.bin` or other binary | every change |

## The smoke route

`games/<title ID>/smoke.tsv` is the game's boot smoke test, the route `scripts/device_smoke.py` plays on a phone ([06-dev-loop.md](../agents/06-dev-loop.md#4-a-multi-game-check-on-the-phone-scriptsdevice_smokepy)).
It is `key <TAB> value` lines under a `#` comment that says where the route goes:

```
# Fresh save through the title and the file select into the first course.
save	new
keys	f600:A,f900:A
secs	90
reach	2400@60
window	45	15
shots	50,58
```

`save` is where the run starts (`new` for an empty save). `keys` are the presses from the start, as `DM_KEYS` steps
([Scripted input](../agents/05-debugging.md#scripted-input-and-thread-scheduling)): `f<frame>:<button>` counts presented frames.
`reach <frame>@<seconds>` is the frame the game must have presented by that second: the log's `[nvn] frame <n>` lines name every 300th
frame, with their time. Both count the same frames, on a phone as on the Mac. `secs` is the run's length, `window` the start and length of the measured frame times, `shots` the seconds of the
screenshots; `quick`, `hang`, `prebuild` and `capture` are optional. `pr_ready.py` refuses a route the harness cannot read, and one
without `save` or `reach`.

No route of your own? Record the run on video (it shows each press) and attach it with that run's full log (it has the frame
lines); the maintainers write `smoke.tsv` from them. Until then `pr_ready.py` lists the route as missing: say in the pull request that
the video and log are attached for it.

A phone starts a game later than a Mac, so a route can carry its own values for one: `android_save`, `android_keys`, `android_secs`,
`android_reach`, `android_window`, `android_shots` and `android_hang` replace the row of the same name when the route runs on a phone, and
the Mac harness skips them. `android_save` names the save folder a phone run copies (a Mac route's `save run` has no meaning there).
A route of only `android_*` rows is a phone's alone: it needs `android_save` and `android_reach`, and the Mac harness skips the game as
if it had no `smoke.tsv`, so adding one changes nothing on a Mac.

Before the fix for GitHub issue #2462 a phone counted every presented frame twice for `f<frame>` steps and `DM_REC`, so `keys` written
or recorded on a phone with an older build press at twice the time now. `python3 scripts/smoke_halve.py --write
games/<title ID>/smoke.tsv` halves the route's frame steps (starts, `~f` holds and the repeat intervals of frame steps; a recorded
state that would shrink under one frame inside a stick sweep is dropped, a single-frame tap stays `~f1`); steps in seconds, `reach` and
the other rows stay, and so do the comments, so fix one that names frames of the keys by hand. It marks the route with a comment line
and refuses a marked one, so a route is never halved twice. Run it only on such a route: one written or recorded on a Mac, or on a
phone with a build that has the fix, already counts the right frames.

## The standard set on a phone

`scripts/device_smoke.py` runs the routes on an Android device over adb with two APKs of the app, the base of a pull request and its
head, so a change to shared runtime code gets the multi-game check ([ARCHITECTURE.md](../project/ARCHITECTURE.md), the `regress` guardrail) on
a phone as well as on a Mac:

```
python3 scripts/device_smoke.py run --package <test app id> --baseline base.apk --candidate head.apk \
    --games 0100152000022000 --build-dir <device folder with <title ID>/<the .nup>> --saves <folder with <title ID>/<save name>/>
```

It needs a debuggable test build of the app already set up on the device (keys, firmware), and never touches the game's own saves: each
run plays a copy of the route's save, named in `env-<title ID>.txt`, and stops at once if the app did not take it. It runs the APKs in the
order `ABBA` (A the base) so the device's heat falls on both, prepares the game when the app asks for it, turns the game's mods off, and
checks each run for the frame the route must reach, a crash, a hang, the frame rate and frame times over the window, new `[RED]` kinds,
`[gate]` lines and shaders missing from the shader library. Afterwards it puts the app back as found (the APK, its preferences, the env
file, `ctl.txt`, the mods' switches). `report.md` starts with a `Tested on:` block, the table to paste into the pull request; the same
APK as base and head measures the device's own spread. The script's header lists every option and the verdicts.

## The kit notes of a change

A release game's build kit carries every file of `games/<title ID>/` but its note (`README.md`), code (`.py`), `mod_ports/` and the
prewarm binaries (`kits.py kit_files`, from the `build.gradle` rule of the branch checked). A
pull request that changes one of them adds the kit's next version on top of `kits/games/<title ID>.tsv`
([BUILD-KITS.md, The versions](BUILD-KITS.md#the-versions)): commit the change, run `python3 scripts/kits.py next --only <title ID>`,
put its sentence in words for players, and name who made it (GitHub logins) and the pull request's number once it is open. One pull
request is one version, with no digest: `kits.py stamp` writes that when the kit is published. A new game gets its first version when it
joins the release. A game a signed kit index adds (`pr_ready.py --kit-index`), or any game whose kit notes have a version, counts as a kit
game too.
