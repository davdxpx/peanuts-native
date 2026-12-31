"""Unity Post Processing v1's LUT generator gets its two lost constants back, and no other code changes (peanuts-docs/reference/shaders.md), using synthetic code only.

  python3 -m unittest discover -s packer/tests -p test_unity_acescc_lut.py -v
No game inputs are used.
"""
import ast
import os
from pathlib import Path
import re
import struct
import unittest
from unittest import mock

TOOLS = Path(os.path.dirname(os.path.abspath(__file__))).parent
SHA = '4beffc02e07565c3d9ee6e3b33d6f456f4eae4d16fbe2986417b5d9986a00b00'
OFFSETS = (0x148, 0x248, 0x260, 0x278, 0x280, 0x2F8, 0x348)


def load():
    """The function alone, taken from dmsh_build.py's source (that file runs as a script)"""
    tree = ast.parse((TOOLS / 'dmsh_build.py').read_text(encoding='utf-8'))
    fn = [n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == 'unity_acescc_lut']
    ns = {'struct': struct}
    exec(compile(ast.Module(body=fn, type_ignores=[]), 'dmsh_build.py', 'exec'), ns)
    return ns['unity_acescc_lut']


class UnityAcesccLut(unittest.TestCase):
    def test_other_code_is_left_as_it_is(self):
        lut = load()
        for code in (bytes(4304), bytes(4296), bytes(64), b''):
            self.assertEqual(lut(code), code)

    def test_the_matched_shader_gets_seven_words(self):
        lut, code = load(), bytes(4304)
        with mock.patch('hashlib.sha256') as sha:
            sha.return_value.hexdigest.return_value = SHA
            out = lut(code)
        self.assertEqual(len(out), len(code))
        changed = [o for o in range(0, len(code), 8) if out[o:o + 8] != code[o:o + 8]]
        self.assertEqual(changed, list(OFFSETS))
        self.assertEqual(struct.unpack_from('<Q', out, 0x148)[0], 0x010378000007F0FE)

    def test_the_android_build_takes_it(self):
        self.assertIn("'unity_acescc_lut', 'job_for'", (TOOLS / 'vk_android_build.py').read_text(encoding='utf-8'))

    def test_the_rust_builder_makes_the_same_change(self):
        """crates/shader-chain has the same shader and words, and crates/pack-pipeline asks for them: both builders make one library"""
        crates = TOOLS.parent / 'crates'
        rust = (crates / 'shader-chain/src/job.rs').read_text(encoding='utf-8')
        self.assertIn(f'ACESCC_LUT_SHA256: &str = "{SHA}"', rust)
        self.assertIn('ACESCC_LUT_LEN: usize = 4304;', rust)
        table = rust[(start := rust.index('const ACESCC_LUT_WORDS')):rust.index('];', start)]
        words = {int(o, 16): int(w.replace('_', ''), 16) for o, w in re.findall(r'\((0x[0-9A-F]+), (0x[0-9A-F_]+)\)', table)}
        with mock.patch('hashlib.sha256') as sha:
            sha.return_value.hexdigest.return_value = SHA
            out = load()(bytes(4304))
        self.assertEqual(words, {o: struct.unpack_from('<Q', out, o)[0] for o in OFFSETS})
        self.assertIn('unity_acescc_lut(&mut code);', (crates / 'pack-pipeline/src/shader_engine.rs').read_text(encoding='utf-8'))


if __name__ == '__main__':
    unittest.main()
