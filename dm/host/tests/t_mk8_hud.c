// PEANUTS: Mario Kart 8 Deluxe 4.0.1's race HUD speedometer and main menu line (hle_mk8_hud.c): the second pane lookup of the lap and coin part's set-up,
// the text its update hands the game's text setter, and the main menu set-up's second pass for the port's line, against a synthetic part, stack and race manager chain.
#include "../hle_mk8_hud.c"
#include <assert.h>

static module_t test_modules[1];
module_t *g_mod = test_modules;
int g_nmod;
static void (*g_gate)(uint64_t *, int);
void gate_obs_set(int id, void (*fn)(uint64_t *, int)) { if (id == OBS_MK8_HUD) g_gate = fn; }

static void reg_frame(uint64_t *r) { memset(r, 0, 100 * sizeof *r); }
int mk8_cups_sound_row(int id) { return id >= 123 ? 40 : id; }   // hle_mk8_cups.c: an extra track reads its bank track's row (here 40)

// The music rows' reads: an extra track's index becomes its bank track's, in the register and in the stack slot it is read from again
static void test_bgm_row(void) {
    uint64_t r[100]; uint8_t stack[0x200] __attribute__((aligned(16))) = {0}, frame[0x80] __attribute__((aligned(16))) = {0};
    int32_t v = 124; memcpy(stack + 0x18c, &v, 4);
    int p = H_BGMROW | (0x18c & 0x3ff) << 4 | 10 << 14 | 1 << 19;   // the slot at [sp + 0x18c], index w10
    reg_frame(r); r[10] = 124; r[GATE_SP] = (uint64_t)(uintptr_t)stack - 16; g_gate(r, p);
    memcpy(&v, stack + 0x18c, 4); assert(r[10] == 40 && v == 40);
    v = 124; memcpy(frame + 0x80 - 0x44, &v, 4);
    p = H_BGMROW | (-0x44 & 0x3ff) << 4 | 11 << 14;   // [x29 - 0x44], index w11
    reg_frame(r); r[11] = 124; r[29] = (uint64_t)(uintptr_t)(frame + 0x80); g_gate(r, p);
    memcpy(&v, frame + 0x80 - 0x44, 4); assert(r[11] == 40 && v == 40);
    v = 30; memcpy(frame + 0x80 - 0x44, &v, 4);
    reg_frame(r); r[11] = 30; r[29] = (uint64_t)(uintptr_t)(frame + 0x80); g_gate(r, p);   // a track of the game's: as it is
    memcpy(&v, frame + 0x80 - 0x44, 4); assert(r[11] == 30 && v == 30);
}

static int g_menu_on;   // the cups table's menutext row (hle_mk8_cups.c's answer)
int mk8_cups_menu_text(const char **pane, uint32_t *label) { if (!g_menu_on) return 0; *pane = "T_PortBy_00"; *label = 12600; return 1; }

// The main menu's set-up: the layout handle kept, the last button block once more for the port's pane and label, then the game's own way on
static void test_menu(void) {
    uint64_t r[100]; uint8_t stack[0x40] __attribute__((aligned(16))) = {0}; uint64_t screen = 0x50000;
    for (int on = 0; on < 2; on++) {
        g_menu_on = on;
        reg_frame(r); r[20] = 0x7770; g_gate(r, H_MENU_MAIN);
        reg_frame(r); g_gate(r, H_MENU_LABEL); assert(r[0] == 0x894);   // the first pass: the game's label
        reg_frame(r); r[19] = screen; r[21] = 0x2222; r[GATE_SP] = (uint64_t)(uintptr_t)stack - 16; g_gate(r, H_MENU_NEXT);
        if (!on) { assert(r[1] == screen + 0x3f0 && r[0] == screen && (r[NZCV] & Z)); continue; }   // no menutext: on as the game
        uint64_t vt, name; memcpy(&vt, stack, 8); memcpy(&name, stack + 8, 8);
        assert(r[0] == 0x7770 && r[1] == (uint64_t)(uintptr_t)stack && vt == 0x2222 && !strcmp((const char *)(uintptr_t)name, "T_PortBy_00") && !(r[NZCV] & Z));
        reg_frame(r); g_gate(r, H_MENU_LABEL); assert(r[0] == 12600);   // the second pass: the port's label
        reg_frame(r); r[19] = screen; g_gate(r, H_MENU_NEXT); assert(r[1] == screen + 0x3f0 && r[0] == screen && (r[NZCV] & Z));
        reg_frame(r); g_gate(r, H_MENU_LABEL); assert(r[0] == 0x894);
    }
    // a set-up whose layout the host did not see: the game's way
    g_menu_on = 1; t_menu_layout = 0;
    reg_frame(r); r[19] = screen; g_gate(r, H_MENU_NEXT); assert(r[0] == screen && (r[NZCV] & Z));
}

