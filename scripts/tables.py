#!/usr/bin/env python3
# The three large generated tables of a game (shader_map.tsv, shader_pairs.tsv, pso_manifest.tsv: games/game.py LARGE_TABLES) outside the working tree
# (peanuts-docs/development/tables.md). A game whose tables are not in games/<title ID>/ has kits/tables/<title ID>.tsv, one row a table: its name, the git
# blob id of its bytes, its size. The bytes are in the store, <store>/<blob id>/<name>: peanuts-tables in the clone's git folder, shared by every linked
# worktree (DM_TABLES_STORE names another folder; a tree that is no git checkout uses a folder of the user's cache). Every blob is in this repository's
# history, so the store is filled from the clone's own objects, and from the remote by blob id when the clone lacks them (a shallow or partial clone).
# games/game.py has the lookup every tool reads a table through (table_path): the folder's own file wins, a table the manifest names must be in the
# store or the tool stops, and without a manifest the path is the folder's as before.
#   tables.py get [--only <title ID>...] [--for <tree>] [--from <url>]   fill the store with every table the tree's manifests name (default: this tree)
#   tables.py check [--release]              every named table is in the store with its size; --release: its bytes too, no large table tracked in games/,
#                                            kits/tables as committed, DM_TABLES_STORE not set to another folder. Exit 1 with one line a problem
#   tables.py path <title ID> <name>         the file the lookup reads (for shell)
#   tables.py paths [<title ID>...]          "<title ID> <TAB> <name> <TAB> <file>" of every named table read from the store (app/build.gradle). Exit 1 when one is
#                                            missing, or has other bytes than its blob id (the lookup hashes each file it returns once a process)
#   tables.py status                         what is in the tree, in the manifests and in the store, and what awaits a sweep
#   tables.py sweep [--check] [--base <ref>] [<title ID>...]   for maintainers: every large table tracked in games/ goes out of the tree: its manifest row is
#                                            written, its bytes go into the store, the file leaves the index and the folder. Staged, never committed or
#                                            pushed. Only a table that is the same at <ref> (default origin/dev) is taken: its blob must be in the
#                                            history others fetch from. --check changes nothing and exits 1 when a table awaits a sweep
#   tables.py restore <title ID>...|--all    the inverse: the tables back into games/<title ID>/, their manifest rows removed, staged
# Tests: need() skips a test that reads a table the store lacks ("needs the large tables: python3 scripts/tables.py get"), and fails it with
# PN_TABLES_REQUIRED=1 (CI). Standard library only; Python 3.9.
import argparse, hashlib, os, re, shutil, subprocess, sys, tempfile, unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
FALLBACK = 'https://github.com/igawa6/peanuts-native.git'   # where a tree without a remote, or one that is no git checkout, fetches from
MANIFESTS = 'kits/tables'
HEAD = '# large tables kept out of games/<title ID>/ (peanuts-docs/development/tables.md): name, git blob id, bytes. Written by scripts/tables.py'
ID = re.compile('[0-9A-F]{16}')
NEEDS = 'needs the large tables: python3 scripts/tables.py get'

if str(REPO / 'games') not in sys.path: sys.path.insert(0, str(REPO / 'games'))
_before, sys.dont_write_bytecode = sys.dont_write_bytecode, True   # no games/__pycache__: release-kits.sh wants games as committed, ignored files too
try: import game
finally: sys.dont_write_bytecode = _before
LARGE = game.LARGE_TABLES


class Problem(Exception):
    pass


def git(tree, *args, data=None, check=True, env=None):
    r = subprocess.run(['git', *args], cwd=tree, input=data, capture_output=True, env=env)
    if check and r.returncode: raise Problem(f'git {" ".join(args[:3])} in {tree}: {r.stderr.decode(errors="replace").strip()[-400:]}')
    return r


def checkout(tree):   # a git checkout of its own, as games/game.py tables_store reads it (a folder that only sits inside another checkout is none)
    return (Path(tree) / '.git').exists()


def blob_id(path):
    """The git blob id of a file's bytes (git hash-object, SHA-1)"""
    h = hashlib.sha1(b'blob %d\0' % os.path.getsize(path))
    with open(path, 'rb') as f:
        for part in iter(lambda: f.read(1 << 20), b''): h.update(part)
    return h.hexdigest()


