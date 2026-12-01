#!/usr/bin/env python3
"""Build kits and mod kits for developers (peanuts/docs/BUILD-KITS.md, "Making and checking kits"): make each game's kit, prove it right, compare two releases and try kits
on a phone. Python 3 and its standard library only; every command exits non-zero on any problem.

  kits.py build [--only <title ID>...] [--version V]
      ./gradlew nxKits for the release's games (android/app/gradle.properties' nxGames, as the release APK) or these, with the fake pack engine (no stage).
  kits.py verify [<dir>] [--complete] [--only <title ID>...] [--twice [--version V]] [--allow-dev-seeds]
      each kit, the manifest and the game index in <dir> (default android/app/build/nxkits) against the tree and build.gradle's own rules; --twice runs
      nxKits twice first and wants the same bytes both times.
  kits.py equivalence [--only <title ID>...]
      from the tree alone: a remote tools.zip with each game's kit placed over it (Kits.place) holds what a bundled tools.zip holds of the game.
  kits.py diff <old manifest> <new manifest> [--kits <dir>...]
      each game unchanged, play only, build, new or gone; with the kits at hand, the files that changed.
  kits.py install --serial <serial> [--only <title ID>...] [<dir>]
      the kits and the manifest into the test app's cache over adb (dev.nxnative.android.test.peanuts only), for a test without GitHub.
  kits.py seed [<dir>] [--version V] [--date YYYY-MM-DD]
      peanuts/kits/history.tsv's first rows, rev 1 for every release game, before anything is published.
  kits.py history <version> --manifest <m> [--dir <d>] [--previous <d>...] [--only <title ID>...] [--need] [--first-publish] [--dry-run] [--date D]
  kits.py merge <published manifest or index, or -> <new manifest or index> --only <title ID>...
      both for release-kits.sh: the history rows of the changed kits, and a fix's manifest and game index.
  kits.py mods build [<dir>] [--only <title ID>...] [--list-only]
      the mod kits (BUILD-KITS.md, "Mod kits"): each port's kit, modkit-<title ID>-<port>-<first 12 hex digits of its SHA-256>.zip, made from
      dm/games/<title ID>/mod_ports/<port>.tsv and its versions and notes in peanuts/kits/mods/, and their list, modkits.tsv, into <dir> (default
      android/app/build/nxmodkits). The APK build runs it (build.gradle nxModKitsAssets); --list-only: the list alone, what a remote APK carries.
  kits.py mods verify [<dir>]
      each mod kit and the list in <dir> are what this tree makes, a kit holds one recipe and no code, the recipe writes nowhere but into romfs/, its version needs
      at least the port level its rows ask for (dev.peanuts.mods.ModPort), and the notes are words for players.
  kits.py mods merge <published list, or -> <new list>
      for release-kits.sh: the published list with this tree's versions. A published version whose recipe changed is refused: a change is a new version.
  kits.py mods install --serial <serial> [<dir>]
      the list and the mod kits into the test app's cache over adb, for a test without GitHub.
  kits.py keygen <private key file>
      a new signing key: the private half to that file, outside the repository (whoever publishes the kits keeps it), the public half to
      peanuts/kits/signing-key.pub, which every remote APK carries.
  kits.py sign <private key file> <file>...
      <file>.sig for each (release-kits.sh: the manifest, the index, the history), checked with peanuts/kits/signing-key.pub. Both need openssl.

Developed by @davdxpx.
"""
import argparse
import datetime
import hashlib
import io
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
DIR = 'android/app/build/nxkits'
GENERATED = 'android/app/build/generated/nxgenericprofile/assets/profiles'   # nxGenericProfiles' play files, what the APK carries
BAKED = 'android/app/build/generated/nxkits/assets/kits/manifest.tsv'   # the manifest a remote APK carries
BAKED_INDEX = 'android/app/build/generated/nxkits/assets/kits/index.tsv'   # and its game index
HISTORY = 'peanuts/kits/history.tsv'
NOTES = 'peanuts/kits/notes'
HISTORY_HEAD = '# build kit history\tformat 1'
MANIFEST_COLUMNS = '# title ID\trev\tfile\tsize\tsha256\tbuild\tplay'
SIGNING_KEY = 'peanuts/kits/signing-key.pub'   # the releases' public key a remote APK carries (build.gradle NX_KITS_KEY, Kits.signed)
MAX_KIT = 64 << 20   # Kits.MAX_KIT: the app takes no manifest with a larger kit, so one would stop every game's kits
TEST_APP = 'dev.nxnative.android.test.peanuts'   # never the Peanuts Native release (dev.nxnative.android.peanuts): players' data
KIT_TIME = (1980, 2, 1, 0, 0, 0)   # nxKits' fixed entry time, new GregorianCalendar(1980, 1, 1) (months count from 0)
KIT_COMMENT = b'Developed by @davdxpx'   # every kit's zip comment, as nxKits writes it
PLAY = ('profile.bin', 'seed', 'programs')
KINDS = ('first', 'build', 'play')
SHADER_TABLES = ('shader_map.tsv', 'shader_pairs.tsv', 'pso_pairs.tsv')
ID = re.compile('[0-9A-F]{16}')
MOD_DIR = 'android/app/build/nxmodkits'
MOD_NOTES = 'peanuts/kits/mods'
MOD_LIST = 'modkits.tsv'
MOD_HEAD = '# mod kits\tformat 1'
MOD_NOTES_HEAD = '# mod kit notes\tformat 1'
MOD_PORT_JAVA = 'android/app/src/main/java/dev/peanuts/mods/ModPort.java'
MOD_KINDS = ('about', 'new', 'fixed', 'not')   # ModKits.Note: what the mod is here, what is new, what is fixed, what is not in it
MOD_MAX_KIT = 1 << 20   # ModKits.MAX_KIT
MOD_PORT = re.compile('[a-z0-9-]{1,32}')
MOD_VERSION = re.compile(r'(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})')
# Gradle's default excludes (Ant's DirectoryScanner list): a Zip task such as nxPackTools leaves these out, nxKits' own walk of a folder does not
DEFAULT_EXCLUDES = ('**/*~', '**/#*#', '**/.#*', '**/%*%', '**/._*', '**/CVS', '**/CVS/**', '**/.cvsignore', '**/SCCS', '**/SCCS/**', '**/vssver.scc',
                    '**/.svn', '**/.svn/**', '**/.DS_Store', '**/.git', '**/.git/**', '**/.gitattributes', '**/.gitignore', '**/.gitmodules',
                    '**/.hg', '**/.hg/**', '**/.hgignore', '**/.hgsub', '**/.hgsubstate', '**/.hgtags', '**/.bzr', '**/.bzr/**', '**/.bzrignore')


class Problem(Exception):
    pass


def sha(b):
    return hashlib.sha256(b).hexdigest()


def ant(pattern):
    """An Ant (Gradle) path pattern as a regular expression: ** any number of folders, none too; * and ? within one name"""
    rx = re.escape(pattern).replace(r'\*\*/', '(?:.*/)?').replace(r'/\*\*', '(?:/.*)?').replace(r'\*', '[^/]*').replace(r'\?', '[^/]')
    return re.compile(rx + r'\Z')


def block(text, start):
    """The text of a Groovy block from its start to its closing brace"""
    i = text.index(start)
    depth = 0
    for k in range(text.index('{', i), len(text)):
        depth += {'{': 1, '}': -1}.get(text[k], 0)
        if depth == 0:
            return text[i:k + 1]
    raise ValueError(start + ' is not closed')


