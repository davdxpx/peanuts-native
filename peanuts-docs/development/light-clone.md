# A light clone

The three generated tables of each game, `shader_map.tsv`, `shader_pairs.tsv` and `pso_manifest.tsv`, are no longer in the working tree
once they have landed ([tables.md](tables.md)): `kits/tables/<title ID>.tsv` names them, and their bytes stay in the history. So a plain
clone is already the light one. Its working folder is 156 MB without `.git`.

## Cloning

```sh
git clone --depth 1 --branch dev https://github.com/igawa6/peanuts-native.git peanuts-native
```

A clone of one commit is 220 MB on disk, 64 MB of it in `.git`. A full clone (without `--depth 1`) adds the history, about 230 MB of
`.git`, and needs no network for the tables afterwards. Measured with git 2.56 on a local copy of the tree, 2026-12-18.

That clone is enough for work on the app, the engine, the tools and the docs, and for a new game's profile: the split writes its tables
into `games/<title ID>/`, and they are committed with the profile as before.

## The tables, when a command needs them

```sh
python3 scripts/tables.py get
```

It puts every table the manifests name into the store, `.git/peanuts-tables/` (644 MB). A full clone takes them from its own objects. A
shallow or partial clone fetches the 576 distinct blobs by id in one go: 106 MB from GitHub, in 24 seconds on the line it was measured on.
Build kits, the APK, the packer tools that read a game's tables and the tests that read them need them; without them each stops, or a test
is skipped, with a line that names this command.

## A clone made before the tables left the tree

`git pull` takes the tables out of the working folder like any other deleted file. Its own objects still hold them, so
`python3 scripts/tables.py get` needs no network. A sparse checkout set up with the earlier recipe of this page (`!shader_map.tsv` and
the others) can be turned off with `git sparse-checkout disable`: the patterns are no longer needed.
