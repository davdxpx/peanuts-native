#!/usr/bin/env python3
"""Mod kits for developers (peanuts/docs/BUILD-KITS.md, "Mod kits"): the versioned conversion of a whole mod (dm/games/<title ID>/mod_ports/<port>.tsv, such as
CTGP Deluxe's) as a signed kit, so a fix of it reaches players without an app release. Python 3 and its standard library only; every command exits non-zero on
any problem.

  modkits.py build [<dir>] [--only <title ID>...]
      each port's kit, modkit-<title ID>-<port>-<first 12 hex digits of its SHA-256>.zip, and the list, modkits.tsv, into <dir> (default
      android/app/build/nxmodkits). The APK build runs it for the APK's games (build.gradle nxModKitsAssets): the APK brings each port's newest kit.
  modkits.py verify [<dir>]
      each kit and the list in <dir> are what this tree makes, a kit holds one recipe and no code, the recipe writes nowhere but into romfs/, its version needs at
      least the port level its rows ask for (dev.peanuts.mods.ModPort), and the notes are words for players.
  modkits.py merge <published list, or -> <new list>
      for release-modkits.sh: the published list with this tree's versions and notes. A published version whose recipe changed is refused: a change is a new version.
  modkits.py install --serial <serial> [<dir>]
      the list and the kits into the test app's cache over adb (dev.nxnative.android.test.peanuts only), for a test without GitHub.

A port's versions and their notes are in peanuts/kits/mods/<title ID>-<port>.tsv, newest first: "version <1.0.0> <YYYY-MM-DD> <port level>", then rows
"about|new|fixed|not <text>". Signing is kits.py sign.

Developed by @davdxpx.
"""
import argparse
import io
import re
import sys
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import kits  # noqa: E402

REPO = kits.REPO
DIR = 'android/app/build/nxmodkits'
NOTES = 'peanuts/kits/mods'
LIST = 'modkits.tsv'
HEAD = '# mod kits\tformat 1'
NOTES_HEAD = '# mod kit notes\tformat 1'
PORT_JAVA = 'android/app/src/main/java/dev/peanuts/mods/ModPort.java'
KINDS = ('about', 'new', 'fixed', 'not')   # ModKits.Note: what the mod is here, what is new, what is fixed, what is not in it
MAX_KIT = 1 << 20   # ModKits.MAX_KIT
PORT = re.compile('[a-z0-9-]{1,32}')
VERSION = re.compile(r'(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})')
Problem, sha = kits.Problem, kits.sha


def key(version):
    return tuple(int(x) for x in version.split('.'))


# ----- the tree

def recipes(repo, only=()):
    """Every port of the tree: (title ID, port, its recipe's path)"""
    return [(p.parts[-3], p.stem, p) for p in sorted((Path(repo) / 'dm/games').glob('*/mod_ports/*.tsv')) if not only or p.parts[-3] in only]


def rows_of(text):
    """A recipe's rows as ModPort.parse reads them: '#' starts a comment, tab-separated"""
    out = []
    for line in text.split('\n'):
        line = line.split('#', 1)[0].replace('\r', '')
        if line.strip():
            out.append([c.strip() for c in line.split('\t')])
    return out


def levels(repo):
    """ModPort.ROWS: the row kinds each port level brought, the first level's first"""
    m = re.search(r'ROWS = \{([^}]*)\};', (Path(repo) / PORT_JAVA).read_text(encoding='utf-8'))
    if not m:
        raise Problem(f'{PORT_JAVA}: no ROWS = {{...}}: the row kinds of each port level')
    return [set(x.split()) for x in re.findall(r'"([^"]*)"', m[1])]


def level_of(repo, text):
    """The lowest port level whose app can run the recipe's rows"""
    need = 1
    kinds = levels(repo)
    for c in rows_of(text):
        at = next((n for n, k in enumerate(kinds, 1) if c[0] in k), None)
        if at is None:
            raise Problem(f'no port level has the row kind {c[0]} ({PORT_JAVA} ROWS)')
        need = max(need, at)
    return need


