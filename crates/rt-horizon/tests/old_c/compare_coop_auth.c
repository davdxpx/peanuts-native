// SPDX-License-Identifier: GPL-3.0-only
// rt-horizon's co-op auth (coop_auth.rs) beside the C it was ported from (old_coop_auth.h):
// SHA-256, HMAC-SHA256, HKDF-SHA256, constant-time compare, wipe, Crockford room code normalize / random / format / keys,
// handshake proofs, link keys, frame/UDP tags, and 64-packet replay window across boundary and randomized inputs.
#include "old_coop_auth.h"
#include "pn_horizon.h"
#include <stdio.h>

static uint64_t g_rng = 0x9e3779b97f4a7c15ull;
static uint64_t rng_next(void) {
    uint64_t x = g_rng;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    g_rng = x;
    return x * 0x2545f4914f6cdd1dull;
}

static void fill_rand(uint8_t *buf, size_t n) {
    for (size_t i = 0; i < n; i++) buf[i] = (uint8_t)(rng_next() >> 32);
}

static long g_checks, g_bad;

static void check_bytes(const char *what, const uint8_t *a, const uint8_t *b, size_t n) {
    g_checks++;
    if (n && memcmp(a, b, n) != 0) {
        if (g_bad++ < 16) printf("FAIL %s: %zu bytes differ\n", what, n);
    }
}

static void check_int(const char *what, int a, int b) {
    g_checks++;
    if (a != b) {
        if (g_bad++ < 16) printf("FAIL %s: old=%d new=%d\n", what, a, b);
    }
}

static void check_u64(const char *what, uint64_t a, uint64_t b) {
    g_checks++;
    if (a != b) {
        if (g_bad++ < 16) printf("FAIL %s: old=%llu new=%llu\n", what, (unsigned long long)a, (unsigned long long)b);
    }
}

