// Peanuts Co-op, auth: internet play's room code and message authentication. SHA-256 as FIPS 180-4 §6.2 specifies
// it, HMAC-SHA256 as RFC 2104 / FIPS 198-1, HKDF as RFC 5869.
// Integrity and authentication only: nothing here encrypts (encryption would take a vetted library such as Monocypher).
// - Room code: 16 symbols of Crockford's base32 (0-9 and A-Z without I, L, O, U), 80 bits from the system's random source, shown XXXX-XXXX-XXXX-XXXX.
// - Keys: prk = HKDF-Extract(the protocol's salt, the 16 symbols); k_auth = Expand(prk, "auth"); room id = Expand(prk, "relay room id", 16), the
//   only thing a relay sees (it cannot get the code or k_auth back from it). A link's keys: HKDF over k_auth with both nonces as the salt.
// Algorithms live in crates/rt-horizon/src/coop_auth.rs (pn_horizon.h); this file is the thin C bridge and system-RNG glue.
#include "coop_int.h"
#include "../../include/pn_horizon.h"

_Static_assert(sizeof(csha) == sizeof(PnHzCoopSha), "csha size mismatch");
_Static_assert(_Alignof(csha) == _Alignof(PnHzCoopSha), "csha align mismatch");
_Static_assert(offsetof(csha, h) == offsetof(PnHzCoopSha, h), "csha.h offset mismatch");
_Static_assert(offsetof(csha, len) == offsetof(PnHzCoopSha, len), "csha.len offset mismatch");
_Static_assert(offsetof(csha, buf) == offsetof(PnHzCoopSha, buf), "csha.buf offset mismatch");
_Static_assert(offsetof(csha, n) == offsetof(PnHzCoopSha, n), "csha.n offset mismatch");
_Static_assert(sizeof(chmac) == sizeof(PnHzCoopHmac), "chmac size mismatch");
_Static_assert(_Alignof(chmac) == _Alignof(PnHzCoopHmac), "chmac align mismatch");
_Static_assert(offsetof(chmac, in) == offsetof(PnHzCoopHmac, inner), "chmac.in offset mismatch");
_Static_assert(offsetof(chmac, out) == offsetof(PnHzCoopHmac, outer), "chmac.out offset mismatch");
_Static_assert(COOP_ROOM_LEN == PN_HZ_COOP_ROOM_LEN, "COOP_ROOM_LEN mismatch");
_Static_assert(COOP_ROOM_SHOWN == PN_HZ_COOP_ROOM_SHOWN, "COOP_ROOM_SHOWN mismatch");
_Static_assert(CAUTH_TAG == PN_HZ_COOP_AUTH_TAG, "CAUTH_TAG mismatch");

void csha_init(csha *s) {
    pn_hz_coop_sha_init((PnHzCoopSha *)(void *)s);
}

void csha_update(csha *s, const void *data, size_t n) {
    pn_hz_coop_sha_update((PnHzCoopSha *)(void *)s, (const uint8_t *)data, n);
}

void csha_final(csha *s, uint8_t out[32]) {
    pn_hz_coop_sha_final((PnHzCoopSha *)(void *)s, out);
}

void csha256(const void *p, size_t n, uint8_t out[32]) {
    pn_hz_coop_sha256((const uint8_t *)p, n, out);
}

void chmac_key(chmac *k, const void *key, size_t n) {
    pn_hz_coop_hmac_key((PnHzCoopHmac *)(void *)k, (const uint8_t *)key, n);
}

void chmac_start(const chmac *k, csha *s) {
    pn_hz_coop_hmac_start((const PnHzCoopHmac *)(const void *)k, (PnHzCoopSha *)(void *)s);
}

void chmac_end(const chmac *k, csha *s, uint8_t out[32]) {
    pn_hz_coop_hmac_end((const PnHzCoopHmac *)(const void *)k, (PnHzCoopSha *)(void *)s, out);
}

void chmac_once(const void *key, size_t kn, const void *msg, size_t mn, uint8_t out[32]) {
    pn_hz_coop_hmac_once((const uint8_t *)key, kn, (const uint8_t *)msg, mn, out);
}

void chkdf_extract(const void *salt, size_t sn, const void *ikm, size_t in, uint8_t prk[32]) {
    pn_hz_coop_hkdf_extract((const uint8_t *)salt, sn, (const uint8_t *)ikm, in, prk);
}

int chkdf_expand(const uint8_t prk[32], const void *info, size_t infon, uint8_t *out, size_t outn) {
    return (int)pn_hz_coop_hkdf_expand(prk, (const uint8_t *)info, infon, out, outn);
}

int cct_eq(const void *a, const void *b, size_t n) {
    return (int)pn_hz_coop_ct_eq((const uint8_t *)a, (const uint8_t *)b, n);
}

void cwipe(void *p, size_t n) {
    pn_hz_coop_wipe((uint8_t *)p, n);
}

int coop_room_normalize(const char *in, char out[COOP_ROOM_LEN + 1]) {
    return (int)pn_hz_coop_room_normalize(in, out);
}

void coop_room_new(char out[COOP_ROOM_LEN + 1]) {
    uint8_t r[COOP_ROOM_LEN];
    cplat_random(r, sizeof r);
    pn_hz_coop_room_from_random(r, out);
    pn_hz_coop_wipe(r, sizeof r);
}

void coop_room_format(const char *norm, char out[COOP_ROOM_SHOWN]) {
    pn_hz_coop_room_format(norm, out);
}

void croom_keys(const char *norm, uint8_t k_auth[32], uint8_t room_id[16]) {
    pn_hz_coop_room_keys(norm, k_auth, room_id);
}

void cauth_proof(const uint8_t k_auth[32], int host, const uint8_t ns[16], const uint8_t nh[16], const uint8_t *hello, size_t hn, uint8_t out[32]) {
    pn_hz_coop_auth_proof(k_auth, host, ns, nh, hello, hn, out);
}

void cauth_link_keys(conn *c, const uint8_t k_auth[32], const uint8_t ns[16], const uint8_t nh[16], int host) {
    pn_hz_coop_link_keys(k_auth, ns, nh, host,
                         (PnHzCoopHmac *)(void *)&c->ktx,
                         (PnHzCoopHmac *)(void *)&c->krx,
                         (PnHzCoopHmac *)(void *)&c->kutx,
                         (PnHzCoopHmac *)(void *)&c->kurx);
    c->seq_tx = 0;
    c->seq_rx = 0;
    c->useq_tx = 0;
    c->useq_max = 0;
    c->uwin = 0;
    c->keyed = 1;
}

void cauth_frame_tag(const chmac *k, uint64_t seq, const uint8_t *hdr5, const uint8_t *body, size_t n, uint8_t tag[CAUTH_TAG]) {
    pn_hz_coop_frame_tag((const PnHzCoopHmac *)(const void *)k, seq, hdr5, body, n, tag);
}

void cauth_udp_tag(const chmac *k, const uint8_t *pkt, size_t n, uint8_t tag[CAUTH_TAG]) {
    pn_hz_coop_udp_tag((const PnHzCoopHmac *)(const void *)k, pkt, n, tag);
}

int cauth_replay_ok(uint64_t *max, uint64_t *win, uint64_t seq) {
    return (int)pn_hz_coop_replay_ok(max, win, seq);
}
