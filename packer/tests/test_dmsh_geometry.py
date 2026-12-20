"""Synthetic geometry lowering, compiler and optional native GPU regressions."""
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import dmsh_geometry


def mask_reader():
    # GenerateVertexPassthroughForCompute treats ViewportMask (int[1]) as a
    # scalar output. SPIRV-Cross emits this invalid array-copy expression.
    return '''#include <metal_stdlib>
using namespace metal;
template<typename T, uint N>
inline void spvArrayCopyFromStackToStack(thread T (&dst)[N], thread const T (&src)[N])
{ for (uint i = 0; i < N; i++) dst[i] = src[i]; }
struct main0_out
{
    float4 gl_Position [[position]];
    float gl_PointSize [[point_size]];
};
vertex main0_out main0(uint vid [[vertex_id]], constant uint& mask [[buffer(0)]], constant uint& points [[buffer(1)]])
{
    main0_out out = {};
    float2 positions[] = {float2(-1.0, -1.0), float2(3.0, -1.0), float2(-1.0, 3.0)};
    out.gl_Position = float4(points ? float2(0.0) : positions[vid], 0.0, 1.0);
    out.gl_PointSize = 64.0;
    float bits = as_type<float>(mask);
    spvArrayCopyFromStackToStack(gl_BuiltIn_5253, as_type<int>(bits).elements);
    return out;
}
fragment float4 pixel() { return float4(1.0, 0.0, 0.0, 1.0); }
'''


class GeometryReader(unittest.TestCase):
    def test_capture_loads_preserve_input_reads(self):
        source = 'device _22* vertex_output [[id(1)]]; device _22* geometry_vb_output [[id(2)]];'
        self.assertEqual(dmsh_geometry.capture_input(source),
                         'device volatile _22* vertex_output [[id(1)]]; device _22* geometry_vb_output [[id(2)]];')
        self.assertEqual(dmsh_geometry.capture_input('kernel void main0() {}'), 'kernel void main0() {}')
        with self.assertRaisesRegex(ValueError, 'capture-input declaration'):
            dmsh_geometry.capture_input('unknown vertex_output;')

    def test_ordinary_reader_is_unchanged(self):
        src = mask_reader().replace('    spvArrayCopyFromStackToStack(gl_BuiltIn_5253, as_type<int>(bits).elements);\n', '')
        self.assertEqual(dmsh_geometry.reader(src), src)

    def test_unknown_mask_expression_is_rejected(self):
        for expression in ('gl_BuiltIn_5253[0] = 1;',
                           'spvArrayCopyFromStackToStack(gl_BuiltIn_5253, as_type<int>(bits + 1.0).elements);'):
            with self.subTest(expression=expression), self.assertRaisesRegex(ValueError, 'viewport-mask expression'):
                dmsh_geometry.reader(mask_reader().replace(
                    'spvArrayCopyFromStackToStack(gl_BuiltIn_5253, as_type<int>(bits).elements);', expression))

    @unittest.skipUnless(shutil.which('xcrun'), 'requires the Metal compiler')
    def test_viewport_mask_reader_compiles(self):
        with tempfile.TemporaryDirectory(prefix='dmsh_geometry_test_') as d:
            src = Path(d) / 'reader.metal'
            src.write_text(dmsh_geometry.reader(mask_reader()))
            for sdk in ('macosx', 'iphoneos'):
                with self.subTest(sdk=sdk):
                    r = subprocess.run(['xcrun', '-sdk', sdk, 'metal',
                                        '-fmodules-cache-path=' + d + '/modules', '-fsyntax-only', str(src)],
                                       capture_output=True, text=True)
                    self.assertEqual(r.returncode, 0, r.stderr)


def geometry_header(passthrough=True, vertices=1, topology=7, invocations=1):
    return struct.pack('<5I', int(passthrough) << 24, 0, invocations << 24, topology << 24, vertices)


class GeometryOutputLayout(unittest.TestCase):
    def test_passthrough_uses_input_primitive_vertex_count(self):
        layouts = [dmsh_geometry.output_layout(geometry_header(), t) for t in range(5)]
        self.assertEqual([g['vertices'] for g in layouts], [1, 2, 2, 3, 3])
        self.assertEqual([g['index_stride'] for g in layouts], [2, 4, 4, 6, 6])
        self.assertEqual([g['output'] for g in layouts], [1, 6, 6, 7, 7])

    def test_regular_geometry_retains_declared_bound(self):
        for t in range(5):
            self.assertEqual(dmsh_geometry.output_layout(geometry_header(False, 12, 6, 3), t),
                             {'vertices': 12, 'invocations': 3, 'output': 6, 'index_stride': 24})

    def test_invalid_header_or_topology_is_rejected(self):
        for code, t in ((b'', 0), (geometry_header(), 5), (geometry_header(), -1),
                        (geometry_header(False, vertices=0), 0), (geometry_header(invocations=0), 0),
                        (geometry_header(False, topology=3), 0)):
            with self.subTest(code=code, topology=t), self.assertRaises(ValueError):
                dmsh_geometry.output_layout(code, t)

    @unittest.skipUnless(os.environ.get('DM_TEST_GEOMETRY'), 'set DM_TEST_GEOMETRY to the native t_geometry executable')
    def test_native_passthrough_canaries_and_compaction(self):
        layouts = [dmsh_geometry.output_layout(geometry_header(), t) for t in range(5)]
        with tempfile.TemporaryDirectory(prefix='geometry_bounds_') as d:
            path = Path(d) / 'layouts.json'; path.write_text(json.dumps(layouts))
            r = subprocess.run([os.environ['DM_TEST_GEOMETRY'], '--passthrough-layouts', str(path)], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)