def unsafe(path):
    """Why a path is none a port may write (ModPort.data), or '': a port brings files of the game's RomFS, never code"""
    if not path.startswith('romfs/') or '\\' in path or any(x in ('', '.', '..') for x in path.rstrip('/').split('/')):
        return 'outside romfs/'
    low = path.lower()
    if low.startswith('romfs/skyline/') or re.search(r'\.(nro|nso|npdm|nsp|so|py|ips|elf|dll)$', low):
        return 'code'
    return ''


def player_text(s):
    """What is wrong with a note as player words (UI-RULES: calm sentences, no separator glyphs, no dashes), or ''"""
    if not s or '\t' in s or '\n' in s:
        return 'empty, or holds a tab or a line break'
    if re.search('[\u00b7\u2022\u2013\u2014]| - ', s):
        return 'a separator glyph or a dash'
    if '!' in s or not s.endswith('.'):
        return 'not sentences ending in a full stop'
    return ''


def notes(repo, title, port):
    """A port's versions, newest first: {version, date, needs, notes: [(kind, text)]}"""
    p = Path(repo) / NOTES / f'{title}-{port}.tsv'
    if not p.is_file():
        raise Problem(f'{NOTES}/{p.name}: every port needs its versions and their notes')
    lines = p.read_text(encoding='utf-8').split('\n')
    if lines[0] != NOTES_HEAD:
        raise Problem(f'{p.name}: the first line is not "{NOTES_HEAD}"')
    out = []
    for n, line in enumerate(lines[1:], 2):
        if not line or line.startswith('#'):
            continue
        c = line.split('\t')
        if c[0] == 'version' and len(c) == 4 and VERSION.fullmatch(c[1]) and re.fullmatch(r'\d{4}-\d{2}-\d{2}', c[2]) and re.fullmatch(r'[1-9]\d?', c[3]):
            if out and key(c[1]) >= key(out[-1]['version']):
                raise Problem(f'{p.name}:{n}: {c[1]} is not older than {out[-1]["version"]} above it (newest first)')
            out.append(dict(version=c[1], date=c[2], needs=int(c[3]), notes=[]))
        elif c[0] in KINDS and len(c) == 2 and out:
            why = player_text(c[1])
            if why:
                raise Problem(f'{p.name}:{n}: {why}')
            out[-1]['notes'].append((c[0], c[1]))
        else:
            raise Problem(f'{p.name}:{n}: not a row ("version <1.0.0> <YYYY-MM-DD> <port level>", or {", ".join(KINDS)} and a text)')
    if not out or any(not v['notes'] for v in out):
        raise Problem(f'{p.name}: no version, or one without a note')
    return out


# ----- a kit

def entry(title, port):
    return f'dm/games/{title}/mod_ports/{port}.tsv'


def kit_tsv(title, port, version, needs, recipe):
    return (f'format\t1\nkind\tmod\ntitle_id\t{title}\nport\t{port}\nversion\t{version}\nneeds\t{needs}\nfile\t{entry(title, port)}\t{sha(recipe)}\n').encode()


def kit_zip(title, port, version, needs, recipe):
    """A kit's bytes: kit.tsv and the recipe, stored, with fixed times, so the same recipe makes the same bytes on every computer"""
    b = io.BytesIO()
    with zipfile.ZipFile(b, 'w', zipfile.ZIP_STORED) as z:
        z.comment = kits.KIT_COMMENT
        for name, data in (('kit.tsv', kit_tsv(title, port, version, needs, recipe)), (entry(title, port), recipe)):
            i = zipfile.ZipInfo(name, kits.KIT_TIME)
            i.create_system = 3
            i.external_attr = 0o644 << 16
            z.writestr(i, data)
    return b.getvalue()


def kit_row(title, port, v, data):
    return dict(title=title, port=port, version=v['version'], date=v['date'], needs=v['needs'], file=f'modkit-{title}-{port}-{sha(data)[:12]}.zip', size=len(data), sha256=sha(data))