def rules(repo):
    """build.gradle's two rules for a game's folder, read from build.gradle itself so neither has a copy here to keep in step: what nxPackTools (tools.zip)
    leaves out, with Gradle's default excludes, and what nxKits skips"""
    g = (repo / 'android/app/build.gradle').read_text(encoding='utf-8')
    try:
        tools, kits = block(g, "tasks.register('nxPackTools', Zip)"), block(g, "tasks.register('nxKits')")
    except ValueError as e:
        raise Problem(f'android/app/build.gradle: {e}')
    for want in ('''nxGames.each { include nxKits == 'remote' ? "dm/games/$it/game.tsv" : "dm/games/$it/**" }''', "include 'dm/games/*/patches.py'", "exclude 'dm/games/*/mod_ports/**'"):
        if want not in tools:
            raise Problem(f"build.gradle's nxPackTools no longer has {want}: kits.py's tools_files models a game's includes after it")
    excludes = [p for line in tools.splitlines() if line.strip().startswith('exclude ') for p in re.findall(r"'([^']+)'", line.split('//')[0])]
    m = re.search(r"def skip = \{ String rel -> rel\.startsWith\('mod_ports/'\) \|\| rel in \[([^\]]*)\] \|\| rel\.split\('/'\)\.any \{ it in \[([^\]]*)\] \}", kits)
    if not excludes or not m:
        raise Problem("build.gradle: nxPackTools' excludes or nxKits' skip rule are not where kits.py reads them")
    if "|| rel.endsWith('.py') }" not in kits:
        raise Problem("build.gradle: nxKits no longer leaves code (.py) out of a kit: kit_files models that it does")
    names = lambda s: set(re.findall(r"'([^']+)'", s))
    return {'exclude': [ant(p) for p in excludes + list(DEFAULT_EXCLUDES)], 'skip_top': names(m[1]), 'skip_part': names(m[2])}


def walk(repo, g):
    d = repo / 'dm/games' / g
    return {f.relative_to(d).as_posix(): f for f in sorted(d.rglob('*')) if f.is_file()}


def tools_files(repo, g, mode, r, files=None):
    """What tools.zip takes of dm/games/<g>/ (nxPackTools), by its path in the zip: every file in a bundled APK, game.tsv in a remote one, patches.py in both, a mod port in none
    (it comes as a mod kit, mod_make)"""
    out = {}
    for sub, f in (files if files is not None else walk(repo, g)).items():
        path = f'dm/games/{g}/{sub}'
        if (mode == 'bundled' or sub in ('game.tsv', 'patches.py')) and not any(x.match(path) for x in r['exclude']):
            out[path] = f
    return out


def kit_files(repo, g, r, files=None):
    """What nxKits puts of dm/games/<g>/ into the game's kit: no code (patches.py comes with the APK's tools.zip)"""
    return {f'dm/games/{g}/{sub}': f for sub, f in (files if files is not None else walk(repo, g)).items()
            if sub not in r['skip_top'] and not set(sub.split('/')) & r['skip_part'] and not sub.endswith('.py') and not sub.startswith('mod_ports/')}


def compare(a, b, an, bn):
    """What differs between two {path: SHA-256} trees"""
    return ([f'{p}: only in {an}' for p in sorted(set(a) - set(b))] + [f'{p}: only in {bn}' for p in sorted(set(b) - set(a))]
            + [f'{p}: not the same bytes in {an} and {bn}' for p in sorted(set(a) & set(b)) if a[p] != b[p]])


def release_games(repo):
    """The release APK's games: android/app/gradle.properties' nxGames (peanuts/release-titles.txt; test_android_games.py keeps the two the same)"""
    for line in (repo / 'android/app/gradle.properties').read_text(encoding='utf-8').splitlines():
        if line.startswith('nxGames='):
            return [g.strip() for g in line[len('nxGames='):].split(',') if g.strip()]
    raise Problem('android/app/gradle.properties has no nxGames row')


def prewarm(repo):
    """The release seeds' SHA-256 by title ID (peanuts/prewarm-sha256.tsv)"""
    p = repo / 'peanuts/prewarm-sha256.tsv'
    return dict(line.split('\t')[:2] for line in p.read_text(encoding='utf-8').splitlines() if line.strip()) if p.is_file() else {}


def game_name(repo, g):
    p = repo / 'dm/games' / g / 'game.tsv'
    rows = [line.split('\t') for line in p.read_text(encoding='utf-8').splitlines()] if p.is_file() else []
    return next((c[1] for c in rows if c[0] == 'name' and len(c) > 1), '')


def version_of(repo):
    return (repo / 'peanuts/VERSION').read_text(encoding='utf-8').strip()


# ----- the manifest and the kit

def read_manifest(path):
    """A manifest's head {app, commit, line} and its rows by title ID, as nxKits writes it and Kits.parse reads it; Problem when it is not well formed"""
    path = Path(path)
    text = path.read_text(encoding='utf-8')
    lines = text.split('\n')
    m = re.fullmatch(r'# build kits\tformat 1\tapp (\S+)\tcommit (\S+)', lines[0])
    if not m or not text.endswith('\n'):
        raise Problem(f'{path}: not a format 1 manifest ("# build kits<TAB>format 1<TAB>app V<TAB>commit C", one row a line)')
    rows = {}
    for n, line in enumerate(lines[1:-1], 2):
        if line.startswith('#'):
            continue
        c = line.split('\t')
        if (len(c) != 7 or not ID.fullmatch(c[0]) or not re.fullmatch(r'[1-9][0-9]{0,5}', c[1]) or not re.fullmatch(r'kit-[0-9A-F]{16}-[0-9a-f]{12}\.zip', c[2])
                or not re.fullmatch(r'[1-9][0-9]{0,9}', c[3]) or not all(re.fullmatch('[0-9a-f]{64}', x) for x in c[4:])):
            raise Problem(f'{path}:{n}: not a manifest row (title ID, rev, file, size, SHA-256, build digest, play digest)')
        if c[0] in rows:
            raise Problem(f'{path}:{n}: {c[0]} has a row already')
        rows[c[0]] = dict(id=c[0], rev=int(c[1]), file=c[2], size=int(c[3]), sha256=c[4], build=c[5], play=c[6])
    return dict(app=m[1], commit=m[2], line=lines[0]), rows


def manifest_text(line, rows):
    return '\n'.join([line, MANIFEST_COLUMNS] + ['\t'.join(str(r[k]) for k in ('id', 'rev', 'file', 'size', 'sha256', 'build', 'play')) for r in rows.values()]) + '\n'


def one_manifest(d):
    ms = sorted(p for p in Path(d).glob('kits-*.tsv') if not p.name.startswith(('kits-index-', 'kits-history')))
    if len(ms) != 1:
        raise Problem(f'{d}: {len(ms)} manifests (kits-<version>.tsv), one expected: run kits.py build')
    return ms[0]


def read_index(path):
    """The game index (kits-index-<version>.tsv): its app version, its first line and each game's row by title ID, a row being the game's NX_PROFILES line
    as Profile.parse reads it (title ID first, at least 5 columns). Problem when it is not well formed"""
    path = Path(path)
    text = path.read_text(encoding='utf-8')
    lines = text.split('\n')
    m = re.fullmatch(r'# build kit index\tformat 1\tapp (\S+)', lines[0])
    if not m or not text.endswith('\n'):
        raise Problem(f'{path}: not a format 1 game index ("# build kit index<TAB>format 1<TAB>app V", one row a line)')
    rows = {}
    for n, line in enumerate(lines[1:-1], 2):
        c = line.split('\t')
        if not ID.fullmatch(c[0]) or len(c) < 5:
            raise Problem(f'{path}:{n}: not a game\'s row (title ID first, at least 5 columns)')
        if c[0] in rows:
            raise Problem(f'{path}:{n}: {c[0]} has a row already')
        rows[c[0]] = line
    return m[1], lines[0], rows


def read_kit(path):
    """A kit's zip entries (ZipInfo, in order) and its files {name: bytes}"""
    try:
        with zipfile.ZipFile(path) as z:
            infos = z.infolist()
            return infos, {i.filename: z.read(i) for i in infos}
    except (zipfile.BadZipFile, OSError, EOFError) as e:
        raise Problem(f'{Path(path).name}: not a zip ({e})')


