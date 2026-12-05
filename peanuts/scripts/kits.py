#!/usr/bin/env python3
"""Build kits and mod kits for developers (peanuts/docs/BUILD-KITS.md, "Making and checking kits"): make each game's kit, prove it right, compare two releases and try kits
on a phone. Python 3 and its standard library only; every command exits non-zero on any problem.

  kits.py build [--only <title ID>...] [--version V]
      ./gradlew nxKits for the release's games (android/app/gradle.properties' nxGames, as the release APK) or these, with the fake pack engine (no stage).
  kits.py verify [<dir>] [--complete] [--only <title ID>...] [--twice [--version V]] [--allow-dev-seeds]
      each kit, the manifest and the game index in <dir> (default android/app/build/nxkits) against the tree and build.gradle's own rules, and each kit's
      baseline within the release's gate epochs (docs/env_switches.tsv); --twice runs nxKits twice first and wants the same bytes both times.
  kits.py equivalence [--only <title ID>...]
      from the tree alone: a remote tools.zip with each game's kit placed over it (Kits.place) holds what a bundled tools.zip holds of the game.
  kits.py diff <old manifest> <new manifest> [--kits <dir>...]
      each game unchanged, play only, build, new or gone; with the kits at hand, the files that changed.
  kits.py install --serial <serial> [--only <title ID>...] [<dir>]
      the kits and the manifest into the test app's cache over adb (dev.nxnative.android.test.peanuts only), for a test without GitHub.
  kits.py next [--only <title ID>...] [<dir>] [--date YYYY-MM-DD]
      a new version on top of the notes (peanuts/kits/games/<title ID>.tsv) of each release game, or these, that changed since its newest one: a draft with the
      authors and pull requests from the commits, and a changed row when its baseline rose. Put its sentences in better words before you commit it.
  kits.py stamp [<dir>] [--only <title ID>...] [--again]
      the digest of each game's kit into its newest version, so that verify sees a kit that changed without a new version.
  kits.py history [<file>]
      the history the app reads, from the notes; release-kits.sh publishes it and a remote APK carries it.
  kits.py published <new manifest> [<published manifest>...] [--history <published history>]
  kits.py merge <published manifest or index, or -> <new manifest or index> --only <title ID>...
      both for release-kits.sh: that no published version changes, and a fix's manifest and game index.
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
GAME_NOTES = 'peanuts/kits/games'   # each game's versions and what each changed
NOTES_HEAD = '# kit notes\tformat 1'
HISTORY_HEAD = '# build kit history\tformat 1'
MANIFEST_COLUMNS = '# title ID\tversion\tfile\tsize\tsha256\tbuild\tplay'   # and baseline from 0.2.0 on (has_baselines)
SIGNING_KEY = 'peanuts/kits/signing-key.pub'   # the releases' public key a remote APK carries (build.gradle NX_KITS_KEY, Kits.signed)
MAX_KIT = 64 << 20   # Kits.MAX_KIT: the app takes no manifest with a larger kit, so one would stop every game's kits
TEST_APP = 'dev.nxnative.android.test.peanuts'   # never the Peanuts Native release (dev.nxnative.android.peanuts): players' data
KIT_TIME = (1980, 2, 1, 0, 0, 0)   # nxKits' fixed entry time, new GregorianCalendar(1980, 1, 1) (months count from 0)
KIT_COMMENT = b'Developed by @davdxpx'   # every kit's zip comment, as nxKits writes it
PLAY = ('profile.bin', 'seed', 'programs')
KINDS = ('about', 'new', 'game', 'fixed', 'changed', 'shaders', 'not')   # KitNotes: where it comes from, new, a game version, fixed, another default, shaders, no longer (or not) in it
SHADER_TABLES = ('shader_map.tsv', 'shader_pairs.tsv', 'pso_pairs.tsv')
ID = re.compile('[0-9A-F]{16}')
MOD_DIR = 'android/app/build/nxmodkits'
MOD_NOTES = 'peanuts/kits/mods'
MOD_LIST = 'modkits.tsv'
MOD_HEAD = '# mod kits\tformat 1'
MOD_PORT_JAVA = 'android/app/src/main/java/dev/peanuts/mods/ModPort.java'
MOD_MAX_KIT = 1 << 20   # ModKits.MAX_KIT
MOD_PORT = re.compile('[a-z0-9-]{1,32}')
VERSION = re.compile(r'(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})')
AUTHORS = r'([A-Za-z0-9][A-Za-z0-9-]{0,38}(,[A-Za-z0-9][A-Za-z0-9-]{0,38})*)?'   # GitHub logins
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
        if (len(c) not in (7, 8) or not ID.fullmatch(c[0]) or not VERSION.fullmatch(c[1]) or not re.fullmatch(r'kit-[0-9A-F]{16}-[0-9a-f]{12}\.zip', c[2])
                or not re.fullmatch(r'[1-9][0-9]{0,9}', c[3]) or not all(re.fullmatch('[0-9a-f]{64}', x) for x in c[4:7]) or c[7:] and not EPOCH.fullmatch(c[7])):
            raise Problem(f'{path}:{n}: not a manifest row (title ID, version, file, size, SHA-256, build digest, play digest, and from 0.2.0 on the baseline)')
        if c[0] in rows:
            raise Problem(f'{path}:{n}: {c[0]} has a row already')
        rows[c[0]] = dict(id=c[0], version=c[1], file=c[2], size=int(c[3]), sha256=c[4], build=c[5], play=c[6], **({'baseline': int(c[7])} if c[7:] else {}))
    return dict(app=m[1], commit=m[2], line=lines[0]), rows


def manifest_text(line, rows):
    columns = MANIFEST_COLUMNS + ('\tbaseline' if any('baseline' in r for r in rows.values()) else '')
    return '\n'.join([line, columns] + ['\t'.join(str(r[k]) for k in ('id', 'version', 'file', 'size', 'sha256', 'build', 'play', 'baseline') if k in r) for r in rows.values()]) + '\n'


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


def kit_tsv(g, files, hashes=None):
    """kit.tsv as nxKits writes it for these files (every entry but kit.tsv), with the build digest (dm/games/) and the play digest (profiles/). hashes: the files'
    SHA-256s, their own when None (kit_digest)"""
    names = sorted(files)
    hashes = hashes or {n: sha(files[n]) for n in names}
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
    out += stale(repo, d, rows)
    out += check_baselines(repo, d, head['app'], rows)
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
        version = f'{a["version"]} to {b["version"]}' if a and b and a['version'] != b['version'] else (b or a)['version']
        out.append(f'{g}  {kind:<9}  {version:<14}  {game_name(repo, g)}'.rstrip())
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


# ----- notes: a kit's versions (peanuts/kits/games/ and peanuts/kits/mods/, one shape)

def player_text(s):
    """What is wrong with a text as player words (UI-RULES: calm sentences, no separator glyphs, no dashes), or ''"""
    if not s or '\t' in s or '\n' in s:
        return 'empty, or holds a tab or a line break'
    if re.search('[·•–—]| - ', s):
        return 'a separator glyph or a dash'
    if '!' in s or not s.endswith('.'):
        return 'not sentences ending in a full stop'
    return ''


def version_key(version):
    return tuple(int(x) for x in version.split('.'))


def kit_notes(path, mod=False):
    """A kit's versions, newest first: {version, date, needs (a mod kit: its port level) or app and digest (a build kit: its app version, and the digest of its kit
    once it has one), notes: [(kind, text, authors, PRs)]}"""
    p = Path(path)
    lines = p.read_text(encoding='utf-8').split('\n')
    if lines[0] != NOTES_HEAD:
        raise Problem(f'{p.name}: the first line is not "{NOTES_HEAD}"')
    out = []
    for n, line in enumerate(lines[1:], 2):
        if not line or line.startswith('#'):
            continue
        c = line.split('\t')
        if c[0] == 'version' and len(c) > 3 and VERSION.fullmatch(c[1]) and re.fullmatch(r'\d{4}-\d{2}-\d{2}', c[2]) \
                and (len(c) == 4 and re.fullmatch(r'[1-9]\d?', c[3]) if mod else len(c) < 6 and re.fullmatch(r'\d+(\.\d+)+', c[3]) and re.fullmatch('([0-9a-f]{64})?', ''.join(c[4:]))):
            if out and version_key(c[1]) >= version_key(out[-1]['version']):
                raise Problem(f'{p.name}:{n}: {c[1]} is not older than {out[-1]["version"]} above it (newest first)')
            out.append(dict(version=c[1], date=c[2], notes=[], **(dict(needs=int(c[3])) if mod else dict(app=c[3], digest=''.join(c[4:])))))
        elif c[0] in KINDS and 2 <= len(c) <= 4 and out:
            c += [''] * (4 - len(c))
            why = player_text(c[1]) or ('' if re.fullmatch(AUTHORS, c[2]) else 'authors are GitHub logins with commas') or ('' if re.fullmatch(r'([1-9]\d*(,[1-9]\d*)*)?', c[3]) else 'PRs are numbers with commas')
            if why:
                raise Problem(f'{p.name}:{n}: {why}')
            out[-1]['notes'].append(tuple(c))
        else:
            raise Problem(f'{p.name}:{n}: not a row ("version <1.0.0> <YYYY-MM-DD> <{"port level" if mod else "app version> [<digest>]"}>", or {", ".join(KINDS)}, a text, authors and PRs)')
    if not out or any(not v['notes'] for v in out):
        raise Problem(f'{p.name}: no version, or one without a note')
    return out


def check_steps(versions):
    """What breaks the version rule of a build kit's notes (BUILD-KITS.md, "The versions"): the first is 1.0.0; new, game and not raise the middle number, the other
    kinds the last, and the first number only where builds break or a game version goes"""
    out, last = [], None
    for v in reversed(versions):
        k, kinds = version_key(v['version']), {x[0] for x in v['notes']}
        want = (1, 0, 0) if last is None else (last[0], last[1] + 1, 0) if kinds & {'new', 'game', 'not'} else (last[0], last[1], last[2] + 1)
        if k != want and (last is None or k != (last[0] + 1, 0, 0)):
            out.append(f'{v["version"]} should be {".".join(map(str, want))}, or {last[0] + 1}.0.0 for a break' if last else f'the first version is {v["version"]}, not 1.0.0')
        last = k
    return out


def game_notes(repo, g):
    """A game's versions, newest first, [] without any"""
    p = Path(repo) / GAME_NOTES / f'{g}.tsv'
    return kit_notes(p) if p.is_file() else []