def manifests(tree, only=None):
    """{title ID: {name: (blob id, bytes)}} of the tree's kits/tables"""
    d, out = Path(tree) / MANIFESTS, {}
    for f in sorted(d.glob('*.tsv')) if d.is_dir() else []:
        if not ID.fullmatch(f.stem): raise Problem(f'{f}: a table manifest is named <title ID>.tsv')
        if only and f.stem not in only: continue
        try: out[f.stem] = game.table_rows(f.stem, tree)
        except SystemExit as e: raise Problem(str(e))
    return out


def has(store, blob, name, size):
    try: return (store / blob / name).stat().st_size == size
    except OSError: return False


def put(store, blob, name, size, write):
    """A table into the store: write(file) gives its bytes; they are checked by size and by blob id before the file takes its name, and it is read-only"""
    d = store / blob; d.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix=name + '.', suffix='.tmp', dir=d)
    try:
        with os.fdopen(fd, 'wb') as f: write(f)
        if os.path.getsize(tmp) != size or blob_id(tmp) != blob: raise Problem(f'blob {blob} ({name}): the bytes read are not the ones the manifest names')
        os.chmod(tmp, 0o444); os.replace(tmp, d / name)
    finally:
        if os.path.exists(tmp): os.unlink(tmp)


class Objects:
    """Blobs out of a git object database, one git cat-file process"""
    def __init__(self, where):
        self.where = where
        self.p = subprocess.Popen(['git', 'cat-file', '--batch'], cwd=where, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                  env=dict(os.environ, GIT_NO_LAZY_FETCH='1'))   # a partial clone must not fetch them one by one: get() fetches the lot

    def here(self, blobs):
        r = git(self.where, 'cat-file', '--batch-check', data=''.join(b + '\n' for b in blobs).encode(), env=dict(os.environ, GIT_NO_LAZY_FETCH='1'))
        return {l.split()[0] for l in r.stdout.decode().splitlines() if l.split()[1:2] == ['blob']}

    def copy(self, blob, out):
        self.p.stdin.write(blob.encode() + b'\n'); self.p.stdin.flush()
        head = self.p.stdout.readline().split()
        if len(head) != 3 or head[1] != b'blob': raise Problem(f'blob {blob} is not in {self.where}')
        left = int(head[2])
        while left:
            part = self.p.stdout.read(min(left, 1 << 20))
            if not part: raise Problem(f'blob {blob}: git cat-file stopped')
            out.write(part); left -= len(part)
        self.p.stdout.read(1)

    def close(self):
        self.p.stdin.close(); self.p.wait(); self.p.stdout.close()


def remotes(tree, given=None):
    """Where the tree's blobs are fetched from, in order: --from, the tree's remotes (origin first), then the project's repository"""
    out = list(given or [])
    if checkout(tree) and not given:
        names = git(tree, 'remote').stdout.decode().split()
        for n in sorted(names, key=lambda n: n != 'origin'):
            url = git(tree, 'remote', 'get-url', n, check=False).stdout.decode().strip()
            if url and '://' not in url and not re.match(r'[\w.-]+@[\w.-]+:', url) and (Path(tree) / url).exists(): url = str((Path(tree) / url).resolve())   # a path relative to the tree
            if url: out.append(url)
    return list(dict.fromkeys(out + ([] if given else [FALLBACK])))


def wanted(tree, only=None):
    """[(title ID, name, blob id, bytes)] of the tree's manifests"""
    return [(g, n, b, s) for g, rows in manifests(tree, only).items() for n, (b, s) in sorted(rows.items())]