def kit_tsv(g, files):
    """kit.tsv as nxKits writes it for these files (every entry but kit.tsv), with the build digest (dm/games/) and the play digest (profiles/)"""
    names = sorted(files)
    hashes = {n: sha(files[n]) for n in names}
    digest = lambda part: sha(''.join(f'{n}\t{hashes[n]}\n' for n in names if n.startswith(part)).encode('utf-8'))
    build, play = digest('dm/games/'), digest('profiles/')
    profile = files.get(f'profiles/{g}.profile.bin')
    head = ['format\t1', f'title_id\t{g}', f'profile_schema\t{profile[:8].hex() if profile else ""}', f'build\t{build}', f'play\t{play}']
    return '\n'.join(head + [f'file\t{n}\t{hashes[n]}' for n in names]) + '\n', build, play


def kit_listing(path, g):
    """A kit's kit.tsv file rows {path: SHA-256} and its game.tsv"""
    _, files = read_kit(path)
    rows = [line.split('\t') for line in files.get('kit.tsv', b'').decode('utf-8').splitlines()]
    return {c[1]: c[2] for c in rows if c[0] == 'file' and len(c) == 3}, files.get(f'dm/games/{g}/game.tsv', b'')


# ----- verify

def check_kit(repo, d, row, r, seeds, generated, allow_dev_seeds):
    """What is wrong with one manifest row and its kit"""
    g, p = row['id'], Path(d) / row['file']
    if not p.is_file():
        return [f'{g}: the manifest names {row["file"]}, which is not there']
    out = []
    data = p.read_bytes()
    h = sha(data)
    if len(data) != row['size']:
        out.append(f'{g}: {p.name} has {len(data)} bytes, the manifest says {row["size"]}')
    if h != row['sha256']:
        out.append(f'{g}: {p.name} has SHA-256 {h}, the manifest says {row["sha256"]}')
    if len(data) > MAX_KIT:
        out.append(f'{g}: {p.name} has {len(data)} bytes, more than the app takes ({MAX_KIT >> 20} MB)')
    if p.name != f'kit-{g}-{h[:12]}.zip':
        out.append(f'{g}: {p.name} is not named kit-{g}-<first 12 of its SHA-256>.zip (kit-{g}-{h[:12]}.zip)')
    try:
        infos, files = read_kit(p)
    except Problem as e:
        return out + [f'{g}: {e}']
    names = [i.filename for i in infos]
    if len(set(names)) != len(names):
        out.append(f'{g}: {p.name} holds an entry twice')
    if names[:1] != ['kit.tsv']:
        out.append(f'{g}: kit.tsv is not its first entry')
    if any(i.is_dir() for i in infos) or any(i.date_time != KIT_TIME for i in infos):
        out.append(f'{g}: entries that nxKits does not write (a folder entry, or not the fixed time {KIT_TIME})')
    with zipfile.ZipFile(p) as z:
        if z.comment != KIT_COMMENT:
            out.append(f'{g}: its zip comment is {z.comment!r}, nxKits writes {KIT_COMMENT!r}')
    tsv = files.pop('kit.tsv', None)
    if tsv is None:
        return out + [f'{g}: no kit.tsv']
    lines = [line.split('\t') for line in tsv.decode('utf-8', 'replace').splitlines()]
    head = {c[0]: c[1] for c in lines if c[0] != 'file' and len(c) == 2}
    listed = {c[1]: c[2] for c in lines if c[0] == 'file' and len(c) == 3}
    if head.get('format') != '1':
        out.append(f'{g}: kit.tsv is not format 1')
    if head.get('title_id') != g:
        out.append(f'{g}: kit.tsv is of {head.get("title_id")!r}')
    for n in sorted(set(files) | set(listed)):
        if n not in listed:
            out.append(f'{g}: {n} is in the zip, not in kit.tsv')
        elif n not in files:
            out.append(f'{g}: kit.tsv lists {n}, the zip lacks it')
        elif sha(files[n]) != listed[n]:
            out.append(f'{g}: {n} does not have the SHA-256 kit.tsv gives it')
    want, build, play = kit_tsv(g, files)
    if tsv.decode('utf-8', 'replace') != want:
        out.append(f'{g}: kit.tsv is not what nxKits writes for these files')
    if build != row['build'] or play != row['play']:
        out.append(f'{g}: the manifest\'s build or play digest is not the kit\'s (build {build}, play {play})')
    prefix, play_names = f'dm/games/{g}/', {f'profiles/{g}.{x}' for x in PLAY}
    out += [f'{g}: {n} is neither in the game\'s folder nor one of its play files' for n in sorted(files) if not n.startswith(prefix) and n not in play_names]
    out += [f'{g}: {n} is code, which only the APK brings' for n in sorted(files) if n.endswith('.py')]
    # the game's folder: exactly what a bundled tools.zip takes of it from this tree, but its code
    bundled = {path: sha(f.read_bytes()) for path, f in tools_files(repo, g, 'bundled', r).items() if not path.endswith('.py')}
    out += [f'{g}: {x}' for x in compare(bundled, {n: sha(b) for n, b in files.items() if n.startswith(prefix)}, 'the tree (tools.zip)', 'the kit')]
    # the play files: profile.bin and seed always, programs with a vk_programs.bin
    for x in ('profile.bin', 'seed'):
        if f'profiles/{g}.{x}' not in files:
            out.append(f'{g}: no profiles/{g}.{x}')
    programs = repo / 'dm/games' / g / 'vk_programs.bin'
    if (f'profiles/{g}.programs' in files) != programs.is_file() or programs.is_file() and files[f'profiles/{g}.programs'] != programs.read_bytes():
        out.append(f'{g}: profiles/{g}.programs is not dm/games/{g}/vk_programs.bin')
    seed = files.get(f'profiles/{g}.seed')
    if g in seeds and seed is not None and sha(seed) != seeds[g] and not allow_dev_seeds:
        out.append(f'{g}: its seed is not the release\'s (peanuts/prewarm-sha256.tsv): build with PN_PREWARM_SEEDS=<the release seeds> (CONTRIBUTING.md)')
    if generated and (generated / f'{g}.profile.bin').is_file():
        for x in PLAY:
            f = generated / f'{g}.{x}'
            if (f'profiles/{g}.{x}' in files) != f.is_file() or f.is_file() and files[f'profiles/{g}.{x}'] != f.read_bytes():
                out.append(f'{g}: profiles/{g}.{x} is not the one the APK carries ({GENERATED})')
    return out


def verify(repo, d, complete=False, only=(), allow_dev_seeds=False):
    """Every problem of the kits and the manifest in d, [] when they are right"""
    d = Path(d)
    m = one_manifest(d)
    head, rows = read_manifest(m)
    out = [] if m.name == f'kits-{head["app"]}.tsv' else [f'{m.name} is a manifest of {head["app"]}']
    r, seeds = rules(repo), prewarm(repo)
    default = d.resolve() == (repo / DIR).resolve()
    for row in rows.values():
        out += check_kit(repo, d, row, r, seeds, repo / GENERATED if default else None, allow_dev_seeds)
    last = newest(read_history(repo))
    for g, row in rows.items():
        prev = last.get(g)
        rev = 1 if prev is None else prev[0] if prev[1] == row['sha256'] else prev[0] + 1
        if row['rev'] != rev:
            out.append(f'{g}: rev {row["rev"]}, the history makes it rev {rev}: run kits.py build again (nxKits reads {HISTORY})')
    named = {row['file'] for row in rows.values()}
    out += [f'{z.name}: a kit no manifest row names' for z in sorted(d.glob('kit-*.zip')) if z.name not in named]
    if complete:
        release = release_games(repo)
        out += [f'{g}: a release game without a kit' for g in release if g not in rows]
        out += [f'{g}: a kit of a game the release does not have' for g in rows if g not in release]
    out += [f'{g}: no kit' for g in only if g not in rows]
    index = d / f'kits-index-{head["app"]}.tsv'
    if not index.is_file():
        out.append(f'no {index.name}, the game index nxKits writes')
    else:
        try:
            app, _, games = read_index(index)
            out += [f'{index.name} is of {app}'] if app != head['app'] else []
            out += [f'{g}: no row in {index.name}' for g in rows if g not in games]
            out += [f'{g}: a row in {index.name}, no kit' for g in games if g not in rows]
        except Problem as e:
            out.append(str(e))
    for baked, made in ((repo / BAKED, m), (repo / BAKED_INDEX, index)):
        if default and baked.is_file() and made.is_file() and baked.read_bytes() != made.read_bytes():
            out.append(f'{baked.relative_to(repo).as_posix()} (what a remote APK carries) is not {made.name}')
    return out


