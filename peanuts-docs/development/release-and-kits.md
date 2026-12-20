# A release and its kits

What the maintainer runs for a release: its prewarm seeds, the checks of its APK, its build kits, and the rules of the mods in
**Get mods**. Version numbers, tags and branches: [RELEASING.md](../project/RELEASING.md). What a kit is, in full:
[BUILD-KITS.md](BUILD-KITS.md).

## Release prewarm inputs

For a signed generic-host build, set `PN_PREWARM_SEEDS` to a directory containing
`<title ID>.seed` for each selected title listed in `release/prewarm-sha256.tsv`.
The build checks these captures against the recorded SHA-256 values. To reproduce
a published version, extract its signed APK's `assets/profiles/*.seed` into that
directory with `unzip -j`. Development builds can collect their own pipelines
during play when a seed is absent.

## Checks of a release APK

Version numbers, tags, version codes, hotfix branches and the beta channel: [RELEASING.md](../project/RELEASING.md).

Run both on the APK that is to be published, after it is built and signed:

- `ANDROID_HOME=<the Android SDK> python3 scripts/check-min-api.py <apk>` must print "nothing newer than API 33" (with "outside the N guarded
  calls" after it when the APK has some). It lists every platform method and field the app's code calls that is newer than the app's minimum
  Android version; the compiler does not say so, and such a call closes the app on older phones (0.1.1 and 0.1.2 did, on Android 13). It reads the
  code without its version checks, so it stays a check at API 33: the calls behind an `SDK_INT >= 33` check would be listed at 31. A newer call the
  app makes on purpose behind an `SDK_INT` check (Peanuts Local's room browser uses three API 34 calls from Android 14 on) is a row of its `GUARDED`
  list: it is printed as allowed and does not fail the check. The lint gate below is what proves each such call is behind its check.
- `ANDROID_HOME=<the Android SDK> python3 packer/tests/test_android_api31.py` must pass. The app installs on Android 12 (minSdk 31): every API 32+
  call needs an `if (Build.VERSION.SDK_INT >= 33)` check with the call unchanged inside it, and its lint gate requires 0 NewApi and 0 InlinedApi.
- `python3 scripts/check-apk-holes.py <apk>` must print "no holes". Updating an APK in place can leave a replaced entry in the file as dead bytes.
  Peanuts release-type builds recreate the final archive on every invocation and reuse the build outputs that feed it.

## Build kits

Build kits are developed by [@davdxpx](https://github.com/davdxpx). A remote release APK (`-PnxKits=remote`) carries no game's tables: each game's build kit comes from this repository's kits release of the app's line (`kits` for 0.1.x, `kits-<major>.<minor>` from 0.2.0 on)
([BUILD-KITS.md](BUILD-KITS.md)). Every other build bundles the tables as before. A kit is data only: a profile's `patches.py` stays in the APK,
so a change to it needs an app release.

`scripts/kits.py`'s commands, each with what it does and proves: [BUILD-KITS.md, Making and checking kits](BUILD-KITS.md#making-and-checking-kits).

Your side, per release, from the release's tree (the large tables in the store first, [tables.md](tables.md); `release-kits.sh` runs
`tables.py check --release`):

```
python3 scripts/tables.py get
python3 scripts/kits.py next
python3 scripts/kits.py build --version <version>
python3 scripts/kits.py stamp
PN_KITS_KEY=<the releases' private key file> scripts/release-kits.sh <version> [--dry-run]
```

then the release APK with `-PnxKits=remote`. `next` and `stamp` write `kits/games/`: put the drafts in words for players and commit them before the
release script, which wants them as committed. `kits.py next --check` says which games need a version and writes nothing.
Set `PN_PREWARM_SEEDS` for `kits.py build` as for the APK (above). The script checks everything
and signs before it uploads anything, and a remote APK takes no manifest, index or history without the signature of the key in
`kits/signing-key.pub`. A fix of a game's tables is the same commands from the release's tree with the fixed profile, the script with
`--only <title ID>`; a fix that changes the tools or a `patches.py` needs an app release, and the script refuses it. The private key stays with whoever publishes the kits, never in the repository; a remote APK is not built without the public key
(`-PnxKitsKey=<file>` takes a test key).

## The catalogue

A mod for **Get mods** is a file in `kits/catalog/<title ID>/` ([BUILD-KITS.md](BUILD-KITS.md#the-catalogue)), checked by `kits.py mods verify`:

1. Only mods whose makers allow players to download and install them. No paid mods, no copies of other games' content.
2. The source is the makers' own download page. No upload of a mod elsewhere, no mirror by someone else.
3. A `works` or a `port` is played on a real device with the versions its row names, said in one sentence. Without a test it is `untested`.
4. A mod with code (`build`) only with a test run, and the pull request says what its code does.
5. Makers may have their entry taken out at any time with an issue; it is taken out.
