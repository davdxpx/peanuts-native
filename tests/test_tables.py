"""The three large generated tables of a game kept outside the working tree (scripts/tables.py, games/game.py table_path; peanuts-docs/development/tables.md).

The lookup: the folder's own file wins, a profile from elsewhere never borrows, a table kits/tables/<title ID>.tsv names must be in the store with its size or
the tool stops, and a table no manifest names is the folder's path as before (the phone, a build kit, the Builder's packer kit, any older tree), with the
same digests. The tool: get (from the clone's own objects, by blob id from another repository, and for a tree that is no git checkout), sweep and restore
byte for byte, check. And two guards: no new direct path to one of the three tables outside game.py, and no tools.zip rule takes kits/."""
import hashlib
import importlib.util
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / 'scripts'))
import tables  # noqa: E402
import kits  # noqa: E402

GID, OTHER = '0100000000AB0000', '0100000000CD0000'
MAP, PAIRS, PSO = tables.game.LARGE_TABLES
GIT_ENV = {'GIT_AUTHOR_NAME': 'Test', 'GIT_AUTHOR_EMAIL': 'test@example.invalid', 'GIT_COMMITTER_NAME': 'Test', 'GIT_COMMITTER_EMAIL': 'test@example.invalid',
           'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_CONFIG_SYSTEM': os.devnull, 'GIT_CONFIG_NOSYSTEM': '1'}
ENV_OUT = ('DM_TABLES_STORE', 'PN_TABLES_REQUIRED', 'DM_GAMES_DIR', 'DM_GAMES_FIRST', 'DM_GAME', 'XDG_CACHE_HOME')


def git(tree, *args):
    return subprocess.run(['git', *args], cwd=tree, capture_output=True, text=True, check=True, env={**os.environ, **GIT_ENV}).stdout


def blob(data):
    return hashlib.sha1(b'blob %d\0' % len(data) + data).hexdigest()


def load_game(root):
    """games/game.py as a module of the tree at root (its HERE is root/games), not this checkout's. No bytecode: a games/__pycache__ in a fixture clone
    would be an untracked file there (CI does not set PYTHONDONTWRITEBYTECODE)"""
    spec = importlib.util.spec_from_file_location(f'game_{abs(hash(str(root)))}', root / 'games' / 'game.py')
    m = importlib.util.module_from_spec(spec)
    before, sys.dont_write_bytecode = sys.dont_write_bytecode, True
    try: spec.loader.exec_module(m)
    finally: sys.dont_write_bytecode = before
    return m


class Base(unittest.TestCase):
    """A small tree: games/game.py, two profiles with tables, and git when asked"""
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix='tables_'))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        self.addCleanup(self.writable)
        saved = {k: os.environ.pop(k, None) for k in ENV_OUT}
        self.addCleanup(lambda: [os.environ.update({k: v}) for k, v in saved.items() if v is not None])
        os.environ['XDG_CACHE_HOME'] = str(self.tmp / 'cache')
        self.root = self.tmp / 'tree'
        (self.root / 'games').mkdir(parents=True)
        shutil.copy(REPO / 'games/game.py', self.root / 'games/game.py')
        self.data = {GID: {MAP: b'package\tindex\tstage\tdm_ctl_sha16\tsource\nvs.bin\t0\tvertex\t00000000000000aa\tmain\n', PAIRS: b'00000000000000aa\t00000000000000bb\n',
                           PSO: b'S\t00000000000000aa\tvertex\n'},
                     OTHER: {MAP: b'package\tindex\tstage\tdm_ctl_sha16\tsource\n'}}   # a game that never had pairs or a pso_manifest.tsv
        for g, files in self.data.items():
            d = self.root / 'games' / g; d.mkdir()
            (d / 'game.tsv').write_bytes(b'name\tGame\nbuild\tv0\t1.0.0\tmain=' + b'0' * 32 + b'\n')
            for n, b in files.items(): (d / n).write_bytes(b)

    def writable(self):   # the store's files and folders are read-only: rmtree needs them writable
        for p in self.tmp.rglob('*'):
            try: p.chmod(0o755 if p.is_dir() else 0o644)
            except OSError: pass

    def commit(self):
        git(self.root, 'init', '-q', '-b', 'dev', '.')
        git(self.root, 'add', '-A'); git(self.root, 'commit', '-q', '-m', 'profiles')

    def sweep(self):
        return tables.sweep(self.root, base='HEAD', say=lambda *a: None)

    def files(self):
        return {p.relative_to(self.root).as_posix(): p.read_bytes() for p in sorted(self.root.rglob('*')) if p.is_file() and '.git' not in p.parts}