def build(repo, games, version, rerun=False):
    """./gradlew nxKits for these games with the fake pack engine (no stage needed): build/nxkits"""
    app = repo / 'android/app'
    gradlew = app / ('gradlew.bat' if os.name == 'nt' else 'gradlew')
    cmd = [str(gradlew), 'nxKits', '-PnxApp=peanuts', '-PnxPackEngine=fake', f'-PnxVersion={version}', '-PnxGames=' + ','.join(games)]
    seeds = [g for g in games if g in prewarm(repo)]
    if seeds and not os.environ.get('PN_PREWARM_SEEDS'):
        print(f'kits.py: PN_PREWARM_SEEDS is not set: {len(seeds)} games get a generated seed, not the release\'s, and verify refuses them '
              '(--allow-dev-seeds for a test on a phone)', file=sys.stderr)
    print('+ ' + ' '.join(cmd[1:] + (['--rerun-tasks'] if rerun else [])), flush=True)
    if subprocess.run(cmd + (['--rerun-tasks'] if rerun else []), cwd=app).returncode:
        raise Problem('nxKits failed')


def twice(repo, games, version):
    """nxKits twice, every task rerun: the same tree must make the same bytes"""
    d = repo / DIR
    build(repo, games, version, rerun=True)
    with tempfile.TemporaryDirectory() as t:
        first = Path(t) / 'first'
        shutil.copytree(d, first)
        build(repo, games, version, rerun=True)
        a = {p.name: p.read_bytes() for p in first.iterdir()}
        b = {p.name: p.read_bytes() for p in d.iterdir()}
    return [f'{n}: not the same on the second run' for n in sorted(set(a) | set(b)) if a.get(n) != b.get(n)]


# ----- equivalence

def equivalence(repo, games):
    """For each game, a remote tools.zip's files of it with its kit placed over them exactly as Kits.place does (the kit's dm/games/<id>/ in place of the
    folder, whose .py files stay) against a bundled tools.zip's: every difference, [] when remote equals bundled. Both sides from the tree with
    build.gradle's rules"""
    r, out = rules(repo), []
    for g in games:
        files = walk(repo, g)
        if 'game.tsv' not in files:
            out.append(f'{g}: no dm/games/{g}/game.tsv')
            continue
        hashes = {f'dm/games/{g}/{sub}': sha(f.read_bytes()) for sub, f in files.items()}
        prefix = f'dm/games/{g}/'
        bundled = {p: hashes[p] for p in tools_files(repo, g, 'bundled', r, files)}
        placed = {p: hashes[p] for p in tools_files(repo, g, 'remote', r, files) if not p.startswith(prefix) or p.endswith('.py')}   # place keeps only the code
        placed.update({p: hashes[p] for p in kit_files(repo, g, r, files) if p.startswith(prefix)})
        out += [f'{g}: {x}' for x in compare(bundled, placed, 'a bundled tools.zip', 'a remote one with the kit placed')]
    return out


# ----- diff

def classify(a, b):
    return 'new' if a is None else 'gone' if b is None else 'unchanged' if a['sha256'] == b['sha256'] else 'play only' if a['build'] == b['build'] else 'build'


def diff(repo, old, new, kit_dirs=()):
    """Lines: each game of either manifest and how it changed; with kits at hand the files that changed"""
    (_, ro), (_, rn) = read_manifest(old), read_manifest(new)
    find = lambda name: next((Path(k) / name for k in kit_dirs if (Path(k) / name).is_file()), None)
    out, count = [], {}
    for g in list(ro) + [g for g in rn if g not in ro]:
        a, b = ro.get(g), rn.get(g)
        kind = classify(a, b)
        count[kind] = count.get(kind, 0) + 1
        rev = f'rev {a["rev"]} to {b["rev"]}' if a and b and a['rev'] != b['rev'] else f'rev {(b or a)["rev"]}'
        out.append(f'{g}  {kind:<9}  {rev:<12}  {game_name(repo, g)}'.rstrip())
        if kit_dirs and kind in ('build', 'play only'):
            pa, pb = find(a['file']), find(b['file'])
            if not pa or not pb:
                out.append(f'    ({", ".join(x["file"] for x, p in ((a, pa), (b, pb)) if not p)} not at hand)')
                continue
            la, lb = kit_listing(pa, g)[0], kit_listing(pb, g)[0]
            for p in sorted(set(la) | set(lb)):
                if la.get(p) != lb.get(p):
                    out.append(f'    {"added" if p not in la else "removed" if p not in lb else "changed":<8} {p}')
    out.append(', '.join(f'{count[k]} {k}' for k in ('unchanged', 'play only', 'build', 'new', 'gone') if k in count))
    return out


# ----- history

def player_text(s):
    """What is wrong with a text as player words (UI-RULES: calm sentences, no separator glyphs, no dashes), or ''"""
    if not s or '\t' in s or '\n' in s:
        return 'empty, or holds a tab or a line break'
    if re.search('[·•–—]| - ', s):
        return 'a separator glyph or a dash'
    if '!' in s or not s.endswith('.'):
        return 'not sentences ending in a full stop'
    return ''


def player_line(s):
    """The same for a history line, which is one sentence"""
    return player_text(s) or ('not one sentence ending in a full stop' if re.search(r'[.?]\s', s) else '')


def read_history(repo):
    """peanuts/kits/history.tsv's rows: title ID, rev, date, app version, kit SHA-256, kind, line"""
    p = repo / HISTORY
    if not p.is_file():
        return []
    lines = p.read_text(encoding='utf-8').split('\n')
    if lines[0] != HISTORY_HEAD:
        raise Problem(f'{HISTORY}: the first line is not "# build kit history<TAB>format 1"')
    rows = []
    for n, line in enumerate(lines[1:], 2):
        if not line:
            continue
        c = line.split('\t')
        if (len(c) != 7 or not ID.fullmatch(c[0]) or not re.fullmatch('[1-9][0-9]*', c[1]) or not re.fullmatch(r'\d{4}-\d{2}-\d{2}', c[2]) or not c[3]
                or not re.fullmatch('[0-9a-f]{64}', c[4]) or c[5] not in KINDS or player_line(c[6])):
            raise Problem(f'{HISTORY}:{n}: not a history row (title ID, rev, YYYY-MM-DD, app version, SHA-256, first|build|play, one sentence)')
        rows.append(c)
    return rows


def check_history(rows):
    """What breaks the history's rules: per game rev 1 is "first", each next rev is one more, a rev's rows (a change and its note) name one kit"""
    out, last = [], {}
    for c in rows:
        g, rev, prev = c[0], int(c[1]), last.get(c[0])
        if prev is None and (rev != 1 or c[5] != 'first'):
            out.append(f'{g}: its first row is rev {rev} {c[5]}, not rev 1 first')
        elif prev and rev == prev[0] and (c[4], c[5]) != prev[1:]:
            out.append(f'{g}: two rows of rev {rev} with another kit or kind')
        elif prev and rev not in (prev[0], prev[0] + 1):
            out.append(f'{g}: rev {rev} after rev {prev[0]}')
        elif prev and rev == prev[0] + 1 and c[5] == 'first':
            out.append(f'{g}: rev {rev} is not its first kit')
        last[g] = (rev, c[4], c[5])
    return out


