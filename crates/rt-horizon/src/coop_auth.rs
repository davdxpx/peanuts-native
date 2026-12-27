// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Co-op internet play's room code and message authentication (`engine/peanuts/coop/coop_auth.c`):
//! SHA-256 (FIPS 180-4 section 6.2), HMAC-SHA256 (RFC 2104 / FIPS 198-1), HKDF-SHA256 (RFC 5869),
//! Crockford base32 room codes, handshake proofs, per-direction link keys, frame/UDP tags, and a
//! 64-packet datagram replay window.
//!
//! Integrity and authentication only: nothing here encrypts.
//!
//! Ported from pokopia-native's co-op module (`engine/peanuts/coop/coop_auth.c`, MIT licence,
//! `engine/peanuts/coop/LICENSE`, credited in `app/NOTICE.md`).

use core::ffi::{CStr, c_char};
use core::hint::black_box;
use core::mem::MaybeUninit;
use core::ptr::{copy_nonoverlapping, read_volatile, write_volatile};
use core::slice;

/// Number of Crockford base32 symbols in a normalized co-op room code (80 bits).
pub const PN_HZ_COOP_ROOM_LEN: usize = 16;

/// Buffer size for a formatted co-op room code (`XXXX-XXXX-XXXX-XXXX` plus NUL).
pub const PN_HZ_COOP_ROOM_SHOWN: usize = 20;

/// Truncated HMAC-SHA256 tag length in bytes attached to each frame and datagram (128 bits, RFC 4868).
pub const PN_HZ_COOP_AUTH_TAG: usize = 16;

/// Streaming SHA-256 state, layout-compatible with C `csha` in `engine/peanuts/coop/coop_int.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PnHzCoopSha {
    pub h: [u32; 8],
    pub len: u64,
    pub buf: [u8; 64],
    pub n: usize,
}

/// Pre-hashed HMAC-SHA256 inner and outer pad states, layout-compatible with C `chmac`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PnHzCoopHmac {
    pub inner: PnHzCoopSha,
    pub outer: PnHzCoopSha,
}

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const B32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

const ROOM_KEY_SALT: &[u8] = b"pokopia-coop room v1";
const PROOF_LABEL_HOST: &[u8] = b"PKP3 host proof";
const PROOF_LABEL_STATION: &[u8] = b"PKP3 station proof";

#[inline]
unsafe fn raw_slice<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        // SAFETY: caller verified `ptr` is non-null and valid for `len` bytes.
        unsafe { slice::from_raw_parts(ptr, len) }
    }
}

#[inline]
fn wipe_bytes(buf: &mut [u8]) {
    let ptr = buf.as_mut_ptr();
    for i in 0..buf.len() {
        // SAFETY: `i < buf.len()` is in bounds of `buf`.
        unsafe { write_volatile(ptr.add(i), 0) };
    }
}

#[inline]
fn wipe_sha(s: &mut PnHzCoopSha) {
    let h_ptr = s.h.as_mut_ptr();
    for i in 0..8 {
        // SAFETY: `i < 8` is in bounds of `s.h`.
        unsafe { write_volatile(h_ptr.add(i), 0) };
    }
    // SAFETY: valid mutable references to fields of `s`.
    unsafe {
        write_volatile(&mut s.len, 0);
        write_volatile(&mut s.n, 0);
    }
    wipe_bytes(&mut s.buf);
}

#[inline]
fn wipe_hmac(k: &mut PnHzCoopHmac) {
    wipe_sha(&mut k.inner);
    wipe_sha(&mut k.outer);
}