def list_text(rows, note_rows):
    out = [HEAD]
    for r in sorted(rows, key=lambda r: (r['title'], r['port'], [-x for x in key(r['version'])])):
        out.append('\t'.join(['kit', r['title'], r['port'], r['version'], r['date'], str(r['needs']), r['file'], str(r['size']), r['sha256']]))
    for t, p, v, k, s in note_rows:
        out.append('\t'.join(['note', t, p, v, k, s]))
    return '\n'.join(out) + '\n'


def read_list(path):
    """A list's kit rows and its note rows, as ModKits.parse reads it; Problem when it is not well formed"""
    path = Path(path)
    text = path.read_text(encoding='utf-8')
    lines = text.split('\n')
    if lines[0] != HEAD or lines[-1]:
        raise Problem(f'{path}: not a format 1 mod kit list')
    rows, note_rows = [], []
    for n, line in enumerate(lines[1:-1], 2):
        c = line.split('\t')
        ok = len(c) > 3 and kits.ID.fullmatch(c[1]) and PORT.fullmatch(c[2]) and VERSION.fullmatch(c[3])
        if ok and c[0] == 'kit' and len(c) == 9 and re.fullmatch(r'\d{4}-\d{2}-\d{2}', c[4]) and re.fullmatch(r'[1-9]\d?', c[5]) and re.fullmatch('[0-9a-f]{64}', c[8]) \
                and c[6] == f'modkit-{c[1]}-{c[2]}-{c[8][:12]}.zip' and re.fullmatch(r'[1-9]\d{0,6}', c[7]) and int(c[7]) <= MAX_KIT:
            if any((r['title'], r['port'], r['version']) == (c[1], c[2], c[3]) for r in rows):
                raise Problem(f'{path}:{n}: {c[2]} {c[3]} has a row already')
            rows.append(dict(title=c[1], port=c[2], version=c[3], date=c[4], needs=int(c[5]), file=c[6], size=int(c[7]), sha256=c[8]))
        elif ok and c[0] == 'note' and len(c) == 6 and c[4] in KINDS and c[5]:
            note_rows.append(tuple(c[1:]))
        else:
            raise Problem(f'{path}:{n}: not a kit or note row')
    return rows, note_rows


# ----- the commands

def make(repo, only=()):
    """The tree's kits by file name, and its list"""
    out, rows, note_rows = {}, [], []
    for title, port, p in recipes(repo, only):
        if not kits.ID.fullmatch(title) or not PORT.fullmatch(port):
            raise Problem(f'{p}: not dm/games/<title ID>/mod_ports/<port>.tsv with a port of a-z, 0-9 and -')
        recipe = p.read_bytes().replace(b'\r\n', b'\n')
        vs = notes(repo, title, port)
        need = level_of(repo, recipe.decode('utf-8'))
        if vs[0]['needs'] < need:
            raise Problem(f'{NOTES}/{title}-{port}.tsv: {vs[0]["version"]} says port level {vs[0]["needs"]}, the recipe\'s rows need {need}')
        for c in rows_of(recipe.decode('utf-8')):
            for to in {'move': c[2:3], 'gamefile': c[2:3], 'text': c[1:2], 'texture': c[1:2]}.get(c[0], []):
                if unsafe(to):
                    raise Problem(f'{p}: {to}: {unsafe(to)}: a port writes into romfs/ only and never code')
        data = kit_zip(title, port, vs[0]['version'], vs[0]['needs'], recipe)
        if len(data) > MAX_KIT:
            raise Problem(f'{p}: the kit is larger than the app takes')
        r = kit_row(title, port, vs[0], data)
        rows.append(r)
        out[r['file']] = data
        note_rows += [(title, port, v['version'], k, s) for v in vs for k, s in v['notes']]
    return out, list_text(rows, note_rows)


def build(repo, d, only=()):
    out, text = make(repo, only)
    d = Path(d)
    d.mkdir(parents=True, exist_ok=True)
    for f in d.glob('modkit-*.zip'):
        f.unlink()
    for name, data in out.items():
        (d / name).write_bytes(data)
    (d / LIST).write_bytes(text.encode())
    return out