def newest(rows):
    """Each game's newest rev and kit: {title ID: (rev, SHA-256)}"""
    out = {}
    for c in rows:
        if c[0] not in out or int(c[1]) >= out[c[0]][0]:
            out[c[0]] = (int(c[1]), c[4])
    return out


def builds(game_tsv):
    """game.tsv's build rows as {version tag: the version players read}"""
    out = {}
    for line in game_tsv.decode('utf-8', 'replace').splitlines():
        c = line.split('\t')
        if c[0] == 'build' and len(c) > 1:
            out[c[1]] = c[2] if len(c) > 2 and re.fullmatch(r'\d+(\.\d+)+', c[2]) else c[1]
    return out


def change(old, new, old_game=b'', new_game=b''):
    """The kind and the player line of a kit's change. old and new: kit.tsv's file rows {path: SHA-256}, old None for a game's first kit.
    A version gained comes first: its shader list changes with it, and players look for their version"""
    if old is None:
        return 'first', 'First build kit.'
    changed = {p for p in set(old) | set(new) if old.get(p) != new.get(p)}
    kind = 'build' if any(p.startswith('dm/games/') for p in changed) else 'play'
    top = {p.split('/')[3] for p in changed if p.startswith('dm/games/') and p.count('/') == 3}
    was = builds(old_game)
    gained = [v for k, v in builds(new_game).items() if k not in was]
    if gained:
        return kind, f'Builds version{"s" if len(gained) > 1 else ""} {" and ".join(gained)} now.'
    if top & set(SHADER_TABLES):
        return kind, 'New shader list.'
    if kind == 'play':
        return kind, 'Changes to how the game runs.'
    return kind, 'Updated build files.'


def note(repo, g):
    """The game's own line for its next change (peanuts/kits/notes/<title ID>.txt), '' without one"""
    p = repo / NOTES / f'{g}.txt'
    try:
        text = ' '.join(p.read_text(encoding='utf-8').split()) if p.is_file() else ''
    except UnicodeDecodeError:
        raise Problem(f'{NOTES}/{g}.txt is not UTF-8')
    if text and player_line(text):
        raise Problem(f'{NOTES}/{g}.txt: {player_line(text)}')
    return text


def write_history(repo, rows):
    p = repo / HISTORY
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text('\n'.join([HISTORY_HEAD] + ['\t'.join(c) for c in rows]) + '\n', encoding='utf-8', newline='\n')


def history(repo, version, manifest, d, previous=(), only=(), need=False, first_publish=False, dry=False, date=None):
    """The history rows of the manifest's changed kits (only these games with only). need: the previous kits to compare with that are not at hand, one name a
    line. Otherwise the rows are added to peanuts/kits/history.tsv and the notes used are emptied (dry: printed only). Returns the printed lines"""
    head, rows = read_manifest(manifest)
    if head['app'] != version:
        raise Problem(f'{manifest} is a manifest of {head["app"]}, not {version}')
    hist = read_history(repo)
    if bad := check_history(hist):
        raise Problem(f'{HISTORY}: ' + '; '.join(bad))
    for g in only:
        if g not in rows:
            raise Problem(f'{g}: not in {manifest}')
    last, dirs = newest(hist), [Path(d)] + [Path(x) for x in previous]
    find = lambda name: next((x / name for x in dirs if (x / name).is_file()), None)
    date = date or datetime.date.today().isoformat()
    needed, added, used = [], [], []
    for g in (only or list(rows)):
        row, prev = rows[g], last.get(g)
        if prev and prev[1] == row['sha256']:
            if row['rev'] != prev[0]:
                raise Problem(f'{g}: the manifest gives its kit rev {row["rev"]}, the history rev {prev[0]}: run kits.py build again (nxKits reads the history)')
            continue
        if first_publish and prev:
            raise Problem(f'{g}: nothing is published yet, and its kit is not the one {HISTORY} was seeded with: run kits.py seed --version {version} first')
        rev = prev[0] + 1 if prev else 1
        if row['rev'] != rev:
            raise Problem(f'{g}: the manifest gives its kit rev {row["rev"]}, the history needs rev {rev}: run kits.py build again (nxKits reads the history)')
        old_name = f'kit-{g}-{prev[1][:12]}.zip' if prev else None
        if need:
            if old_name and not find(old_name):
                needed.append(old_name)
            continue
        old = old_game = None
        if prev:
            p = find(old_name)
            if not p:
                raise Problem(f'{g}: its previous kit {old_name} is not at hand (release-kits.sh downloads it from the release)')
            if sha(p.read_bytes()) != prev[1]:
                raise Problem(f'{g}: {old_name} is not the kit the history names (SHA-256 {prev[1]})')
            old, old_game = kit_listing(p, g)
        p = find(row['file'])
        if not p:
            raise Problem(f'{g}: {row["file"]} is not in {d}')
        new, new_game = kit_listing(p, g)
        kind, line = change(old, new, old_game or b'', new_game)
        added.append([g, str(rev), date, version, row['sha256'], kind, line])
        if own := note(repo, g):
            added.append([g, str(rev), date, version, row['sha256'], kind, own])
            used.append(g)
    if need:
        return needed
    if not dry and added:
        write_history(repo, hist + added)
        for g in used:
            (repo / NOTES / f'{g}.txt').write_text('', encoding='utf-8')
    unused = sorted(p.stem for p in (repo / NOTES).glob('*.txt') if p.stem not in used and p.read_text(encoding='utf-8').strip()) if (repo / NOTES).is_dir() else []
    return (['\t'.join(c) for c in added] + [f'({len(added)} history rows {"would be " if dry else ""}added to {HISTORY})']
            + [f'(note of {g} kept: its kit did not change)' for g in unused])


def seed(repo, d, version, date=None):
    """peanuts/kits/history.tsv's first rows from the manifest in d: rev 1, "first", for every release game. Refused once the history has a change: it is
    for before the first publish (release-kits.sh refuses to publish a kit that differs from its seeded row then)"""
    _, rows = read_manifest(one_manifest(d))
    hist = read_history(repo)
    if any(c[1] != '1' or c[5] != 'first' for c in hist):
        raise Problem(f'{HISTORY} has changes after the first kits: seeding would drop them')
    release = release_games(repo)
    if missing := [g for g in release if g not in rows]:
        raise Problem(f'{len(missing)} release games have no kit in {d}: {" ".join(missing)}')
    date = date or datetime.date.today().isoformat()
    write_history(repo, [[g, '1', date, version, rows[g]['sha256'], 'first', 'First build kit.'] for g in release])
    return len(release)


# ----- signing

def openssl(*args):
    try:
        r = subprocess.run(['openssl', *[str(a) for a in args]], capture_output=True, text=True)
    except FileNotFoundError:
        raise Problem('signing needs openssl, which is not installed')
    if r.returncode:
        raise Problem(f'openssl {args[0]}: {r.stderr.strip()}')


def keygen(repo, private):
    """A new signing key (ECDSA P-256): the private half to private, never inside the repository, the public half to peanuts/kits/signing-key.pub"""
    private = Path(private).resolve()
    if private.exists():
        raise Problem(f'{private} exists: a key is never overwritten')
    if Path(repo).resolve() in private.parents:
        raise Problem('the private key must not be inside the repository: whoever publishes the kits keeps it')
    (Path(repo) / SIGNING_KEY).parent.mkdir(parents=True, exist_ok=True)
    openssl('ecparam', '-name', 'prime256v1', '-genkey', '-noout', '-out', private)
    openssl('ec', '-in', private, '-pubout', '-out', Path(repo) / SIGNING_KEY)
    return Path(repo) / SIGNING_KEY