fn sha_block(h: &mut [u32; 8], p: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (t, word) in w.iter_mut().take(16).enumerate() {
        let off = 4 * t;
        *word = u32::from_be_bytes([p[off], p[off + 1], p[off + 2], p[off + 3]]);
    }
    for t in 16..64 {
        let x0 = w[t - 15];
        let s0 = x0.rotate_right(7) ^ x0.rotate_right(18) ^ (x0 >> 3);
        let x1 = w[t - 2];
        let s1 = x1.rotate_right(17) ^ x1.rotate_right(19) ^ (x1 >> 10);
        w[t] = w[t - 16]
            .wrapping_add(s0)
            .wrapping_add(w[t - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut k] = *h;
    for t in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = k
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K256[t])
            .wrapping_add(w[t]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        k = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(k);
}

pub fn sha_init(s: &mut PnHzCoopSha) {
    s.h = H0;
    s.len = 0;
    s.buf = [0u8; 64];
    s.n = 0;
}

pub fn sha_update(s: &mut PnHzCoopSha, mut data: &[u8]) {
    s.len = s.len.wrapping_add(data.len() as u64);
    if s.n >= 64 {
        s.n = 0;
    }
    if s.n > 0 {
        let take = (64 - s.n).min(data.len());
        s.buf[s.n..s.n + take].copy_from_slice(&data[..take]);
        s.n += take;
        data = &data[take..];
        if s.n < 64 {
            return;
        }
        let block = s.buf;
        sha_block(&mut s.h, &block);
        s.n = 0;
    }
    while data.len() >= 64 {
        let mut block = [0u8; 64];
        block.copy_from_slice(&data[..64]);
        sha_block(&mut s.h, &block);
        data = &data[64..];
    }
    if !data.is_empty() {
        s.buf[..data.len()].copy_from_slice(data);
        s.n = data.len();
    }
}

pub fn sha_final(s: &mut PnHzCoopSha) -> [u8; 32] {
    let bits = s.len.wrapping_mul(8);
    let mut pad = [0u8; 72];
    pad[0] = 0x80;
    let rem = if s.n >= 64 { 0 } else { s.n };
    let padn = if rem < 56 { 56 - rem } else { 120 - rem };
    pad[padn..padn + 8].copy_from_slice(&bits.to_be_bytes());
    sha_update(s, &pad[..padn + 8]);
    let mut out = [0u8; 32];
    for (i, &word) in s.h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut s = PnHzCoopSha {
        h: H0,
        len: 0,
        buf: [0u8; 64],
        n: 0,
    };
    sha_update(&mut s, data);
    sha_final(&mut s)
}

pub fn hmac_key(key: &[u8]) -> PnHzCoopHmac {
    let mut kb = [0u8; 64];
    if key.len() > 64 {
        let mut digest = sha256(key);
        kb[..32].copy_from_slice(&digest);
        wipe_bytes(&mut digest);
    } else {
        kb[..key.len()].copy_from_slice(key);
    }
    let mut pad = [0u8; 64];
    for i in 0..64 {
        pad[i] = kb[i] ^ 0x36;
    }
    let mut inner = PnHzCoopSha {
        h: H0,
        len: 0,
        buf: [0u8; 64],
        n: 0,
    };
    sha_update(&mut inner, &pad);
    for i in 0..64 {
        pad[i] = kb[i] ^ 0x5c;
    }
    let mut outer = PnHzCoopSha {
        h: H0,
        len: 0,
        buf: [0u8; 64],
        n: 0,
    };
    sha_update(&mut outer, &pad);
    wipe_bytes(&mut kb);
    wipe_bytes(&mut pad);
    PnHzCoopHmac { inner, outer }
}

pub fn hmac_end(k: &PnHzCoopHmac, s: &mut PnHzCoopSha) -> [u8; 32] {
    let mut ih = sha_final(s);
    let mut o = k.outer;
    sha_update(&mut o, &ih);
    let out = sha_final(&mut o);
    wipe_bytes(&mut ih);
    wipe_sha(&mut o);
    out
}

pub fn hmac_once(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = hmac_key(key);
    let mut s = k.inner;
    sha_update(&mut s, msg);
    let out = hmac_end(&k, &mut s);
    wipe_hmac(&mut k);
    wipe_sha(&mut s);
    out
}

pub fn hkdf_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    const ZERO: [u8; 32] = [0u8; 32];
    let effective_salt = if salt.is_empty() { &ZERO[..] } else { salt };
    hmac_once(effective_salt, ikm)
}

fn hkdf_expand_uninit(prk: &[u8; 32], info: &[u8], out: &mut [MaybeUninit<u8>]) -> bool {
    if out.len() > 255 * 32 {
        return false;
    }
    let mut k = hmac_key(prk);
    let mut t = [0u8; 32];
    let mut has_t = false;
    let mut counter = 1u8;
    for chunk in out.chunks_mut(32) {
        let mut s = k.inner;
        if has_t {
            sha_update(&mut s, &t);
        }
        if !info.is_empty() {
            sha_update(&mut s, info);
        }
        sha_update(&mut s, &[counter]);
        t = hmac_end(&k, &mut s);
        wipe_sha(&mut s);
        has_t = true;
        for (dst, &src) in chunk.iter_mut().zip(&t) {
            dst.write(src);
        }
        counter = counter.wrapping_add(1);
    }
    wipe_hmac(&mut k);
    wipe_bytes(&mut t);
    true
}

pub fn hkdf_expand(prk: &[u8; 32], info: &[u8], out: &mut [u8]) -> bool {
    // SAFETY: `MaybeUninit<u8>` has identical layout to `u8` and `hkdf_expand_uninit` only writes
    // initialized `u8` values into `out`.
    let out_uninit =
        unsafe { slice::from_raw_parts_mut(out.as_mut_ptr().cast::<MaybeUninit<u8>>(), out.len()) };
    hkdf_expand_uninit(prk, info, out_uninit)
}

pub fn room_normalize(input: &[u8]) -> Option<[u8; PN_HZ_COOP_ROOM_LEN]> {
    let mut out = [0u8; PN_HZ_COOP_ROOM_LEN];
    let mut k = 0usize;
    for &raw in input {
        if raw == b'-' || raw == b' ' {
            continue;
        }
        let mut ch = if raw.is_ascii_lowercase() {
            raw - b'a' + b'A'
        } else {
            raw
        };
        if ch == b'O' {
            ch = b'0';
        } else if ch == b'I' || ch == b'L' {
            ch = b'1';
        }
        if !B32.contains(&ch) || k == PN_HZ_COOP_ROOM_LEN {
            return None;
        }
        out[k] = ch;
        k += 1;
    }
    (k == PN_HZ_COOP_ROOM_LEN).then_some(out)
}

pub fn room_from_random(rand16: &[u8; PN_HZ_COOP_ROOM_LEN]) -> [u8; PN_HZ_COOP_ROOM_LEN] {
    let mut out = [0u8; PN_HZ_COOP_ROOM_LEN];
    for i in 0..PN_HZ_COOP_ROOM_LEN {
        // 256 is a multiple of 32: no bias.
        out[i] = B32[(rand16[i] & 31) as usize];
    }
    out
}

pub fn room_keys(norm: &[u8]) -> ([u8; 32], [u8; 16]) {
    let mut prk = hkdf_extract(ROOM_KEY_SALT, norm);
    let mut k_auth = [0u8; 32];
    let mut room_id = [0u8; 16];
    let _ = hkdf_expand(&prk, b"auth", &mut k_auth);
    let _ = hkdf_expand(&prk, b"relay room id", &mut room_id);
    wipe_bytes(&mut prk);
    (k_auth, room_id)
}

// The station proves the code first and the host answers only after checking it, so a stranger
// who dials a host learns nothing it could guess the code from offline. Both proofs bind both
// nonces; the station's also binds its HELLO (platform and Uid).
pub fn auth_proof(
    k_auth: &[u8; 32],
    host: bool,
    ns: &[u8; 16],
    nh: &[u8; 16],
    hello: &[u8],
) -> [u8; 32] {
    let mut k = hmac_key(k_auth);
    let mut s = k.inner;
    sha_update(
        &mut s,
        if host {
            PROOF_LABEL_HOST
        } else {
            PROOF_LABEL_STATION
        },
    );
    sha_update(&mut s, ns);
    sha_update(&mut s, nh);
    if !hello.is_empty() {
        sha_update(&mut s, hello);
    }
    let out = hmac_end(&k, &mut s);
    wipe_hmac(&mut k);
    wipe_sha(&mut s);
    out
}

pub fn replay_ok(max: &mut u64, win: &mut u64, seq: u64) -> bool {
    if seq == 0 {
        return false;
    }
    if seq > *max {
        let d = seq - *max;
        *win = if d >= 64 { 1 } else { (*win << d) | 1 };
        *max = seq;
        return true;
    }
    let d = *max - seq;
    if d >= 64 || ((*win >> d) & 1) != 0 {
        return false;
    }
    *win |= 1u64 << d;
    true
}

/// Initializes a streaming SHA-256 context.
///
/// # Safety
/// If `s` is non-null, it must be valid for writing a `PnHzCoopSha`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_sha_init(s: *mut PnHzCoopSha) {
    if s.is_null() {
        return;
    }
    // SAFETY: `s` is non-null and valid for writes per contract; `ptr::write` accepts uninitialized memory.
    unsafe {
        s.write(PnHzCoopSha {
            h: H0,
            len: 0,
            buf: [0u8; 64],
            n: 0,
        });
    }
}

/// Feeds `n` bytes from `data` into a streaming SHA-256 context.
///
/// # Safety
/// If `s` is non-null it must point to an initialized `PnHzCoopSha`. If `n > 0`, `data` must be
/// non-null and readable for `n` bytes without overlapping `s`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_sha_update(s: *mut PnHzCoopSha, data: *const u8, n: usize) {
    if s.is_null() || (n > 0 && data.is_null()) {
        return;
    }
    // SAFETY: pointers and lengths checked above per contract.
    let bytes = unsafe { raw_slice(data, n) };
    // SAFETY: `s` is non-null and valid per contract.
    sha_update(unsafe { &mut *s }, bytes);
}

/// Finalizes a streaming SHA-256 context and writes the 32-byte digest into `out`.
///
/// # Safety
/// If non-null, `s` must point to an initialized `PnHzCoopSha` and `out` must be writable for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_sha_final(s: *mut PnHzCoopSha, out: *mut u8) {
    if s.is_null() || out.is_null() {
        return;
    }
    // SAFETY: `s` is non-null and valid per contract.
    let digest = sha_final(unsafe { &mut *s });
    // SAFETY: `out` is non-null and writable for 32 bytes per contract; `digest` is a local stack array.
    unsafe { copy_nonoverlapping(digest.as_ptr(), out, 32) };
}

/// Computes SHA-256 over `n` bytes at `data` and writes the 32-byte digest into `out`.
///
/// # Safety
/// If `n > 0`, `data` must be readable for `n` bytes; `out` must be writable for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_sha256(data: *const u8, n: usize, out: *mut u8) {
    if out.is_null() || (n > 0 && data.is_null()) {
        return;
    }
    // SAFETY: pointers and lengths validated above per contract.
    let bytes = unsafe { raw_slice(data, n) };
    let digest = sha256(bytes);
    // SAFETY: `out` is non-null and writable for 32 bytes per contract; `digest` is a local stack array.
    unsafe { copy_nonoverlapping(digest.as_ptr(), out, 32) };
}