def get(tree, only=None, urls=None, say=print):
    """Fills the tree's store with the tables its manifests name. From the tree's own git objects when they are there (every full clone: no network),
    else one fetch of the missing blobs by id, into a repository of its own inside the store that is deleted afterwards (the clone keeps its size).
    → 0, or 1 with a line for each table that could not be had"""
    tree = Path(tree)
    rows = wanted(tree, only)
    store = game.tables_store(tree)
    need = {(b, n): s for g, n, b, s in rows if not has(store, b, n, s)}
    if only and (lost := sorted(set(only) - {g for g, _, _, _ in rows})):
        say(f'[RED] no {MANIFESTS} manifest of {" ".join(lost)}: a title ID with a typo, or a game whose tables are all in its folder'); return 1
    if not rows: say(f'{tree}: no kits/tables manifest{" of " + " ".join(only) if only else ""}: every table is in the tree, nothing to get'); return 0
    if not need: say(f'the large tables: all {len(rows)} are in {store}'); return 0
    store.mkdir(parents=True, exist_ok=True)
    blobs, got, fetched, lines = sorted({b for b, _ in need}), {}, '', []
    scratch = Path(tempfile.mkdtemp(prefix='.fetch-', dir=store))
    sources = []
    try:
        if checkout(tree):
            own = Objects(tree); sources.append(own)
            got.update({b: own for b in own.here(blobs)})
        missing = [b for b in blobs if b not in got]
        if missing:
            git(scratch, 'init', '-q', '--bare', '.')
            for url in remotes(tree, urls):
                r = git(scratch, 'fetch', '-q', '--no-tags', '--no-write-fetch-head', '--stdin', url, data=''.join(b + '\n' for b in missing).encode(), check=False)
                if r.returncode: lines.append(f'{url}: {r.stderr.decode(errors="replace").strip().splitlines()[-1:] or ["git fetch failed"]}')
                there = Objects(scratch); sources.append(there)
                new = there.here(missing)
                if new:
                    packed = sum(f.stat().st_size for f in (scratch / 'objects').rglob('*') if f.is_file())
                    fetched += f', {len(new)} fetched by id from {url} ({packed / 1e6:.1f} MB)'
                got.update({b: there for b in new})
                missing = [b for b in missing if b not in got]
                if not missing: break
        for (b, n), s in sorted(need.items()):
            if b in got: put(store, b, n, s, lambda f: got[b].copy(b, f))
    finally:
        for o in sources: o.close()
        shutil.rmtree(scratch, ignore_errors=True)
    lost = [(g, n, b) for g, n, b, s in rows if not has(store, b, n, s)]
    for g, n, b in lost: say(f'[RED] {g}/{n}: blob {b} is in neither this clone nor a remote ({"; ".join(lines) or "no remote had it"})')
    local = len({b for b, src in got.items() if checkout(tree) and src is sources[0]})
    say(f'the large tables: {len(need) - len({(b, n) for g, n, b in lost})} of {len(need)} files written to {store} ({local} blobs from this clone{fetched}); '
        f'{len(rows) - len(lost)} of {len(rows)} tables are there')
    return 1 if lost else 0


def tracked(tree, only=None):
    """[(path, blob id)] of the large tables in games/<title ID>/: git's index for a checkout, else the folder"""
    out = []
    if checkout(tree):
        for l in git(tree, 'ls-files', '-s', '-z', '--', 'games').stdout.decode().split('\0'):
            if not l: continue
            meta, path = l.split('\t', 1)
            c = path.split('/')
            if len(c) == 3 and ID.fullmatch(c[1]) and c[2] in LARGE and (not only or c[1] in only): out.append((path, meta.split()[1]))
    else:
        for f in sorted((Path(tree) / 'games').glob('*/*')):
            if f.name in LARGE and ID.fullmatch(f.parent.name) and f.is_file() and (not only or f.parent.name in only): out.append((f'games/{f.parent.name}/{f.name}', blob_id(f)))
    return out


def check(tree, release=False, say=print):
    """→ the problems, a line each"""
    tree, out = Path(tree), []
    store, default = game.tables_store(tree), None
    rows = wanted(tree)
    if release and os.environ.get('DM_TABLES_STORE'):
        env = os.environ.pop('DM_TABLES_STORE')
        try: default = game.tables_store(tree)
        finally: os.environ['DM_TABLES_STORE'] = env
        if Path(env).resolve() != default.resolve(): out.append(f'DM_TABLES_STORE is set ({env}): a release reads the clone\'s own store ({default}); unset it')
    for g in sorted({g for g, _, _, _ in rows}):
        if not (tree / 'games' / g / 'game.tsv').is_file(): out.append(f'{MANIFESTS}/{g}.tsv: no profile games/{g}')
    if rows and not store.is_dir(): out.append(f'the store {store} is not there ({len(rows)} tables named): run python3 scripts/tables.py get')
    else:
        for g, n, b, s in rows:
            f, own = store / b / n, (tree / 'games' / g / n).exists()
            if own and not release: continue   # the folder's own file is the one read
            if not f.is_file(): out.append(f'{g}/{n} is not in the store ({MANIFESTS}/{g}.tsv names it): run python3 scripts/tables.py get')
            elif f.stat().st_size != s: out.append(f'{g}/{n}: the stored file has {f.stat().st_size} bytes, not {s} ({MANIFESTS}/{g}.tsv): run python3 scripts/tables.py get')
            elif release and blob_id(f) != b: out.append(f'{g}/{n}: the stored file has other bytes than {MANIFESTS}/{g}.tsv names ({b[:12]}): delete {f} and run python3 scripts/tables.py get')
    if release:
        for path, _ in tracked(tree): out.append(f'{path} is in the tree: python3 scripts/tables.py sweep, and commit, before a release')
        if checkout(tree):
            dirty = git(tree, 'status', '--porcelain', '--untracked-files=all', '--', MANIFESTS).stdout.decode().splitlines()
            out += [f'{MANIFESTS} is not as committed: {l.strip()}' for l in dirty]
    if not out: say(f'the large tables: {len(rows)} tables of {len({g for g, _, _, _ in rows})} games are in {store}, sizes{" and bytes" if release else ""} checked')
    return out


