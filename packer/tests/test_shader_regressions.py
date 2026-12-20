"""Shader regressions between two builds of a game's shader libraries (tools/shader_regressions.py; GitHub issue #272): a shader that translated in the newest other b-*/ of the same
game and fails now is listed, new keys and shaders that failed before are not, and another game's stamped library is never the previous build. Build reports only: no game files,
translator or Metal needed."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[2]
TOOL = REPO / 'tools/shader_regressions.py'
spec = importlib.util.spec_from_file_location('shader_regressions', TOOL)
sr = importlib.util.module_from_spec(spec); spec.loader.exec_module(sr)

FAIL = 'NotSupportedException: MSL 2.3 image atomics require IGN with a discarded result'


class Base(unittest.TestCase):
    def setUp(self):
        self.lib = Path(tempfile.mkdtemp()); self.addCleanup(shutil.rmtree, self.lib)
        self.mtime = 1_000_000

    def build(self, chain, rows, game=None):   # a library folder with dmsh_build.py's report; each later call is newer
        d = self.lib / ('b-' + chain); d.mkdir()
        (d / sr.REPORT).write_text(json.dumps([{'key': k, 'st': st, 'err': err} for k, st, err in rows]))
        if game: (d / 'inputs.tsv').write_text(f'game\t{game}\ninputs\t0123456789ab\n')
        self.mtime += 10; os.utime(d / sr.REPORT, (self.mtime, self.mtime))

    def tool(self, chain):
        return subprocess.run([sys.executable, str(TOOL), str(self.lib), chain], capture_output=True, text=True)


class Compare(Base):
    def test_lists_only_shaders_that_were_ok(self):
        self.build('old', [('a', 'ok', ''), ('b', 'ok', ''), ('c', 'translation failed', 'x')])
        self.build('new', [('a', 'ok', ''), ('b', 'translation failed', FAIL), ('c', 'translation failed', 'x'), ('d', 'metal failed', 'y')])
        self.assertEqual(sr.compare(str(self.lib), 'new'), ('b-old', [('b', 'translation failed', FAIL)]))
        r = self.tool('new')
        self.assertEqual(r.returncode, 1)
        self.assertEqual(r.stdout.splitlines(), ['shader regressions against b-old: 1', f'[RED] b: translated in b-old, translation failed in b-new: {FAIL}'])

    def test_newest_other_build(self):
        self.build('older', [('a', 'ok', '')])
        self.build('old', [('a', 'translation failed', 'x')])
        self.build('new', [('a', 'translation failed', 'x')])
        self.assertEqual(sr.compare(str(self.lib), 'new'), ('b-old', []))
        self.assertEqual(self.tool('new').returncode, 0)

    def test_other_game_skipped(self):   # one chain version serves every game: only the stamp tells the games apart
        self.build('mine', [('a', 'ok', '')], game='010069C01AB82000')
        self.build('theirs', [('a', 'ok', '')], game='01006000040C2000')
        self.build('new', [('a', 'translation failed', FAIL)], game='010069C01AB82000')
        self.assertEqual(sr.compare(str(self.lib), 'new')[0], 'b-mine')

    def test_nothing_to_compare(self):
        self.build('new', [('a', 'translation failed', FAIL)])
        (self.lib / 'cas').mkdir(); (self.lib / 'b-empty').mkdir()   # dmsh_build.py's compile cache, a folder without a report
        r = self.tool('new')
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertIn('no earlier build', r.stdout)

    def test_no_report(self):
        self.assertEqual(self.tool('new').returncode, 2)


if __name__ == '__main__': unittest.main()