/// Pre-hashes the inner and outer HMAC-SHA256 pads for `key` into `k`.
///
/// # Safety
/// `k` must be writable for `PnHzCoopHmac`; if `n > 0`, `key` must be readable for `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_hmac_key(k: *mut PnHzCoopHmac, key: *const u8, n: usize) {
    if k.is_null() || (n > 0 && key.is_null()) {
        return;
    }
    // SAFETY: pointers and lengths validated above per contract.
    let key_bytes = unsafe { raw_slice(key, n) };
    let mut val = hmac_key(key_bytes);
    // SAFETY: `k` is non-null and writable per contract; `ptr::write` accepts uninitialized memory.
    unsafe { k.write(val) };
    wipe_hmac(&mut val);
}

/// Copies the pre-hashed inner SHA-256 state from `k` into `s`.
///
/// # Safety
/// `k` must be readable for `PnHzCoopHmac` and `s` writable for `PnHzCoopSha`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_hmac_start(k: *const PnHzCoopHmac, s: *mut PnHzCoopSha) {
    if k.is_null() || s.is_null() {
        return;
    }
    // SAFETY: `k` and `s` are non-null and valid per contract.
    let mut inner = unsafe { (*k).inner };
    // SAFETY: `s` is non-null and writable per contract; `ptr::write` accepts uninitialized memory.
    unsafe { s.write(inner) };
    wipe_sha(&mut inner);
}

/// Finalizes a streaming HMAC-SHA256 started with `pn_hz_coop_hmac_start` and writes 32 bytes to `out`.
///
/// # Safety
/// `k` must be readable, `s` valid for read/write, and `out` writable for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_hmac_end(
    k: *const PnHzCoopHmac,
    s: *mut PnHzCoopSha,
    out: *mut u8,
) {
    if k.is_null() || s.is_null() || out.is_null() {
        return;
    }
    // Copy `k->outer` by value before taking `&mut *s` so there is no aliasing overlap even if `s` points into `k`.
    // SAFETY: `k` is non-null and readable per contract.
    let mut outer = unsafe { (*k).outer };
    // SAFETY: `s` is non-null and valid for read/write per contract.
    let mut ih = sha_final(unsafe { &mut *s });
    sha_update(&mut outer, &ih);
    let mut digest = sha_final(&mut outer);
    // SAFETY: `out` is non-null and writable for 32 bytes per contract; `digest` is a local stack array.
    unsafe { copy_nonoverlapping(digest.as_ptr(), out, 32) };
    wipe_bytes(&mut ih);
    wipe_sha(&mut outer);
    wipe_bytes(&mut digest);
}

/// Computes single-shot HMAC-SHA256 over `msg` with `key`, writing 32 bytes to `out`.
///
/// # Safety
/// If `kn > 0`, `key` must be readable for `kn` bytes; if `mn > 0`, `msg` must be readable for `mn`
/// bytes; `out` must be writable for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_hmac_once(
    key: *const u8,
    kn: usize,
    msg: *const u8,
    mn: usize,
    out: *mut u8,
) {
    if out.is_null() || (kn > 0 && key.is_null()) || (mn > 0 && msg.is_null()) {
        return;
    }
    // SAFETY: pointers and lengths validated above per contract.
    let key_bytes = unsafe { raw_slice(key, kn) };
    // SAFETY: pointers and lengths validated above per contract.
    let msg_bytes = unsafe { raw_slice(msg, mn) };
    let mut digest = hmac_once(key_bytes, msg_bytes);
    // SAFETY: `out` is non-null and writable for 32 bytes per contract; `digest` is a local stack array.
    unsafe { copy_nonoverlapping(digest.as_ptr(), out, 32) };
    wipe_bytes(&mut digest);
}

/// Computes RFC 5869 HKDF-Extract (SHA-256), writing the 32-byte PRK into `prk`.
/// A null or empty `salt` uses 32 zero bytes, matching RFC 5869 section 2.2.
///
/// # Safety
/// If `salt` is non-null and `sn > 0`, `salt` must be readable for `sn` bytes. If `in_len > 0`,
/// `ikm` must be readable for `in_len` bytes. `prk` must be writable for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_hkdf_extract(
    salt: *const u8,
    sn: usize,
    ikm: *const u8,
    in_len: usize,
    prk: *mut u8,
) {
    if prk.is_null() || (in_len > 0 && ikm.is_null()) {
        return;
    }
    let salt_bytes = if salt.is_null() || sn == 0 {
        &[]
    } else {
        // SAFETY: `salt` is non-null and valid for `sn` bytes per contract.
        unsafe { raw_slice(salt, sn) }
    };
    // SAFETY: `ikm` and `in_len` validated above per contract.
    let ikm_bytes = unsafe { raw_slice(ikm, in_len) };
    let mut derived = hkdf_extract(salt_bytes, ikm_bytes);
    // SAFETY: `prk` is non-null and writable for 32 bytes per contract; `derived` is a local stack array.
    unsafe { copy_nonoverlapping(derived.as_ptr(), prk, 32) };
    wipe_bytes(&mut derived);
}

/// Computes RFC 5869 HKDF-Expand (SHA-256). Returns `0` on success, or `-1` when `outn > 255 * 32`
/// or a required pointer is null.
///
/// # Safety
/// `prk` must be readable for 32 bytes; if `infon > 0`, `info` must be readable for `infon` bytes;
/// if `outn > 0`, `out` must be writable for `outn` bytes and must not overlap `info`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_hkdf_expand(
    prk: *const u8,
    info: *const u8,
    infon: usize,
    out: *mut u8,
    outn: usize,
) -> i32 {
    if outn > 255 * 32
        || prk.is_null()
        || (infon > 0 && info.is_null())
        || (outn > 0 && out.is_null())
    {
        return -1;
    }
    let mut prk_arr = [0u8; 32];
    // SAFETY: `prk` is non-null and readable for 32 bytes per contract.
    prk_arr.copy_from_slice(unsafe { slice::from_raw_parts(prk, 32) });
    // SAFETY: `info` and `infon` validated above per contract.
    let info_bytes = unsafe { raw_slice(info, infon) };
    let out_slice = if outn == 0 {
        &mut []
    } else {
        // SAFETY: `out` is non-null and writable for `outn` bytes per contract; `MaybeUninit<u8>`
        // accepts uninitialized C output buffers.
        unsafe { slice::from_raw_parts_mut(out.cast::<MaybeUninit<u8>>(), outn) }
    };
    let ok = hkdf_expand_uninit(&prk_arr, info_bytes, out_slice);
    wipe_bytes(&mut prk_arr);
    if ok { 0 } else { -1 }
}

/// Constant-time comparison of `n` bytes at `a` and `b`. Returns `1` if equal, `0` otherwise.
///
/// # Safety
/// If `n > 0`, both `a` and `b` must be readable for `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_ct_eq(a: *const u8, b: *const u8, n: usize) -> i32 {
    if n == 0 {
        return 1;
    }
    if a.is_null() || b.is_null() {
        return 0;
    }
    let mut d = 0u8;
    for i in 0..n {
        // SAFETY: `a` and `b` are non-null and readable for `n` bytes per contract.
        let xa = unsafe { read_volatile(a.add(i)) };
        // SAFETY: `b` is non-null and readable for `n` bytes per contract.
        let xb = unsafe { read_volatile(b.add(i)) };
        d |= xa ^ xb;
    }
    i32::from(black_box(d) == 0)
}

