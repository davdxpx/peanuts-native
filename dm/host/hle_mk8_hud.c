// PEANUTS: Mario Kart 8 Deluxe 4.0.1: a speedometer in the race HUD, as CTGP Deluxe has it. CTGP's plugin (32-bit, it cannot run here) writes the player's
// speed into the text pane T_SOM_00 of its lap and coin layout (rc_L_LapCoin_00, the box right of the lap counter); its mod port brings that layout (a
// "member" row of dev.peanuts.mods.ModPort). Without a layout that has the pane, nothing changes: the lookup finds none and every frame's call does nothing.
// The game reaches the host through the observation gates of its patches.py (dm/games/0100152000022000/patches.py says where), each of a kind below:
//   H_FIND   the lap and coin part's set-up (main+0x5128e0) looks its panes up by name (main+0x8ad8e8). Its lookup of T_Molec_00 (the lap number) runs twice:
//            the second time for T_SOM_00, which the host keeps for the part; the game gets T_Molec_00 as before.
//   H_SPEED  the part's update (main+0x512e0c, every frame) ends in a tail call of the game's text setter (main+0x8adc54, pane x0, UTF-16 text x1); the host
//            gives it the speedometer's pane and the speed, or no pane (the setter then returns at once) while the number shown is still right.
#include "hle.h"
#include <stdio.h>
#include <string.h>

enum { H_FIND, H_SPEED };
enum { NZCV = 768 / 8, GATE_SP = 792 / 8, Z = 1u << 30 };
enum { PART_PANE_MOLEC = 0xc8, PART_ANIMS = 0x70, PART_LAYOUT = 0x30, PART_PLAYER = 0xd3, MAX_PARTS = 8, MAX_RACERS = 12 };
// The race manager (main+0x7e7434): [[[main+0x12fb388]] + 0x20] + 8, when bit 2 of its byte +0x180 is set; its racers (main+0x508310, the minimap):
// [[manager + 0x1b0] + 0x238] + 0x50 + index * 8; a racer's kart at +0x50, its speed (float, distance a frame) at +0x574
enum { RACE_ROOT = 0x12fb388, RACER_LIST = 0x238, KART = 0x50, KART_SPEED = 0x574 };
#define SPEED_SCALE 10.0f   // the number shown: the game's speed times this (no unit; CTGP's box has room for 3 digits)

static const char SOM_NAME[] = "T_SOM_00";
static struct { uint64_t part, pane; int shown; uint16_t text[4]; } g_part[MAX_PARTS];
static __thread uint64_t t_pending_part, t_pending_molec;   // between the two passes of a part's lookup

static uint8_t *main_base(void) { for (int i = 0; i < g_nmod; i++) if (!strcmp(g_mod[i].name, "main")) return g_mod[i].base; return NULL; }
static uint64_t (*g_main)(void) = NULL;   // the tests give main's base of their own
static uint64_t base(void) { return g_main ? g_main() : (uint64_t)(uintptr_t)main_base(); }
static uint64_t rd(uint64_t a) { return a && !(a & 7) ? *(const uint64_t *)(uintptr_t)a : 0; }

// The speed of racer index (the part's player), or -1 when there is no race or no such racer
static float racer_speed(int index) {
    uint64_t b = base(), m = b ? rd(rd(rd(rd(b + RACE_ROOT)) + 0x20) + 8) : 0;
    if (!m || !(*(const uint8_t *)(uintptr_t)(m + 0x180) & 4) || index < 0 || index >= MAX_RACERS) return -1;
    uint64_t kart = rd(rd(rd(rd(m + 0x1b0) + RACER_LIST) + 0x50 + 8 * (uint64_t)index) + KART);
    return kart && !(kart & 3) ? *(const float *)(uintptr_t)(kart + KART_SPEED) : -1;
}

static int slot(uint64_t part, int make) {
    for (int i = 0; i < MAX_PARTS; i++) if (g_part[i].part == part) return i;
    if (!make) return -1;
    for (int i = 0; i < MAX_PARTS; i++) if (!g_part[i].part) { g_part[i].part = part; return i; }
    memmove(&g_part[0], &g_part[1], sizeof g_part[0] * (MAX_PARTS - 1));   // the oldest part goes (a part of a race long over)
    memset(&g_part[MAX_PARTS - 1], 0, sizeof g_part[0]); g_part[MAX_PARTS - 1].part = part;
    return MAX_PARTS - 1;
}

// The number in the game's own digits (full-width, as main+0x8bf59c writes them for this font)
static void digits(uint16_t *out, int v) {
    char s[8]; snprintf(s, sizeof s, "%d", v < 0 ? 0 : v > 999 ? 999 : v);
    int n = 0; for (; s[n]; n++) out[n] = (uint16_t)(0xFF10 + s[n] - '0');
    out[n] = 0;
}

static void hud_gate(uint64_t *regs, int param) {
    switch (param & 15) {
    case H_FIND: {   // nop after `bl main+0x8ad8e8` (x0 = the pane found), before `fmov s8, wzr; b.ne <the bl>`; it stands for `ldr x8, [x19, #0x70]` and `str x0, [x19, #0xc8]`
        uint64_t part = regs[19];
        if (t_pending_part != part) {   // the first pass: x0 is T_Molec_00. Look T_SOM_00 up the same way (x0 the layout, x1 a sead::SafeString at sp: {vtable x21, name})
            t_pending_part = part; t_pending_molec = regs[0];
            uint8_t *sp = (uint8_t *)(uintptr_t)(regs[GATE_SP] + 16);
            uint64_t name = (uint64_t)(uintptr_t)SOM_NAME;
            memcpy(sp, &regs[21], 8); memcpy(sp + 8, &name, 8);
            regs[0] = part + PART_LAYOUT; regs[1] = (uint64_t)(uintptr_t)sp;
            regs[NZCV] = 0;   // b.ne: once more
            return;
        }
        int i = slot(part, 1);   // the second pass: x0 is T_SOM_00 or null
        g_part[i].pane = regs[0]; g_part[i].shown = -1;
        if (regs[0]) LOG("mk8 hud: a speedometer in the race HUD (%s of part %#llx)", SOM_NAME, (unsigned long long)part);
        regs[0] = t_pending_molec; t_pending_part = 0;
        memcpy((uint8_t *)(uintptr_t)part + PART_PANE_MOLEC, &regs[0], 8);
        regs[8] = rd(part + PART_ANIMS);
        regs[NZCV] = Z;
        return;
    }
    case H_SPEED: {   // `ldp x29, x30, [sp, #0x70]` of the part's update; the update returns through `b main+0x8adc54` (x0 pane, x1 text)
        uint64_t part = regs[19];
        int i = slot(part, 0);
        regs[0] = 0;
        if (i < 0 || !g_part[i].pane) return;
        float s = racer_speed(*(const uint8_t *)(uintptr_t)(part + PART_PLAYER));
        int v = s < 0 ? 0 : (int)(s * SPEED_SCALE + 0.5f);
        if (v == g_part[i].shown) return;   // the number shown is still right
        g_part[i].shown = v;
        digits(g_part[i].text, v);
        regs[0] = g_part[i].pane; regs[1] = (uint64_t)(uintptr_t)g_part[i].text;
        return;
    }
    }
}

__attribute__((constructor)) static void mk8_hud_attach(void) { gate_obs_set(OBS_MK8_HUD, hud_gate); }