class Lookup(Base):
    def setUp(self):
        super().setUp()
        self.store = self.tmp / 'store'
        os.environ['DM_TABLES_STORE'] = str(self.store)
        self.game = load_game(self.root)

    def keep_out(self, g, name):
        """the table out of its folder: into the store, and its manifest row"""
        b = self.data[g][name]
        (self.store / blob(b)).mkdir(parents=True, exist_ok=True); (self.store / blob(b) / name).write_bytes(b)
        rows = dict(self.game.table_rows(g, self.root)); rows[name] = (blob(b), len(b))
        tables.write_manifest(self.root, g, rows)
        (self.root / 'games' / g / name).unlink()
        return self.store / blob(b) / name

    def test_not_named_is_the_folder_path(self):
        """no manifest (the phone, a build kit, the Builder's packer kit, any older tree): every name is the folder's path, there or not"""
        for g in (GID, OTHER):
            for n in tables.game.LARGE_TABLES + ('pso_pairs.tsv', 'game.tsv'):
                self.assertEqual(self.game.table_path(self.root / 'games' / g, n), self.root / 'games' / g / n)
                self.assertEqual(self.game.Game(self.root / 'games' / g).table(n), self.root / 'games' / g / n)
        self.assertFalse(self.game.table_path(self.root / 'games' / OTHER, PSO).exists(), 'a table the game never had reads as missing, as before')

    def test_not_named_keeps_every_digest(self):
        """the most important case: without a manifest the inputs digest of each game is the one the old lookup (self.dir / name) gives"""
        sys.path.insert(0, str(REPO / 'packer'))
        import dmsh_chain
        for g in (GID, OTHER):
            new = dmsh_chain.inputs(self.game.Game(self.root / 'games' / g))
            with mock.patch.object(self.game.Game, 'table', lambda s, n: s.dir / n):
                old = dmsh_chain.inputs(self.game.Game(self.root / 'games' / g))
            self.assertEqual(new, old, g)
        # and with the tables kept out, the same digest again
        before = dmsh_chain.inputs(self.game.Game(self.root / 'games' / GID))
        for n in (MAP, PAIRS, PSO): self.keep_out(GID, n)
        self.assertEqual(dmsh_chain.inputs(self.game.Game(self.root / 'games' / GID)), before)

    def test_named_is_the_store_file(self):
        f = self.keep_out(GID, MAP)
        self.assertEqual(self.game.table_path(self.root / 'games' / GID, MAP), f)
        self.assertEqual(self.game.Game(self.root / 'games' / GID).table(MAP).read_bytes(), self.data[GID][MAP])
        self.assertEqual(f.name, MAP, 'the store file keeps the table\'s name')
        self.assertEqual(self.game.table_path(self.root / 'games' / GID, PAIRS), self.root / 'games' / GID / PAIRS, 'a table the manifest does not name: the folder\'s')

    def test_own_file_wins(self):
        """a pull request's own table beats the manifest's, even with other bytes"""
        self.keep_out(GID, MAP)
        (self.root / 'games' / GID / MAP).write_bytes(b'# changed by a pull request\n')
        self.assertEqual(self.game.table_path(self.root / 'games' / GID, MAP), self.root / 'games' / GID / MAP)
        shutil.rmtree(self.store)
        self.assertEqual(self.game.table_path(self.root / 'games' / GID, MAP), self.root / 'games' / GID / MAP, 'and needs no store')

    def test_a_profile_from_elsewhere_never_borrows(self):
        """a provisional or overlay profile (DM_GAMES_DIR, a copy) with the same title ID reads its own folder only"""
        self.keep_out(GID, MAP)
        other = self.tmp / 'provisional' / GID; other.mkdir(parents=True)
        shutil.copy(self.root / 'games' / GID / 'game.tsv', other / 'game.tsv')
        self.assertEqual(self.game.table_path(other, MAP), other / MAP)
        self.assertFalse(self.game.table_path(other, MAP).exists())

    def test_named_and_absent_stops(self):
        f = self.keep_out(GID, MAP)
        f.unlink()
        with self.assertRaises(SystemExit) as e: self.game.table_path(self.root / 'games' / GID, MAP)
        self.assertEqual(str(e.exception), f'[RED] {GID}/{MAP} is not here (kits/tables/{GID}.tsv names it): run python3 scripts/tables.py get')
        with self.assertRaises(SystemExit): self.game.Game(self.root / 'games' / GID).table(MAP)
        f.write_bytes(self.data[GID][MAP])   # a get later: found, nothing was remembered
        self.assertEqual(self.game.table_path(self.root / 'games' / GID, MAP), f)

    def test_named_and_another_size_stops(self):
        f = self.keep_out(GID, PAIRS)
        f.write_bytes(self.data[GID][PAIRS][:-3])
        with self.assertRaises(SystemExit) as e: self.game.table_path(self.root / 'games' / GID, PAIRS)
        self.assertIn('is not here', str(e.exception)); self.assertIn(f'not {len(self.data[GID][PAIRS])}', str(e.exception))

    def test_named_and_other_bytes_stops(self):
        """a stored file with the manifest's size and other bytes (a disk fault, an edit by hand) stops the tool too: the lookup hashes what it returns"""
        f = self.keep_out(GID, MAP)
        f.write_bytes(self.data[GID][MAP].replace(b'vertex', b'pixel!'))
        self.assertEqual(f.stat().st_size, len(self.data[GID][MAP]))
        with self.assertRaises(SystemExit) as e: self.game.table_path(self.root / 'games' / GID, MAP)
        self.assertTrue(str(e.exception).startswith(f'[RED] {GID}/{MAP}: the stored file '), str(e.exception))
        self.assertIn('other bytes', str(e.exception))
        f.write_bytes(self.data[GID][MAP])
        self.assertEqual(self.game.table_path(self.root / 'games' / GID, MAP), f)

    def test_store_folder_gone_stops(self):
        self.keep_out(GID, PSO)
        os.environ['DM_TABLES_STORE'] = str(self.tmp / 'nowhere')
        with self.assertRaises(SystemExit): self.game.table_path(self.root / 'games' / GID, PSO)

    def test_a_bad_manifest_row_stops(self):
        tables.write_manifest(self.root, GID, {MAP: ('x' * 40, 3)})
        with self.assertRaises(SystemExit) as e: self.game.table_rows(GID, self.root)
        self.assertIn('not a row of a large table', str(e.exception))

    def test_default_store(self):
        os.environ.pop('DM_TABLES_STORE')
        self.assertEqual(self.game.tables_store(self.root), self.tmp / 'cache' / 'peanuts-native' / 'tables', 'no git checkout: the user\'s cache')
        self.commit()
        self.assertEqual(self.game.tables_store(self.root), self.root / '.git' / 'peanuts-tables')
        git(self.root, 'worktree', 'add', '-q', '--detach', str(self.tmp / 'linked'))
        self.assertEqual(self.game.tables_store(self.tmp / 'linked').resolve(), (self.root / '.git' / 'peanuts-tables').resolve(), 'one store for every linked worktree')


