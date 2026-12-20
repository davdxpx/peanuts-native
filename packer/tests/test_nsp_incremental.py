"""NSP script reuse across derived and provisional builds. Real fingerprints and mock tool runs; no game files or Xcode needed."""
import collections
import importlib.util
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest import mock

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / 'games')); sys.path.insert(0, str(REPO / 'packer'))
import game, nacp, profile_guess
spec = importlib.util.spec_from_file_location('build_ipa_from_nsp', REPO / 'scripts/build_ipa_from_nsp.py')
nsp = importlib.util.module_from_spec(spec); spec.loader.exec_module(nsp)
nsp.pg, nsp.nacp = profile_guess, nacp   # main sets them

TID = 0x0100AAAA00000000
BID, BID2 = 'ab' * 16, 'cd' * 16


def nso(path, bid):   # an NSO header: the build ID at +0x40
    path.parent.mkdir(parents=True, exist_ok=True); path.write_bytes(b'NSO0' + bytes(0x3c) + bytes.fromhex(bid) + bytes(0x50))


def control(path, disp):   # control.nacp with the display version at 0x3060
    path.parent.mkdir(parents=True, exist_ok=True); path.write_bytes(bytes(0x3060) + disp.encode().ljust(0x10, b'\0') + bytes(0xa0))


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp()).resolve(); self.addCleanup(shutil.rmtree, self.tmp)
        self.src = self.tmp / 'games' / f'{TID:016X}'; self.src.mkdir(parents=True)
        (self.src / 'game.tsv').write_text('\n'.join([f'title_id\t{TID:016X}', f'program_id\t{TID:016X}', 'name\tTest Game', 'modules\tmain', 'app_category\tpublic.app-category.games',
                                                      'romfs_marker\ta/b', f'build\tv0\t1.0.0\tmain={BID}', 'package\tv0', 'shader_versions\tv0']) + '\n')
        (self.src / 'shader_map.tsv').write_text('# registered\npkg.bin\t0\tvertex\tregistered\tx\n')
        (self.src / 'shader_facts_manual.tsv').write_text('k\t{"manual": 1}\n')
        (self.src / 'pso_manifest.tsv').write_text('S\tk\tvertex\n')
        (self.src / 'dmsh_chain.h').write_text('#define DMSH_CHAIN "old"\n')
        self.ex = self.tmp / 'extract/v65536'; nso(self.ex / 'ExeFS/main', BID2); control(self.ex / 'control.nacp', '1.1.0')
        (self.ex / 'RomFS').mkdir(); (self.ex / 'RomFS/a.bin').write_bytes(b'romfs')
        self.pdir = self.tmp / 'derived' / f'{TID:016X}'
        for cm in (mock.patch.dict(os.environ, {'DM_GAMES_DIR': str(self.tmp / 'games')}), mock.patch.object(nsp, 'PROG', mock.Mock()), mock.patch.object(nsp, 'say', lambda m: None)):
            cm.__enter__(); self.addCleanup(cm.__exit__, None, None, None)

    def derive(self, ver='v65536', mods=('main',), app=None):
        return nsp.derive_profile(game.Game(self.src), self.pdir, ver, self.ex, list(mods), app)


