// PEANUTS: Mario Kart 8 Deluxe 4.0.1: the extra cups a mod adds (its cups table romfs/Peanuts/cups.tsv, written by dev.peanuts.mods.ModPort). The game has 25 cups (12 base, 12
// Booster Course Pass, the battle cup) and 123 track IDs; an extra cup is index 25 to 31, an extra track ID 123 and up, and both live in tables of the host's. The game reaches them
// through the observation gates of its patches.py (dm/games/0100152000022000/patches.py says where and why), each a site of one kind below: the host computes the game's own
// value, or an extra cup's or track's. Without a cups table there are no extra cups, and every gate gives the game's own value. The Booster Course Pass is never touched: its
// cups keep the pass's answer, and an extra cup holds the mod's tracks under their own IDs and folders.
#include "hle.h"
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int dm_aoc_usable(int index);   // hle_fs.c

// At most 7 extra cups (25-31): the save keeps a cup's Grand Prix rank and trophy as a byte in rows of 32 a class (main+0x8670b4 reads +0x588 + class * 0x20 +
// cup), so cups up to 31 keep their results in the game's own save, in bytes no other cup uses
enum { BASE_CUPS = 25, BASE_IDS = 123, MAX_CUPS = 7, MAX_TRACKS = 4 * MAX_CUPS, RACE_MAP = 0xc80, ARENA_MAP = 0x1058, REC_TABLE = 96,
       TRACK_ENUM = 0xed765d, NZCV = 768 / 8, GATE_SP = 792 / 8 };
// The site kinds (bits 0-3 of a gate's parameter, then 5 bits per register); the generator of the rows numbers them the same way
enum { K_CTOR, K_CUP, K_MAP_RACE, K_MAP_ARENA, K_NAME, K_PASS, K_CUPLABEL, K_PICT, K_PAGE, K_PAGE2, K_REC, K_LOOP, K_ICON };

typedef struct { char folder[32], pict[40]; uint32_t label; int32_t prefix; int standin; } mk8_track_t;
typedef struct {
    int ncups, ntracks;
    uint32_t cup_label[MAX_CUPS];
    char cup_icon[MAX_CUPS][32];
    mk8_track_t track[MAX_TRACKS];
    uint8_t cup[MAX_CUPS][0x80];                                 // the game's cup entry layout: up to 8 tracks of {ID, platform prefix label or -1, name label, flag}
    int32_t race_map[MAX_TRACKS][2], arena_map[MAX_TRACKS][2];   // the game's track -> {cup, place} entries
} mk8_cups_t;
static mk8_cups_t g;
static uint64_t g_obj;            // the game's course object (cup table at +0, maps at +0xC80 and +0x1058)
static int g_ready, g_has_pass, g_page_extra;

static int extra_cup(int64_t c) { return c >= BASE_CUPS && c < BASE_CUPS + g.ncups; }
static int extra_id(int64_t id) { return id >= BASE_IDS && id < BASE_IDS + g.ntracks; }
static int name_ok(const char *s, size_t max) {
    size_t n = strlen(s);
    if (!n || n >= max) return 0;
    for (; *s; s++) if (!((*s >= 'A' && *s <= 'Z') || (*s >= 'a' && *s <= 'z') || (*s >= '0' && *s <= '9') || *s == '_')) return 0;
    return 1;
}
static int number(const char *s, uint32_t *out) { char *e; unsigned long v = strtoul(s, &e, 10); if (!*s || *e || v > 0xffffffffUL) return 0; *out = (uint32_t)v; return 1; }

// A track's enum name -> its ID (the position in main's comma-separated track list minus 1), or -1
static int track_id(const char *list, const char *name) {
    int idx = 0; size_t n = strlen(name);
    for (const char *p = list; *p; idx++) {
        while (*p == ' ') p++;
        const char *e = strchr(p, ','); if (!e) e = p + strlen(p);
        const char *t = e; while (t > p && t[-1] == ' ') t--;
        if ((size_t)(t - p) == n && !memcmp(p, name, n)) return idx - 1;
        p = *e ? e + 1 : e;
    }
    return -1;
}