def history_text(repo, only=()):
    """The build kits' history as the app reads it (Kits.history): a version row and its note rows for each version of each game"""
    out = [HISTORY_HEAD]
    for p in sorted((Path(repo) / GAME_NOTES).glob('*.tsv')):
        for v in game_notes(repo, p.stem) if not only or p.stem in only else []:
            out.append('\t'.join(['version', p.stem, '-', v['version'], v['date'], v['app']]))
            out += ['\t'.join(['note', p.stem, '-', v['version'], *n]).rstrip('\t') for n in v['notes']]
    return '\n'.join(out) + '\n'


def kit_digest(repo, g, files):
    """What a version of a game's kit stands for: the SHA-256 of kit.tsv, which names every file's SHA-256, with the release's seed where the game has one
    (peanuts/prewarm-sha256.tsv). So it does not depend on a JDK's deflate, and a kit built without the release's seeds has the release kit's digest"""
    hashes, seed = {n: sha(b) for n, b in files.items()}, prewarm(repo).get(g)
    if seed and f'profiles/{g}.seed' in hashes:
        hashes[f'profiles/{g}.seed'] = seed
    return sha(kit_tsv(g, files, hashes)[0].encode('utf-8'))


def stale(repo, d, rows):
    """What is wrong with the kits' versions: not the newest of the game's notes, no notes, or a kit that is not the one its newest version stands for"""
    out = []
    for g, row in rows.items():
        try:
            versions = game_notes(repo, g)
        except Problem as e:
            out.append(str(e))
            continue
        if not versions:
            out.append(f'{g}: no versions ({GAME_NOTES}/{g}.tsv): kits.py next --only {g}')
            continue
        out += [f'{g}: {x}' for x in check_steps(versions)]
        v, p = versions[0], Path(d) / row['file']
        if row['version'] != v['version']:
            out.append(f'{g}: the manifest says {row["version"]}, its notes {v["version"]}: run kits.py build again (nxKits reads {GAME_NOTES})')
        elif p.is_file():
            try:
                files = {n: b for n, b in read_kit(p)[1].items() if n != 'kit.tsv'}
            except Problem:
                continue   # no kit at all: check_kit says so
            if not v['digest']:
                out.append(f'{g}: {v["version"]} has no digest yet: kits.py stamp --only {g}')
            elif v['digest'] != kit_digest(repo, g, files):
                out.append(f'{g}: its kit is not the one {v["version"]} stands for: a change is a new version (kits.py next --only {g})')
    return out


