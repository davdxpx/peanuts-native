# Build kits

A game's build kit is what the app needs to build that one game: its profile's tables (`dm/games/<title ID>/`: `shader_map.tsv`,
`shader_pairs.tsv`, `game.tsv` and the rest) and its play files (`profiles/<title ID>.profile.bin`, `.seed`, `.programs`). Most of the APK
used to be these tables, for every game, whether the player had the game or not. A kit is data only: code (a profile's `patches.py`) stays in
the APK, and the app fetches nothing before the player allows it ([Trust](#trust)).

Build kits are developed by [@davdxpx](https://github.com/davdxpx), and every kit says so in its zip comment.

## Two kinds of APK

| | `-PnxKits=bundled` | `-PnxKits=remote` |
|---|---|---|
| When | the default, for every build: dev, test, CI, `-PnxGames` bring-up apps, the fake engine, and a release until its kits are published | `-PnxKits=remote`, for a release whose kits are on the kits release |
| `tools.zip` | every game's `dm/games/<title ID>/` | each game's `game.tsv` only (`PackCheck`), and every `patches.py` (`patch_nso.py` loads them all) |
| A build | reads the tables from `tools.zip` | gets the game's kit first, then reads it |
| Settings › App | as before | **Build kits** under Updates |

A remote APK is about 59 MB smaller for 95 games, and a game added later costs about 6 KB in it. A bundled one also carries the [mod kits](#mod-kits), a remote one gets a mod's when the mod is added.

## The kit and the manifest

`./gradlew nxKits` (in `android/app`, with the release's `-PnxGames` and `-PnxVersion`) writes into `build/nxkits`:

- `kit-<title ID>-<first 12 hex digits of its SHA-256>.zip`: the game's files at the paths a bundled APK has them, but its `patches.py`, and `kit.tsv`
  (format, title ID, the profile's schema, the build and play digests, each file's SHA-256). Fixed entry times and no app version or commit
  in it: the same files make the same bytes, so a kit that did not change between two releases keeps its name and is not downloaded again.
  Its zip comment is `Developed by @davdxpx`, which the app does not read.
- `kits-<version>.tsv`, the manifest: a first line `# build kits`, `format 1`, `app <version>`, `commit <commit>`, then one row a game:
  title ID, version, file, size, SHA-256, the build digest and the play digest, and from 0.2.0 on the [baseline](#baselines). A remote APK carries it as
  `assets/kits/manifest.tsv`. An app before 0.2.0 reads the first seven columns of a row and leaves the others out; the `kits.py` of 0.1.x takes seven only.
- A game's version is the newest of its notes ([The versions](#the-versions)), so the manifest in an APK and the one published agree.
- `kits-index-<version>.tsv`, the game index: a first line `# build kit index`, `format 1`, `app <version>`, then each game's `NX_PROFILES`
  row as `Profile.parse` reads it, made from the same rows. A fix on the `kits` release can so change what the app knows of a game, a new
  build row for one, without an app update. A fetched index replaces the rows of games the APK has and adds none, and only a row with as
  many columns as the APK's row of the game: a cut row never loses a game's keys. When `Profile.parse` cannot take the result, the app
  starts with the APK's own rows.
- The app uses a manifest only when every row is well formed: a row's file must be `kit-<its title ID>-<the first 12 of its SHA-256>.zip`
  and its size at most 64 MB, so a row never points at another game's kit or a download without end.

A remote APK carries the manifest, the index and the history as `assets/kits/manifest.tsv`, `index.tsv` and `history.tsv`. The history is
the one at the APK's build; later versions come with the fetched `kits-history.tsv`.

The app uses a manifest only when it is well formed and for its own version. A fetched one (a fix) comes before the APK's, and the app takes
a fetched manifest, history or index only when the releases' key signed it.

## The versions

Each game has its kit's versions in `peanuts/kits/games/<title ID>.tsv`, newest first, and each mod kit in `peanuts/kits/mods/`, in the same shape
(`kits.py kit_notes`, `dev.peanuts.build.KitNotes`). A first line `# kit notes`, `format 1`, then tab-separated:

| Row | Columns |
|---|---|
| `version` | the number, the date (`YYYY-MM-DD`), the app version it came with and the kit's digest (a mod kit: its port level instead) |
| a kind | one or a few sentences for players, the GitHub names of who made it (commas), the pull requests (commas). The last two may be empty |

A change is a row. The kinds, and what What's new shows for them:

| Kind | Heading | For |
|---|---|---|
| `about` | none, first | where it comes from: another project's profile, another person's data or mod |
| `new` | New | a first version, a feature, a frame rate |
| `game` | Game version | a game version it builds now |
| `fixed` | Fixed | a fix |
| `changed` | Changed | another default |
| `shaders` | Shaders | its shader tables or the shaders prepared before play |
| `not` | No longer in it (a mod kit: Not in it) | something taken away |

**The numbers.** 1.0.0 is the first time Peanuts Native offered the game. `new`, `game` and `not` raise the middle number, the other kinds the last. The first
number rises only where builds made before no longer work or a game version is no longer built. The commits of one pull request are one version. Notes,
tests and tools are none. `kits.py verify` checks the numbers.

**Who made it** is who did the work, also where someone else landed the commit. A project or person whose data a version uses, without a pull request here, goes
into an `about` row. Say only what the commits, the pull request or the release notes say. Plain sentences, no dashes, no separator glyphs.

**The digest** is the SHA-256 of the kit's `kit.tsv`, which names every file's SHA-256, with the release's seed for a game in `peanuts/prewarm-sha256.tsv`. So
it does not depend on a JDK's deflate, and a kit built without the release's seeds has the same. It says which kit a version stands for: `kits.py verify`
fails for a kit that changed and kept its version.

A later app may add kinds and columns: an earlier one shows a sentence of a kind it does not know without a heading, and leaves further columns out.

**The next version** of a game that changed:

1. `kits.py next [--only <title ID>]` writes a draft on top: the kind and the sentence from what changed since the newest version (a raised baseline: a
   `changed` row), the authors and pull requests from the commits.
2. Put the sentence in better words, and check the names. A break needs its number by hand.
3. `kits.py build`, then `kits.py stamp` writes the digest. Commit `peanuts/kits/games/`.

## Baselines

A game's `baseline` in its `game.tsv` (0 without one) is the gate epoch it was checked at ([docs/development.md, Gates](../../docs/development.md#gates)). It
travels in the kit, and from 0.2.0 on the manifest names it in its last column. A release plays kits within its window: from F, the newest retired epoch, to E,
the newest epoch (`dm/tools/env_switches.py --epoch`). `kits.py verify` fails a kit whose baseline is above E, which needs a newer app, or below F, whose old
defaults the app no longer has. Raising a game's baseline is a new version of its kit, published without an app release: `kits.py next` drafts its `changed` row.

## Publishing

`peanuts/scripts/release-kits.sh <version>` puts the kits, the manifest, the index and the history on the `kits` pre-release of this repository. It
uploads only kits that are not there yet. A fix of a game's tables is a new `kits.py build` from the release's tree with the fixed profile,
then the script again: the new manifest replaces the old one, and phones use it at their next build. A fix must not change the tools, since
the app version's own tools and host read the kit, nor a `patches.py`, which no kit carries: both need an app release, and the script refuses a
fix with either. It signs the manifest, the index and the history with `PN_KITS_KEY` before it uploads anything.

## Trust

A kit release must not become a second way to ship code to every player, outside the APK's signature. So:

- **No code in a kit.** `nxKits` leaves every `.py` out, a remote `tools.zip` carries every profile's `patches.py`, and `Kits.place` keeps the
  APK's while it puts the kit's tables in place. A kit that holds a `.py` is refused, even one a manifest names. A change to a `patches.py`, a new
  game version that needs new cuts among them, ships with an app release.
- **Signed files.** The release's `kits-<version>.tsv`, `kits-index-<version>.tsv` and `kits-history.tsv` each have a `.sig` beside them, ECDSA
  P-256 over SHA-256. A remote APK carries the public key (`peanuts/kits/signing-key.pub`, `BuildConfig.NX_KITS_KEY`) and takes a fetched file
  only when its signature checks out (`Kits.signed`); otherwise it keeps the one in hand. A kit is used only when its SHA-256 is the one a
  signed manifest, or the APK's own, names. `-PnxKits=remote` refuses to build without the key; `-PnxKitsKey=<file>` takes a test key.
- **The key.** `kits.py keygen <private key file>` makes a pair: the private half goes to that file, which must be outside the repository and
  stays with whoever publishes the kits, the public half to `peanuts/kits/signing-key.pub`, to commit. `release-kits.sh` signs with
  `PN_KITS_KEY=<private key file>` (`kits.py sign`) and checks each signature with the public key first, so a key that is not its pair stops
  the publish before anything is uploaded. A new key needs an app release: phones keep checking with the key their APK carries.
- **Who changes it.** Only igawa6 and davdxpx change `signing-key.pub`: it is one of the protected files in `.github/CODEOWNERS`, and
  `.github/workflows/protected-files.yml` fails and closes any other account's pull request that touches one.
- **The player decides.** A remote APK fetches nothing, no manifest, no kit, no check in the background, until the player allows it: the build
  card's or the Builds page's **Allow build kit downloads** when a kit is missing, or **Download build kits** in Settings › App › Build kits. Kits on the phone and kit files
  the player picks need no network and no yes. The answer is `files/peanuts/kits/allowed` (`Kits.allowed`).

## Making and checking kits

`peanuts/scripts/kits.py` needs Python 3 and nothing else, and every command exits non-zero on any problem.

| Command | What it does, and what it proves |
|---|---|
| `kits.py build [--only <title ID>...] [--version V]` | `./gradlew nxKits` for the release's games (`nxGames` in `android/app/gradle.properties`, as the release APK) or these, with the fake pack engine, so no stage is needed. `--version` defaults to `peanuts/VERSION`. For a release, set `PN_PREWARM_SEEDS` as for the APK (CONTRIBUTING.md): the games in `peanuts/prewarm-sha256.tsv` carry the release's seeds. |
| `kits.py verify [<dir>] [--complete]` | Each kit in `<dir>` (`android/app/build/nxkits`) is a zip whose `kit.tsv` is format 1, of its game, lists every file with its SHA-256 and is what `nxKits` writes. Its `dm/games/<title ID>/` holds exactly what a bundled `tools.zip` takes of the game. Its play files are there, the APK's own when the build folder has them, and a seed in `peanuts/prewarm-sha256.tsv` is the release's. Its version is the newest of its notes and stands for this kit. Each manifest row matches its file: the name's 12 hex digits, size, SHA-256, build and play digests, and from 0.2.0 on the baseline of its `game.tsv`. Each kit's baseline lies within the release's [window](#baselines). No kit without a row, no row without a kit. The index has a well formed row for each game of the manifest and no other. `--complete`: a kit for every release game. `--twice` runs `nxKits` twice first and wants the same bytes. `--allow-dev-seeds` takes generated seeds, for a phone test. |
| `kits.py equivalence` | From the tree alone, for every release game: a remote `tools.zip` with the kit placed over it, as `Kits.place` does, holds what a bundled `tools.zip` holds. A remote APK builds exactly what a bundled one builds. Both rules come from `build.gradle` itself, and `test_kits_tools.py` runs this for every profile. |
| `kits.py diff <old manifest> <new manifest> [--kits <dir>...]` | Each game: unchanged, play only, build, new or gone, with its versions. With the kits at hand, which files changed. |
| `kits.py next [--only <title ID>...] [<dir>] [--date D]`, `kits.py stamp [<dir>] [--only <title ID>...] [--again]` | A draft of the next version of each game that changed, and the digest of its kit into it ([The versions](#the-versions)). `stamp` leaves a version that stands for another kit; `--again` replaces it, for before the first publish. |
| `kits.py history [<file>]`, `kits.py published <new manifest> [<published manifest>...] [--history <file>]` | The history the app reads, from the notes, and that no published version changes. |
| `kits.py install --serial <serial> [--only <title ID>...]` | Below. |
| `kits.py keygen <private key file>`, `kits.py sign <private key file> <file>...` | The signing key, and `<file>.sig` for each file ([Trust](#trust)). Both need `openssl`. |

`release-kits.sh <version> [--only <title ID>]... [--allow] [--dry-run]` checks before it uploads anything: `PN_KITS_KEY` is set, `kits.py
verify` (every release game, or each `--only` game), `dm/games` and `peanuts/kits/games` as committed (a published kit must come back from the tag byte for byte), for a
fix nothing changed outside `dm/games/<title ID>/` and `peanuts/kits/` and no `patches.py` against the tag `v<version>-1` (a hotfix's `v<version>` when it has no `-1`), and no published
version changed or gone. Then it signs. `--only` publishes those games' kits and index rows into the published manifest and index of the version; the
first publish of a version takes every game. Afterwards it deletes the kits no manifest of the last three versions names (a hotfix X.Y.Z.W is one). `--dry-run` checks and downloads, but uploads,
deletes and writes nothing.

### Kits on a phone without GitHub

1. Build the test app as a remote APK (`-PnxKits=remote`, which needs a stage) with `-PnxVersion=<V>`, and `-PnxKitsKey=<file>` for a test key.
2. `kits.py build --version <V>`: the app takes a manifest of its own version only.
3. `kits.py install --serial <serial>` puts each kit into `files/peanuts/kits/<SHA-256>.zip` of the test app,
   `dev.nxnative.android.test.peanuts`, and the manifest into `files/peanuts/kits/manifest.tsv`, where the app keeps one it fetched. It goes
   through `/data/local/tmp` and `run-as`, checks the test app's version first and each file's SHA-256 after. It never touches the Peanuts
   Native app.
4. Leave **Download build kits** off: the app builds with these kits and fetches nothing. Turned on, it asks the release for a newer
   manifest of its version, which would replace yours, so then use a version the `kits` release has none of.

## In the app (`dev.peanuts.build.Kits`)

- **Build**: before anything is imported, `Kits.fetch` gets this version's newest manifest (four seconds at most, the one in hand
  otherwise), then the game's kit when the cache lacks it, from
  `https://github.com/igawa6/peanuts-native/releases/download/kits/<file>`. The SHA-256 must match the manifest's, or the file is not used.
  A failure stops the build before anything is written (`BuildListener.NO_KIT`): the card and the Builds page offer **Try again** and **Use a kit file…**.
  Before the player allowed downloads, a kit on the phone still builds, and a missing one stops the build with **Allow build kit downloads** in place of
  **Try again**.
- **The kit a build took stays pinned** (`pin-<title ID>.tsv` in the cache, a manifest of one row): the packer, the table readers and the pack's
  record use it even when a background check brings a newer manifest during the build, and pruning keeps it. Without internet a build stops at
  once, before any download timeout. When a newer kit (a fix) cannot be downloaded, a build of a game that was built before takes its previous kit
  and says so on the card; its cover still offers the fix.
- **The packer**: `Kits.place` puts the kit's `dm/games/<title ID>/` over the game's folder of the unpacked tools before the first step, so
  every tool finds the profile where it looks.
- **The launcher's readers** (`RuntimeShaders`, `Prepare`) read `Kits.tables`: the kit, or `tools.zip` in a bundled APK.
- **Play** needs no kit: the build keeps the game's pairs, the kit's `profile.bin`, seed and programs, and which kit it was (`kit.tsv`) in
  `<pack>/kit/` (`Kits.keep`), and `GenericProfile` plays with them while their profile has the form this app's host reads; a mod build's own `<pack>/profile.bin` still comes first.
- **Fixes**: each manifest row has two digests, one over what a build reads (`dm/games/`) and one over what play reads (`profiles/`).
  Once a start, when a game is built, the app fetches this version's newest manifest (`KitsAhead`). A newer kit that changes only the
  play files is applied at once (`<pack>/kit/` replaced). One that changes what a build reads shows on the cover, "A fix is ready", and a tap
  asks: **Rebuild now** (Prepare redoes code and shaders, which keep what did not change) or **Play now**, which asks again the next day.
- **More versions without an app update**: with the manifest the app fetches this version's game index (`kits-index-<version>.tsv`: the
  `NX_PROFILES` rows). Its rows replace the APK's rows of the same games (`Kits.index`, read by `Profile.all` in every process from the next
  start), so a fix that adds a build row to a game's `game.tsv` makes that game version buildable and playable at once. It never adds a game.
- **What's new**: the app fetches `kits-history.tsv` too (the APK carries one). The game sheet's Build kit row and the fix question show a game's versions, newest
  first, with what each changed, who made it and the one its pack was built with. Three show, the older ones on a tap. The fix question shows the newest one's.
- **Build all** fetches the kits of every queued game in one go before the first build.
- **Builds with mods** get the game's kit first too.
- **Ready ahead** (`KitsAhead`, Settings › App › Build kits), once downloads are allowed: **For my games** (the default) keeps the library's
  games' kits on the phone, **For all games** every game's, **Only when I build** none. A daily check on Wi-Fi, or on any network with **Use
  mobile data**, and one check when a scan finds a new game. A choice there that downloads (turning on **Download build kits**, **For my
  games**, **For all games**, turning on **Use mobile data**, **Check now**), and **Download for my games** in the question after an update
  from a bundled app ("Your games stay as they are"), starts the download at once and shows it in a dialog: kits on the
  phone of the kits wanted, their megabytes of the total (the manifest's sizes), and the game whose kit downloads now. **Hide** leaves it
  running and Build kits shows it again while it runs; **Cancel** drops the kit downloading now (its part file goes) and stops. It ends with
  all kits on the phone, or what stopped it: no Wi-Fi with **Use mobile data** off (**Use mobile data this time**, or **Wait for Wi-Fi**),
  GitHub not reachable (**Try again**), or kits that failed (**Retry**). The job and the dialog share one run (`KitsAhead.go`): a check that
  comes while one runs waits for its end, and keeps the app up meanwhile. Each kit asks the Wi-Fi rule again before it downloads.
- **Use a kit file…**: a kit downloaded on another device. It is checked when the APK's manifest or the last one fetched names its
  SHA-256. A file no manifest names is taken only when it holds no Python at all and has the app's own `game.tsv` and play files byte for
  byte, so only the tables differ: `game.tsv`'s rows become the game's environment, and no kit brings code. It is
  "Not checked": builds of the game use it and say so, no fix is asked about meanwhile, and Settings › App › Build kits stops using it.
  Such a file is read with limits (a zip bomb): at most 256 MB unpacked, and at most 16 MB for each file it compares (`kit.tsv`, `game.tsv`,
  play files). The largest kit unpacks to 26 MB today.
- Placing a kit replaces the game's folder of the unpacked tools only when the kit has the game's `game.tsv`, and keeps its `patches.py`.
- The cache is `files/peanuts/kits/<sha256>.zip`. After an app update, kits no manifest of the new version names are removed.
- **A pack made on a computer** (`peanuts/scripts/peanuts_build.py`) gets `<pack>/kit/pairs.bin` from the checkout's tables, with the same rule, so
  a remote app plays it with the whole preparing list and no kit.

## Mod kits

A mod kit is the conversion of one whole mod that was made for another version of a game, CTGP Deluxe's for Mario Kart 8 Deluxe the first. There
are few of them, and none is a mod: the player adds the mod as they download it, and the kit says how its files go into the game's version the app
plays. A kit is data only. It holds no code, nothing of the game and nothing of the mod.

| | Build kit | Mod kit |
|---|---|---|
| File | `kit-<title ID>-<sha12>.zip` | `modkit-<title ID>-<port>-<sha12>.zip` |
| Holds | the game's tables and play files | one recipe, `dm/games/<title ID>/mod_ports/<port>.tsv`, and `kit.tsv` |
| List | `kits-<app version>.tsv`, for one app version | `modkits.tsv`, one for all app versions |
| Versions and their notes | `peanuts/kits/games/` | `peanuts/kits/mods/`, the same shape |
| Which app | the manifest's app version | any that has the port level the kit needs |
| In the APK | a bundled APK has every game's tables | every APK has the list (`assets/kits/mods/modkits.tsv`), a bundled one each port's newest kit too |
| It comes | when the game is built | when the mod is added |

Signing, downloading, the player's yes, the cache and **Use a kit file…** are the build kits' (`dev.peanuts.build.Kits`), and `kits.py` and
`release-kits.sh` make and publish both kinds; there is no second system.

### When a mod is added

The list names each port's mod and the files it is known by (`mod` and `match` rows, from the recipe), so the app knows CTGP Deluxe before its kit is
there: in a zip by its entries, before anything is extracted, in a folder by its files (`ModKits.of`). Then it gets the kit (`dev.peanuts.ui.ModKitGet`):

1. Downloads allowed: the newest list and the port's newest kit this app can run, from the `kits` release. 64 KB for CTGP Deluxe.
2. Not allowed yet: it asks. Without a kit on the phone, **Allow downloads**, **Use a kit file…** or **Cancel**; a bundled APK, which has one, offers
   **Allow downloads** for the newest or **Use 1.0.0**. Nothing is fetched before the yes.
3. The download fails: **Try again**, **Use a kit file…** or **Cancel**, with the reason. A kit that is on the phone is used instead.

Without a kit the mod is not installed, and nothing is left of the try.

### A mod that was added before

- **As it is**, by an app without ports (every release up to 0.1.9 put CTGP Deluxe into the list as a code mod, whose build fails). Its row says so and
  offers **Convert**, Mods & Cheats offers it once when it opens, and Play asks before it starts such a mod. The kit is got as above, and the mod is
  converted where it lies (`PortInstall.convert`): its files go to the port's places, its code goes, and what the mod then holds is what an install of it
  holds, record and kept files too. Nothing is added again, and about 330 MB of space is needed meanwhile.
- **By a port before mod kits.** It works, but has no record, and without the mod's own archives (`.port/src/`) a later version could not make its texts
  and pictures. Its row offers **Add again**, and the mod that is added takes its place, with its switch and its place in the order (`ModStore.takePlace`).
- **A converted folder added by hand.** A folder some app already converted is not the mod's download, so no kit knows it. With its record and archives
  (`.port/`) it is taken over as it is, record and all, and its kit updates it (`PortInstall.carried`). Without them it is refused, with the way to the
  download, since a mod added so could never be updated.

A mod is never there twice. Every copy of a port's mod (its record names the port; or it has none and has the port's name, as `Name (2)` too, or the
mod's own files) gives way to the one whose record was written last: at an install of the mod, and once a run when its game's Mods section opens, which
merges copies an earlier app left beside each other (`PortInstall.merge`). The one that stays has the switch and the place of the first copy in the order.
Copies without any record stay as they are: their row says what they need.

### The version and its text

`peanuts/kits/mods/<title ID>-<port>.tsv` has a port's versions in the shape of [The versions](#the-versions), its `version` rows with the port level. `about` says
what the mod is here, whose it is and who converted it, `not` what of the mod is not there. Say only what the version does in an app of its level.

A published version never changes. A change of a recipe is a new version with its own text, and `kits.py mods merge` refuses the old number. A port is
published from 1.0.0 on: an earlier version, which a branch carries until its 1.0.0 is ready, stays out of the
published list, and a port without any other with it.

### The port level

`ModPort.LEVEL` says what an app's ports can do: the rows a recipe may have (`ModPort.ROWS`, a string for each level) and what the game does with
their result. A kit names the level it needs, and `kits.py mods verify` refuses a recipe with a row of a higher one. Raise it, with the new rows, when a
recipe needs something of the app that an older app has not. An older app keeps the newest version it can run and says which one needs a newer
Peanuts Native.

### A kit's change of an installed mod

The install (`ModImporter`) keeps in the mod's folder, `.port/`, which version it is and where each file came from (`port.tsv`), and the mod's files
the port does not install, such as its archives with texts and pictures and the music no place plays (`src/`, 228 MB of 5 GB for CTGP
Deluxe, never code). So **Update** and **Go back** (`PortInstall`) need no download of the mod:

1. Everything new is made beside the mod (`.port/next/`). An error or a stop here leaves the version before.
2. A journal with every move is written. From here the new version is what the mod becomes.
3. Files are moved, not copied. A stop here is finished at the next look (`ModRuntime.mods`, in the launcher and at a game's start), so a mod is
   never between two versions.

It never runs while a game runs, and nothing changes a mod but a tap on **Update** or **Go back**. The version a mod had stays in the cache, also
when an app update no longer brings it.

### What is refused

- A list that is not well formed as a whole, or not signed with the releases' key (`Kits.fetchSigned`). A later app's rows do not stop an
  earlier one: a row of a kind it does not know is passed over, a note of a kind it does not know shows without a heading, and further columns of a note
  are left out.
- A list that lacks a version the app has in hand. The releases only ever add, so such a list is an older one, however well it is signed.
- A kit whose bytes are not the ones its list names, or that holds anything but its `kit.tsv` and its recipe.
- A recipe that writes anywhere but into the game's RomFS, or any code (`ModPort.data`: `exefs`, Skyline's folder, `.nro` and the like, a path
  with `..`). The same rule keeps a mod's own code out, whatever the recipe says.
- A version that needs a higher level, also by hand.

### In the app

- **Mods & Cheats**: a row under the mod, **Mod kit**, with its version, or the one that is ready and what it brings. A tap shows What's new with
  **Update to 1.1.0** or **Go back to 1.0.0**.
- **Settings › App › Updates**: **Mod kits** in a bundled APK, with **Download mod kits**, **Check now** and **Use a kit file…**. In a remote APK
  they come with **Build kits**, with the same yes.
- Once allowed, newer kits are looked for daily, when Mods & Cheats opens for a game with such a mod (once a run of the app), and when a mod is added
  or converted.

`-PnxModKits=true`, the default, lets a bundled APK take newer mod kits. `false` leaves it with the ones it came with: no key, no row in Settings.

### Making and publishing

| Command | What it does |
|---|---|
| `kits.py mods build [<dir>] [--list-only]` | each port's kit and the list into `android/app/build/nxmodkits`. The same recipe makes the same bytes. The APK build runs it (`nxModKitsAssets`), for a remote APK with `--list-only`. |
| `kits.py mods verify [<dir>]` | the kits are what this tree makes, one recipe each, no code, the level fits, the texts are words for players |
| `kits.py mods merge <published list> <new list>` | the published list with this tree's versions |
| `kits.py mods install --serial <serial> [<dir>]` | list and kits into the test app's cache, for a test without GitHub |
| `PN_KITS_KEY=<private key file> release-kits.sh --mods [--dry-run]` | checks all of it, signs the list and uploads to the `kits` release. It deletes nothing: a player can go back to every version. A version's publish without `--only` does the same: its APK names the kits. |

A fix of a conversion: change the recipe, add its version on top of the port's text, open a pull request, and after its merge run
`release-kits.sh --mods`. It needs no app release unless it needs a higher port level.

## From a bundled app

A remote APK installs over one that carried every game's tables, skipped versions included:

- Games, builds, saves, mods and settings stay. A game that is built plays as before and needs no kit and no network: every APK carries each game's profile, seed and
  programs, and the preparing list is the one the game made under the old app (`files/peanuts/profiles/<title ID>.pairs`). A game never started there has none until its
  kit comes; it starts the same.
- The first start asks once (`SmallerApp`), when there are built games and no answer yet: download the kits of the library's games, or ask at each build.
- A build without its kit stops before anything is written. **Use a kit file…** names the file and opens the kits release.
- A later release whose host reads another form of the profile plays a built game with its own profile until the pack has the newer kit's (`GenericProfile.plays`).
- A later bundled release always plays with its own files, and a build there removes what a remote app kept (`<pack>/kit/`).
- Android installs no older version over a newer one. The app says so and never offers to uninstall, which can delete saves.

For a release: the kits of the exact version are published before the APK, or every build stops until they are. A hotfix X.Y.Z.W is a version of its own
with its own manifest and index ([RELEASING.md](RELEASING.md#build-kits-of-a-hotfix)); the app never falls back to another version's.

## Privacy

Nothing is downloaded before the player allows it. After that, GitHub sees the phone's address and which kits it downloads. The manifest is
the same file for everyone. Nothing is uploaded.