class Tool(Base):
    def test_sweep_then_restore_byte_for_byte(self):
        self.commit()
        before = self.files()
        self.assertEqual(tables.sweep(self.root, base='HEAD', dry=True, say=lambda *a: None), 1, 'sweep --check: four tables wait')
        self.assertEqual(self.sweep(), 0)
        self.assertEqual(tables.sweep(self.root, base='HEAD', dry=True, say=lambda *a: None), 0)
        self.assertFalse(any((self.root / 'games' / g / n).exists() for g in self.data for n in self.data[g]))
        rows = (self.root / 'kits/tables' / f'{GID}.tsv').read_text().splitlines()
        self.assertEqual(rows[0], tables.HEAD)
        self.assertEqual(rows[1:], [f'{n}\t{blob(b)}\t{len(b)}' for n, b in sorted(self.data[GID].items())])
        status = git(self.root, 'status', '--porcelain')
        self.assertIn(f'D  games/{GID}/{MAP}', status); self.assertIn(f'A  kits/tables/{GID}.tsv', status)
        store = self.root / '.git' / 'peanuts-tables'
        self.assertTrue(all((store / blob(b) / n).read_bytes() == b for g in self.data for n, b in self.data[g].items()))
        self.assertFalse(os.access(store / blob(self.data[GID][MAP]) / MAP, os.W_OK), 'read-only')
        self.assertEqual(tables.check(self.root, say=lambda *a: None), [])
        git(self.root, 'commit', '-q', '-m', 'sweep')
        self.assertEqual(tables.restore(self.root, say=lambda *a: None), 0)
        self.assertEqual(self.files(), before, 'every table back byte for byte, every manifest gone')
        self.assertEqual(git(self.root, 'diff', '--cached', '--stat', 'HEAD~1'), '', 'the index is the tree before the sweep')

    def test_sweep_leaves_what_is_not_landed_or_not_committed(self):
        self.commit()
        git(self.root, 'branch', 'landed')
        (self.root / 'games' / GID / MAP).write_bytes(b'# new\n'); git(self.root, 'commit', '-qam', 'new map')
        self.assertEqual(tables.sweep(self.root, base='landed', say=lambda *a: None), 0)
        self.assertTrue((self.root / 'games' / GID / MAP).is_file(), 'a table that is not the same on the base stays: its blob is in no history others have')
        self.assertFalse((self.root / 'games' / GID / PAIRS).exists())
        (self.root / 'games' / OTHER / MAP).write_bytes(b'# dirty\n')
        git(self.root, 'commit', '-q', '-m', 'sweep')
        (self.root / 'games' / GID / MAP).write_bytes(b'# dirty\n')
        with self.assertRaises(tables.Problem): tables.sweep(self.root, base='HEAD', say=lambda *a: None)

    def test_get_from_the_clone_objects(self):
        self.commit(); self.sweep(); git(self.root, 'commit', '-q', '-m', 'sweep')
        store = self.root / '.git' / 'peanuts-tables'
        self.writable(); shutil.rmtree(store)
        self.assertEqual(len(tables.check(self.root, say=lambda *a: None)), 1, 'the store is not there')
        said = []
        self.assertEqual(tables.get(self.root, say=said.append), 0)
        self.assertIn('4 blobs from this clone', said[-1])
        self.assertEqual(tables.check(self.root, release=True, say=lambda *a: None), [])
        self.assertEqual(load_game(self.root).Game(self.root / 'games' / GID).table(MAP).read_bytes(), self.data[GID][MAP])

    def test_get_by_blob_id_from_another_repository(self):
        """a clone without the blobs (shallow, partial, or a fresh repository holding only the swept tree) fetches them by id from its remote"""
        self.commit(); self.sweep(); git(self.root, 'commit', '-q', '-m', 'sweep')
        shallow = self.tmp / 'shallow'
        git(self.tmp, 'clone', '-q', '--depth', '1', '--no-local', f'file://{self.root}', str(shallow))
        self.assertEqual(git(shallow, 'cat-file', '--batch-check', '--batch-all-objects').count(blob(self.data[GID][MAP])), 0, 'the clone lacks the blob')
        said = []
        self.assertEqual(tables.get(shallow, say=said.append), 0, said)
        self.assertIn('fetched by id', said[-1])
        self.assertEqual(load_game(shallow).Game(shallow / 'games' / GID).table(PSO).read_bytes(), self.data[GID][PSO])
        self.assertEqual(git(shallow, 'status', '--porcelain'), '', 'the checkout is clean')

    def test_get_without_a_checkout(self):
        """a tree from git archive: the store is under the user's cache, the blobs come from the repository given"""
        self.commit(); self.sweep(); git(self.root, 'commit', '-q', '-m', 'sweep')
        export = self.tmp / 'export'; export.mkdir()
        tar = subprocess.run(['git', 'archive', 'HEAD'], cwd=self.root, capture_output=True, check=True).stdout
        subprocess.run(['tar', '-x', '-C', str(export)], input=tar, check=True)
        with self.assertRaises(SystemExit): load_game(export).Game(export / 'games' / GID).table(MAP)
        self.assertEqual(tables.get(export, urls=[f'file://{self.root}'], say=lambda *a: None), 0)
        self.assertEqual(load_game(export).Game(export / 'games' / GID).table(MAP), self.tmp / 'cache/peanuts-native/tables' / blob(self.data[GID][MAP]) / MAP)

    def test_get_of_a_blob_nobody_has(self):
        self.commit()
        tables.write_manifest(self.root, GID, {MAP: ('1' * 40, 5)})
        said = []
        self.assertEqual(tables.get(self.root, urls=[f'file://{self.root}'], say=said.append), 1)
        self.assertTrue(any(l.startswith(f'[RED] {GID}/{MAP}: blob 1111') for l in said), said)

    def test_get_only_of_an_unknown_title_id(self):
        self.commit(); self.sweep(); git(self.root, 'commit', '-q', '-m', 'sweep')
        said = []
        self.assertEqual(tables.get(self.root, only={'0100000000EF0000'}, say=said.append), 1, 'a typo is no success')
        self.assertTrue(said[-1].startswith('[RED] no kits/tables manifest of 0100000000EF0000'), said)
        self.assertEqual(tables.get(self.root, only={GID, '0100000000EF0000'}, say=lambda *a: None), 1)
        self.assertEqual(tables.get(self.root, only={GID}, say=lambda *a: None), 0)

    def test_paths_as_gradle_runs_it(self):
        """app/build.gradle runs python3 scripts/tables.py paths <nxGames>: the store's files, and exit 1 with a [RED] line when one has other bytes"""
        self.commit(); self.sweep(); git(self.root, 'commit', '-q', '-m', 'sweep')
        (self.root / 'scripts').mkdir(); shutil.copy(REPO / 'scripts/tables.py', self.root / 'scripts/tables.py')
        os.environ['DM_TABLES_STORE'] = str(self.tmp / 'store')
        self.assertEqual(tables.get(self.root, say=lambda *a: None), 0)
        run = lambda: subprocess.run([sys.executable, str(self.root / 'scripts/tables.py'), 'paths', GID, OTHER], capture_output=True, text=True,
                                     env={**os.environ, 'PYTHONDONTWRITEBYTECODE': '1'})
        r = run()
        self.assertEqual((r.returncode, r.stderr), (0, ''))
        f = self.tmp / 'store' / blob(self.data[GID][PAIRS]) / PAIRS
        self.assertIn(f'{GID}\t{PAIRS}\t{f}', r.stdout.splitlines())
        self.assertEqual(len(r.stdout.splitlines()), 4)
        f.chmod(0o644); f.write_bytes(b'x' * f.stat().st_size)
        r = run()
        self.assertEqual(r.returncode, 1)
        self.assertTrue(r.stderr.startswith(f'[RED] {GID}/{PAIRS}: the stored file '), r.stderr)
        self.assertEqual(r.stdout, '')

    def test_check(self):
        self.commit(); self.sweep(); git(self.root, 'commit', '-q', '-m', 'sweep')
        store = self.root / '.git' / 'peanuts-tables'
        f = store / blob(self.data[GID][PAIRS]) / PAIRS
        f.chmod(0o644); f.write_bytes(b'x' * f.stat().st_size)   # same size, other bytes
        self.assertEqual(tables.check(self.root, say=lambda *a: None), [], 'sizes only')
        self.assertEqual(len(tables.check(self.root, release=True, say=lambda *a: None)), 1, 'with --release the bytes too')
        f.unlink()
        self.assertEqual(tables.check(self.root, say=lambda *a: None), [f'{GID}/{PAIRS} is not in the store (kits/tables/{GID}.tsv names it): run python3 scripts/tables.py get'])
        (self.root / 'games' / OTHER / MAP).write_bytes(b'# a new table\n'); git(self.root, 'add', '-A')
        self.assertTrue(any('is in the tree' in l for l in tables.check(self.root, release=True, say=lambda *a: None)), 'a release wants every table swept')
        os.environ['DM_TABLES_STORE'] = str(self.tmp / 'elsewhere')
        self.assertTrue(any(l.startswith('DM_TABLES_STORE is set') for l in tables.check(self.root, release=True, say=lambda *a: None)))

    def test_need(self):
        with mock.patch.object(tables, 'wanted', lambda tree, only=None: [(GID, MAP, '1' * 40, 5)]):
            with self.assertRaises(unittest.SkipTest) as e: tables.need(GID)
            self.assertEqual(str(e.exception), 'needs the large tables: python3 scripts/tables.py get')
            os.environ['PN_TABLES_REQUIRED'] = '1'
            with self.assertRaises(AssertionError): tables.need(GID)


