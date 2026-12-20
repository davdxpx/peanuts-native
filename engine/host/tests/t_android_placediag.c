// Placed memory's diagnostics (vka_placediag.h; vka_mem.c "N placements" and "N give-backs" lines, [longframe] "waited for give-backs"): asks counted by their text,
// the top asks and the rest on the line, a range given back and placed again within 2 s counted once, and a placement that waits for a queued give-back over its range
// (vka_pend.h, as vka_mem.c pend_wait does it) counted with its time. Prints an example of the line's tail
#include "../../gfx/vk_android/vka_pend.h"
#include "../../gfx/vk_android/vka_placediag.h"
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static int fails;
#define CHECK(c, ...) do { if (!(c)) { fails++; printf("FAIL %s:%d: ", __FILE__, __LINE__); printf(__VA_ARGS__); printf("\n"); } } while (0)
static uint64_t mono_ns(void) { struct timespec ts; clock_gettime(CLOCK_MONOTONIC, &ts); return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec; }
#define MIB (1ull << 20)

static vkpg_tab g_pg;
static vkpd_tab g_pend = VKPD_INIT;
static pthread_mutex_t g_pl = PTHREAD_MUTEX_INITIALIZER;
static _Atomic int queued;

static int pend_wait(uint64_t lo, uint64_t hi) {   // vka_mem.c pend_wait_as: caller holds g_pl; 1 = it waited
    if (!vkpd_busy(&g_pend, lo, hi)) return 0;
    uint64_t t0 = mono_ns();
    pthread_mutex_unlock(&g_pl); vkpd_wait(&g_pend, lo, hi); pthread_mutex_lock(&g_pl);
    vkpg_pend(&g_pg, mono_ns() - t0);
    return 1;
}
static void *giveback(void *arg) {   // gpb_pool_del + the worker: detach under g_pl (pending, in the ring), the give-back 60 ms later
    uint64_t *r = arg;
    pthread_mutex_lock(&g_pl); vkpd_add(&g_pend, r[0], r[1]); vkpg_gone(&g_pg, r[0], r[1], mono_ns()); pthread_mutex_unlock(&g_pl);
    atomic_store(&queued, 1);
    usleep(60000);
    vkpd_done(&g_pend, r[0], r[1]);
    return NULL;
}

int main(void) {
    char line[512];
    // asks by text: the same literal, an equal text at another address, the top three by bytes and the rest
    static const char buf[] = "a buffer";
    char buf2[16]; strcpy(buf2, "a buffer");
    vkpg_ask(&g_pg, buf, 4 * MIB); vkpg_ask(&g_pg, buf2, 4 * MIB); vkpg_ask(&g_pg, buf, 0);
    vkpg_ask(&g_pg, "the pool's address", 64 * MIB);
    vkpg_ask(&g_pg, "a texture's address, block-compressed", 16 * MIB); vkpg_ask(&g_pg, "a texture's address", 2 * MIB);
    vkpg_ask(&g_pg, "a linear texture", 1 * MIB);
    CHECK(g_pg.nw == 5, "rows %d (want 5: one per text)", g_pg.nw);
    CHECK(g_pg.w[0].n == 2 && g_pg.w[0].bytes == 8 * MIB, "a buffer: %llu asks, %llu bytes", (unsigned long long)g_pg.w[0].n, (unsigned long long)g_pg.w[0].bytes);
    vkpg_line(&g_pg, line, sizeof line);
    CHECK(strstr(line, "by ask: the pool's address 1 (64 MiB), a texture's address, block-compressed 1 (16 MiB), a buffer 2 (8 MiB), the rest 2 (3 MiB)"), "top asks: %s", line);
    static char names[20][16];   // (static: the table holds the pointers)
    for (int i = 0; i < 20; i++) { snprintf(names[i], sizeof names[i], "ask %d", i); vkpg_ask(&g_pg, names[i], MIB); }
    CHECK(g_pg.nw == VKPG_WHY && g_pg.other_n == 20 - (VKPG_WHY - 5), "past %d texts: other %llu", VKPG_WHY, (unsigned long long)g_pg.other_n);

    // placed again: same start and size within 2 s, once per give-back
    uint64_t now = 10ull * 1000000000ull;
    vkpg_gone(&g_pg, 0x100000, 0x900000, now);
    CHECK(!vkpg_place(&g_pg, 0x100000, 0x800000, now + 1000), "another size is not placed again");
    CHECK(vkpg_place(&g_pg, 0x100000, 0x900000, now + 1500000000ull), "same range 1.5 s later: placed again");
    CHECK(!vkpg_place(&g_pg, 0x100000, 0x900000, now + 1600000000ull), "the give-back counts once");
    vkpg_gone(&g_pg, 0x200000, 0x300000, now);
    CHECK(!vkpg_place(&g_pg, 0x200000, 0x300000, now + 2500000000ull), "2.5 s later: not counted");
    for (int i = 0; i < 100; i++) vkpg_gone(&g_pg, 0x1000000 + (uint64_t)i * 0x10000, 0x1010000 + (uint64_t)i * 0x10000, now + 3000000000ull);   // the ring wraps
    CHECK(vkpg_place(&g_pg, 0x1000000 + 99 * 0x10000, 0x1010000 + 99 * 0x10000, now + 3000000001ull), "the newest of a wrapped ring is found");
    CHECK(!vkpg_place(&g_pg, 0x1000000, 0x1010000, now + 3000000001ull), "the oldest of a wrapped ring is gone");
    CHECK(g_pg.again_n == 2 && g_pg.again_bytes == 8 * MIB + 0x10000, "placed again %llu, %llu bytes", (unsigned long long)g_pg.again_n, (unsigned long long)g_pg.again_bytes);

    // a placement over a give-back queued on another thread waits, and the wait is counted with its time
    uint64_t r[2] = {0x40000000, 0x40800000}; pthread_t th;
    pthread_create(&th, NULL, giveback, r);
    while (!atomic_load(&queued)) usleep(100);
    pthread_mutex_lock(&g_pl);
    int waited = 0; while (pend_wait(r[0], r[1])) waited++;
    int again = vkpg_place(&g_pg, r[0], r[1], mono_ns());
    pthread_mutex_unlock(&g_pl);
    pthread_join(th, NULL);
    CHECK(waited == 1 && g_pg.pend_n == 1, "waits %d, counted %llu", waited, (unsigned long long)g_pg.pend_n);
    CHECK(g_pg.pend_ns >= 40000000ull, "the wait's time %.1f ms (the give-back took 60 ms)", g_pg.pend_ns / 1e6);
    CHECK(again && g_pg.again_n == 3, "the range given back and placed after the wait: placed again");
    pthread_mutex_lock(&g_pl); CHECK(!pend_wait(r[0], r[1]), "nothing pending: no wait"); pthread_mutex_unlock(&g_pl);
    CHECK(g_pg.pend_n == 1, "a call that did not wait is not counted");

    vkpg_line(&g_pg, line, sizeof line);
    printf("example: placed memory: 256 placements: ...; 812 memory maps of 65530 at the last count%s\n", line);
    if (fails) { printf("t_android_placediag: %d failed\n", fails); return 1; }
    printf("t_android_placediag: ok\n");
    return 0;
}