def stamp(repo, d, only=(), again=False):
    """The digest of each game's kit into the newest version of its notes. One that stands for another kit already is left, and named: a change is a new version.
    again: replaced (before the first publish, when no player has the version yet)"""
    _, rows = read_manifest(one_manifest(d))
    n, left = 0, []
    for g in only or rows:
        if g not in rows:
            raise Problem(f'{g}: no kit in {d}')
        versions = game_notes(repo, g)
        if not versions:
            left.append(f'{g}: no versions: kits.py next --only {g}')
            continue
        v = versions[0]
        h = kit_digest(repo, g, {x: b for x, b in read_kit(Path(d) / rows[g]['file'])[1].items() if x != 'kit.tsv'})
        if v['digest'] == h:
            continue
        if v['digest'] and not again:
            left.append(f'{g}: {v["version"]} stands for another kit: a change is a new version (kits.py next --only {g})')
            continue
        p = repo / GAME_NOTES / f'{g}.tsv'
        row = '\t'.join(['version', v['version'], v['date'], v['app']])
        text = p.read_text(encoding='utf-8')
        p.write_text(re.sub(r'(?m)^' + re.escape(row) + r'(\t[0-9a-f]{64})?$', row + '\t' + h, text, count=1), encoding='utf-8', newline='\n')
        n += 1
    return n, left