int main(void) {
    // 1. Struct layout parity
    check_int("sizeof(sha)", (int)sizeof(old_csha), (int)sizeof(PnHzCoopSha));
    check_int("sizeof(hmac)", (int)sizeof(old_chmac), (int)sizeof(PnHzCoopHmac));
    check_int("ROOM_LEN", OLD_COOP_ROOM_LEN, PN_HZ_COOP_ROOM_LEN);
    check_int("ROOM_SHOWN", OLD_COOP_ROOM_SHOWN, PN_HZ_COOP_ROOM_SHOWN);
    check_int("AUTH_TAG", OLD_CAUTH_TAG, PN_HZ_COOP_AUTH_TAG);

    // 2. SHA-256 single-shot and streaming across lengths 0..300
    uint8_t msg[320];
    for (size_t len = 0; len <= 300; len++) {
        fill_rand(msg, len);
        uint8_t d_old[32], d_new[32];
        old_csha256(msg, len, d_old);
        pn_hz_coop_sha256(msg, len, d_new);
        check_bytes("sha256", d_old, d_new, 32);

        // Random chunked streaming
        old_csha so;
        PnHzCoopSha sn;
        old_csha_init(&so);
        pn_hz_coop_sha_init(&sn);
        size_t off = 0;
        while (off < len) {
            size_t step = (size_t)(rng_next() % 73);
            if (step > len - off) step = len - off;
            old_csha_update(&so, msg + off, step);
            pn_hz_coop_sha_update(&sn, msg + off, step);
            off += step;
        }
        old_csha_final(&so, d_old);
        pn_hz_coop_sha_final(&sn, d_new);
        check_bytes("sha256_stream", d_old, d_new, 32);
    }

    // 3. HMAC-SHA256 across key lengths 0..160 (short, 64, >64) and streaming
    uint8_t key[160];
    for (size_t kl = 0; kl <= 160; kl++) {
        size_t ml = (size_t)(rng_next() % 260);
        fill_rand(key, kl);
        fill_rand(msg, ml);
        uint8_t m_old[32], m_new[32];
        old_chmac_once(key, kl, msg, ml, m_old);
        pn_hz_coop_hmac_once(key, kl, msg, ml, m_new);
        check_bytes("hmac_once", m_old, m_new, 32);

        old_chmac ko;
        PnHzCoopHmac kn;
        old_csha so;
        PnHzCoopSha sn;
        old_chmac_key(&ko, key, kl);
        pn_hz_coop_hmac_key(&kn, key, kl);
        old_chmac_start(&ko, &so);
        pn_hz_coop_hmac_start(&kn, &sn);
        size_t split = ml ? (size_t)(rng_next() % ml) : 0;
        old_csha_update(&so, msg, split);
        old_csha_update(&so, msg + split, ml - split);
        pn_hz_coop_sha_update(&sn, msg, split);
        pn_hz_coop_sha_update(&sn, msg + split, ml - split);
        old_chmac_end(&ko, &so, m_old);
        pn_hz_coop_hmac_end(&kn, &sn, m_new);
        check_bytes("hmac_stream", m_old, m_new, 32);
    }

    // 4. HKDF-Extract & HKDF-Expand across salt/ikm/info/output lengths and boundary 255*32
    uint8_t salt[96], info[96], prk_old[32], prk_new[32];
    static uint8_t okm_old[255 * 32 + 1], okm_new[255 * 32 + 1];
    for (int i = 0; i < 200; i++) {
        size_t sl = (i % 5 == 0) ? 0 : (size_t)(rng_next() % sizeof salt);
        size_t il = (size_t)(rng_next() % 128);
        size_t infl = (i % 4 == 0) ? 0 : (size_t)(rng_next() % sizeof info);
        size_t ol = (i == 0) ? 0 : (i == 1) ? 255 * 32 : (size_t)(rng_next() % 512);
        fill_rand(salt, sl);
        fill_rand(msg, il);
        fill_rand(info, infl);
        const uint8_t *sp = (i % 10 == 0) ? NULL : salt;
        old_chkdf_extract(sp, sl, msg, il, prk_old);
        pn_hz_coop_hkdf_extract(sp, sl, msg, il, prk_new);
        check_bytes("hkdf_extract", prk_old, prk_new, 32);

        int ro = old_chkdf_expand(prk_old, infl ? info : NULL, infl, okm_old, ol);
        int rn = (int)pn_hz_coop_hkdf_expand(prk_new, infl ? info : NULL, infl, okm_new, ol);
        check_int("hkdf_expand_rc", ro, rn);
        check_bytes("hkdf_expand", okm_old, okm_new, ol);
    }
    check_int("hkdf_expand_overflow",
              old_chkdf_expand(prk_old, info, 4, okm_old, 255 * 32 + 1),
              (int)pn_hz_coop_hkdf_expand(prk_new, info, 4, okm_new, 255 * 32 + 1));

    // 5. ct_eq and wipe
    for (int i = 0; i < 200; i++) {
        size_t n = (size_t)(rng_next() % 128);
        uint8_t a[128], b[128];
        fill_rand(a, n);
        memcpy(b, a, n);
        if (n && (i & 1)) b[rng_next() % n] ^= (uint8_t)(1 + (rng_next() % 255));
        check_int("ct_eq", old_cct_eq(a, b, n), (int)pn_hz_coop_ct_eq(a, b, n));
        old_cwipe(a, n);
        pn_hz_coop_wipe(b, n);
        check_bytes("wipe", a, b, n);
        for (size_t j = 0; j < n; j++) {
            check_int("wipe_zero", 0, b[j]);
        }
    }

    // 6. Room code normalize, from_random, format, room_keys
    static const char *const cases[] = {
        NULL,
        "",
        "0123456789ABCDEF",
        "0123-4567-89ab-cdef",
        "o i l O I L 0123-4567-89",
        "  o1i-l234 5678-vwxz  ",
        "0123456789ABCDEU",
        "0123456789ABCDE",
        "0123456789ABCDEFG",
        "0123-4567-89AB-CD!F",
        "----0123----4567----89AB----CDEF----",
        "\x80" "123456789ABCDEF",
    };
    for (size_t i = 0; i < sizeof cases / sizeof *cases; i++) {
        char o_old[OLD_COOP_ROOM_LEN + 1] = {0}, o_new[PN_HZ_COOP_ROOM_LEN + 1] = {0};
        int ro = old_coop_room_normalize(cases[i], o_old);
        int rn = (int)pn_hz_coop_room_normalize(cases[i], o_new);
        check_int("room_normalize_rc", ro, rn);
        if (ro && rn) {
            check_bytes("room_normalize_out", (const uint8_t *)o_old, (const uint8_t *)o_new, OLD_COOP_ROOM_LEN + 1);
        }
    }
    static const char alphabet[] = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz- !@#_\x80\xff";
    for (int i = 0; i < 5000; i++) {
        char raw[40];
        size_t n = (size_t)(rng_next() % 32);
        for (size_t j = 0; j < n; j++) raw[j] = alphabet[rng_next() % (sizeof alphabet - 1)];
        raw[n] = 0;
        char o_old[OLD_COOP_ROOM_LEN + 1] = {0}, o_new[PN_HZ_COOP_ROOM_LEN + 1] = {0};
        int ro = old_coop_room_normalize(raw, o_old);
        int rn = (int)pn_hz_coop_room_normalize(raw, o_new);
        check_int("room_normalize_rand_rc", ro, rn);
        if (ro && rn) {
            check_bytes("room_normalize_rand_out", (const uint8_t *)o_old, (const uint8_t *)o_new, OLD_COOP_ROOM_LEN + 1);
        }
    }

    for (int i = 0; i < 500; i++) {
        uint8_t r[16];
        fill_rand(r, sizeof r);
        char c_old[OLD_COOP_ROOM_LEN + 1], c_new[PN_HZ_COOP_ROOM_LEN + 1];
        old_coop_room_from_random(r, c_old);
        pn_hz_coop_room_from_random(r, c_new);
        check_bytes("room_from_random", (const uint8_t *)c_old, (const uint8_t *)c_new, OLD_COOP_ROOM_LEN + 1);

        // Test format across full and truncated lengths 0..16
        size_t cut = (i < 17) ? (size_t)i : 16;
        char sub[17];
        memcpy(sub, c_old, cut);
        sub[cut] = 0;
        char f_old[OLD_COOP_ROOM_SHOWN], f_new[PN_HZ_COOP_ROOM_SHOWN];
        memset(f_old, 0xaa, sizeof f_old);
        memset(f_new, 0xaa, sizeof f_new);
        old_coop_room_format(sub, f_old);
        pn_hz_coop_room_format(sub, f_new);
        check_bytes("room_format", (const uint8_t *)f_old, (const uint8_t *)f_new, strlen(f_old) + 1);

        uint8_t ka_old[32], ka_new[32], rid_old[16], rid_new[16];
        old_croom_keys(c_old, ka_old, rid_old);
        pn_hz_coop_room_keys(c_new, ka_new, rid_new);
        check_bytes("room_keys_auth", ka_old, ka_new, 32);
        check_bytes("room_keys_id", rid_old, rid_new, 16);
    }

    // 7. Handshake proofs, link keys, frame tags, UDP tags
    for (int i = 0; i < 200; i++) {
        uint8_t k_auth[32], ns[16], nh[16], hello[48], hdr5[5], body[200];
        fill_rand(k_auth, sizeof k_auth);
        fill_rand(ns, sizeof ns);
        fill_rand(nh, sizeof nh);
        size_t hn = (i % 3 == 0) ? 0 : (size_t)(1 + (rng_next() % sizeof hello));
        fill_rand(hello, hn);
        int host = i & 1;

        uint8_t p_old[32], p_new[32];
        old_cauth_proof(k_auth, host, ns, nh, hn ? hello : NULL, hn, p_old);
        pn_hz_coop_auth_proof(k_auth, host, ns, nh, hn ? hello : NULL, hn, p_new);
        check_bytes("auth_proof", p_old, p_new, 32);

        old_chmac o_tx, o_rx, o_utx, o_urx;
        PnHzCoopHmac n_tx, n_rx, n_utx, n_urx;
        old_cauth_link_keys(k_auth, ns, nh, host, &o_tx, &o_rx, &o_utx, &o_urx);
        pn_hz_coop_link_keys(k_auth, ns, nh, host, &n_tx, &n_rx, &n_utx, &n_urx);

        uint64_t seq = rng_next();
        size_t bn = (i % 4 == 0) ? 0 : (size_t)(rng_next() % sizeof body);
        fill_rand(hdr5, sizeof hdr5);
        fill_rand(body, bn);
        uint8_t t_old[OLD_CAUTH_TAG], t_new[PN_HZ_COOP_AUTH_TAG];

        old_cauth_frame_tag(&o_tx, seq, hdr5, bn ? body : NULL, bn, t_old);
        pn_hz_coop_frame_tag(&n_tx, seq, hdr5, bn ? body : NULL, bn, t_new);
        check_bytes("frame_tag_tx", t_old, t_new, OLD_CAUTH_TAG);

        old_cauth_frame_tag(&o_rx, seq + 1, hdr5, bn ? body : NULL, bn, t_old);
        pn_hz_coop_frame_tag(&n_rx, seq + 1, hdr5, bn ? body : NULL, bn, t_new);
        check_bytes("frame_tag_rx", t_old, t_new, OLD_CAUTH_TAG);

        old_cauth_udp_tag(&o_utx, bn ? body : NULL, bn, t_old);
        pn_hz_coop_udp_tag(&n_utx, bn ? body : NULL, bn, t_new);
        check_bytes("udp_tag_tx", t_old, t_new, OLD_CAUTH_TAG);

        old_cauth_udp_tag(&o_urx, bn ? body : NULL, bn, t_old);
        pn_hz_coop_udp_tag(&n_urx, bn ? body : NULL, bn, t_new);
        check_bytes("udp_tag_rx", t_old, t_new, OLD_CAUTH_TAG);
    }

    // 8. Replay window parity across edge cases and 100,000 randomized sequence steps
    uint64_t max_o = 0, win_o = 0, max_n = 0, win_n = 0;
    static const uint64_t edges[] = {0, 1, 1, 2, 64, 1, 2, 3, 65, 1, 2, 3, 63, 128, 64, 65, 65, 200, 136, 137, 137, 0};
    for (size_t i = 0; i < sizeof edges / sizeof *edges; i++) {
        check_int("replay_edge", old_cauth_replay_ok(&max_o, &win_o, edges[i]), (int)pn_hz_coop_replay_ok(&max_n, &win_n, edges[i]));
        check_u64("replay_edge_max", max_o, max_n);
        check_u64("replay_edge_win", win_o, win_n);
    }
    max_o = win_o = max_n = win_n = 0;
    for (int i = 0; i < 100000; i++) {
        uint64_t seq;
        uint64_t r = rng_next();
        switch (r % 6) {
            case 0: seq = 0; break;
            case 1: seq = max_o + 1; break;
            case 2: seq = max_o + (r % 80); break;
            case 3: seq = max_o > (r % 70) ? max_o - (r % 70) : 0; break;
            case 4: seq = max_o > 63 ? max_o - 63 : 1; break;
            default: seq = max_o > 64 ? max_o - 64 : 1; break;
        }
        check_int("replay_rand", old_cauth_replay_ok(&max_o, &win_o, seq), (int)pn_hz_coop_replay_ok(&max_n, &win_n, seq));
        check_u64("replay_rand_max", max_o, max_n);
        check_u64("replay_rand_win", win_o, win_n);
    }

    printf("%ld checks, %ld different\n", g_checks, g_bad);
    return g_bad != 0;
}
