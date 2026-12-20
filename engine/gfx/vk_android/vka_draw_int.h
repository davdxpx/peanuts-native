// What the files of the draw path share (vka_draw.c and the files split from it: vka_dstate.c, vka_ndsr.c, vka_drawdiag.c). Private to them; the rest of the
// replay uses vka.h
#pragma once
#include "vka.h"
#pragma GCC visibility push(hidden)   // (the library's own: reached without the GOT, as the statics these were)

// vka_dstate.c: the queue's state records
extern int g_vattr_clear;   // DM_VK_VATTR_CLEAR (vka_draw_sub_begin reads it live)

// vka_ndsr.c: FSR 1 and SGSR 1 in place of a game's neural upscaler (DM_VK_NDSR), run by vka_dispatch
extern _Atomic int g_ndsr_fits;   // a network DM_VK_NDSR can replace was dispatched (nxhost_ndsr_status)
int ndsr_fsr(VkCommandBuffer cb, int tin, int tout, vka_img *a, vka_img *b, VkFormat fb, int sq, int kernel);   // 0 = not done
int ndsr_sgsr(VkCommandBuffer cb, int tin, int tout, vka_img *a, vka_img *b, VkFormat fb, int sq);   // 0 = not done: FSR 1 instead

// vka_drawdiag.c: diagnostics
int texstats_table(VkCommandBuffer cb, const vka_bstate *s, uint64_t fs, const vka_res *r, int n, vka_img **ims, int *bs, int *ts, int m, int cap);   // DM_VK_TEX_STATS_TABLE

// vka_draw.c
int prog_ps(const prog_t *p, vka_progsh *ps);   // a program's shaders by its serial (beside resolve)

#pragma GCC visibility pop