/// Zeroes `n` bytes at `p` using volatile writes so the compiler cannot elide the wipe.
///
/// # Safety
/// If `p` is non-null and `n > 0`, `p` must be writable for `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_wipe(p: *mut u8, n: usize) {
    if p.is_null() || n == 0 {
        return;
    }
    for i in 0..n {
        // SAFETY: `p` is non-null and writable for `n` bytes per contract.
        unsafe { write_volatile(p.add(i), 0) };
    }
}

/// Normalizes a Crockford base32 room code: skips `'-'` and `' '`, uppercases ASCII letters, maps
/// `'O'` to `'0'` and `'I'`/`'L'` to `'1'`, and requires exactly 16 valid symbols.
/// Returns `1` on success and writes the 16 symbols plus NUL into `out`; returns `0` otherwise and
/// NUL-terminates `out` when non-null.
///
/// # Safety
/// If `input` is non-null, it must be NUL-terminated. If `out` is non-null, it must be writable for
/// at least `PN_HZ_COOP_ROOM_LEN + 1` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_room_normalize(input: *const c_char, out: *mut c_char) -> i32 {
    if out.is_null() {
        return 0;
    }
    if input.is_null() {
        // SAFETY: `out` is non-null and writable for at least 1 byte per contract.
        unsafe { out.write(0) };
        return 0;
    }
    // SAFETY: `input` is non-null and NUL-terminated per contract.
    let bytes = unsafe { CStr::from_ptr(input) }.to_bytes();
    match room_normalize(bytes) {
        Some(mut norm) => {
            // SAFETY: `out` is writable for `PN_HZ_COOP_ROOM_LEN + 1` bytes per contract; `norm` is local.
            unsafe {
                copy_nonoverlapping(norm.as_ptr(), out.cast::<u8>(), PN_HZ_COOP_ROOM_LEN);
                out.add(PN_HZ_COOP_ROOM_LEN).write(0);
            }
            wipe_bytes(&mut norm);
            1
        }
        None => {
            // SAFETY: `out` is non-null and writable per contract.
            unsafe { out.write(0) };
            0
        }
    }
}

/// Maps 16 random bytes (`rand16[i] & 31`) into 16 Crockford base32 symbols plus NUL in `out`.
///
/// # Safety
/// `rand16` must be readable for `PN_HZ_COOP_ROOM_LEN` bytes and `out` writable for
/// `PN_HZ_COOP_ROOM_LEN + 1` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_room_from_random(rand16: *const u8, out: *mut c_char) {
    if rand16.is_null() || out.is_null() {
        return;
    }
    let mut r = [0u8; PN_HZ_COOP_ROOM_LEN];
    // SAFETY: `rand16` is non-null and readable for 16 bytes per contract.
    r.copy_from_slice(unsafe { slice::from_raw_parts(rand16, PN_HZ_COOP_ROOM_LEN) });
    let mut code = room_from_random(&r);
    wipe_bytes(&mut r);
    // SAFETY: `out` is non-null and writable for 17 bytes per contract; `code` is local.
    unsafe {
        copy_nonoverlapping(code.as_ptr(), out.cast::<u8>(), PN_HZ_COOP_ROOM_LEN);
        out.add(PN_HZ_COOP_ROOM_LEN).write(0);
    }
    wipe_bytes(&mut code);
}

/// Formats a normalized room code as `XXXX-XXXX-XXXX-XXXX` (stopping at NUL or 16 chars) in `out`.
///
/// # Safety
/// If `norm` is non-null it must be NUL-terminated (or at least 16 bytes). `out` must be writable
/// for `PN_HZ_COOP_ROOM_SHOWN` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_room_format(norm: *const c_char, out: *mut c_char) {
    if out.is_null() {
        return;
    }
    if norm.is_null() {
        // SAFETY: `out` is non-null and writable per contract.
        unsafe { out.write(0) };
        return;
    }
    let mut tmp = [0u8; PN_HZ_COOP_ROOM_SHOWN];
    let mut k = 0usize;
    for i in 0..PN_HZ_COOP_ROOM_LEN {
        // SAFETY: we stop at the first NUL byte and never read past `PN_HZ_COOP_ROOM_LEN`.
        let ch = unsafe { *norm.add(i) } as u8;
        if ch == 0 {
            break;
        }
        if i > 0 && i % 4 == 0 {
            tmp[k] = b'-';
            k += 1;
        }
        tmp[k] = ch;
        k += 1;
    }
    tmp[k] = 0;
    // SAFETY: `out` is non-null and writable for `PN_HZ_COOP_ROOM_SHOWN` bytes per contract; `tmp` is local.
    unsafe { copy_nonoverlapping(tmp.as_ptr(), out.cast::<u8>(), k + 1) };
    wipe_bytes(&mut tmp);
}

/// Derives `k_auth` (32 bytes) and `room_id` (16 bytes) from a normalized room code.
///
/// # Safety
/// `norm` must be NUL-terminated; `k_auth` must be writable for 32 bytes and `room_id` for 16 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_room_keys(
    norm: *const c_char,
    k_auth: *mut u8,
    room_id: *mut u8,
) {
    if norm.is_null() || k_auth.is_null() || room_id.is_null() {
        return;
    }
    // SAFETY: `norm` is non-null and NUL-terminated per contract.
    let norm_bytes = unsafe { CStr::from_ptr(norm) }.to_bytes();
    let (mut ka, mut rid) = room_keys(norm_bytes);
    // SAFETY: `k_auth` and `room_id` are non-null and writable for 32 / 16 bytes per contract; locals do not overlap.
    unsafe {
        copy_nonoverlapping(ka.as_ptr(), k_auth, 32);
        copy_nonoverlapping(rid.as_ptr(), room_id, 16);
    }
    wipe_bytes(&mut ka);
    wipe_bytes(&mut rid);
}

/// Computes the 32-byte handshake proof binding `ns`, `nh`, and optional `hello` bytes.
///
/// # Safety
/// `k_auth` must be readable for 32 bytes, `ns` and `nh` for 16 bytes each, `hello` for `hn` bytes
/// when `hn > 0`, and `out` writable for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_auth_proof(
    k_auth: *const u8,
    host: i32,
    ns: *const u8,
    nh: *const u8,
    hello: *const u8,
    hn: usize,
    out: *mut u8,
) {
    if k_auth.is_null()
        || ns.is_null()
        || nh.is_null()
        || out.is_null()
        || (hn > 0 && hello.is_null())
    {
        return;
    }
    let mut ka = [0u8; 32];
    let mut ns_arr = [0u8; 16];
    let mut nh_arr = [0u8; 16];
    // SAFETY: pointers validated above per contract.
    ka.copy_from_slice(unsafe { slice::from_raw_parts(k_auth, 32) });
    // SAFETY: `ns` is non-null and readable for 16 bytes per contract.
    ns_arr.copy_from_slice(unsafe { slice::from_raw_parts(ns, 16) });
    // SAFETY: `nh` is non-null and readable for 16 bytes per contract.
    nh_arr.copy_from_slice(unsafe { slice::from_raw_parts(nh, 16) });
    // SAFETY: `hello` and `hn` validated above per contract.
    let hello_bytes = unsafe { raw_slice(hello, hn) };
    let mut digest = auth_proof(&ka, host != 0, &ns_arr, &nh_arr, hello_bytes);
    // SAFETY: `out` is non-null and writable for 32 bytes per contract; `digest` is a local stack array.
    unsafe { copy_nonoverlapping(digest.as_ptr(), out, 32) };
    wipe_bytes(&mut ka);
    wipe_bytes(&mut digest);
}