def sign(repo, private, files):
    """<file>.sig for each file (ECDSA P-256 over SHA-256, as Kits.signed checks it), each checked with peanuts/kits/signing-key.pub: a private key that
    is not its pair is refused, since no app would take the files"""
    pub = Path(repo) / SIGNING_KEY
    if not pub.is_file():
        raise Problem(f'no {SIGNING_KEY}: the public key a remote APK carries (kits.py keygen)')
    for f in files:
        openssl('dgst', '-sha256', '-sign', private, '-out', f'{f}.sig', f)
        try:
            openssl('dgst', '-sha256', '-verify', pub, '-signature', f'{f}.sig', f)
        except Problem:
            Path(f'{f}.sig').unlink(missing_ok=True)
            raise Problem(f'{f}: the signature does not check with {SIGNING_KEY}, so the private key is not its pair and no app would take the file')
    return len(files)


def merge(published, new, only):
    """A fix of these games: the published manifest's rows with theirs from the new one, under the new head. Likewise a game index; published None for an
    index when none is published: then only these games' rows (the app keeps its own row of every other game)"""
    if Path(new).read_text(encoding='utf-8').startswith('# build kit index\t'):
        an, line, rn = read_index(new)
        ap, _, rp = read_index(published) if published else (an, line, {})
        if ap != an:
            raise Problem(f'{published} is of {ap}, {new} of {an}')
        for g in only:
            if g not in rn:
                raise Problem(f'{g}: not in {new}')
            rp[g] = rn[g]
        return '\n'.join([line] + list(rp.values())) + '\n'
    if not published:
        raise Problem('a fix\'s manifest needs the published one')
    (hp, rp), (hn, rn) = read_manifest(published), read_manifest(new)
    if hp['app'] != hn['app']:
        raise Problem(f'{published} is of {hp["app"]}, {new} of {hn["app"]}')
    for g in only:
        if g not in rn:
            raise Problem(f'{g}: not in {new}')
        rp[g] = rn[g]
    return manifest_text(hn['line'], rp)


# ----- install

def adb(serial, *args):
    r = subprocess.run(['adb', '-s', serial, *args], capture_output=True, text=True)
    if r.returncode:
        raise Problem(f'adb {" ".join(args)}: {(r.stderr or r.stdout).strip()}')
    return r.stdout


def install(repo, d, serial, only=()):
    """The kits (only these games' with only) and the whole manifest into the test app's cache, files/peanuts/kits/<sha256>.zip and manifest.tsv, as
    Kits.fetch leaves them: the app builds with them and fetches nothing it has. The test app's version must be the manifest's (Kits.manifest)"""
    m = one_manifest(d)
    head, rows = read_manifest(m)
    for g in only:
        if g not in rows:
            raise Problem(f'{g}: no kit in {d}')
    v = re.search(r'versionName=(\S+)', adb(serial, 'shell', 'dumpsys', 'package', TEST_APP))
    if not v:
        raise Problem(f'{TEST_APP} is not installed on {serial}')
    if v[1] != head['app']:
        raise Problem(f'the test app is {v[1]}, the kits are for {head["app"]}: the app takes a manifest of its own version only (kits.py build --version {v[1]})')
    adb(serial, 'shell', 'run-as', TEST_APP, 'mkdir', '-p', 'files/peanuts/kits')

    def put(src, name, want):
        tmp = f'/data/local/tmp/pn-{name}'
        adb(serial, 'push', str(src), tmp)
        try:
            adb(serial, 'shell', 'run-as', TEST_APP, 'cp', tmp, f'files/peanuts/kits/{name}')
        finally:
            adb(serial, 'shell', 'rm', '-f', tmp)
        got = adb(serial, 'shell', 'run-as', TEST_APP, 'sha256sum', f'files/peanuts/kits/{name}').split()[:1]
        if got != [want]:
            raise Problem(f'files/peanuts/kits/{name} on {serial} is not the file sent')
    games = list(only) or list(rows)
    for g in games:
        put(Path(d) / rows[g]['file'], rows[g]['sha256'] + '.zip', rows[g]['sha256'])
    put(m, 'manifest.tsv', sha(m.read_bytes()))
    return f'{len(games)} kits and {m.name} in {TEST_APP} on {serial}'


# ----- mod kits (BUILD-KITS.md, "Mod kits"): the tree

def mod_key(version):
    return tuple(int(x) for x in version.split('.'))


def mod_recipes(repo, only=()):
    """Every port of the tree: (title ID, port, its recipe's path)"""
    return [(p.parts[-3], p.stem, p) for p in sorted((Path(repo) / 'dm/games').glob('*/mod_ports/*.tsv')) if not only or p.parts[-3] in only]


def mod_rows(text):
    """A recipe's rows as ModPort.parse reads them: '#' starts a comment, tab-separated"""
    out = []
    for line in text.split('\n'):
        line = line.split('#', 1)[0].replace('\r', '')
        if line.strip():
            out.append([c.strip() for c in line.split('\t')])
    return out


def mod_levels(repo):
    """ModPort.ROWS: the row kinds each port level brought, the first level's first"""
    m = re.search(r'ROWS = \{([^}]*)\};', (Path(repo) / MOD_PORT_JAVA).read_text(encoding='utf-8'))
    if not m:
        raise Problem(f'{MOD_PORT_JAVA}: no ROWS = {{...}}: the row kinds of each port level')
    return [set(x.split()) for x in re.findall(r'"([^"]*)"', m[1])]


def mod_level_of(repo, text):
    """The lowest port level whose app can run the recipe's rows"""
    need = 1
    kinds = mod_levels(repo)
    for c in mod_rows(text):
        at = next((n for n, k in enumerate(kinds, 1) if c[0] in k), None)
        if at is None:
            raise Problem(f'no port level has the row kind {c[0]} ({MOD_PORT_JAVA} ROWS)')
        need = max(need, at)
    return need


def mod_unsafe(path):
    """Why a path is none a port may write (ModPort.data), or '': a port brings files of the game's RomFS, never code"""
    if not path.startswith('romfs/') or '\\' in path or any(x in ('', '.', '..') for x in path.rstrip('/').split('/')):
        return 'outside romfs/'
    low = path.lower()
    if low.startswith('romfs/skyline/') or re.search(r'\.(nro|nso|npdm|nsp|so|py|ips|elf|dll)$', low):
        return 'code'
    return ''


def mod_notes(repo, title, port):
    """A port's versions, newest first: {version, date, needs, notes: [(kind, text)]}"""
    p = Path(repo) / MOD_NOTES / f'{title}-{port}.tsv'
    if not p.is_file():
        raise Problem(f'{MOD_NOTES}/{p.name}: every port needs its versions and their notes')
    lines = p.read_text(encoding='utf-8').split('\n')
    if lines[0] != MOD_NOTES_HEAD:
        raise Problem(f'{p.name}: the first line is not "{MOD_NOTES_HEAD}"')
    out = []
    for n, line in enumerate(lines[1:], 2):
        if not line or line.startswith('#'):
            continue
        c = line.split('\t')
        if c[0] == 'version' and len(c) == 4 and MOD_VERSION.fullmatch(c[1]) and re.fullmatch(r'\d{4}-\d{2}-\d{2}', c[2]) and re.fullmatch(r'[1-9]\d?', c[3]):
            if out and mod_key(c[1]) >= mod_key(out[-1]['version']):
                raise Problem(f'{p.name}:{n}: {c[1]} is not older than {out[-1]["version"]} above it (newest first)')
            out.append(dict(version=c[1], date=c[2], needs=int(c[3]), notes=[]))
        elif c[0] in MOD_KINDS and len(c) == 2 and out:
            why = player_text(c[1])
            if why:
                raise Problem(f'{p.name}:{n}: {why}')
            out[-1]['notes'].append((c[0], c[1]))
        else:
            raise Problem(f'{p.name}:{n}: not a row ("version <1.0.0> <YYYY-MM-DD> <port level>", or {", ".join(MOD_KINDS)} and a text)')
    if not out or any(not v['notes'] for v in out):
        raise Problem(f'{p.name}: no version, or one without a note')
    return out


