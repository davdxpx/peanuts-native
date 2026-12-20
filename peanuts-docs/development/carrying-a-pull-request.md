# Carrying a pull request over the repository move

The repository moved to a new layout: `android/` became `app/`, `dm/` became `engine/`, `games/`, `packer/` and `third_party/`, and the
folder `peanuts/` is gone. A branch made before the move is carried over by a tool, `scripts/repo_move.py`, which gives every file its new
place and every changed line its new paths and names.

You need git 2.45 or newer (`git --version`), Python 3.9 or newer, and no uncommitted changes (`git status`). Below, `origin` is your fork,
`upstream` is igawa6/peanuts-native and `my-branch` is your pull request's branch.

Do not merge the new `dev` into your branch, and do not press "Update branch" on the pull request: your new files would stay at their old
places.

## The usual case

```
git remote add upstream https://github.com/igawa6/peanuts-native.git   # once; skip it if `git remote` already lists upstream
git fetch upstream
git switch --detach upstream/dev                 # the tool is in the new dev; your branch does not have it
python3 scripts/repo_move.py rebase my-branch    # makes my-branch-moved on the new dev and checks it out; my-branch is not touched
```

Read what it prints. Lines that start with `warning:` or `note:` name places to check by hand. The `git range-diff ...` line it prints
shows, commit by commit, what changed: it should be paths and names only. Then:

```
git push --force-with-lease origin my-branch-moved:my-branch
git branch -f my-branch my-branch-moved          # your local branch, to go on working under its name
git switch my-branch
git branch -D my-branch-moved
```

## When it stops

**"does not rebase cleanly onto dfa15b406144"**: your branch conflicts with `dev` as it was before the move. Settle that first, in the old
layout, then run the tool again from the new `dev`:

```
git rebase dfa15b406144 my-branch                # resolve each conflict, git add <file>, git rebase --continue
git switch --detach upstream/dev
python3 scripts/repo_move.py rebase my-branch
```

**Your branch has merge commits**: do not rebase it. When the tool stops and prints "The short way, as one commit", take it:

```
git switch -c my-branch-flat dfa15b406144
git merge --squash my-branch
git commit
git switch --detach upstream/dev
python3 scripts/repo_move.py rebase my-branch-flat
git push --force-with-lease origin my-branch-flat-moved:my-branch      # to your pull request's branch, not to my-branch-flat
git branch -f my-branch my-branch-flat-moved
git switch my-branch
git branch -D my-branch-flat-moved my-branch-flat
```

When it says instead that such a branch conflicts with `dev`: `git switch my-branch`, `git merge dfa15b406144`, settle the conflict, commit,
and run the tool again from the new `dev` (`git switch --detach upstream/dev` first).

**"A commit needs a hand"**: that is a real conflict with the new `dev`. Resolve it, `git add <file>`, `git cherry-pick --continue`, then
push as above.

## Other setups

- You cloned igawa6/peanuts-native itself and push to your fork through another remote: say `origin/dev` wherever this page says
  `upstream/dev`, give it as a second argument (`python3 scripts/repo_move.py rebase my-branch origin/dev`), and push to your fork's remote.
- git older than 2.45 (Ubuntu 24.04 has 2.43; Debian 12 and Apple's git have 2.39): install a current git first. Ubuntu:
  `sudo add-apt-repository ppa:git-core/ppa && sudo apt update && sudo apt install git`. macOS: `brew install git`. Windows: the current
  Git for Windows.
- Windows: `python` or `py -3` in place of `python3`.
- To start over: `git switch --detach upstream/dev`, then `git branch -D my-branch-moved`, then run the tool again. The tool never changes
  `my-branch`.

## After carrying

- A file the move has no place for (a new folder under `peanuts/`, for example) stays where your branch put it, and the tool says so. Say
  in the pull request where it should go.
- Dev tools moved from `packer/` to `tools/` after the layout move, and the tool does not know that move. A branch that edits one of
  them gets a conflict that names the file: make your change in the file under `tools/` and remove the one under `packer/`.
- The shader container readers `packer/ssr_<name>.py` moved to `packer/formats/` after the layout move too. A branch that edits one
  gets a conflict that names it: make your change in the file under `packer/formats/` and remove the one under `packer/`. A new reader
  added at the old place still works, and the split prints a line saying to move it.
- Engine C code was renamed after the layout move, away from the old Metal names: `nvn_mtl.h` is now `nvn_gpu.h` and the `mtl_*` functions are `gpb_*` (#3446). A branch
  that still uses the old names fails to compile or link. Run `python3 scripts/nvn_rename.py --check` in your branch to list the files it
  would change, then `python3 scripts/nvn_rename.py` to rewrite them, and commit the result.
