# packer/formats

The shader split's archive readers: one module `ssr_<name>.py` per container a game's shaders can hide in (Unreal paks and IoStore,
CPK, Frostbite, RPF, ZIP, BND and the others). `packer/shader_split.py` tries them in the order `packer/shader_readers.py` lists, on
every file of the game, before it reads a file whole.

| Files | What they are |
|---|---|
| `ssr_<name>.py` | one reader each: the magics or names it claims (`MAGICS`, `JOB`, `takes`) and its `scan` |
| `ssr_vc2k_main.py` | a reader of the game's main code (`MAIN` in `shader_readers.py`) rather than of a file |

What a reader module holds, and the order rules, are written at the top of `packer/shader_readers.py`.

## When you touch it

A game whose shaders sit in an archive no reader opens yet: add `ssr_<name>.py` here and its line in `ORDER` (or `MAIN`) of
`shader_readers.py`. No edit of `shader_split.py` is needed. A reader that misreads one format: change that reader only.
The steps of a new game: [NEW-GAME.md](../../peanuts-docs/development/NEW-GAME.md).

## Rules

- **No two readers claim the same magic or tag**: `tests/test_shader_readers.py` checks it, and tries each reader's claim on a
  sample of its own.
- **A reader imports nothing of `shader_split.py`**: it gets the split's helpers as `ss`, the first argument of each call.
- **Not a shader chain file**, so no library's version depends on it. But the split's scan digest follows the imports, so a change
  to any reader makes a phone's next build of every game scan its files again (`packer/shader_split.py` `digest_sources`).
- **The phone runs these too**: `app/build.gradle` packs `packer/formats/*.py` into the app's `tools.zip`.
- **No title ID in a reader.** A reader describes a format; what one game needs goes in its profile
  ([ARCHITECTURE.md, Rules](../../peanuts-docs/project/ARCHITECTURE.md#rules)).
- Do not move the readers back beside `shader_split.py`: the split warns about a reader there.

## Tests

```sh
python3 -m unittest tests/test_shader_readers.py
DM_GAME=<title ID> python3 -m unittest discover -s packer/tests -p 'test_split*.py'
```