def paths(tree, only=None):
    """→ ([(title ID, name, file)], problems) of every named table the lookup reads from the store"""
    rows, bad = [], []
    for g, n, b, s in wanted(tree, only):
        if (Path(tree) / 'games' / g / n).exists(): continue
        try: rows.append((g, n, game.stored_table(g, n, tree)))
        except SystemExit as e: bad.append(str(e))
    return rows, bad


def tree_table(tree, title_id, name):
    """The file of a game's table in another tree (a revision git archive wrote): its folder's own, else the store's when that tree's manifest names it
    (games/game.py stored_table, which stops when it is not there), else the folder's path"""
    p = Path(tree) / 'games' / title_id / name
    return p if p.is_file() else game.stored_table(title_id, name, tree) or p


def need(*ids):
    """For a test that reads large tables of this tree's games (ids: those games' only): returns when the lookup can read each. When the store lacks one,
    the test is skipped with the line NEEDS, and with PN_TABLES_REQUIRED=1 (CI) it fails instead. Call it in the test, in setUp or in setUpClass"""
    lack = [f'{g}/{n}' for g, n, b, s in wanted(REPO, set(ids) or None) if not (REPO / 'games' / g / n).exists() and not has(game.tables_store(REPO), b, n, s)]
    if not lack: return
    if os.environ.get('PN_TABLES_REQUIRED') == '1': raise AssertionError(f'{NEEDS} ({len(lack)} are not in the store, e.g. {lack[0]}; PN_TABLES_REQUIRED=1)')
    raise unittest.SkipTest(NEEDS)


def table(title_id, name):
    """For tests: the file the lookup reads for a game of this tree (call need() first)"""
    return game.table_path(REPO / 'games' / title_id, name)


def profile_copy(title_id, dst):
    """For tests that hand a profile folder to code that reads it by path (the app's Java): a copy of games/<title ID>/ in dst with its large tables
    as the lookup reads them (call need() first) → dst"""
    dst = Path(dst)
    shutil.copytree(REPO / 'games' / title_id, dst, dirs_exist_ok=True)
    for n in LARGE:
        f = table(title_id, n)
        if f.is_file() and not (dst / n).is_file(): shutil.copyfile(f, dst / n)
    return dst


def every(name):
    """For tests: [(profile folder, file)] of every game of this tree that has the table, in its folder or named by its manifest, by title ID (call need() first)"""
    named = {g for g, n, _, _ in wanted(REPO) if n == name}
    return [(d, table(d.name, name)) for d in sorted((REPO / 'games').iterdir())
            if ID.fullmatch(d.name) and ((d / name).is_file() or d.name in named)]


# ---- for maintainers: out of the tree and back

def write_manifest(tree, g, rows):
    f = Path(tree) / MANIFESTS / f'{g}.tsv'
    if not rows:
        if f.exists(): f.unlink()
        return
    f.parent.mkdir(parents=True, exist_ok=True)
    with open(f, 'w', encoding='utf-8', newline='\n') as h: h.write(HEAD + '\n' + ''.join(f'{n}\t{b}\t{s}\n' for n, (b, s) in sorted(rows.items())))