class Guards(unittest.TestCase):
    # a direct path to one of the three tables of a profile folder bypasses the lookup (games/game.py table_path); these are the split's own OUTPUT tables,
    # a test's fixture folder, and the tool itself
    ALLOWED = {('scripts/pack_android.py', "map_keys(tmp / 'shader_map.tsv')"), ('scripts/pack_android.py', "str(tmp / f) for f in ('shader_map.tsv'"),
               ('engine/peanuts/mods/mod_shaders.py', "split_dir / 'shader_map.tsv'"), ('engine/peanuts/reuse/shader_reuse.py', "Path(argv[2]).parent / 'shader_map.tsv'")}
    PATH = re.compile(r"""(/\s*|join\([^)]*)['"](shader_map|shader_pairs|pso_manifest)\.tsv['"]""")

    def test_no_direct_path_to_a_large_table(self):
        found = []
        for d in ('scripts', 'packer', 'engine', 'tools', 'games'):
            for f in sorted((REPO / d).rglob('*.py')):
                rel = f.relative_to(REPO).as_posix()
                if '/tests/' in f'/{rel}' or rel == 'games/game.py' or '/third_party/' in f'/{rel}': continue
                for i, line in enumerate(f.read_text(encoding='utf-8', errors='replace').splitlines(), 1):
                    if self.PATH.search(line.split('#')[0]) and not any(rel == a and s in line for a, s in self.ALLOWED):
                        found.append(f'{rel}:{i}: {line.strip()[:160]}')
        self.assertEqual(found, [], 'read a large table through games/game.py table_path (g.table(name)), or add the line here when it is the split\'s own output')

    def test_no_tools_zip_rule_takes_kits(self):
        """the manifests stay out of every tools.zip, so a phone and the Builder's packer kit never see one and keep the old path"""
        r = kits.rules(REPO)
        for mode, scope, p in r['include']:
            for path in ('kits/tables/0100000000AB0000.tsv', 'kits/games/0100000000AB0000.tsv'):
                self.assertFalse(kits.ant(p.replace('$it', '0100000000AB0000')).match(path), f'{mode} {p}')
        tools = kits.block((REPO / 'app/build.gradle').read_text(encoding='utf-8'), "tasks.register('nxPackTools', Zip)")
        self.assertNotIn('kits/', tools)

    def test_one_list_of_the_three(self):
        self.assertEqual(tables.LARGE, ('shader_map.tsv', 'shader_pairs.tsv', 'pso_manifest.tsv'))
        self.assertTrue(set(kits.SHADER_TABLES) & set(tables.LARGE) <= {'shader_map.tsv', 'shader_pairs.tsv'})


if __name__ == '__main__':
    unittest.main()
