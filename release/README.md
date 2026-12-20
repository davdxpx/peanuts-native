# release

The lists a release is made from: which games ship, the game catalog, the credits, and the numbers a
release is checked against. The maintainer owns this folder: a contributor's pull request does not change the release list or the
catalog, and the maintainer adds a game after the project's own device runs ([CONTRIBUTING.md, A new-game pull request](../CONTRIBUTING.md#a-new-game-pull-request)).

| File | What it is | How it changes |
|---|---|---|
| `release-titles.txt` | the games the release ships, one title ID a line | the maintainer |
| `games.tsv` | the games players see in the Supported games table, in its order | the maintainer |
| `games.json` | the game catalog; the app carries a copy of it | `scripts/games_catalog.py`, never by hand |
| `contributors.tsv` | what each contributor made, for the contributors page | by hand; `scripts/credits.py` writes the contributors page from it |
| `prewarm-sha256.tsv` | the SHA-256 of each release game's prewarm seed, checked by a signed build | with the release's seeds ([Release prewarm inputs](../peanuts-docs/development/release-and-kits.md#release-prewarm-inputs)) |
| `obs-gates.tsv` | the observation gate numbers between rewritten code and the host | appended only |
| `aspect-tested.tsv` | the games whose aspect rows were run on a device | after a device run |
| `game-ids-allowlist.tsv` | the game IDs shared code still names (`scripts/check_game_ids.py`) | shrinks only |

## When you touch it

Making a release, adding a game to it, crediting someone, or recording a device result. How a release is numbered, tagged and
published: [RELEASING.md](../peanuts-docs/project/RELEASING.md); what the maintainer runs for it:
[release-and-kits.md](../peanuts-docs/development/release-and-kits.md).

## Rules

- **A hand edit of `release-titles.txt`, `games.tsv` or `games.json` gets a pull request sent back**: `pr_ready.py` reports it as
  a maintainer-owned file. After a change to `games.tsv` or a profile, run `python3 scripts/games_catalog.py`, which writes
  `games.json` and the Supported games page ([STYLE.md, Generated pages](../peanuts-docs/STYLE.md#generated-pages)).
- **Gate numbers are only appended, never renumbered or reused**: a pack keeps the numbers it was rewritten with
  ([ARCHITECTURE.md, Rules](../peanuts-docs/project/ARCHITECTURE.md#rules), P4; `tests/test_obs_gates.py`).
- **`game-ids-allowlist.tsv` only shrinks**: a row is a game that a profile key should describe instead. A row a pull request
  changes counts as the game's own only when it names only that pull request's games.
- `app/gradle.properties` `nxGames` follows `release-titles.txt` (`packer/tests/test_android_games.py` keeps the two the same).

## Tests

`python3 -m unittest tests/test_obs_gates.py tests/test_game_ids.py tests/test_credits.py tests/test_catalog_version.py`.