# ----- mod kits: a kit and the list

def mod_entry(title, port):
    return f'dm/games/{title}/mod_ports/{port}.tsv'


def mod_kit_tsv(title, port, version, needs, recipe):
    return (f'format\t1\nkind\tmod\ntitle_id\t{title}\nport\t{port}\nversion\t{version}\nneeds\t{needs}\nfile\t{mod_entry(title, port)}\t{sha(recipe)}\n').encode()


def mod_zip(title, port, version, needs, recipe):
    """A kit's bytes: kit.tsv and the recipe, stored, with fixed times, so the same recipe makes the same bytes on every computer"""
    b = io.BytesIO()
    with zipfile.ZipFile(b, 'w', zipfile.ZIP_STORED) as z:
        z.comment = KIT_COMMENT
        for name, data in (('kit.tsv', mod_kit_tsv(title, port, version, needs, recipe)), (mod_entry(title, port), recipe)):
            i = zipfile.ZipInfo(name, KIT_TIME)
            i.create_system = 3
            i.external_attr = 0o644 << 16
            z.writestr(i, data)
    return b.getvalue()


def mod_list_text(kits, mods, notes):
    """The list: each port's kits, newest first; its mod's name and how the app knows it (so a mod is known before its kit is here); the notes"""
    out = [MOD_HEAD]
    for r in sorted(kits, key=lambda r: (r['title'], r['port'], [-x for x in mod_key(r['version'])])):
        out.append('\t'.join(['kit', r['title'], r['port'], r['version'], r['date'], str(r['needs']), r['file'], str(r['size']), r['sha256']]))
    out += ['\t'.join(r) for r in mods]
    out += ['\t'.join(['note', *n] if len(n) > 1 else n) for n in notes]
    return '\n'.join(out) + '\n'


def mod_read_list(path):
    """A list's kit rows, its mod and match rows and its note rows, as ModKits.parse reads it; Problem when it is not well formed"""
    path = Path(path)
    lines = path.read_text(encoding='utf-8').split('\n')
    if lines[0] != MOD_HEAD or lines[-1]:
        raise Problem(f'{path}: not a format 1 mod kit list')
    kits, mods, notes, later = [], [], [], []
    for n, line in enumerate(lines[1:-1], 2):
        c = line.split('\t')
        ok = len(c) > 3 and ID.fullmatch(c[1]) and MOD_PORT.fullmatch(c[2])
        if ok and c[0] == 'kit' and len(c) == 9 and MOD_VERSION.fullmatch(c[3]) and re.fullmatch(r'\d{4}-\d{2}-\d{2}', c[4]) and re.fullmatch(r'[1-9]\d?', c[5]) \
                and re.fullmatch('[0-9a-f]{64}', c[8]) and c[6] == f'modkit-{c[1]}-{c[2]}-{c[8][:12]}.zip' and re.fullmatch(r'[1-9]\d{0,6}', c[7]) and int(c[7]) <= MOD_MAX_KIT:
            if any((r['title'], r['port'], r['version']) == (c[1], c[2], c[3]) for r in kits):
                raise Problem(f'{path}:{n}: {c[2]} {c[3]} has a row already')
            kits.append(dict(title=c[1], port=c[2], version=c[3], date=c[4], needs=int(c[5]), file=c[6], size=int(c[7]), sha256=c[8]))
        elif ok and c[0] in ('mod', 'match') and len(c) == 4 and c[3]:
            mods.append(tuple(c))
        elif ok and c[0] == 'note' and len(c) >= 6 and MOD_VERSION.fullmatch(c[3]) and re.fullmatch('[a-z]{1,16}', c[4]) and c[5]:
            notes.append(tuple(c[1:]))   # a later kind or column is kept as it is
        elif ok and re.fullmatch('[a-z]{1,16}', c[0]) and c[0] not in ('kit', 'mod', 'match', 'note'):
            later.append(line)   # a later kind of row, kept as it is
        else:
            raise Problem(f'{path}:{n}: not a kit, mod, match or note row')
    return kits, mods, notes + [(x,) for x in later]


# ----- mod kits: the commands

def mod_make(repo, only=()):
    """The tree's kits by file name, and its list"""
    out, kits, mods, notes = {}, [], [], []
    for title, port, p in mod_recipes(repo, only):
        if not ID.fullmatch(title) or not MOD_PORT.fullmatch(port):
            raise Problem(f'{p}: not dm/games/<title ID>/mod_ports/<port>.tsv with a port of a-z, 0-9 and -')
        recipe = p.read_bytes().replace(b'\r\n', b'\n')
        text = recipe.decode('utf-8')
        v, *older = mod_notes(repo, title, port)
        need = mod_level_of(repo, text)
        if v['needs'] < need:
            raise Problem(f'{MOD_NOTES}/{title}-{port}.tsv: {v["version"]} says port level {v["needs"]}, the recipe\'s rows need {need}')
        for c in mod_rows(text):
            for to in {'move': c[2:3], 'gamefile': c[2:3], 'text': c[1:2], 'texture': c[1:2]}.get(c[0], []):
                if mod_unsafe(to):
                    raise Problem(f'{p}: {to}: {mod_unsafe(to)}: a port writes into romfs/ only and never code')
        data = mod_zip(title, port, v['version'], v['needs'], recipe)
        if len(data) > MOD_MAX_KIT:
            raise Problem(f'{p}: the kit is larger than the app takes')
        name = f'modkit-{title}-{port}-{sha(data)[:12]}.zip'
        kits.append(dict(title=title, port=port, version=v['version'], date=v['date'], needs=v['needs'], file=name, size=len(data), sha256=sha(data)))
        out[name] = data
        mods += [({'name': 'mod'}.get(c[0], c[0]), title, port, c[1]) for c in sorted((c for c in mod_rows(text) if c[0] in ('name', 'match')), key=lambda c: c[0] != 'name')]
        notes += [(title, port, x['version'], k, s) for x in (v, *older) for k, s in x['notes']]
    return out, mod_list_text(kits, mods, notes)


def mod_build(repo, d, only=(), list_only=False):
    """The kits and the list into d; list_only: the list alone, what a remote APK carries (it gets a kit when a mod is added)"""
    out, text = mod_make(repo, only)
    d = Path(d)
    d.mkdir(parents=True, exist_ok=True)
    for f in d.glob('modkit-*.zip'):
        f.unlink()
    for name, data in {} if list_only else out.items():
        (d / name).write_bytes(data)
    (d / MOD_LIST).write_bytes(text.encode())
    return out


def mod_verify(repo, d):
    """What is wrong with the kits and the list in d"""
    out, text = mod_make(repo)
    d, problems = Path(d), []
    mod_read_list(d / MOD_LIST)
    if (d / MOD_LIST).read_bytes() != text.encode():
        problems.append(f'{MOD_LIST} is not what this tree makes')
    for name, data in out.items():
        f = d / name
        if not f.is_file():
            problems.append(f'{name}: missing')
        elif f.read_bytes() != data:
            problems.append(f'{name}: not the bytes this tree makes')
    return problems + [f'{f.name}: no row names it' for f in sorted(d.glob('modkit-*.zip')) if f.name not in out]


