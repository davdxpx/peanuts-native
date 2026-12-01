#!/bin/sh
# Publishes the mod kits of this tree (peanuts/docs/BUILD-KITS.md, "Mod kits") to the "kits" pre-release of the app's own repository, where the app takes a newer
# version of a mod's conversion from. They belong to no app version, so a fix of a conversion is this script alone, from a tree that has it committed:
#
#   PN_KITS_KEY=<private key file> peanuts/scripts/release-modkits.sh [--dry-run]
#
# In this order, and nothing is uploaded before every check passed:
# - modkits.py build and verify: each port's newest version, with its notes (peanuts/kits/mods/), its level and no code;
# - the recipes and their notes are committed: a published kit must come back from the tree byte for byte;
# - the published list: its versions stay. A published version whose recipe changed is refused, a change is a new version (modkits.py merge);
# - the list is signed with PN_KITS_KEY (kits.py sign, checked with the key the app carries).
# Then it makes the "kits" release when it is not there, uploads the kits that are not there yet (a kit's name carries its SHA-256) and the list over the old one.
# Nothing is ever deleted: a player can go back to every version.
#
# --dry-run checks everything and downloads what it compares with, but uploads nothing: each such step is printed.
# PN_KITS_REPO=<owner/name> publishes to another repository, for a test.
#
# Developed by @davdxpx.

set -eu
cd "$(git rev-parse --show-toplevel)"
usage='usage: release-modkits.sh [--dry-run]'
dry=''
while [ $# -gt 0 ]; do
    case $1 in
        --dry-run) dry=1; shift ;;
        *) echo "$usage" >&2; exit 2 ;;
    esac
done
key=${PN_KITS_KEY:-}
[ -n "$key" ] || [ -n "$dry" ] || { echo "PN_KITS_KEY=<the releases' private key file> is not set: the app takes no list unsigned" >&2; exit 1; }
repo=${PN_KITS_REPO:-igawa6/peanuts-native}
dir=android/app/build/nxmodkits
run() { if [ -n "$dry" ]; then echo "would run: $*"; else "$@"; fi; }

dirty=$(git status --porcelain --ignored --untracked-files=all -- 'dm/games/*/mod_ports' peanuts/kits/mods)
if [ -n "$dirty" ]; then
    echo "the recipes or their notes are not as committed, so the kits could not be made again from the tree:" >&2
    echo "$dirty" | sed 's/^/  /' >&2
    exit 1
fi
python3 peanuts/scripts/modkits.py build "$dir"
python3 peanuts/scripts/modkits.py verify "$dir"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
release=''
if gh release view kits --repo "$repo" >/dev/null 2>&1; then
    release=1
    gh release view kits --repo "$repo" --json assets --jq '.assets[].name' > "$tmp/there"
else
    : > "$tmp/there"
fi
published=-
if grep -qx modkits.tsv "$tmp/there"; then
    mkdir "$tmp/online"
    gh release download kits --repo "$repo" --pattern modkits.tsv --dir "$tmp/online" >/dev/null
    published=$tmp/online/modkits.tsv
fi
python3 peanuts/scripts/modkits.py merge "$published" "$dir/modkits.tsv" > "$tmp/modkits.tsv"
if [ "$published" != - ] && cmp -s "$published" "$tmp/modkits.tsv"; then echo "mod kits on $repo: nothing new"; exit 0; fi

if [ -n "$key" ]; then python3 peanuts/scripts/kits.py sign "$key" "$tmp/modkits.tsv"; else echo "would sign with PN_KITS_KEY: modkits.tsv"; fi

[ -n "$release" ] || run gh release create kits --repo "$repo" --prerelease --title "Build kits" \
    --notes "Each game's build kit for the app's builds, the mod kits, and their lists. The app downloads them itself; nothing to do here. Developed by @davdxpx."
new=0
for f in $(awk -F'\t' '$1 == "kit" { print $7 }' "$dir/modkits.tsv"); do
    if grep -qx "$f" "$tmp/there"; then continue; fi
    run gh release upload kits "$dir/$f" --repo "$repo"
    new=$((new + 1))
done
run gh release upload kits "$tmp/modkits.tsv" "$tmp/modkits.tsv.sig" --repo "$repo" --clobber
echo "mod kits on $repo: $new uploaded, and the list${dry:+ (dry run: nothing changed)}"