def verify(repo, d):
    """What is wrong with the kits and the list in d"""
    out, text = make(repo)
    d, problems = Path(d), []
    read_list(d / LIST)
    if (d / LIST).read_bytes() != text.encode():
        problems.append(f'{LIST} is not what this tree makes')
    for name, data in out.items():
        f = d / name
        if not f.is_file():
            problems.append(f'{name}: missing')
        elif f.read_bytes() != data:
            problems.append(f'{name}: not the bytes this tree makes')
    problems += [f'{f.name}: no row names it' for f in sorted(d.glob('modkit-*.zip')) if f.name not in out]
    return problems


def merge(published, new):
    """The published list with the new one's versions and notes; the new one's notes must hold every published version's"""
    rows, note_rows = read_list(new)
    if not published:
        return list_text(rows, note_rows)
    old, old_notes = read_list(published)
    have = {(r['title'], r['port'], r['version']): r for r in rows}
    for r in old:
        k = (r['title'], r['port'], r['version'])
        if k in have and have[k]['sha256'] != r['sha256']:
            raise Problem(f'{r["port"]} {r["version"]} is published and its recipe changed: a change is a new version ({NOTES}/{r["title"]}-{r["port"]}.tsv)')
        if k not in have:
            rows.append(r)
    for n in old_notes:
        if n not in note_rows and not any(x[:3] == n[:3] for x in note_rows):
            note_rows.append(n)
    return list_text(rows, note_rows)


def install(repo, d, serial):
    d = Path(d)
    rows, _ = read_list(d / LIST)
    kits.adb(serial, 'shell', 'run-as', kits.TEST_APP, 'mkdir', '-p', 'files/peanuts/kits/mods')
    for src, name in [(d / r['file'], 'mods/' + r['sha256'] + '.zip') for r in rows] + [(d / LIST, LIST)]:
        tmp = '/data/local/tmp/pn-' + name.replace('/', '-')
        kits.adb(serial, 'push', str(src), tmp)
        try:
            kits.adb(serial, 'shell', 'run-as', kits.TEST_APP, 'cp', tmp, f'files/peanuts/kits/{name}')
        finally:
            kits.adb(serial, 'shell', 'rm', '-f', tmp)
    return f'{len(rows)} mod kits and {LIST} in {kits.TEST_APP} on {serial}'


def main(argv=None):
    ap = argparse.ArgumentParser(prog='modkits.py', description=__doc__.split('\n\n')[0], epilog='Developed by @davdxpx.')
    sub = ap.add_subparsers(dest='cmd', required=True)
    p = sub.add_parser('build'); p.add_argument('dir', nargs='?'); p.add_argument('--only', action='append', default=[], metavar='TITLE_ID')
    p = sub.add_parser('verify'); p.add_argument('dir', nargs='?')
    p = sub.add_parser('merge'); p.add_argument('published'); p.add_argument('new')
    p = sub.add_parser('install'); p.add_argument('dir', nargs='?'); p.add_argument('--serial', required=True)
    a = ap.parse_args(argv)
    sys.stdout.reconfigure(newline='\n', encoding='utf-8')   # release-modkits.sh reads the output
    d = Path(getattr(a, 'dir', None) or REPO / DIR)
    try:
        if a.cmd == 'build':
            out = build(REPO, d, a.only)
            print(f'mod kits: {len(out)} in {d}')
        elif a.cmd == 'verify':
            problems = verify(REPO, d)
            for x in problems:
                print(x, file=sys.stderr)
            if problems:
                raise Problem(f'{len(problems)} problems in {d}')
            print(f'verify: {len(list(d.glob("modkit-*.zip")))} mod kits and {LIST} are right')
        elif a.cmd == 'merge':
            sys.stdout.write(merge(None if a.published == '-' else a.published, a.new))
        elif a.cmd == 'install':
            print(install(REPO, d, a.serial))
    except (Problem, OSError) as e:
        print(f'modkits.py: {e}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