// Parses a cups table (text) into *c. 0 on success, else a line number (or -1) and nothing is taken; track_list is main's track enum text (NULL: stand-ins become ID 16).
// Rows: "cup <name label> <icon name> <folder 1..4>" in page order, "track <folder> <name label> <prefix label or -> <sound bank track>"
int mk8_cups_parse(const char *text, const char *track_list, mk8_cups_t *c) {
    memset(c, 0, sizeof *c);
    char folders[MAX_CUPS][4][32];
    struct { char folder[32]; uint32_t label; int32_t prefix; char bank[32]; } rows[MAX_TRACKS];
    int nrows = 0, line = 0;
    for (const char *p = text; *p; ) {
        const char *e = strchr(p, '\n'); size_t n = e ? (size_t)(e - p) : strlen(p);
        char buf[512], *f[8]; int nf = 0; line++;
        if (n >= sizeof buf) return line;
        memcpy(buf, p, n); buf[n] = 0; if (n && buf[n - 1] == '\r') buf[n - 1] = 0;
        p = e ? e + 1 : p + n;
        if (!buf[0] || buf[0] == '#') continue;
        for (char *s = buf, *t; nf < 8 && (t = strsep(&s, "\t")); ) f[nf++] = t;
        if (!strcmp(f[0], "cup") && nf == 7) {
            if (c->ncups == MAX_CUPS || !number(f[1], &c->cup_label[c->ncups]) || !name_ok(f[2], sizeof c->cup_icon[0])) return line;
            strcpy(c->cup_icon[c->ncups], f[2]);
            for (int k = 0; k < 4; k++) { if (!name_ok(f[3 + k], 32)) return line; strcpy(folders[c->ncups][k], f[3 + k]); }
            c->ncups++;
        } else if (!strcmp(f[0], "track") && nf == 5) {
            if (nrows == MAX_TRACKS || !name_ok(f[1], 32) || !number(f[2], &rows[nrows].label) || !name_ok(f[4], 32)) return line;
            uint32_t pre;
            if (!strcmp(f[3], "-")) rows[nrows].prefix = -1; else if (number(f[3], &pre)) rows[nrows].prefix = (int32_t)pre; else return line;
            strcpy(rows[nrows].folder, f[1]); strcpy(rows[nrows].bank, f[4]); nrows++;
        } else return line;
    }
    if (!c->ncups) return -1;
    memset(c->race_map, 0xff, sizeof c->race_map); memset(c->arena_map, 0xff, sizeof c->arena_map);
    for (int r = 0; r < c->ncups; r++)
        for (int k = 0; k < 4; k++) {
            int i = 0; while (i < nrows && strcmp(rows[i].folder, folders[r][k])) i++;
            if (i == nrows) return -1;   // a cup's track without its track row
            mk8_track_t *t = &c->track[4 * r + k];
            strcpy(t->folder, rows[i].folder); snprintf(t->pict, sizeof t->pict, "%s_00", rows[i].folder);
            t->label = rows[i].label; t->prefix = rows[i].prefix;
            int sid = track_list ? track_id(track_list, rows[i].bank) : -1;
            t->standin = (sid >= 16 && sid < 64) || (sid >= 75 && sid < BASE_IDS) ? sid : 16;   // a race track with a record (not the seasons or the arenas)
            uint8_t *rec = c->cup[r] + 16 * k; int32_t id = BASE_IDS + 4 * r + k;
            memcpy(rec, &id, 4); memcpy(rec + 4, &t->prefix, 4); memcpy(rec + 8, &t->label, 4); rec[12] = 0;
            c->race_map[4 * r + k][0] = BASE_CUPS + r; c->race_map[4 * r + k][1] = k;
        }
    c->ntracks = 4 * c->ncups;
    return 0;
}

static uint8_t *main_base(void) { for (int i = 0; i < g_nmod; i++) if (!strcmp(g_mod[i].name, "main")) return g_mod[i].base; return NULL; }

// The first cups table in the mods' folders (DM_ROMFS_OVERLAY, the first folder wins as for any file)
static void load_table(void) {
    const char *ov = getenv("DM_ROMFS_OVERLAY");
    if (!ov) return;   // the gates are in 4.0.1's main only (its patches.py rows are keyed by its build), so this runs on no other build
    char *roots = strdup(ov), *save = NULL;
    if (!roots) return;
    for (char *root = strtok_r(roots, ":", &save); root; root = strtok_r(NULL, ":", &save)) {
        char path[1024]; snprintf(path, sizeof path, "%s/Peanuts/cups.tsv", root);
        FILE *f = fopen(path, "rb"); if (!f) continue;
        static char text[64 * 1024]; size_t n = fread(text, 1, sizeof text - 1, f); fclose(f); text[n] = 0;
        int bad = n == sizeof text - 1 ? -1 : mk8_cups_parse(text, (const char *)main_base() + TRACK_ENUM, &g);
        if (bad) { memset(&g, 0, sizeof g); LOG("[RED] mk8 cups: %s %s%d: no extra cups", path, bad > 0 ? "line " : "", bad > 0 ? bad : 0); break; }
        g_has_pass = dm_aoc_usable(1);   // add-on 0100152000023001, the Booster Course Pass
        LOG("mk8 cups: %d extra cups (%d tracks from ID %d) from %s; Booster Course Pass %s", g.ncups, g.ntracks, BASE_IDS, path, g_has_pass ? "owned" : "not owned: page 2 shows the extra cups");
        break;
    }
    free(roots);
}