/// Derives the four per-direction HMAC keys (`ktx`, `krx`, `kutx`, `kurx`) for an authenticated link.
///
/// # Safety
/// `k_auth` must be readable for 32 bytes, `ns` and `nh` for 16 bytes each, and all four output
/// `PnHzCoopHmac` pointers must be non-null and writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_link_keys(
    k_auth: *const u8,
    ns: *const u8,
    nh: *const u8,
    host: i32,
    ktx: *mut PnHzCoopHmac,
    krx: *mut PnHzCoopHmac,
    kutx: *mut PnHzCoopHmac,
    kurx: *mut PnHzCoopHmac,
) {
    if k_auth.is_null()
        || ns.is_null()
        || nh.is_null()
        || ktx.is_null()
        || krx.is_null()
        || kutx.is_null()
        || kurx.is_null()
    {
        return;
    }
    let mut salt = [0u8; 32];
    // SAFETY: `ns` and `nh` are non-null and readable for 16 bytes each per contract.
    salt[..16].copy_from_slice(unsafe { slice::from_raw_parts(ns, 16) });
    // SAFETY: `nh` is non-null and readable for 16 bytes per contract.
    salt[16..].copy_from_slice(unsafe { slice::from_raw_parts(nh, 16) });
    // SAFETY: `k_auth` is non-null and readable for 32 bytes per contract.
    let ka = unsafe { slice::from_raw_parts(k_auth, 32) };
    let mut prk = hkdf_extract(&salt, ka);
    let mut key_buf = [0u8; 32];
    let is_host = host != 0;

    // Each direction and each path gets its own key: a frame cannot be reflected back or replayed as a datagram.
    let _ = hkdf_expand(
        &prk,
        if is_host { b"tcp h2s" } else { b"tcp s2h" },
        &mut key_buf,
    );
    let mut h_tx = hmac_key(&key_buf);
    let _ = hkdf_expand(
        &prk,
        if is_host { b"tcp s2h" } else { b"tcp h2s" },
        &mut key_buf,
    );
    let mut h_rx = hmac_key(&key_buf);
    let _ = hkdf_expand(
        &prk,
        if is_host { b"udp h2s" } else { b"udp s2h" },
        &mut key_buf,
    );
    let mut h_utx = hmac_key(&key_buf);
    let _ = hkdf_expand(
        &prk,
        if is_host { b"udp s2h" } else { b"udp h2s" },
        &mut key_buf,
    );
    let mut h_urx = hmac_key(&key_buf);

    // SAFETY: all four output pointers are non-null and writable per contract; `ptr::write` accepts uninitialized memory.
    unsafe {
        ktx.write(h_tx);
        krx.write(h_rx);
        kutx.write(h_utx);
        kurx.write(h_urx);
    }
    wipe_hmac(&mut h_tx);
    wipe_hmac(&mut h_rx);
    wipe_hmac(&mut h_utx);
    wipe_hmac(&mut h_urx);
    wipe_bytes(&mut salt);
    wipe_bytes(&mut prk);
    wipe_bytes(&mut key_buf);
}

/// Computes the 16-byte TCP frame tag: first 16 bytes of `HMAC(k, le64(seq) || hdr5 || body)`.
///
/// # Safety
/// `k` must be readable, `hdr5` readable for 5 bytes, `body` readable for `n` bytes when `n > 0`,
/// and `tag` writable for `PN_HZ_COOP_AUTH_TAG` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_frame_tag(
    k: *const PnHzCoopHmac,
    seq: u64,
    hdr5: *const u8,
    body: *const u8,
    n: usize,
    tag: *mut u8,
) {
    if k.is_null() || hdr5.is_null() || tag.is_null() || (n > 0 && body.is_null()) {
        return;
    }
    // seq is each direction's frame count since the keys were made, known to both ends and never
    // sent, so a frame dropped, repeated or moved fails the next check.
    let sq = seq.to_le_bytes();
    // SAFETY: `k` is non-null and readable per contract.
    let hmac = unsafe { &*k };
    let mut s = hmac.inner;
    sha_update(&mut s, &sq);
    // SAFETY: `hdr5` is non-null and readable for 5 bytes per contract.
    sha_update(&mut s, unsafe { slice::from_raw_parts(hdr5, 5) });
    if n > 0 {
        // SAFETY: `body` is non-null and readable for `n` bytes per contract.
        sha_update(&mut s, unsafe { raw_slice(body, n) });
    }
    let mut t = hmac_end(hmac, &mut s);
    // SAFETY: `tag` is non-null and writable for `PN_HZ_COOP_AUTH_TAG` bytes per contract; `t` is local.
    unsafe { copy_nonoverlapping(t.as_ptr(), tag, PN_HZ_COOP_AUTH_TAG) };
    wipe_sha(&mut s);
    wipe_bytes(&mut t);
}

/// Computes the 16-byte UDP datagram tag: first 16 bytes of `HMAC(k, pkt[..n])`.
///
/// # Safety
/// `k` must be readable, `pkt` readable for `n` bytes when `n > 0`, and `tag` writable for
/// `PN_HZ_COOP_AUTH_TAG` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_udp_tag(
    k: *const PnHzCoopHmac,
    pkt: *const u8,
    n: usize,
    tag: *mut u8,
) {
    if k.is_null() || tag.is_null() || (n > 0 && pkt.is_null()) {
        return;
    }
    // SAFETY: `k` is non-null and readable per contract.
    let hmac = unsafe { &*k };
    let mut s = hmac.inner;
    // SAFETY: `pkt` and `n` validated above per contract.
    sha_update(&mut s, unsafe { raw_slice(pkt, n) });
    let mut t = hmac_end(hmac, &mut s);
    // SAFETY: `tag` is non-null and writable for `PN_HZ_COOP_AUTH_TAG` bytes per contract; `t` is local.
    unsafe { copy_nonoverlapping(t.as_ptr(), tag, PN_HZ_COOP_AUTH_TAG) };
    wipe_sha(&mut s);
    wipe_bytes(&mut t);
}