def mod_merge(published, new):
    """The published list with the new one's versions, mods and notes. A published version whose recipe changed is refused: a change is a new version. A port is
    published from 1.0.0 on: an earlier version (what a branch carries until its 1.0.0 is ready) stays out, and a port that has no other with it"""
    kits, mods, notes = mod_read_list(new)
    kits = [r for r in kits if mod_key(r['version']) >= (1, 0, 0)]
    ports = {(r['title'], r['port']) for r in kits}
    mods, notes = [r for r in mods if r[1:3] in ports], [n for n in notes if n[:2] in ports and mod_key(n[2]) >= (1, 0, 0)]
    if not published:
        return mod_list_text(kits, mods, notes)
    old, old_mods, old_notes = mod_read_list(published)
    have = {(r['title'], r['port'], r['version']): r for r in kits}
    for r in old:
        k = (r['title'], r['port'], r['version'])
        if k in have and have[k]['sha256'] != r['sha256']:
            raise Problem(f'{r["port"]} {r["version"]} is published and its recipe changed: a change is a new version ({MOD_NOTES}/{r["title"]}-{r["port"]}.tsv)')
        if k not in have:
            kits.append(r)
    mods += [r for r in old_mods if not any(x[1:3] == r[1:3] for x in mods)]
    notes += [n for n in old_notes if len(n) == 1 or not any(x[:3] == n[:3] for x in notes)]
    return mod_list_text(kits, mods, notes)


def mod_install(d, serial):
    """The list and the kits of d into the test app's cache, as ModKits leaves them"""
    d = Path(d)
    kits = mod_read_list(d / MOD_LIST)[0]
    adb(serial, 'shell', 'run-as', TEST_APP, 'mkdir', '-p', 'files/peanuts/kits/mods')
    for src, name in [(d / r['file'], 'mods/' + r['sha256'] + '.zip') for r in kits if (d / r['file']).is_file()] + [(d / MOD_LIST, MOD_LIST)]:
        tmp = '/data/local/tmp/pn-' + name.replace('/', '-')
        adb(serial, 'push', str(src), tmp)
        try:
            adb(serial, 'shell', 'run-as', TEST_APP, 'cp', tmp, f'files/peanuts/kits/{name}')
        finally:
            adb(serial, 'shell', 'rm', '-f', tmp)
    return f'{len(kits)} mod kits and {MOD_LIST} in {TEST_APP} on {serial}'


def mods(repo, a):
    """kits.py mods <command>"""
    d = Path(getattr(a, 'dir', None) or repo / MOD_DIR)
    if a.mods == 'build':
        print(f'mod kits: {len(mod_build(repo, d, a.only, a.list_only))} in {d}')
    elif a.mods == 'verify':
        problems = mod_verify(repo, d)
        for x in problems:
            print(x, file=sys.stderr)
        if problems:
            raise Problem(f'{len(problems)} problems in {d}')
        print(f'verify: {len(list(d.glob("modkit-*.zip")))} mod kits and {MOD_LIST} are right')
    elif a.mods == 'merge':
        sys.stdout.write(mod_merge(None if a.published == '-' else a.published, a.new))
    else:
        print(mod_install(d, a.serial))


# ----- the command line

def main(argv=None):
    ap = argparse.ArgumentParser(prog='kits.py', description=__doc__.split('\n\n')[0], epilog='Developed by @davdxpx.')
    sub = ap.add_subparsers(dest='cmd', required=True)
    only = dict(action='append', default=[], metavar='TITLE_ID')
    p = sub.add_parser('build'); p.add_argument('--only', **only); p.add_argument('--version')
    p = sub.add_parser('verify'); p.add_argument('dir', nargs='?'); p.add_argument('--complete', action='store_true'); p.add_argument('--only', **only)
    p.add_argument('--twice', action='store_true'); p.add_argument('--version'); p.add_argument('--allow-dev-seeds', action='store_true')
    p = sub.add_parser('equivalence'); p.add_argument('--only', **only)
    p = sub.add_parser('diff'); p.add_argument('old'); p.add_argument('new'); p.add_argument('--kits', action='append', default=[])
    p = sub.add_parser('install'); p.add_argument('dir', nargs='?'); p.add_argument('--serial', required=True); p.add_argument('--only', **only)
    p = sub.add_parser('seed'); p.add_argument('dir', nargs='?'); p.add_argument('--version'); p.add_argument('--date')
    p = sub.add_parser('history'); p.add_argument('version'); p.add_argument('--manifest', required=True); p.add_argument('--dir', default=None)
    p.add_argument('--previous', action='append', default=[]); p.add_argument('--only', **only); p.add_argument('--need', action='store_true')
    p.add_argument('--first-publish', action='store_true'); p.add_argument('--dry-run', action='store_true'); p.add_argument('--date')
    p = sub.add_parser('merge'); p.add_argument('published'); p.add_argument('new'); p.add_argument('--only', action='append', required=True)
    m = sub.add_parser('mods').add_subparsers(dest='mods', required=True)
    p = m.add_parser('build'); p.add_argument('dir', nargs='?'); p.add_argument('--only', **only); p.add_argument('--list-only', action='store_true')
    p = m.add_parser('verify'); p.add_argument('dir', nargs='?')
    p = m.add_parser('merge'); p.add_argument('published'); p.add_argument('new')
    p = m.add_parser('install'); p.add_argument('dir', nargs='?'); p.add_argument('--serial', required=True)
    p = sub.add_parser('keygen'); p.add_argument('private')
    p = sub.add_parser('sign'); p.add_argument('private'); p.add_argument('files', nargs='+')
    a = ap.parse_args(argv)
    sys.stdout.reconfigure(newline='\n', encoding='utf-8')   # release-kits.sh reads the output (a manifest, kit names): no CR LF on Windows
    repo = REPO
    for g in getattr(a, 'only', None) or []:
        if not ID.fullmatch(g):
            ap.error(f'not a title ID: {g}')
    d = Path(getattr(a, 'dir', None) or repo / DIR)
    try:
        if a.cmd in ('build', 'verify') and a.only and (bad := [g for g in a.only if g not in release_games(repo)]):
            raise Problem(f'not a release game (android/app/gradle.properties nxGames): {" ".join(bad)}')
        if a.cmd == 'build':
            build(repo, a.only or release_games(repo), a.version or version_of(repo))
        elif a.cmd == 'verify':
            problems = twice(repo, a.only or release_games(repo), a.version or version_of(repo)) if a.twice else []
            problems += verify(repo, d, a.complete, a.only, a.allow_dev_seeds)
            for x in problems:
                print(x, file=sys.stderr)
            if problems:
                raise Problem(f'{len(problems)} problems in {d}')
            m = one_manifest(d)
            kits = list(d.glob('kit-*.zip'))
            print(f'verify: {len(kits)} kits ({sum(k.stat().st_size for k in kits) / 1048576:.1f} MB) and {m.name} are right' + (', and the same on a second run' if a.twice else ''))
        elif a.cmd == 'equivalence':
            games = a.only or release_games(repo)
            problems = equivalence(repo, games)
            for x in problems:
                print(x, file=sys.stderr)
            if problems:
                raise Problem(f'{len(problems)} differences')
            print(f'equivalence: for all {len(games)} games a remote tools.zip with the kit placed holds what a bundled one does')
        elif a.cmd == 'diff':
            print('\n'.join(diff(repo, a.old, a.new, a.kits)))
        elif a.cmd == 'install':
            print(install(repo, d, a.serial, a.only))
        elif a.cmd == 'seed':
            n = seed(repo, d, a.version or version_of(repo), a.date)
            print(f'{HISTORY}: rev 1 for {n} games')
        elif a.cmd == 'history':
            print('\n'.join(history(repo, a.version, a.manifest, a.dir or repo / DIR, a.previous, a.only, a.need, a.first_publish, a.dry_run, a.date)))
        elif a.cmd == 'merge':
            sys.stdout.write(merge(None if a.published == '-' else a.published, a.new, a.only))
        elif a.cmd == 'mods':
            mods(repo, a)
        elif a.cmd == 'keygen':
            print(f'kits.py: the public key is in {keygen(repo, a.private)}: commit it. Keep {a.private} with whoever publishes the kits, never in git.')
        elif a.cmd == 'sign':
            print(f'signed {sign(repo, a.private, a.files)} files')
    except Problem as e:
        print(f'kits.py: {e}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
