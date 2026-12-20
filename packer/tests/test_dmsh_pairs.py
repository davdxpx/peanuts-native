"""Both shader-pair tables must feed the shader build's pairs and the profile's inputs digest (#283, #276)."""
import ast
import collections
import os
from pathlib import Path
import sys
import tempfile
import types
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import dmsh_chain


def builder():
    # Use the production function as vk_android_build.py takes it: by name from the file's source.
    tree = ast.parse((TOOLS / 'dmsh_build.py').read_text())
    ns = dict(collections=collections, os=os)
    exec(compile(ast.Module(body=[n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == 'load_pairs'],
                            type_ignores=[]), str(TOOLS / 'dmsh_build.py'), 'exec'), ns)
    return ns


class Pairing(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.profile = self.root / 'profile'; self.profile.mkdir()
        self.package = self.root / 'shader/pkg'; self.package.mkdir(parents=True)
        self.g = types.SimpleNamespace(table=lambda n: self.profile / n, rows=[])
        self.g.table('shader_pairs.tsv').write_text('# BNSH\nv\tf0\n')
        self.extra = self.package.parent / 'pso_pairs.tsv'
        self.extra.write_text('# BAHS\nv\tf1\nv\tf6\nv\tf1\n\n')
        self.ns = builder()
        self.ns.update(PAIRS=self.ns['load_pairs'](self.g, self.package))

    def test_split_fallback_union_and_defaults(self):
        self.assertEqual(self.ns['PAIRS'], {'v': {'f0', 'f1', 'f6'}})

    def test_profile_table_wins_and_optional_table(self):
        self.g.table('pso_pairs.tsv').write_text('v\tf6\n')
        self.assertEqual(self.ns['load_pairs'](self.g, self.package), {'v': {'f0', 'f6'}})
        self.g.table('pso_pairs.tsv').unlink(); self.extra.unlink()
        self.assertEqual(self.ns['load_pairs'](self.g, self.package), {'v': {'f0'}})

    def test_profile_input_stamp_changes(self):
        missing = dmsh_chain.inputs(self.g)
        self.g.table('pso_pairs.tsv').write_text('v\tf6\n')
        present = dmsh_chain.inputs(self.g)
        self.g.table('pso_pairs.tsv').write_text('v\tf1\n')
        self.assertNotEqual(missing, present)
        self.assertNotEqual(present, dmsh_chain.inputs(self.g))


if __name__ == '__main__': unittest.main()