// Track records, 96 a table in each user's save block: time trial records of 0x1a0 bytes (empty: -1 at +0xc; a sead string at +0x80, the ghost's file name, its buffer pointer at
// +0x88) and the ghost list's entries of 0x5c (empty: -1 at +0, main+0x8def38 empties one so). An extra track's entry is the host's, a copy of the table's first empty entry with the
// pointers that pointed into that entry (its string's buffer) moved to the copy. A table with no empty entry gives the stand-in's (the track whose sound bank the extra track uses),
// emptied: never another track's record or ghost name. One block per table base and stride
static pthread_mutex_t g_rec_lock = PTHREAD_MUTEX_INITIALIZER;
static struct { uint64_t base; int64_t stride; uint8_t *mem; uint8_t made[MAX_TRACKS]; } g_rec[32];
static void rec_make(uint8_t *e, uint64_t base, int64_t stride, int k) {
    int mark = stride == 0x1a0 ? 0xc : stride == 0x5c ? 0 : -1, sid = g.track[k].standin;
    const uint8_t *t = NULL;
    for (int p = 0; mark >= 0 && p < REC_TABLE && !t; p++) {
        int32_t v; memcpy(&v, (const uint8_t *)(uintptr_t)(base + (uint64_t)p * stride) + mark, 4);
        if (v == -1) t = (const uint8_t *)(uintptr_t)(base + (uint64_t)p * stride);
    }
    int empty = t != NULL;
    if (!t) t = (const uint8_t *)(uintptr_t)(base + (uint64_t)(sid < 75 ? sid - 16 : sid - 27) * stride);
    memcpy(e, t, (size_t)stride);
    for (int64_t o = 0; o + 8 <= stride; o += 8) {
        uint64_t v; memcpy(&v, e + o, 8);
        if (v >= (uintptr_t)t && v < (uintptr_t)t + stride) { v += (uintptr_t)e - (uintptr_t)t; memcpy(e + o, &v, 8); }
    }
    if (!empty && mark >= 0) {
        int32_t none = -1; memcpy(e + mark, &none, 4);
        uint64_t s; memcpy(&s, e + 0x88, 8);
        if (stride == 0x1a0 && s >= (uintptr_t)e && s < (uintptr_t)e + stride) *(char *)(uintptr_t)s = 0;
    }
}
static uint64_t rec_entry(uint64_t base, int64_t stride, int k) {
    pthread_mutex_lock(&g_rec_lock);
    int b = 0; while (b < 32 && g_rec[b].mem && !(g_rec[b].base == base && g_rec[b].stride == stride)) b++;
    uint64_t out = 0;
    if (b < 32) {
        if (!g_rec[b].mem && (g_rec[b].mem = calloc(MAX_TRACKS, (size_t)stride))) {
            g_rec[b].base = base; g_rec[b].stride = stride;
            LOG("mk8 cups: track records at %#llx (stride %#llx): extra tracks' entries in the host's table %d", (unsigned long long)base, (unsigned long long)stride, b);
        }
        if (g_rec[b].mem) {
            uint8_t *e = g_rec[b].mem + (size_t)k * stride;
            if (!g_rec[b].made[k]) { rec_make(e, base, stride, k); g_rec[b].made[k] = 1; }
            out = (uint64_t)(uintptr_t)e;
        }
    }
    pthread_mutex_unlock(&g_rec_lock);
    return out;
}

static void set_cmp(uint64_t *regs, uint32_t a, uint32_t b) {   // the flags of cmp wA, wB
    uint32_t r = a - b;
    regs[NZCV] = (uint64_t)((r >> 31) << 31 | (uint32_t)(r == 0) << 30 | (uint32_t)(a >= b) << 29 | (((a ^ b) & (a ^ r)) >> 31) << 28);
}

