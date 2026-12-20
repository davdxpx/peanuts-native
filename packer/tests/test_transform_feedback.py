"""Decode interleaved feedback declarations."""
import ast
from pathlib import Path
import struct
import unittest

path = Path(__file__).resolve().parents[1] / 'dmsh_build.py'
nodes = [n for n in ast.parse(path.read_text()).body if isinstance(n, ast.FunctionDef) and n.name == 'tf_layout']
scope = dict(struct=struct)
exec(compile(ast.Module(body=nodes, type_ignores=[]), str(path), 'exec'), scope)

LAYOUT = [{'stride': 20, 'outputs': [[0, 2], [1, 3]]}, [], [], []]
SPLIT_LAYOUT = [{'stride': 12, 'outputs': [[0, 3]]}, {'stride': 4, 'outputs': [[1, 1]]}, {'stride': 4, 'outputs': [[1, 1]]}, []]


class FeedbackTests(unittest.TestCase):
    def test_component_counts_are_bytes_and_stream_order_is_preserved(self):
        control = bytearray(0x880)
        struct.pack_into('<H', control, 0x6dc, 20)
        control[0x6e8] = 2
        control[0xdc:0xde] = bytes([32, 33])
        control[0x4dc:0x4de] = bytes([2, 3])
        self.assertEqual(scope['tf_layout']('test', control), LAYOUT)

    def test_three_separate_single_output_streams(self):
        control = bytearray(0x880)
        struct.pack_into('<4H', control, 0x6dc, 12, 4, 4, 0)
        for b, (location, components) in enumerate(((32, 3), (33, 1), (33, 1))):
            control[0x6e8 + b] = 1
            control[0xdc + b * 128] = location
            control[0x4dc + b * 128] = components
        self.assertEqual(scope['tf_layout']('test', control), SPLIT_LAYOUT)


if __name__ == '__main__':
    unittest.main()