def builds(game_tsv):
    """game.tsv's build rows as {version tag: the version players read}, of those the app offers (android_builds)"""
    out, offered = {}, None
    for line in game_tsv.decode('utf-8', 'replace').splitlines():
        c = line.split('\t')
        if c[0] == 'build' and len(c) > 1:
            out[c[1]] = c[2] if len(c) > 2 and re.fullmatch(r'\d+(\.\d+)+', c[2]) else c[1]
        if c[0] == 'android_builds':
            offered = set(c[1:])
    return {k: v for k, v in out.items() if offered is None or k in offered}


def change(changed, old_game, new_game):
    """The kind and the sentence of a game's next version. changed: the paths of its folder that changed ([] when only its play files did). A version gained comes
    first: its shader list changes with it, and players look for their version. Both are only a first draft: whoever writes the version puts it in better words"""
    names = lambda d: f'{"s" if len(d) > 1 else ""} {" and ".join(d)}'
    was, now = builds(old_game), builds(new_game)
    if lost := [v for k, v in was.items() if k not in now]:
        return 'not', f'Builds version{names(lost)} no more.'
    if gained := [v for k, v in now.items() if k not in was]:
        return 'game', f'Builds version{names(gained)} too.'
    if set(changed) & set(SHADER_TABLES):
        return 'shaders', 'New shader list.'
    return 'fixed', 'Changes to how the game runs.' if not changed else 'Updated build files.'


def people(repo, commits):
    """The GitHub logins of who wrote these commits, and their pull requests. A login comes from a GitHub noreply address, else from GitHub (gh), else the author is
    left out and named on stderr; who only landed a commit (its committer) is no author of it"""
    authors, prs = [], []
    login = lambda mail: (re.fullmatch(r'(?:\d+\+)?([A-Za-z0-9-]+)@users\.noreply\.github\.com', mail) or [None, None])[1]
    ask = lambda path, jq: subprocess.run(['gh', 'api', path, '--jq', jq], cwd=repo, capture_output=True, text=True).stdout.split() if shutil.which('gh') else []
    for c in commits:
        mail, committer, subject, also = git(repo, 'show', '-s', '--format=%ae%n%ce%n%s%n%(trailers:key=Co-authored-by,valueonly,separator=%x09)', c).split('\n')[:4]
        base = 'repos/{owner}/{repo}/commits/' + c
        who = [login(mail) or next(iter(ask(base, '.author.login // empty')), None)]
        who += [login(m) for m in re.findall('<([^>]+)>', also) if m != committer]
        if who[0] is None:
            print(f'kits.py: the author of {c[:9]} has no known GitHub login: add it by hand', file=sys.stderr)
        authors += [x for x in who if x and x not in authors]
        prs += [x for x in re.findall(r'\(#(\d+)\)', subject) + ask(base + '/pulls', '.[].number') if x not in prs]
    return authors, prs