def status(tree, say=print):
    tree = Path(tree)
    store, rows, own = game.tables_store(tree), wanted(tree), tracked(tree)
    size = lambda p: (tree / p).stat().st_size if (tree / p).is_file() else 0
    say(f'tree      {len(own)} large tables in games/ ({sum(size(p) for p, _ in own) / 1e6:.1f} MB), of {len({p.split("/")[1] for p, _ in own})} games: they await a sweep')
    say(f'manifests {len(rows)} tables of {len({g for g, _, _, _ in rows})} games named in {MANIFESTS} ({sum(s for _, _, _, s in rows) / 1e6:.1f} MB)')
    there = [r for r in rows if has(store, r[2], r[1], r[3])]
    files = [f for f in store.glob('*/*') if f.is_file()] if store.is_dir() else []
    named = {(b, n) for _, n, b, _ in rows}
    say(f'store     {store}: {len(there)} of the {len(rows)} named tables are there, {len(rows) - len(there)} missing; '
        f'{len(files)} files, {sum(f.stat().st_size for f in files) / 1e6:.1f} MB, {sum(1 for f in files if (f.parent.name, f.name) not in named)} of them named by no manifest of this tree')
    both = sorted(f'{g}/{n}' for g, n, _, _ in rows if (tree / 'games' / g / n).exists())
    if both: say(f'both      {len(both)} tables are in games/ and named by a manifest (the folder\'s own file is the one read): {" ".join(both[:8])}{" ..." if len(both) > 8 else ""}')
    if len(rows) != len(there): say('          python3 scripts/tables.py get fetches the missing ones')
    return 0


def sweep(tree, only=None, base='origin/dev', dry=False, say=print):
    """Every large table tracked in games/ out of the tree: bytes into the store, the manifest row, then out of the index and the folder. All staged.
    A table goes only when it is committed, unchanged, and the same at base: then its blob is in the history every clone can fetch from"""
    tree = Path(tree)
    if not checkout(tree): raise Problem(f'{tree} is no git checkout: a sweep works on tracked files')
    own = tracked(tree, only)
    if dry:
        say(f'{len(own)} large tables of {len({p.split("/")[1] for p, _ in own})} games await a sweep (python3 scripts/tables.py sweep)' if own else 'no large table awaits a sweep')
        return 1 if own else 0
    if not own: say('no large table is tracked in games/: nothing to sweep'); return 0
    if git(tree, 'rev-parse', '-q', '--verify', base + '^{commit}', check=False).returncode:
        raise Problem(f'no revision {base}: name the branch the tables have landed on with --base (a table is swept only when its blob is in that history)')
    at = lambda rev: {l.split('\t', 1)[1]: (l.split()[2], l.split()[3]) for l in git(tree, 'ls-tree', '-r', '-l', '-z', rev, '--', 'games').stdout.decode().split('\0') if l}
    head, landed = at('HEAD'), at(base)   # {path: (blob id, bytes)}
    changed = {l[3:] for l in git(tree, 'status', '--porcelain', '-z', '--', 'games').stdout.decode().split('\0') if l}
    dirty = [p for p, b in own if head.get(p, ('',))[0] != b or p in changed]
    if dirty: raise Problem(f'{len(dirty)} large tables have changes that are not committed (e.g. {dirty[0]}): commit them first; nothing was changed')
    wait = [(p, b) for p, b in own if landed.get(p, ('',))[0] != b]
    take = [(p, b) for p, b in own if landed.get(p, ('',))[0] == b]
    store = game.tables_store(tree); store.mkdir(parents=True, exist_ok=True)
    objects, rows, total = Objects(tree), {}, 0
    try:
        for p, b in take:
            _, g, n = p.split('/')
            s = int(head[p][1])
            if not has(store, b, n, s): put(store, b, n, s, lambda f: objects.copy(b, f))
            rows.setdefault(g, dict(game.table_rows(g, tree)))[n] = (b, s); total += s
    finally: objects.close()
    for g, r in rows.items(): write_manifest(tree, g, r)
    if take:
        git(tree, 'rm', '-q', '--pathspec-from-file=-', '--pathspec-file-nul', data='\0'.join(p for p, _ in take).encode())
        git(tree, 'add', '--', *[f'{MANIFESTS}/{g}.tsv' for g in rows])
    for p, _ in wait: say(f'left in the tree: {p} is not the same at {base} (not landed there yet)')
    say(f'swept {len(take)} large tables of {len(rows)} games ({total / 1e6:.1f} MB) out of games/: their rows are in {MANIFESTS}, their bytes in {store}. '
        f'Staged, not committed: look at git status, commit, and open the pull request' + (f'; {len(wait)} left in the tree' if wait else ''))
    return 0


