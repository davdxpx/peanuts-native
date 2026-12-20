# kits

The notes and manifests behind build kits and mod kits. A build kit is one game's profile, packed and signed, published as a release
asset: the app downloads it when it builds that game, so a fix to a game's profile reaches players without a new APK
([BUILD-KITS.md](../peanuts-docs/development/BUILD-KITS.md)). The kits themselves are made from `games/` by `scripts/kits.py`;
this folder holds what they are checked and described by.

| Files | What they are |
|---|---|
| `games/<title ID>.tsv` | the kit notes of each release game: every version, newest first, with its date, app version, digest, what changed, who made it and the pull request ([The versions](../peanuts-docs/development/BUILD-KITS.md#the-versions)) |
| `tables/<title ID>.tsv` | where a landed game's three large tables are: name, git blob id, size ([tables.md](../peanuts-docs/development/tables.md)) |
| `mods/<title ID>-<mod>.tsv` | the notes of each mod kit, in the same shape ([Mod kits](../peanuts-docs/development/BUILD-KITS.md#mod-kits)) |
| `catalog/<title ID>/<mod>.tsv` | the entries of the mod catalogue, Get mods ([The catalogue](../peanuts-docs/development/BUILD-KITS.md#the-catalogue)) |
| `signing-key.pub` | the public half of the key every remote APK trusts a kits release with ([Trust](../peanuts-docs/development/BUILD-KITS.md#trust)) |
| `first-versions.tsv` | the first app version that reads each thing a kit may hold, for a kit's minimum app version ([Minimum app version](../peanuts-docs/development/BUILD-KITS.md#minimum-app-version)) |

## When you touch it

A pull request that changes a file a release game's kit carries adds the kit's next version on top of `kits/games/<title ID>.tsv`
([profile-rules.md, The kit notes of a change](../peanuts-docs/development/profile-rules.md#the-kit-notes-of-a-change)). A new
thing a kit may hold that older apps cannot read gets its row in `first-versions.tsv`.

## Rules

- **Tools write the rows; a person writes only the words.** `python3 scripts/kits.py next --only <title ID>` drafts the version
  on top; you put its sentence in words for players and check the names and the pull request. Never write a digest: `kits.py stamp`
  writes it when the kit is built for a release. `kits.py verify` checks the numbers.
- **`tables/` is written by `scripts/tables.py` only**, when a maintainer sweeps a landed game's tables out of the tree. A pull
  request that changes a table changes it in `games/<title ID>/` and leaves the manifest as it is
  ([tables.md, Changing a table](../peanuts-docs/development/tables.md#changing-a-table-of-a-game-already-in-the-project)).
- **`signing-key.pub` is a protected file**: `.github/CODEOWNERS` names the accounts that may change it, and any other account's
  pull request that touches it is closed.
- A game's first version is written when it joins the release, not in its new-game pull request.
- The kit notes are what players read in the app: plain sentences, no dashes, no separator glyphs.

## Tests

`python3 -m unittest tests/test_kits.py tests/test_kits_tools.py tests/test_mod_kits.py tests/test_tables.py`.
After `python3 scripts/tables.py get`, `python3 scripts/kits.py next --check --only <title ID>` writes nothing and exits 1 when the game's kit changed without a new
version; `kits.py verify` checks built kits against the tree ([Making and checking kits](../peanuts-docs/development/BUILD-KITS.md#making-and-checking-kits)).