def git(repo, *args):
    r = subprocess.run(['git', *args], cwd=repo, capture_output=True, text=True, encoding='utf-8', errors='replace')
    if r.returncode:
        raise Problem(f'git {args[0]}: {r.stderr.strip()}')
    return r.stdout


def next_versions(repo, d, games, date=None):
    """A version on top of the notes of each game whose folder changed since its newest version, or whose kit in d is not the one that version stands for: a draft
    with the kind, the sentence, the authors and the pull requests from the commits, to be put in better words before it is committed"""
    out, date = [], date or datetime.date.today().isoformat()
    rows = read_manifest(one_manifest(d))[1] if Path(d).is_dir() and list(Path(d).glob('kits-[0-9]*.tsv')) else {}
    for g in games:
        p, folder = repo / GAME_NOTES / f'{g}.tsv', f'dm/games/{g}'
        versions = game_notes(repo, g)
        since = git(repo, 'log', '-1', '--format=%H', '--', f'{GAME_NOTES}/{g}.tsv').strip() if versions else ''
        span = [f'{since}..HEAD'] if since else []
        skip = lambda f: f.endswith(('README.md', '.py')) or f.startswith('mod_ports/')
        commits, changed = [], set()
        for c in git(repo, 'log', '--reverse', '--format=%H', *span, '--', folder).split():
            files = [f[len(folder) + 1:] for f in git(repo, 'diff-tree', '--root', '-r', '--no-commit-id', '--name-only', c, '--', folder).split('\n') if f]
            if [f for f in files if not skip(f)]:
                commits.append(c)
                changed |= {f for f in files if not skip(f)}
        other = [x for x in stale(repo, d, {g: rows[g]} if g in rows else {}) if 'stands for' in x]
        if versions and (not commits and not other or git(repo, 'status', '--porcelain', '--', f'{GAME_NOTES}/{g}.tsv').strip()):
            continue   # nothing changed, or a version is being written already
        show = lambda at: subprocess.run(['git', 'show', f'{at}:{folder}/game.tsv'], cwd=repo, capture_output=True).stdout
        new = (repo / folder / 'game.tsv').read_bytes()
        if versions:
            last = version_key(versions[0]['version'])
            kind, text = change(changed, show(since), new)
            v = (last[0] + 1, 0, 0) if kind == 'not' else (last[0], last[1] + 1, 0) if kind == 'game' else (last[0], last[1], last[2] + 1)
            notes = baseline_notes(g, changed, show(since), new, (kind, text))
        else:
            names = list(builds(new).values())
            kind, text, v = 'new', f'Builds version{"s" if len(names) > 1 else ""} {" and ".join(names)}.', (1, 0, 0)
            notes = [(kind, text)]
        authors, prs = people(repo, commits)
        head = ['\t'.join(['version', '.'.join(map(str, v)), date, version_of(repo)])] + ['\t'.join([k, t, ','.join(authors), ','.join(prs)]).rstrip('\t') for k, t in notes]
        old = p.read_text(encoding='utf-8').split('\n', 1)[1] if versions else ''
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text('\n'.join([NOTES_HEAD, *head]) + '\n' + old, encoding='utf-8', newline='\n')
        out.append(f'{g} {head[0].split(chr(9))[1]}: {" ".join(t for _, t in notes)} ({", ".join(authors) or "no author found"})')
    return out


