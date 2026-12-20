"""The functions of dmsh_build.py that vk_android_build.py takes by name, tested alone: package records (record_index), the keys of a partial build
(build_keys), driver table arrays (c2_array), constant sampler IDs (const_sampler) and arrays of handles read by record (ubo_tex_step).
Their checks were part of the Metal build's tests (test_shader_toolchain_cache.py, test_dmsh_reflect.py DriverTableArrays), which went with that build."""
import ast
import mmap
import os
from pathlib import Path
import re
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
NAMES = ('record_index', 'build_keys', 'c2_array', 'const_sampler', 'ubo_tex_step')
NS = {'os': os, 're': re, 'mmap': mmap}   # of the names vk_android_build.py gives them, the ones these five read
exec(compile(ast.Module(body=[n for n in ast.parse((TOOLS / 'dmsh_build.py').read_text()).body if isinstance(n, ast.FunctionDef) and n.name in NAMES],
                        type_ignores=[]), str(TOOLS / 'dmsh_build.py'), 'exec'), NS)


class Taken(unittest.TestCase):
    def test_every_function_is_there(self):
        self.assertEqual([n for n in NAMES if n not in NS], [])


class PackageRecords(unittest.TestCase):
    def test_package_records_are_read_from_the_file_at_their_offsets(self):
        # record_index keeps no package in memory (GitHub issue #1036); record k is still the bytes from its marker to the next one, the last to the end
        recs = [b'BTCDBTCD' + b'\x01' * 40, b'BTCDBTCD' + b'\x02' * 7, b'BTCDBTCD' + b'\x03' * 100]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'pkg.bin'
            for data, want in ((b'header' + b''.join(recs), recs), (b'', [])):
                path.write_bytes(data)
                fd, offs = NS['record_index'](str(path))
                try: self.assertEqual([os.pread(fd, offs[k + 1] - offs[k], offs[k]) for k in range(len(offs) - 1)], want)
                finally: os.close(fd)


class PartialBuild(unittest.TestCase):
    def test_partial_selection_adds_known_pairs_and_full_selection_keeps_every_shader(self):
        locations = {'vertex': None, 'pixel': None, 'other': None}
        pairs = {'vertex': {'pixel', 'not-in-package'}}
        self.assertEqual(NS['build_keys']({'vertex'}, locations, pairs), ['pixel', 'vertex'])
        self.assertEqual(NS['build_keys'](set(), locations, pairs), ['other', 'pixel', 'vertex'])


class DriverTableArrays(unittest.TestCase):
    # vk_android_build.py asks c2_array(name, 'array<') for a texture-like binding of more than one element
    def test_combined_handles(self):   # Luigi's Mansion 3's shadow cascades: element k = the handle at c2 byte 8k
        self.assertEqual(NS['c2_array']('fp_t2das_cb2_0', 'array<'), (0, None))
        self.assertEqual(NS['c2_array']('fp_t2das_cb2_0Smplr', 'array<'), (0, None))

    def test_one_separate_sampler_word(self):   # EA SPORTS FC 27's lights: texture words from c2 byte 0, the sampler word at c2 byte 0x570 ORed into each
        self.assertEqual(NS['c2_array']('fp_t2d_cb196610_10570000', 'array<'), (0, 0x570))
        self.assertEqual(NS['c2_array']('fp_t2d_cb196610_10570000Smplr', 'array<'), (0, 0x570))

    def test_sampler_word_in_another_buffer_is_not_a_driver_table_array(self):   # the sampler word in c3 (slots 0x40002): not this form
        self.assertIsNone(NS['c2_array']('fp_t2d_cb262146_10570000', 'array<'))

    def test_other_forms_are_not_driver_table_arrays(self):
        self.assertIsNone(NS['c2_array']('fp_t2das_cb2_0', 'texture2d<float>'))   # one texture, no array
        self.assertIsNone(NS['c2_array']('fp_t2d_cb3_0', 'array<'))   # an array in the game's own uniform buffer


class Handles(unittest.TestCase):
    def test_constant_sampler_of_a_type_3_handle(self):   # the texture handle at c2 word 0x5C with sampler 0x104
        self.assertEqual(NS['const_sampler']('fp_t_cb65538_3041005C'), 0x104)
        self.assertIsNone(NS['const_sampler']('fp_t_cb2_5C'))
        self.assertIsNone(NS['const_sampler']('not a texture name'))

    def test_step_of_an_array_read_by_record(self):   # c[3], record 0's handle at word 0x38, 0x40 words a record
        self.assertEqual(NS['ubo_tex_step']('fp_t2d_cb3_50100038'), 0x100)
        self.assertEqual(NS['ubo_tex_step']('fp_t_cb7_2A'), 0)
        self.assertEqual(NS['ubo_tex_step']('not a texture name'), 0)


if __name__ == '__main__':
    unittest.main()