static void cups_gate(uint64_t *regs, int param) {
    int kind = param & 15, r0 = param >> 4 & 31, r1 = param >> 9 & 31, r2 = param >> 14 & 31, r3 = param >> 19 & 31;
    switch (kind) {
    case K_CTOR:   // x0 = the course object; its constructor runs once, at the first menu
        g_obj = regs[0];
        if (!g_ready) { g_ready = 1; load_table(); }
        return;
    case K_CUP: {   // add xD, xB, xI, lsl #7: the cup entry (an index the game's check let through only for the extra cups; any other out of range reads entry 0, as before)
        int64_t i = (int64_t)regs[r2];
        if (extra_cup(i) && regs[r1] == g_obj) { regs[r0] = (uint64_t)(uintptr_t)g.cup[i - BASE_CUPS]; return; }
        regs[r0] = regs[r1] + (uint64_t)(i < BASE_CUPS ? i : 0) * 0x80;
        return;
    }
    case K_MAP_RACE: case K_MAP_ARENA: {   // add xD, xB, xI, lsl #3, read at +0xC80 / +0x1058: the track's map entry
        int64_t i = (int64_t)regs[r2];
        if (extra_id(i) && regs[r1] == g_obj) {
            regs[r0] = kind == K_MAP_RACE ? (uint64_t)(uintptr_t)g.race_map[i - BASE_IDS] - RACE_MAP : (uint64_t)(uintptr_t)g.arena_map[i - BASE_IDS] - ARENA_MAP;
            return;
        }
        regs[r0] = regs[r1] + (uint64_t)(i < BASE_IDS ? i : 0) * 8;
        return;
    }
    case K_NAME: {   // the track enum's name for index w19 (ID + 1) above 123: the game's answer is null
        int64_t idx = (int32_t)regs[19];
        regs[0] = extra_id(idx - 1) ? (uint64_t)(uintptr_t)g.track[idx - 1 - BASE_IDS].folder : 0;
        return;
    }
    case K_PASS: {   // the pass check's "none" (3) for cups beyond 23: an extra cup is there (0)
        int32_t cup = *(const int32_t *)(uintptr_t)regs[1];
        regs[9] = extra_cup(cup) ? 0 : 3;
        return;
    }
    case K_CUPLABEL: {   // ldr w0, [x8, x9, lsl #2]: the cup's name label
        int64_t i = (int64_t)regs[9];
        regs[0] = extra_cup(i) ? g.cup_label[i - BASE_CUPS] : *(const uint32_t *)(uintptr_t)(regs[8] + (uint64_t)i * 4);
        return;
    }
    case K_PICT: {   // ldr x20, [x8]: the course picture name of track [x21]
        int32_t id = *(const int32_t *)(uintptr_t)regs[21];
        regs[20] = extra_id(id) ? (uint64_t)(uintptr_t)g.track[id - BASE_IDS].pict : *(const uint64_t *)(uintptr_t)regs[8];
        return;
    }
    case K_PAGE:   // the cup select turns to page 2 with the buttons in w20: without the pass it shows the extra cups, with it L does (bit 11; R and the cursor show the pass's).
        // Never in local wireless play (DM_COOP, hle_coop.c): another console without the same mod has no track 123
        if (g.ncups) g_page_extra = !getenv("DM_COOP") && (!g_has_pass || (regs[20] & 1u << 11));
        return;
    case K_PAGE2: {   // str w25: page 2's button cup (12 to 23); an extra cup, or none (-1) past the last
        int32_t c = (int32_t)regs[25];
        if (g.ncups && g_page_extra && c >= 12 && c < 24) regs[25] = (uint32_t)(c - 12 < g.ncups ? BASE_CUPS + c - 12 : -1);
        return;
    }
    case K_REC: {   // madd xA, xP, xS, xB (a record's address: position, stride, table): position 96 and up is an extra track's (ID 123 + k takes position 107 + k)
        int64_t pos = (int32_t)regs[r1], stride = (int32_t)regs[r2];
        if (pos >= REC_TABLE && extra_id(pos + 16) && stride > 0 && stride <= 0x10000) {
            uint64_t e = rec_entry(regs[r3], stride, (int)(pos + 16 - BASE_IDS));
            if (e) { regs[r0] = e; return; }
        }
        regs[r0] = regs[r3] + (uint64_t)(pos * stride);
        return;
    }
    case K_LOOP:   // cmp wN, #123 closing a loop over track IDs: the extra tracks too
        set_cmp(regs, (uint32_t)regs[r0], BASE_IDS + g.ntracks);
        return;
    case K_ICON: {   // ldr x2, [x8, x9, lsl #3]: the in-race cup icon's name for the cup at [sp + 0x2c] (the game capped it at 23)
        int32_t cup = *(const int32_t *)(uintptr_t)(regs[GATE_SP] + 16 + 0x2c);
        regs[2] = extra_cup(cup) ? (uint64_t)(uintptr_t)g.cup_icon[cup - BASE_CUPS] : *(const uint64_t *)(uintptr_t)(regs[8] + regs[9] * 8);
        return;
    }
    }
}

__attribute__((constructor)) static void mk8_cups_attach(void) { gate_obs_set(OBS_MK8_CUPS, cups_gate); }