def published(new, old, history=None, repo=REPO):
    """What breaks "a published version never changes": a game whose version a published manifest (old) gives another kit, and a published version (history, the
    published kits-history.tsv) the tree's notes no longer have"""
    out, (_, rows) = [], read_manifest(new)
    for m in old:
        for g, r in read_manifest(m)[1].items():
            if g in rows and rows[g]['version'] == r['version'] and (rows[g]['build'], rows[g]['play']) != (r['build'], r['play']):
                out.append(f'{g}: {r["version"]} is published with another kit ({Path(m).name}): a change is a new version (kits.py next --only {g})')
    if history:
        have = set(x for x in history_text(repo).split('\n') if x.startswith('version\t'))
        have = {tuple(x.split('\t')[1:4]) for x in have}
        out += [f'{x.split(chr(9))[1]}: {x.split(chr(9))[3]} is published and not in {GAME_NOTES}' for x in Path(history).read_text(encoding='utf-8').split('\n')
                if x.startswith('version\t') and tuple(x.split('\t')[1:4]) not in have]
    return out


# ----- baselines: the gate epoch each game's kit was checked at (BUILD-KITS.md, "Baselines")

sys.path.insert(0, str(REPO / 'dm/tools'))
import env_switches  # noqa: E402  the gates' table and the window F to E (docs/development.md "Gates")

EPOCH = re.compile('0|[1-9][0-9]{0,5}')   # a baseline, as game.py takes it


def game_baseline(game_tsv, where='game.tsv'):
    """A game.tsv's (bytes) baseline as game.py reads the key: its first baseline row, 0 without one; Problem when that is not an epoch"""
    for line in game_tsv.decode('utf-8', 'replace').splitlines():
        c = line.split('\t')
        if line.strip() and not line.lstrip().startswith('#') and c[0].strip() == 'baseline':
            v = '\t'.join(x.strip() for x in c[1:])
            if not EPOCH.fullmatch(v):
                raise Problem(f'{where}: baseline {v!r} is not an epoch, a whole number from 0')
            return int(v)
    return 0


def has_baselines(app):
    """Whether a manifest of this app version names each kit's baseline (build.gradle nxKits): from 0.2.0 on, whose lines have kits releases of their own. A 0.1.x
    manifest keeps its seven columns, since the 0.1.x kits.py (release-kits.sh of a fix) reads every manifest of the kits release and takes no other row"""
    m = re.match(r'(\d+)\.(\d+)', app)
    return bool(m) and (int(m[1]), int(m[2])) >= (0, 2)


def check_baselines(repo, d, app, rows):
    """What is wrong with the kits' baselines: one outside the release's window F to E (each kit's game.tsv's, every version), and from 0.2.0 on a manifest row
    without one or with another than its kit's"""
    (floor, top), out = env_switches.window(repo), []
    for g, row in rows.items():
        b = row.get('baseline')
        if (b is None) == has_baselines(app):
            out.append(f'{g}: its manifest row has no baseline: run kits.py build again (nxKits writes it from game.tsv)' if b is None else
                       f'{g}: its manifest row has a baseline, which a manifest of {app} has not (the tools of {app} read seven columns)')
        try:
            files = read_kit(Path(d) / row['file'])[1]
        except Problem:
            continue   # no kit, or not a zip: check_kit says so
        try:
            kit = game_baseline(files.get(f'dm/games/{g}/game.tsv', b''), f'{g}: its kit\'s game.tsv')
        except Problem as e:
            out.append(str(e))
            continue
        if b is not None and b != kit:
            out.append(f'{g}: the manifest says baseline {b}, its kit\'s game.tsv {kit}')
        if kit > top:
            out.append(f'{g}: baseline {kit} is above this release\'s newest epoch {top} (docs/env_switches.tsv): the kit needs a newer app')
        elif kit < floor:
            out.append(f'{g}: baseline {kit} is below this release\'s floor {floor} ({env_switches.RETIRED}): the old defaults it keeps are gone, raise its baseline in a new version')
    return out