LEAN_KERNEL = '''struct _22 { float _m0[1]; };
struct spvDescriptorSetBuffer0
{
    device _22* vertex_output [[id(1)]];
    device _22* geometry_vb_output [[id(2)]];
    device uint* gp_s0 [[id(4)]];
};
kernel void main0(constant spvDescriptorSetBuffer0& spvDescriptorSet0 [[buffer(0)]], uint3 gl_GlobalInvocationID [[thread_position_in_grid]])
{
    spvUnsafeArray<float, 134> _41;
    int _10 = int(gl_GlobalInvocationID.x);
    int _12 = _10 * 144;
    int _14 = _12 + 36;
    float _16 = (*spvDescriptorSet0.vertex_output)._m0[_14];
    int _18 = _10 * 144;
    int _20 = _18 + 17;
    float _22 = (*spvDescriptorSet0.vertex_output)._m0[_20];
    _41[17] = _22;
    int _24 = _10 * 144;
    float _26 = (*spvDescriptorSet0.vertex_output)._m0[_24];
    _41[0] = _26;
    _41[5] = as_type<float>(as_type<uint>(_16) & 1u);
    uint _28 = atomic_fetch_add_explicit((device atomic_uint*)spvDescriptorSet0.gp_s0, 1u, memory_order_relaxed);
    int _30 = _10 * 134;
    float _32 = _41[0];
    (*spvDescriptorSet0.geometry_vb_output)._m0[_30] = _32;
    int _34 = _30 + 5;
    float _36 = _41[5];
    (*spvDescriptorSet0.geometry_vb_output)._m0[_34] = _36;
    int _38 = _30 + 17;
    float _40 = _41[17];
    (*spvDescriptorSet0.geometry_vb_output)._m0[_38] = _40;
}
'''


class LeanPassthrough(unittest.TestCase):
    def test_passthrough_bit(self):
        self.assertTrue(dmsh_geometry.passthrough(geometry_header()))
        self.assertFalse(dmsh_geometry.passthrough(geometry_header(False)))
        self.assertFalse(dmsh_geometry.passthrough(b''))

    def test_lean_keeps_mask_and_decision_reads(self):
        src, reads = dmsh_geometry.lean(LEAN_KERNEL, 134)
        self.assertEqual(reads, [36])   # word 17 and the position only fed the copy
        self.assertIn('int _12 = _10 * 1;', src)
        self.assertIn('int _14 = _12 + 0;', src)
        self.assertIn('int _34 = _10;', src)   # one mask word per output vertex
        self.assertEqual(src.count('geometry_vb_output)._m0['), 1)
        self.assertNotIn('_m0[_20]', src)
        self.assertNotIn('_m0[_24]', src)
        self.assertIn('atomic_fetch_add_explicit', src)   # storage writes stay even when unused

    def test_lean_rejects_unknown_shapes(self):
        cases = [('(*spvDescriptorSet0.geometry_vb_output)._m0[_34] = _36;', '(*spvDescriptorSet0.geometry_vb_output)._m0[_10 + 5] = _36;', 'unknown output store'),
                 ('int _14 = _12 + 36;', 'int _14 = _12 + _10;', 'computed capture read'),
                 ('int _34 = _30 + 5;', 'int _34 = _30 + 6;', 'no viewport mask store')]
        for old, new, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                dmsh_geometry.lean(LEAN_KERNEL.replace(old, new), 134)

    def test_capture_writes_each_word_once_through_its_slot(self):
        src = '''struct main0_out
{
    float4 m_3 [[user(locn3)]];
    float4 gl_Position [[position]];
};
vertex main0_out main0(uint vid [[vertex_id]])
{
    main0_out out = {};
    return out;
}
'''
        out = dmsh_geometry.capture(src)
        self.assertIn('short slot[144]', out)
        self.assertEqual(out.count('dm_cw(dm_gs, dm_p,'), 144)
        self.assertIn('dm_cw(dm_gs, dm_p, 0, as_type<uint>(out.gl_Position.x));', out)
        self.assertIn('dm_cw(dm_gs, dm_p, 28, as_type<uint>(out.m_3.x));', out)
        self.assertIn('dm_cw(dm_gs, dm_p, 4, 0x3f800000u);', out)   # point size
        self.assertIn('dm_cw(dm_gs, dm_p, 23, 0x3f800000u);', out)   # an unwritten attribute's w
        self.assertIn('dm_cw(dm_gs, dm_p, 20, 0u);', out)
        self.assertIn('* dm_gs.stride)', out)


if __name__ == '__main__':
    unittest.main()