class DeriveProfile(Base):
    def later_stages(self):   # what refine_after_rewrite and the shader split write into the derived profile
        nsp.set_keys(game.Game(self.pdir), {'mem_used': ('0x4800000', 'rewritten modules')}, 'After the rewrite')
        (self.pdir / 'shader_map.tsv').write_text('# split\npkg.bin\t0\tvertex\tderived\tx\n')

    def assert_kept(self):
        self.assertEqual(game.Game(self.pdir).get('mem_used'), '0x4800000')
        self.assertIn('derived', (self.pdir / 'shader_map.tsv').read_text())

    def assert_fresh(self):
        self.assertNotIn('mem_used', [k for k, _ in game.Game(self.pdir).rows])
        self.assertFalse((self.pdir / 'shader_map.tsv').exists())

    def test_unchanged_inputs_keep_later_stages(self):
        self.assertEqual(self.derive(), '1.1.0')
        self.later_stages()
        self.assertEqual(self.derive(), '1.1.0')
        self.assert_kept()
        self.assertEqual(game.Game(self.pdir).builds()['v65536']['main'], BID2)
        self.assertEqual(self.derive(), '1.1.0'); self.assert_kept()   # still kept on a third run

    def test_changed_inputs_derive_again(self):
        changes = {
            'source game.tsv': lambda: (self.src / 'game.tsv').write_text((self.src / 'game.tsv').read_text() + 'pad_layout\tfull\n'),
            'source manual table': lambda: (self.src / 'shader_facts_manual.tsv').write_text('k\t{"manual": 2}\n'),
            'source chain header': lambda: (self.src / 'dmsh_chain.h').write_text('#define DMSH_CHAIN "new"\n'),
            'new source file': lambda: (self.src / 'bf_want.tsv').write_text('# new\n'),
            'main build': lambda: nso(self.ex / 'ExeFS/main', 'ef' * 16),
            'display version': lambda: control(self.ex / 'control.nacp', '1.2.0'),
        }
        for what, change in changes.items():
            with self.subTest(what):
                self.derive(); self.later_stages(); self.derive(); self.assert_kept()
                change(); self.derive(); self.assert_fresh()
                for p in self.src.iterdir():
                    if p.name not in nsp.DERIVED_SKIP: self.assertEqual((self.pdir / p.name).read_bytes(), p.read_bytes())
        self.assertEqual(game.Game(self.pdir).builds()['v65536'], {'display': '1.2.0', 'main': 'ef' * 16})

    def test_changed_arguments_derive_again(self):
        nso(self.ex / 'ExeFS/sdk', BID)   # in the build row only when the modules name it
        for what, kw in (('version', {'ver': 'v131072'}), ('modules', {'mods': ('main', 'sdk')}), ('title', {'app': 0x0100AAAA00FFF000})):
            with self.subTest(what):
                self.derive(); self.later_stages(); self.derive(); self.assert_kept()
                self.derive(**kw); self.assert_fresh()
        self.assertEqual(game.Game(self.pdir).title_id, 0x0100AAAA00FFF000)

    def test_removed_source_file_goes(self):
        self.derive(); self.later_stages(); self.derive(); self.assert_kept()
        (self.src / 'pso_manifest.tsv').unlink(); self.derive()
        self.assertFalse((self.pdir / 'pso_manifest.tsv').exists()); self.assert_fresh()

    def test_edited_copy_is_kept_until_inputs_change(self):   # the stored digest is of the inputs, not of the derived files
        self.derive(); (self.pdir / 'pso_manifest.tsv').write_text('S\tk2\tpixel\n'); self.derive()
        self.assertEqual((self.pdir / 'pso_manifest.tsv').read_text(), 'S\tk2\tpixel\n')

    def test_shader_only_derivation_preserves_builds_and_registered_patch_file(self):
        source = self.src / 'game.tsv'
        source.write_text(source.read_text() + f'build\tv65536\t1.1.0\tmain={BID2}\nshader_versions\tv0 v65536\n')
        patch = self.src / 'patches.py'; patch.write_text(f'CUTS = {{"{BID}": []}}\n')
        g = game.Game(self.src)
        nsp.derive_profile(g, self.pdir, 'v65536', self.ex, ['main'], shader_only=True)
        derived = game.Game(self.pdir)
        self.assertEqual(derived.rows, g.rows)
        self.assertEqual(derived.builds(), g.builds())
        self.assertTrue((self.pdir / 'patches.py').is_symlink())
        self.assertEqual((self.pdir / 'patches.py').resolve(), patch.resolve())
        derived.table('shader_map.tsv').write_text('generated DLC shader rows\n')
        nsp.derive_profile(g, self.pdir, 'v65536', self.ex, ['main'], shader_only=True)
        self.assertEqual(derived.table('shader_map.tsv').read_text(), 'generated DLC shader rows\n')

    def test_derived_main_without_frame_step_stubs_keeps_the_games_step(self):
        source = self.src / 'game.tsv'; source.write_text(source.read_text() + 'fps_target\t60\n')
        (self.src / 'patches.py').write_text(f'def frame_step(ctx): pass\nFRAME_STEP = {{"{BID}": frame_step}}\n')   # stubs for the registered main only, never run
        self.derive()
        self.assertEqual(game.Game(self.pdir).get('fps_target'), '0')
        self.assertIn('frame step stubs for other builds only', (self.pdir / 'game.tsv').read_text())
        (self.src / 'patches.py').write_text(f'FRAME_STEP = {{"{BID}": 1, "{BID2}": 2}}\n')   # the derived main has stubs too
        self.derive(); self.assertEqual(game.Game(self.pdir).get('fps_target'), '60')
        (self.src / 'patches.py').write_text('CUTS = {}\n'); self.derive()   # no frame step in the profile
        self.assertEqual(game.Game(self.pdir).get('fps_target'), '60')
        (self.src / 'patches.py').write_text(f'FRAME_STEP = {{"{BID}": 1}}\n'); self.derive()
        nsp.derive_profile(game.Game(self.src), self.pdir, 'v65536', self.ex, ['main'], shader_only=True)   # shader tables only: the settings stay
        self.assertEqual(game.Game(self.pdir).get('fps_target'), '60')

    def test_missing_corrupt_and_duplicate_override_rows_derive_again(self):
        for change in ('missing', 'corrupt', 'override', 'indented override', 'truncated'):
            with self.subTest(change):
                self.derive(); p = self.pdir / 'game.tsv'; original = p.read_text()
                if change == 'missing': broken = original.replace('romfs_marker\ta/b\n', '')
                elif change == 'corrupt': broken = original.replace('romfs_marker\ta/b', 'romfs_marker\tx/y')
                elif change == 'override': broken = 'romfs_marker\tx/y\n' + original
                elif change == 'indented override': broken = ' romfs_marker\tx/y\n' + original
                else: broken = original[:original.index('romfs_marker')]
                p.write_text(broken)
                self.derive()
                self.assertEqual(p.read_text(), original)

    def test_repeated_source_rows_and_computed_additions_are_kept(self):
        p = self.src / 'game.tsv'; p.write_text(p.read_text() + 'extra\tone\nextra\tone\n')
        self.derive(); self.later_stages(); self.derive(); self.assert_kept()
        p = self.pdir / 'game.tsv'; p.write_text(p.read_text().replace('extra\tone\n', '', 1))
        self.derive()
        self.assertEqual(game.Game(self.pdir).values('extra'), [['one'], ['one']])

    def test_provisional_computed_mem_used_grows_shrinks_and_stays_stable(self):
        self.derive(); g = game.Game(self.pdir)
        # These reason comments were written by earlier versions of this script.
        for reason in ('the rewritten modules are larger than the default 64 MB of used memory (Age of Calamity: 66.6 MB → 72 MB)',
                       'used memory for the rewritten modules (above the default 64 MB)',
                       'used memory for the current rewritten modules, at least the default 64 MB'):
            g = nsp.set_keys(g, {'mem_used': ('0x4800000', reason)}, 'After the rewrite')
            with mock.patch.object(nsp.pg, 'mem_used') as used:
                for value in (0x5000000, None, 0x4800000):
                    used.return_value = value
                    g = nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched')
                    self.assertEqual(int(g.get('mem_used'), 0), value or 0x4000000)
                    before = g.table('game.tsv').read_bytes()
                    nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched')
                    self.assertEqual(g.table('game.tsv').read_bytes(), before)

    def test_explicit_mem_used_without_registered_profile_is_kept(self):
        self.derive(); p = self.pdir / 'game.tsv'; p.write_text(p.read_text() + 'mem_used\t0x5800000\n')
        g = game.Game(self.pdir)
        with mock.patch.object(nsp.pg, 'mem_used', side_effect=AssertionError('explicit value must win')):
            self.assertIs(nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched'), g)
            self.assertIs(nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched', game.Game(self.src)), g)

    def test_computed_equal_numeric_value_keeps_bytes(self):
        self.derive()
        g = nsp.set_keys(game.Game(self.pdir), {'mem_used': ('75497472', 'used memory for the current rewritten modules, at least the default 64 MB')}, 'After the rewrite')
        before = g.table('game.tsv').read_bytes()
        with mock.patch.object(nsp.pg, 'mem_used', return_value=0x4800000) as used:
            nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched')
        used.assert_called_once()
        self.assertEqual(g.table('game.tsv').read_bytes(), before)

    def test_derived_replace_failure_preserves_original(self):
        self.derive(); p = self.pdir / 'game.tsv'; before = p.read_bytes()
        with mock.patch.object(nsp.os, 'replace', side_effect=OSError('interrupted replace')):
            with self.assertRaisesRegex(OSError, 'interrupted replace'): self.derive(ver='v131072')
        self.assertEqual(p.read_bytes(), before)

    def test_set_keys_replace_failure_preserves_original(self):
        self.derive(); g = game.Game(self.pdir); before = g.table('game.tsv').read_bytes()
        with mock.patch.object(nsp.os, 'replace', side_effect=OSError('interrupted replace')):
            with self.assertRaisesRegex(OSError, 'interrupted replace'):
                nsp.set_keys(g, {'mem_used': ('0x4800000', 'rewritten modules')}, 'After the rewrite')
        self.assertEqual(g.table('game.tsv').read_bytes(), before)
        self.assertEqual(sorted(p.name for p in self.pdir.iterdir() if p.name.startswith('.game.tsv')), [])

    def test_rewrite_changes_update_auto_mem_used(self):
        self.derive(); g = game.Game(self.pdir); reg = game.Game(self.src)
        with mock.patch.object(nsp.pg, 'mem_used') as used:
            for value in (0x4800000, 0x5000000, None):
                used.return_value = value
                g = nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched', reg)
                self.assertEqual(int(g.get('mem_used'), 0), value or 0x4000000)
                before = g.table('game.tsv').read_bytes()
                self.derive(); g = game.Game(self.pdir)
                g = nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched', reg)
                self.assertEqual(g.table('game.tsv').read_bytes(), before)

    def test_explicit_mem_used_is_kept_and_equal_values_do_not_rewrite(self):
        self.derive(); g = nsp.set_keys(game.Game(self.pdir), {'mem_used': ('75497472', '')}, 'After the rewrite')
        before = g.table('game.tsv').read_bytes()
        with mock.patch.object(nsp.pg, 'mem_used', return_value=0x4800000):
            nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched', game.Game(self.src))
        self.assertEqual(g.table('game.tsv').read_bytes(), before)
        with (self.src / 'game.tsv').open('a') as f: f.write('mem_used\t0x5800000\n')
        self.derive(); g = game.Game(self.pdir)
        with mock.patch.object(nsp.pg, 'mem_used', side_effect=AssertionError('explicit value must win')):
            self.assertIs(nsp.refine_after_rewrite(g, self.ex, self.tmp / 'patched', game.Game(self.src)), g)
        self.assertEqual(g.get('mem_used'), '0x5800000')

    def test_provisional_run_invalidates_derivation(self):
        self.derive()
        key = nsp.derived_key(self.pdir)
        self.assertTrue(key.is_file())
        nsp.set_keys(game.Game(self.pdir), {'mem_alias': ('0x80000000', '')}, 'Heap check')
        fam = {'base': self.tmp / 'base', 'updates': [], 'dlc': [], 'dump': True}
        args = nsp.parse_args([str(self.tmp), '--provisional', '--profile-out', str(self.pdir.parent)])
        with mock.patch.object(nsp, 'find_repo', return_value=REPO), \
             mock.patch.object(nsp, '_importable', return_value=True), mock.patch.object(nsp.shutil, 'which', return_value='/dotnet'), \
             mock.patch.object(nsp, 'scan_dump', return_value=(TID, fam)), \
             mock.patch.object(nsp, 'nsp_versions', side_effect=RuntimeError('profile selected')):
            with self.assertRaisesRegex(RuntimeError, 'profile selected'): nsp.main(args)
        self.assertFalse(key.exists())
        self.derive()
        self.assertFalse(game.Game(self.pdir).values('mem_alias'))


class GuessMarkers(Base):   # write_profile marks the memory rows profile_guess.py sizes by rule; a measured value (set_keys) takes the marker away
    def provisional(self, pool='0xCD500000'):
        G = {'modules': ('main', ''), 'mem_reserve': ('0x100000000', 'main sets a heap'), 'mem_alias': ('0x10000000', ''), 'mem_stack': ('0x10000000', ''),
             'app_pool': (pool, 'the sdk is built for the Switch 2 (spec: Ounce): its 9 GB pool' if pool != '0xCD500000' else ''), 'sys_resource': ('0x0', 'no system resource')}
        F = {'sdk': '1.0', 'program': TID, 'mods': {'main': {'bid': BID}},
             'romfs': {'dirs': collections.Counter(), 'extb': {}, 'exts': {}, 'extc': {}, 'biggest': (5, 'a.bin')}}
        pdir = self.tmp / 'provisional' / f'{TID:016X}'
        with mock.patch.object(nsp.pg, 'guess', return_value=G):
            nsp.write_profile(pdir, TID, {'F': F, 'name': 'Test Game', 'version': 'v0', 'display': '1.0.0', 'survey': 'survey'})
        return game.Game(pdir)

    def lines(self, g): return g.table('game.tsv').read_text(encoding='utf-8').splitlines()

    def above(self, g, key):   # the line right above key's row
        ls = self.lines(g); return ls[[l.split('\t', 1)[0] for l in ls].index(key) - 1]

    def test_defaults_are_not_written_and_rule_sized_rows_are_marked(self):
        g = self.provisional()
        keys = [k for k, _ in g.rows]
        self.assertNotIn('mem_stack', keys); self.assertNotIn('app_pool', keys)   # game.py's KEY_DEFAULTS: stated only when they differ
        self.assertEqual((g.get('mem_stack'), g.get('app_pool')), (game.KEY_DEFAULTS['mem_stack'], game.KEY_DEFAULTS['app_pool']))
        self.assertEqual(self.above(g, 'mem_reserve'), '# guess: main sets a heap')
        self.assertEqual(self.above(g, 'mem_alias'), '# guess')
        self.assertFalse(self.above(g, 'sys_resource').startswith('# guess'))

    def test_a_pool_that_differs_is_written_and_marked(self):
        g = self.provisional(pool='0x240000000')
        self.assertEqual(g.get('app_pool'), '0x240000000')
        self.assertTrue(self.above(g, 'app_pool').startswith('# guess: the sdk is built for the Switch 2'))

    def test_a_measured_value_drops_the_marker(self):
        g = nsp.set_keys(self.provisional(), {'mem_alias': ('0x80000000', 'the game asked for a 1.44 GB heap')}, 'Heap check on the Mac')
        self.assertEqual(self.above(g, 'mem_alias'), '# the game asked for a 1.44 GB heap')
        self.assertEqual(sum(l.startswith('# guess') for l in self.lines(g)), 1)   # mem_reserve's is left

class RewriteWorkers(Base):
    def test_explicit_workers_override_the_automatic_module_budget(self):
        g = game.Game(self.src)
        for value, expected in (('1', '1'), ('3', '3'), ('', '14')):
            with self.subTest(value=value):
                out = self.tmp / f'patched-{value or "auto"}'
                env = {'DM_GAME': str(self.src), 'DM_REWRITE_J': value}
                with mock.patch.object(nsp, 'collect_nros', return_value={}), mock.patch.object(nsp, 'patch_files', return_value=[]), \
                     mock.patch.object(nsp.os, 'cpu_count', return_value=14), mock.patch.object(nsp.time, 'sleep'), \
                     mock.patch.object(nsp.subprocess, 'Popen', return_value=mock.Mock(returncode=0, poll=lambda: 0)) as popen:
                    nsp.rewrite(Path(sys.executable), REPO, self.ex / 'ExeFS', out, env, self.tmp / 'logs', g)
                self.assertEqual(popen.call_args.kwargs['env']['DM_REWRITE_J'], expected)
                self.assertEqual(env['DM_REWRITE_J'], value)

    def test_invalid_workers_fail_before_collecting_modules(self):
        for value in ('0', '-1', 'many'):
            with self.subTest(value=value), mock.patch.object(nsp, 'collect_nros') as collect:
                with self.assertRaisesRegex(nsp.BuildError, 'DM_REWRITE_J must be a positive integer'):
                    nsp.rewrite(Path(sys.executable), REPO, self.ex / 'ExeFS', self.tmp / 'patched',
                                {'DM_REWRITE_J': value}, self.tmp / 'logs', game.Game(self.src))
                collect.assert_not_called()


if __name__ == '__main__': unittest.main()