// The race manager chain: [[[main + 0x12fb388]] + 0x20] + 8 -> manager (bit 2 of +0x180), [[manager + 0x1b0] + 0x238] + 0x50 + i * 8 -> racer, [racer + 0x50] -> kart
static uint64_t root_slot, p2[1], p3[8], mgr[0x200 / 8], obj[0x240 / 8], list[(0x50 + 12 * 8) / 8], racer[0x60 / 8];
static uint8_t kart[0x580] __attribute__((aligned(8)));
static uint64_t test_main(void) { return (uint64_t)(uintptr_t)&root_slot - RACE_ROOT; }
static void race(int on, float speed) {
    root_slot = (uint64_t)(uintptr_t)p2; p2[0] = (uint64_t)(uintptr_t)p3; p3[4] = 0; p3[0x20 / 8] = 0;
    uint64_t q[2] = {0, (uint64_t)(uintptr_t)mgr}; static uint64_t holder[2]; memcpy(holder, q, sizeof q);
    p3[0x20 / 8] = (uint64_t)(uintptr_t)holder;   // [p3 + 0x20] -> holder; [holder + 8] -> manager
    ((uint8_t *)mgr)[0x180] = on ? 4 : 0;
    mgr[0x1b0 / 8] = (uint64_t)(uintptr_t)obj; obj[RACER_LIST / 8] = (uint64_t)(uintptr_t)list;
    list[(0x50 + 8 * 2) / 8] = (uint64_t)(uintptr_t)racer;   // the player is racer 2
    racer[KART / 8] = (uint64_t)(uintptr_t)kart;
    memcpy(kart + KART_SPEED, &speed, 4);
}

static int text_is(uint64_t p, const char *ascii) {   // full-width digits
    const uint16_t *t = (const uint16_t *)(uintptr_t)p;
    for (int i = 0; ; i++) { uint16_t want = ascii[i] ? (uint16_t)(0xFF10 + ascii[i] - '0') : 0; if (t[i] != want) return 0; if (!want) return 1; }
}

int main(void) {
    uint64_t r[100];
    g_main = test_main;
    static uint8_t part[0x100] __attribute__((aligned(8))), part2[0x100] __attribute__((aligned(8)));
    uint64_t anims = 0xA11A; memcpy(part + PART_ANIMS, &anims, 8); part[PART_PLAYER] = 2;
    uint8_t stack[0x40] __attribute__((aligned(16))) = {0};

    // the set-up's lookup: the first pass asks for T_SOM_00 (x0 the layout at +0x30, x1 a SafeString {x21, name} at sp), b.ne once more
    reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; r[0] = 0x1111; r[21] = 0x2222; r[GATE_SP] = (uint64_t)(uintptr_t)stack - 16;
    g_gate(r, H_FIND);
    uint64_t vt, name; memcpy(&vt, stack, 8); memcpy(&name, stack + 8, 8);
    assert(r[0] == (uint64_t)(uintptr_t)part + PART_LAYOUT && r[1] == (uint64_t)(uintptr_t)stack && vt == 0x2222 && !strcmp((const char *)(uintptr_t)name, "T_SOM_00"));
    assert(!(r[NZCV] & Z));
    // the second pass: the pane is kept, the game gets T_Molec_00 at +0xc8 and x8 = [x19 + 0x70], and goes on (Z)
    r[0] = 0x3333; g_gate(r, H_FIND);
    uint64_t molec; memcpy(&molec, part + PART_PANE_MOLEC, 8);
    assert(r[0] == 0x1111 && molec == 0x1111 && r[8] == anims && (r[NZCV] & Z) && g_part[slot((uint64_t)(uintptr_t)part, 0)].pane == 0x3333);
    // a layout without T_SOM_00 (the game's own): no pane, the game's values as before
    reg_frame(r); r[19] = (uint64_t)(uintptr_t)part2; r[0] = 0x4444; r[GATE_SP] = (uint64_t)(uintptr_t)stack - 16; g_gate(r, H_FIND);
    r[0] = 0; g_gate(r, H_FIND);
    memcpy(&molec, part2 + PART_PANE_MOLEC, 8); assert(r[0] == 0x4444 && molec == 0x4444 && g_part[slot((uint64_t)(uintptr_t)part2, 0)].pane == 0);

    // the update: the speed of the part's player (racer 2) times 10, in full-width digits, only when the number changes
    race(1, 5.33f);
    reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; g_gate(r, H_SPEED);
    assert(r[0] == 0x3333 && text_is(r[1], "53"));
    reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; g_gate(r, H_SPEED); assert(r[0] == 0);   // the same number: nothing to set
    race(1, 0.0f); reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; g_gate(r, H_SPEED); assert(r[0] == 0x3333 && text_is(r[1], "0"));
    race(1, 250.0f); reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; g_gate(r, H_SPEED); assert(r[0] == 0x3333 && text_is(r[1], "999"));
    race(0, 6.0f); reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; g_gate(r, H_SPEED); assert(r[0] == 0x3333 && text_is(r[1], "0"));   // no race: 0
    race(1, 6.0f); reg_frame(r); r[19] = (uint64_t)(uintptr_t)part2; g_gate(r, H_SPEED); assert(r[0] == 0);   // no pane: the setter returns at once
    reg_frame(r); r[19] = 0x12345678; g_gate(r, H_SPEED); assert(r[0] == 0);   // a part the set-up never saw
    reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; g_gate(r, H_SPEED); assert(r[0] == 0x3333 && text_is(r[1], "60"));
    part[PART_PLAYER] = 12; reg_frame(r); r[19] = (uint64_t)(uintptr_t)part; g_gate(r, H_SPEED); assert(r[0] == 0x3333 && text_is(r[1], "0"));   // no such racer
    test_menu();
    test_bgm_row();
    puts("t_mk8_hud: ok");
    return 0;
}