def restore(tree, only=None, urls=None, say=print):
    """The inverse of a sweep: each named table back into games/<title ID>/ and its manifest row removed, staged in a checkout"""
    tree = Path(tree)
    rows = manifests(tree, only)
    if only and (lost := sorted(set(only) - set(rows))): raise Problem(f'no {MANIFESTS} manifest of {" ".join(lost)}')
    if not rows: say('no table manifest: nothing to restore'); return 0
    if get(tree, only, urls, say): return 1
    store, back, kept, gone, total = game.tables_store(tree), [], [], [], 0
    for g, r in rows.items():
        for n, (b, s) in sorted(r.items()):
            dst = tree / 'games' / g / n
            if dst.exists(): kept.append(f'games/{g}/{n}'); continue   # the folder's own file is the table: only the row goes
            if not dst.parent.is_dir(): raise Problem(f'{MANIFESTS}/{g}.tsv: no profile games/{g}')
            tmp = dst.with_name(n + '.restore.tmp')
            shutil.copyfile(store / b / n, tmp)
            if blob_id(tmp) != b: tmp.unlink(); raise Problem(f'{g}/{n}: the stored file has other bytes than {MANIFESTS}/{g}.tsv names: delete {store / b / n} and run python3 scripts/tables.py get')
            os.chmod(tmp, 0o644); os.replace(tmp, dst); back.append(f'games/{g}/{n}'); total += s
        write_manifest(tree, g, {}); gone.append(f'{MANIFESTS}/{g}.tsv')
    if (tree / MANIFESTS).is_dir() and not any((tree / MANIFESTS).iterdir()): (tree / MANIFESTS).rmdir()
    if checkout(tree):
        if back: git(tree, 'add', '--pathspec-from-file=-', '--pathspec-file-nul', data='\0'.join(back).encode())
        git(tree, 'rm', '-q', '--cached', '--ignore-unmatch', '--pathspec-from-file=-', '--pathspec-file-nul', data='\0'.join(gone).encode())
    say(f'restored {len(back)} large tables of {len(rows)} games ({total / 1e6:.1f} MB) into games/ and removed their manifests'
        + (f'; {len(kept)} were in the tree already' if kept else '') + ('. Staged, not committed' if checkout(tree) else ''))
    return 0


def main(argv):
    ap = argparse.ArgumentParser(description='The three large generated tables of a game, kept out of the working tree (peanuts-docs/development/tables.md)')
    sub = ap.add_subparsers(dest='cmd', required=True)
    p = sub.add_parser('get', help='fill the store with the tables the manifests name'); p.add_argument('--only', action='append', metavar='TITLE_ID'); p.add_argument('--for', dest='tree', metavar='TREE'); p.add_argument('--from', dest='urls', action='append', metavar='URL')
    p = sub.add_parser('check', help='every named table is in the store'); p.add_argument('--release', action='store_true')
    p = sub.add_parser('path', help='the file the lookup reads'); p.add_argument('title_id'); p.add_argument('name')
    p = sub.add_parser('paths', help='every named table read from the store, for the APK build'); p.add_argument('title_id', nargs='*')
    sub.add_parser('status', help='tree, manifests, store, and what awaits a sweep')
    p = sub.add_parser('sweep', help='maintainers: the large tables tracked in games/ leave the tree'); p.add_argument('--check', action='store_true'); p.add_argument('--base', default='origin/dev'); p.add_argument('title_id', nargs='*')
    p = sub.add_parser('restore', help='maintainers: the tables back into games/'); p.add_argument('--all', action='store_true'); p.add_argument('--from', dest='urls', action='append', metavar='URL'); p.add_argument('title_id', nargs='*')
    a = ap.parse_args(argv)
    try:
        if a.cmd == 'get': return get(Path(a.tree).resolve() if a.tree else REPO, set(a.only) if a.only else None, a.urls)
        if a.cmd == 'check':
            bad = check(REPO, a.release)
            for l in bad: print(f'[RED] {l}')
            return 1 if bad else 0
        if a.cmd == 'path': print(game.table_path(REPO / 'games' / a.title_id, a.name)); return 0
        if a.cmd == 'paths':
            rows, bad = paths(REPO, set(a.title_id) or None)
            for l in bad: print(l, file=sys.stderr)
            if bad: return 1
            sys.stdout.write(''.join(f'{g}\t{n}\t{f}\n' for g, n, f in rows)); return 0
        if a.cmd == 'status': return status(REPO)
        if a.cmd == 'sweep': return sweep(REPO, set(a.title_id) or None, a.base, a.check)
        if a.cmd == 'restore':
            if bool(a.all) == bool(a.title_id): ap.error('restore takes title IDs or --all')
            return restore(REPO, None if a.all else set(a.title_id), a.urls)
    except Problem as e:
        print(f'[RED] tables.py: {e}', file=sys.stderr); return 1
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