def baseline_notes(g, changed, old_game, new_game, note):
    """The notes of a game's next version: note, and a changed row when its baseline rose (it takes the newer default of each gate in between that it does not
    hold); that row in note's place when the rise is all that changed"""
    was, now = game_baseline(old_game, f'{g}: game.tsv before'), game_baseline(new_game, f'{g}: game.tsv')
    if now <= was:
        return [note]
    rest = lambda b: [line for line in b.decode('utf-8', 'replace').splitlines() if line.split('\t')[0].strip() != 'baseline']
    row = ('changed', 'Takes the app\'s newer defaults.')
    return [row] if note[0] == 'fixed' and set(changed) == {'game.tsv'} and rest(old_game) == rest(new_game) else [note, row]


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
    if len({'baseline' in r for r in rp.values()}) > 1:
        raise Problem(f'{published} and {new}: rows with and without a baseline, which no manifest has (build the fix from the release\'s tree)')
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
    """A port's versions, newest first (kit_notes)"""
    p = Path(repo) / MOD_NOTES / f'{title}-{port}.tsv'
    if not p.is_file():
        raise Problem(f'{MOD_NOTES}/{p.name}: every port needs its versions and their notes')
    return kit_notes(p, mod=True)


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
    for r in sorted(kits, key=lambda r: (r['title'], r['port'], [-x for x in version_key(r['version'])])):
        out.append('\t'.join(['kit', r['title'], r['port'], r['version'], r['date'], str(r['needs']), r['file'], str(r['size']), r['sha256']]))
    out += ['\t'.join(r) for r in mods]
    out += ['\t'.join(['note', *n] if len(n) > 1 else n).rstrip('\t') for n in notes]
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
        if ok and c[0] == 'kit' and len(c) == 9 and VERSION.fullmatch(c[3]) and re.fullmatch(r'\d{4}-\d{2}-\d{2}', c[4]) and re.fullmatch(r'[1-9]\d?', c[5]) \
                and re.fullmatch('[0-9a-f]{64}', c[8]) and c[6] == f'modkit-{c[1]}-{c[2]}-{c[8][:12]}.zip' and re.fullmatch(r'[1-9]\d{0,6}', c[7]) and int(c[7]) <= MOD_MAX_KIT:
            if any((r['title'], r['port'], r['version']) == (c[1], c[2], c[3]) for r in kits):
                raise Problem(f'{path}:{n}: {c[2]} {c[3]} has a row already')
            kits.append(dict(title=c[1], port=c[2], version=c[3], date=c[4], needs=int(c[5]), file=c[6], size=int(c[7]), sha256=c[8]))
        elif ok and c[0] in ('mod', 'match') and len(c) == 4 and c[3]:
            mods.append(tuple(c))
        elif ok and c[0] == 'note' and len(c) >= 6 and VERSION.fullmatch(c[3]) and re.fullmatch('[a-z]{1,16}', c[4]) and c[5]:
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
        notes += [(title, port, x['version'], *n) for x in (v, *older) for n in x['notes']]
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
    kits = [r for r in kits if version_key(r['version']) >= (1, 0, 0)]
    ports = {(r['title'], r['port']) for r in kits}
    mods, notes = [r for r in mods if r[1:3] in ports], [n for n in notes if n[:2] in ports and version_key(n[2]) >= (1, 0, 0)]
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
    p = sub.add_parser('next'); p.add_argument('dir', nargs='?'); p.add_argument('--only', **only); p.add_argument('--date')
    p = sub.add_parser('stamp'); p.add_argument('dir', nargs='?'); p.add_argument('--only', **only); p.add_argument('--again', action='store_true')
    p = sub.add_parser('history'); p.add_argument('file', nargs='?')
    p = sub.add_parser('published'); p.add_argument('new'); p.add_argument('old', nargs='*'); p.add_argument('--history')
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
        elif a.cmd == 'next':
            print('\n'.join(next_versions(repo, d, a.only or release_games(repo), a.date)) or 'no game changed since its newest version')
        elif a.cmd == 'stamp':
            n, left = stamp(repo, d, a.only, a.again)
            for x in left:
                print(x, file=sys.stderr)
            print(f'{n} digests in {GAME_NOTES}')
            if left:
                raise Problem(f'{len(left)} games without')
        elif a.cmd == 'history':
            (Path(a.file).write_text(history_text(repo), encoding='utf-8', newline='\n') if a.file else sys.stdout.write(history_text(repo)))
        elif a.cmd == 'published':
            problems = published(a.new, a.old, a.history, repo)
            for x in problems:
                print(x, file=sys.stderr)
            if problems:
                raise Problem(f'{len(problems)} published versions changed')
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
