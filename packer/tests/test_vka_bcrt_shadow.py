"""Run the production block-compressed render-target shadow table without a Vulkan device."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[2]
SOURCE = REPO / 'engine/gfx/vk_android/vka_draw.c'
PRELUDE = r'''
#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define NVN_TEXTURE_TARGET_2D 1
#define NVN_TEXTURE_TARGET_2D_ARRAY 3
#define VLOG(...) ((void)0)
static int g_red;
static char g_red_line[256];
#define VRED_ONCE(...) do { g_red++; snprintf(g_red_line, sizeof g_red_line, __VA_ARGS__); } while (0)
typedef struct { int target; uint32_t format, width, height, depth, levels; } tex_desc;
typedef struct { uint64_t size; } tex_layout;
typedef struct { uint64_t serial; tex_desc d; tex_layout L; } tex_t;
typedef struct { uint64_t serial; } vka_img;
typedef void *VkCommandBuffer;
static VkCommandBuffer g_cb;
static uint64_t g_serial;
static vka_img g_imgs[1024];
static struct { int fmt; uint32_t w, h, nl; } g_stub_keys[256];
static int g_nbcsh;
static int pn_vkb_bcrt_slot(int fmt, uint32_t w, uint32_t h, uint32_t nl, bool *is_new) {
    for (int i = 0; i < g_nbcsh; i++) {
        if (g_stub_keys[i].fmt == fmt && g_stub_keys[i].w == w &&
            g_stub_keys[i].h == h && g_stub_keys[i].nl == nl) {
            if (is_new) *is_new = false;
            return i;
        }
    }
    if (g_nbcsh >= 256) return -1;
    int idx = g_nbcsh++;
    g_stub_keys[idx].fmt = fmt;
    g_stub_keys[idx].w = w;
    g_stub_keys[idx].h = h;
    g_stub_keys[idx].nl = nl;
    if (is_new) *is_new = true;
    return idx;
}
static void nvn_tex_layout(const tex_desc *d, int sw2, tex_layout *L) { (void)sw2; L->size = (uint64_t)d->width * d->height * d->depth; }
static uint64_t nvn_new_serial(void) { return ++g_serial; }
static vka_img *vka_tex_get(const tex_t *t, VkCommandBuffer cb) {
    (void)cb; assert(t->serial && t->serial < 1024 && t->d.levels == 1);
    g_imgs[t->serial].serial = t->serial; return &g_imgs[t->serial];
}
'''
MAIN = r'''
int main(void) {
    // Sixteen shapes fit the old table; the seventeenth must still get a shadow.
    for (uint32_t i = 0; i < 17; i++) {
        vka_img *im = bcrt_shadow(0x2c, 16 + i, 16, 1);
        assert(im && im->serial == i + 1);
    }
    assert(g_red == 0);
    // A shape seen before is found again, not made twice.
    assert(bcrt_shadow(0x2c, 16, 16, 1)->serial == 1 && bcrt_shadow(0x2c, 32, 16, 1)->serial == 17 && g_serial == 17);
    // Layers pick the array target.
    vka_img *arr = bcrt_shadow(0x2c, 16, 16, 4);
    assert(arr && g_bcsh[g_nbcsh - 1].d.target == NVN_TEXTURE_TARGET_2D_ARRAY && g_bcsh[0].d.target == NVN_TEXTURE_TARGET_2D);
    // The table grows to its cap and no further.
#ifndef BCSH_MAX
    assert(!"the shadow table has no cap");
#else
    for (uint32_t i = 0; g_nbcsh < BCSH_MAX; i++) assert(bcrt_shadow(0x2d, 8, 8 + i, 1));
    assert(g_red == 0 && g_nbcsh == BCSH_MAX);
    assert(bcrt_shadow(0x2d, 4096, 4096, 1) == NULL && g_nbcsh == BCSH_MAX);
    char want[128]; snprintf(want, sizeof want, "more than %d shadow shapes", BCSH_MAX);
    assert(g_red == 1 && strstr(g_red_line, want));
    // Shapes already in the table still resolve once it is full.
    assert(bcrt_shadow(0x2c, 16, 16, 1)->serial == 1);
    printf("%d\n", BCSH_MAX);
#endif
    return 0;
}
'''


class BcRenderTargetShadows(unittest.TestCase):
    def test_table_grows_past_sixteen_up_to_its_cap(self):
        cc = shutil.which('cc')
        if not cc:
            self.skipTest('needs a C compiler')
        source = SOURCE.read_text(encoding='utf-8')
        # Compile the actual shadow table and its lookup, not a test copy.
        start = source.index('\n', source.index('static int bc_fmt(const vka_fmt *f)')) + 1
        fn_start = source.index('static vka_img *bcrt_shadow(', start)
        end = source.index('\n}\n', fn_start) + 3
        functions = source[start:end]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            (path / 'shadow.c').write_text(PRELUDE + functions + MAIN, encoding='utf-8')
            build = subprocess.run([cc, '-std=c11', '-O1', '-fsanitize=address,undefined', '-fno-sanitize-recover=all',
                                    str(path / 'shadow.c'), '-o', str(path / 'shadow')],
                                   capture_output=True, text=True)
            self.assertEqual(build.returncode, 0, build.stderr)
            run = subprocess.run([str(path / 'shadow')], capture_output=True, text=True)
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertEqual(run.stdout.strip(), '256')


if __name__ == '__main__':
    unittest.main()