/// Updates the 64-packet sliding replay window. Returns `1` if `seq` is fresh and accepted,
/// `0` if `seq == 0`, duplicate, older than the window, or a pointer is null.
///
/// # Safety
/// `max` and `win` must be non-null, writable for `u64`, and must not alias each other.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pn_hz_coop_replay_ok(max: *mut u64, win: *mut u64, seq: u64) -> i32 {
    if max.is_null() || win.is_null() {
        return 0;
    }
    // SAFETY: `max` and `win` are non-null and valid per contract.
    i32::from(replay_ok(unsafe { &mut *max }, unsafe { &mut *win }, seq))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ptr;

    fn hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for &b in bytes {
            use core::fmt::Write as _;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }

    fn unhex(s: &str) -> Vec<u8> {
        assert_eq!(s.len() % 2, 0);
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn sha256_fips_180_4_vectors_and_streaming() {
        // Empty string
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // "abc"
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 448-bit / 56-byte boundary (triggers 2-block padding)
        let msg56 = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            hex(&sha256(msg56)),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 896-bit / 112-byte multi-block vector
        let msg112 = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
        let want112 = "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1";
        assert_eq!(hex(&sha256(msg112)), want112);

        // Chunked streaming across every split size 1..=70 must match single-shot
        for chunk_len in 1..=70 {
            let mut s = PnHzCoopSha {
                h: [0; 8],
                len: 0,
                buf: [0; 64],
                n: 0,
            };
            sha_init(&mut s);
            for chunk in msg112.chunks(chunk_len) {
                sha_update(&mut s, chunk);
            }
            assert_eq!(hex(&sha_final(&mut s)), want112, "chunk_len={chunk_len}");
        }

        // FFI null-data with len 0 must be safe and match empty SHA-256
        let mut out = [0u8; 32];
        // SAFETY: null pointer with length 0 is explicitly handled.
        unsafe { pn_hz_coop_sha256(ptr::null(), 0, out.as_mut_ptr()) };
        assert_eq!(
            hex(&out),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hmac_sha256_rfc4231_vectors() {
        // RFC 4231 Test Case 1
        assert_eq!(
            hex(&hmac_once(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // RFC 4231 Test Case 2
        assert_eq!(
            hex(&hmac_once(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // RFC 4231 Test Case 3
        assert_eq!(
            hex(&hmac_once(&[0xaa; 20], &[0xdd; 50])),
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"
        );
        // RFC 4231 Test Case 6: key > 64 bytes (131 bytes)
        assert_eq!(
            hex(&hmac_once(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        // RFC 4231 Test Case 7: key > 64 bytes and long message
        assert_eq!(
            hex(&hmac_once(
                &[0xaa; 131],
                b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm."
            )),
            "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"
        );
    }

    #[test]
    fn hkdf_sha256_rfc5869_vectors_and_bounds() {
        // RFC 5869 Test Case 1
        let ikm = unhex("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b");
        let salt = unhex("000102030405060708090a0b0c");
        let info = unhex("f0f1f2f3f4f5f6f7f8f9");
        let prk = hkdf_extract(&salt, &ikm);
        assert_eq!(
            hex(&prk),
            "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5"
        );
        let mut okm = [0u8; 42];
        assert!(hkdf_expand(&prk, &info, &mut okm));
        assert_eq!(
            hex(&okm),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );

        // RFC 5869 Test Case 2 (longer inputs/outputs, 82 bytes)
        let ikm2: Vec<u8> = (0x00u8..=0x4f).collect();
        let salt2: Vec<u8> = (0x60u8..=0xaf).collect();
        let info2: Vec<u8> = (0xb0u8..=0xff).collect();
        let prk2 = hkdf_extract(&salt2, &ikm2);
        assert_eq!(
            hex(&prk2),
            "06a6b88c5853361a06104c9ceb35b45cef760014904671014a193f40c15fc244"
        );
        let mut okm2 = [0u8; 82];
        assert!(hkdf_expand(&prk2, &info2, &mut okm2));
        assert_eq!(
            hex(&okm2),
            "b11e398dc80327a1c8e7f78c596a49344f012eda2d4efad8a050cc4c19afa97c59045a99cac7827271cb41c65e590e09da3275600c2f09b8367793a9aca3db71cc30c58179ec3e87c14c01d5c1f3434f1d87"
        );

        // RFC 5869 Test Case 3 (zero-length salt & info)
        let prk3 = hkdf_extract(&[], &ikm);
        assert_eq!(
            hex(&prk3),
            "19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04"
        );
        let mut okm3 = [0u8; 42];
        assert!(hkdf_expand(&prk3, &[], &mut okm3));
        assert_eq!(
            hex(&okm3),
            "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8"
        );

        // Exact max length (255 * 32) succeeds; 255 * 32 + 1 fails with -1
        let mut max_out = vec![0u8; 255 * 32];
        assert!(hkdf_expand(&prk, b"max", &mut max_out));
        let mut too_big = vec![0u8; 255 * 32 + 1];
        assert!(!hkdf_expand(&prk, b"max", &mut too_big));
        // SAFETY: tests explicit error path for outn > 255 * 32.
        let rc = unsafe {
            pn_hz_coop_hkdf_expand(
                prk.as_ptr(),
                ptr::null(),
                0,
                too_big.as_mut_ptr(),
                255 * 32 + 1,
            )
        };
        assert_eq!(rc, -1);
    }

    #[test]
    fn ct_eq_and_wipe_behave_safely() {
        let a = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut b = a;
        // SAFETY: valid buffers of 8 bytes.
        unsafe {
            assert_eq!(pn_hz_coop_ct_eq(a.as_ptr(), b.as_ptr(), a.len()), 1);
            assert_eq!(pn_hz_coop_ct_eq(ptr::null(), ptr::null(), 0), 1);
            assert_eq!(pn_hz_coop_ct_eq(ptr::null(), b.as_ptr(), 1), 0);
            b[7] ^= 1;
            assert_eq!(pn_hz_coop_ct_eq(a.as_ptr(), b.as_ptr(), a.len()), 0);
            pn_hz_coop_wipe(b.as_mut_ptr(), b.len());
            pn_hz_coop_wipe(ptr::null_mut(), 8);
        }
        assert_eq!(b, [0u8; 8]);
    }

    #[test]
    fn room_code_normalize_format_and_from_random() {
        // Valid with dashes, spaces, lowercase, O/I/L lookalikes
        assert_eq!(
            room_normalize(b"o1i l-0123-abcd-efgh"),
            Some(*b"01110123ABCDEFGH")
        );
        assert_eq!(
            room_normalize(b"  0123456789ABCDEF  "),
            Some(*b"0123456789ABCDEF")
        );
        // Invalid characters (U is excluded in Crockford base32), too short, too long
        assert_eq!(room_normalize(b"0123456789ABCDEU"), None);
        assert_eq!(room_normalize(b"0123456789ABCDE"), None);
        assert_eq!(room_normalize(b"0123456789ABCDEFG"), None);
        assert_eq!(room_normalize(b"0123456789ABCD!F"), None);

        // FFI normalize null safety and NUL-termination
        let mut out = [b'X' as c_char; PN_HZ_COOP_ROOM_LEN + 1];
        // SAFETY: valid `out` buffer, null `input` explicitly handled.
        assert_eq!(
            unsafe { pn_hz_coop_room_normalize(ptr::null(), out.as_mut_ptr()) },
            0
        );
        assert_eq!(out[0], 0);
        // SAFETY: valid C string and `out` buffer.
        assert_eq!(
            unsafe { pn_hz_coop_room_normalize(c"oIl0-1234-abcd-vwxz".as_ptr(), out.as_mut_ptr()) },
            1
        );
        // SAFETY: `out` is NUL-terminated by `pn_hz_coop_room_normalize`.
        assert_eq!(
            unsafe { CStr::from_ptr(out.as_ptr()) }.to_bytes(),
            b"01101234ABCDVWXZ"
        );

        // Format
        let mut shown = [0 as c_char; PN_HZ_COOP_ROOM_SHOWN];
        // SAFETY: valid NUL-terminated `out` and `shown` buffers.
        unsafe { pn_hz_coop_room_format(out.as_ptr(), shown.as_mut_ptr()) };
        // SAFETY: `shown` is NUL-terminated.
        assert_eq!(
            unsafe { CStr::from_ptr(shown.as_ptr()) }.to_bytes(),
            b"0110-1234-ABCD-VWXZ"
        );

        // Short input stops at NUL
        // SAFETY: valid NUL-terminated literal and `shown` buffer.
        unsafe { pn_hz_coop_room_format(c"ABCDE".as_ptr(), shown.as_mut_ptr()) };
        // SAFETY: `shown` is NUL-terminated.
        assert_eq!(
            unsafe { CStr::from_ptr(shown.as_ptr()) }.to_bytes(),
            b"ABCD-E"
        );

        // From random masks low 5 bits cleanly
        let rand16: [u8; 16] = [
            0, 1, 31, 32, 33, 63, 64, 95, 128, 129, 200, 223, 224, 250, 254, 255,
        ];
        let mut generated = [0 as c_char; PN_HZ_COOP_ROOM_LEN + 1];
        // SAFETY: valid 16-byte input and 17-byte output.
        unsafe { pn_hz_coop_room_from_random(rand16.as_ptr(), generated.as_mut_ptr()) };
        // SAFETY: `generated` is NUL-terminated.
        let gen_bytes = unsafe { CStr::from_ptr(generated.as_ptr()) }.to_bytes();
        assert_eq!(gen_bytes.len(), 16);
        assert_eq!(
            room_normalize(gen_bytes),
            Some(gen_bytes.try_into().unwrap())
        );
    }

    #[test]
    fn room_keys_proofs_link_keys_and_tags_are_symmetric() {
        let (k_auth, room_id) = room_keys(b"0123456789ABCDEF");
        let (k_auth2, room_id2) = room_keys(b"0123456789ABCDEF");
        assert_eq!(k_auth, k_auth2);
        assert_eq!(room_id, room_id2);
        assert_ne!(k_auth[..16], room_id);

        let ns = [0x11u8; 16];
        let nh = [0x22u8; 16];
        let hello = b"\x010123456789abcdef";
        let ps = auth_proof(&k_auth, false, &ns, &nh, hello);
        let ph = auth_proof(&k_auth, true, &ns, &nh, &[]);
        assert_ne!(ps, ph);
        assert_ne!(ps, auth_proof(&k_auth, false, &ns, &nh, &[]));

        let empty_hmac = PnHzCoopHmac {
            inner: PnHzCoopSha {
                h: [0; 8],
                len: 0,
                buf: [0; 64],
                n: 0,
            },
            outer: PnHzCoopSha {
                h: [0; 8],
                len: 0,
                buf: [0; 64],
                n: 0,
            },
        };
        let (mut h_tx, mut h_rx, mut h_utx, mut h_urx) =
            (empty_hmac, empty_hmac, empty_hmac, empty_hmac);
        let (mut s_tx, mut s_rx, mut s_utx, mut s_urx) =
            (empty_hmac, empty_hmac, empty_hmac, empty_hmac);

        // SAFETY: all buffers and structs are valid and non-null.
        unsafe {
            pn_hz_coop_link_keys(
                k_auth.as_ptr(),
                ns.as_ptr(),
                nh.as_ptr(),
                1,
                &mut h_tx,
                &mut h_rx,
                &mut h_utx,
                &mut h_urx,
            );
            pn_hz_coop_link_keys(
                k_auth.as_ptr(),
                ns.as_ptr(),
                nh.as_ptr(),
                0,
                &mut s_tx,
                &mut s_rx,
                &mut s_utx,
                &mut s_urx,
            );
        }

        // Host tx == Station rx and Station tx == Host rx for both TCP and UDP
        let hdr5 = [0x05u8, 0, 0, 0, 0x0b];
        let body = b"hello coop";
        let mut t1 = [0u8; PN_HZ_COOP_AUTH_TAG];
        let mut t2 = [0u8; PN_HZ_COOP_AUTH_TAG];
        let mut t3 = [0u8; PN_HZ_COOP_AUTH_TAG];
        // SAFETY: valid HMAC structs and buffers.
        unsafe {
            pn_hz_coop_frame_tag(
                &h_tx,
                7,
                hdr5.as_ptr(),
                body.as_ptr(),
                body.len(),
                t1.as_mut_ptr(),
            );
            pn_hz_coop_frame_tag(
                &s_rx,
                7,
                hdr5.as_ptr(),
                body.as_ptr(),
                body.len(),
                t2.as_mut_ptr(),
            );
            pn_hz_coop_frame_tag(
                &s_tx,
                7,
                hdr5.as_ptr(),
                body.as_ptr(),
                body.len(),
                t3.as_mut_ptr(),
            );
        }
        assert_eq!(t1, t2);
        assert_ne!(t1, t3);

        // Sequence number changes frame tag
        // SAFETY: valid HMAC struct and buffers.
        unsafe {
            pn_hz_coop_frame_tag(
                &h_tx,
                8,
                hdr5.as_ptr(),
                body.as_ptr(),
                body.len(),
                t2.as_mut_ptr(),
            );
        }
        assert_ne!(t1, t2);

        // UDP tags symmetric across host utx / station urx and distinct from TCP keys
        let pkt = b"PCU3-datagram-header-and-payload";
        // SAFETY: valid HMAC structs and buffers.
        unsafe {
            pn_hz_coop_udp_tag(&h_utx, pkt.as_ptr(), pkt.len(), t1.as_mut_ptr());
            pn_hz_coop_udp_tag(&s_urx, pkt.as_ptr(), pkt.len(), t2.as_mut_ptr());
            pn_hz_coop_udp_tag(&h_tx, pkt.as_ptr(), pkt.len(), t3.as_mut_ptr());
        }
        assert_eq!(t1, t2);
        assert_ne!(t1, t3);
    }

    #[test]
    fn replay_window_handles_boundaries_and_duplicates() {
        let mut max = 0u64;
        let mut win = 0u64;
        // seq 0 always rejected
        assert!(!replay_ok(&mut max, &mut win, 0));
        assert_eq!((max, win), (0, 0));

        // seq 1 accepted, duplicate rejected
        assert!(replay_ok(&mut max, &mut win, 1));
        assert_eq!((max, win), (1, 1));
        assert!(!replay_ok(&mut max, &mut win, 1));

        // Jump to 64: d = 63, seq 1 is still at bit 63 (already seen), seq 2 is at bit 62 (fresh)
        assert!(replay_ok(&mut max, &mut win, 64));
        assert!(!replay_ok(&mut max, &mut win, 1));
        assert!(replay_ok(&mut max, &mut win, 2));
        assert!(!replay_ok(&mut max, &mut win, 2));

        // Advance to 65: seq 1 now has d = 64 (too old), seq 2 has d = 63 (seen), seq 3 fresh
        assert!(replay_ok(&mut max, &mut win, 65));
        assert!(!replay_ok(&mut max, &mut win, 1));
        assert!(!replay_ok(&mut max, &mut win, 2));
        assert!(replay_ok(&mut max, &mut win, 3));

        // Big jump d >= 64 resets window to 1
        assert!(replay_ok(&mut max, &mut win, 200));
        assert_eq!((max, win), (200, 1));
        assert!(!replay_ok(&mut max, &mut win, 136)); // d = 64 -> rejected
        assert!(replay_ok(&mut max, &mut win, 137)); // d = 63 -> accepted
        assert!(!replay_ok(&mut max, &mut win, 137)); // duplicate -> rejected
    }

    #[test]
    fn ffi_accepts_uninitialized_output_buffers() {
        let msg = b"abc";
        let mut sha = MaybeUninit::<PnHzCoopSha>::uninit();
        let mut d1 = MaybeUninit::<[u8; 32]>::uninit();
        let mut d2 = MaybeUninit::<[u8; 32]>::uninit();
        // SAFETY: FFI functions initialize `MaybeUninit` output buffers via raw writes.
        unsafe {
            pn_hz_coop_sha_init(sha.as_mut_ptr());
            pn_hz_coop_sha_update(sha.as_mut_ptr(), msg.as_ptr(), msg.len());
            pn_hz_coop_sha_final(sha.as_mut_ptr(), d1.as_mut_ptr().cast::<u8>());
            pn_hz_coop_sha256(msg.as_ptr(), msg.len(), d2.as_mut_ptr().cast::<u8>());
            assert_eq!(d1.assume_init(), d2.assume_init());
            assert_eq!(d1.assume_init(), sha256(msg));
        }

        let key = b"super-secret-key";
        let mut hmac = MaybeUninit::<PnHzCoopHmac>::uninit();
        let mut hmac_sha = MaybeUninit::<PnHzCoopSha>::uninit();
        let mut m1 = MaybeUninit::<[u8; 32]>::uninit();
        let mut m2 = MaybeUninit::<[u8; 32]>::uninit();
        // SAFETY: FFI functions initialize `MaybeUninit` output buffers via raw writes.
        unsafe {
            pn_hz_coop_hmac_key(hmac.as_mut_ptr(), key.as_ptr(), key.len());
            pn_hz_coop_hmac_start(hmac.as_ptr(), hmac_sha.as_mut_ptr());
            pn_hz_coop_sha_update(hmac_sha.as_mut_ptr(), msg.as_ptr(), msg.len());
            pn_hz_coop_hmac_end(
                hmac.as_ptr(),
                hmac_sha.as_mut_ptr(),
                m1.as_mut_ptr().cast::<u8>(),
            );
            pn_hz_coop_hmac_once(
                key.as_ptr(),
                key.len(),
                msg.as_ptr(),
                msg.len(),
                m2.as_mut_ptr().cast::<u8>(),
            );
            assert_eq!(m1.assume_init(), m2.assume_init());
            assert_eq!(m1.assume_init(), hmac_once(key, msg));
        }

        let mut prk = MaybeUninit::<[u8; 32]>::uninit();
        let mut okm = MaybeUninit::<[u8; 48]>::uninit();
        // SAFETY: FFI functions initialize `MaybeUninit` output buffers via raw writes.
        unsafe {
            pn_hz_coop_hkdf_extract(
                b"salt".as_ptr(),
                4,
                b"ikm".as_ptr(),
                3,
                prk.as_mut_ptr().cast::<u8>(),
            );
            let prk_val = prk.assume_init();
            assert_eq!(
                pn_hz_coop_hkdf_expand(
                    prk_val.as_ptr(),
                    b"info".as_ptr(),
                    4,
                    okm.as_mut_ptr().cast::<u8>(),
                    48,
                ),
                0
            );
            let mut want_okm = [0u8; 48];
            assert!(hkdf_expand(&prk_val, b"info", &mut want_okm));
            assert_eq!(okm.assume_init(), want_okm);
        }

        let mut norm = MaybeUninit::<[c_char; PN_HZ_COOP_ROOM_LEN + 1]>::uninit();
        let mut from_rand = MaybeUninit::<[c_char; PN_HZ_COOP_ROOM_LEN + 1]>::uninit();
        let mut shown = MaybeUninit::<[c_char; PN_HZ_COOP_ROOM_SHOWN]>::uninit();
        let mut k_auth = MaybeUninit::<[u8; 32]>::uninit();
        let mut room_id = MaybeUninit::<[u8; 16]>::uninit();
        let rand16 = [7u8; PN_HZ_COOP_ROOM_LEN];
        // SAFETY: FFI functions initialize `MaybeUninit` output buffers via raw writes.
        unsafe {
            assert_eq!(
                pn_hz_coop_room_normalize(
                    c"0123-4567-89ab-cdef".as_ptr(),
                    norm.as_mut_ptr().cast::<c_char>(),
                ),
                1
            );
            let norm_val = norm.assume_init();
            assert_eq!(
                CStr::from_ptr(norm_val.as_ptr()).to_bytes(),
                b"0123456789ABCDEF"
            );

            pn_hz_coop_room_from_random(rand16.as_ptr(), from_rand.as_mut_ptr().cast::<c_char>());
            let from_rand_val = from_rand.assume_init();
            assert_eq!(
                CStr::from_ptr(from_rand_val.as_ptr()).to_bytes(),
                b"7777777777777777"
            );

            pn_hz_coop_room_format(norm_val.as_ptr(), shown.as_mut_ptr().cast::<c_char>());
            let shown_val = shown.assume_init();
            assert_eq!(
                CStr::from_ptr(shown_val.as_ptr()).to_bytes(),
                b"0123-4567-89AB-CDEF"
            );

            pn_hz_coop_room_keys(
                norm_val.as_ptr(),
                k_auth.as_mut_ptr().cast::<u8>(),
                room_id.as_mut_ptr().cast::<u8>(),
            );
            let ka_val = k_auth.assume_init();
            let rid_val = room_id.assume_init();
            assert_eq!((ka_val, rid_val), room_keys(b"0123456789ABCDEF"));

            let ns = [0x33u8; 16];
            let nh = [0x44u8; 16];
            let mut proof = MaybeUninit::<[u8; 32]>::uninit();
            pn_hz_coop_auth_proof(
                ka_val.as_ptr(),
                1,
                ns.as_ptr(),
                nh.as_ptr(),
                ptr::null(),
                0,
                proof.as_mut_ptr().cast::<u8>(),
            );
            assert_eq!(
                proof.assume_init(),
                auth_proof(&ka_val, true, &ns, &nh, &[])
            );

            let mut ktx = MaybeUninit::<PnHzCoopHmac>::uninit();
            let mut krx = MaybeUninit::<PnHzCoopHmac>::uninit();
            let mut kutx = MaybeUninit::<PnHzCoopHmac>::uninit();
            let mut kurx = MaybeUninit::<PnHzCoopHmac>::uninit();
            pn_hz_coop_link_keys(
                ka_val.as_ptr(),
                ns.as_ptr(),
                nh.as_ptr(),
                1,
                ktx.as_mut_ptr(),
                krx.as_mut_ptr(),
                kutx.as_mut_ptr(),
                kurx.as_mut_ptr(),
            );
            let mut ftag = MaybeUninit::<[u8; PN_HZ_COOP_AUTH_TAG]>::uninit();
            let mut utag = MaybeUninit::<[u8; PN_HZ_COOP_AUTH_TAG]>::uninit();
            let hdr5 = [1u8, 2, 3, 4, 5];
            pn_hz_coop_frame_tag(
                ktx.as_ptr(),
                1,
                hdr5.as_ptr(),
                msg.as_ptr(),
                msg.len(),
                ftag.as_mut_ptr().cast::<u8>(),
            );
            pn_hz_coop_udp_tag(
                kutx.as_ptr(),
                msg.as_ptr(),
                msg.len(),
                utag.as_mut_ptr().cast::<u8>(),
            );
            assert_ne!(ftag.assume_init(), utag.assume_init());
        }
    }
}
