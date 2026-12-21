// SPDX-License-Identifier: GPL-3.0-only
use std::io::Cursor;

use archives::uepak::UePakReader;
use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};
use shader_split::extract::{fenrir, monogame, rgg, saber};
use shader_split::synth::{build_nvn_ctl, build_nvn_gfx_code};
use shader_split::{ShaderCollector, ShaderStage, DEFAULT_MAX_BLOB_BYTES, GLSLC_MAGIC, scan_blob};

fn w(v: usize) -> [u8; 4] {
    (v as u32).to_le_bytes()
}

fn build_glslc(stage: ShaderStage, seed: u32) -> Vec<u8> {
    let code = build_nvn_gfx_code(stage, 0, &[seed; 16]);
    let ctl = build_nvn_ctl(code.len() as u32, None, 0, 1);
    let mut d = GLSLC_MAGIC.to_vec();
    d.resize(0x80, 0);
    d[0x44..0x48].copy_from_slice(&w(0x80 + ctl.len() + code.len()));
    [d, ctl, code].concat()
}

fn build_gzip(plain: &[u8]) -> Vec<u8> {
    let deflated = compress_to_vec(plain, 6);
    let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    gz.extend_from_slice(&deflated);
    gz.extend_from_slice(&crc32fast::hash(plain).to_le_bytes());
    gz.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    gz
}

#[test]
fn rgg_sllz_and_parc_extract_glslc_shaders() {
    let g = build_glslc(ShaderStage::Ps, 13);
    let mut body = vec![0x00u8];
    let mut bits = 8u8;
    for &b in &g {
        bits -= 1;
        if bits == 0 {
            body.push(0x00);
            bits = 8;
        }
        body.push(b);
    }
    let stored = 16 + body.len();
    let mut sllz_bytes = b"SLLZ\x00\x01".to_vec();
    sllz_bytes.extend(16u16.to_le_bytes());
    sllz_bytes.extend(w(g.len()));
    sllz_bytes.extend(w(stored));
    sllz_bytes.extend(&body);
    assert_eq!(
        rgg::decompress_sllz(&sllz_bytes, "test.sllz", DEFAULT_MAX_BLOB_BYTES).unwrap(),
        g
    );

    let mut nm_root = vec![0u8; 64];
    nm_root[0] = b'.';
    let mut nm_file = vec![0u8; 64];
    nm_file[..6].copy_from_slice(b"a.fxo\0");
    let dt = 0x20 + 128;
    let ft = dt + 32;
    let data_off = ft + 32;
    let mut parc = b"PARC\x00\x00\x00\x00".to_vec();
    parc.extend(w(0x0002_0001));
    parc.extend(w(data_off + sllz_bytes.len()));
    parc.extend(w(1));
    parc.extend(w(dt));
    parc.extend(w(1));
    parc.extend(w(ft));
    parc.extend(&nm_root);
    parc.extend(&nm_file);
    parc.extend([w(0), w(0), w(1), w(0), w(0), w(0), w(0), w(0)].concat());
    parc.extend(
        [
            w(0x8000_0000),
            w(g.len()),
            w(sllz_bytes.len()),
            w(data_off),
            w(0),
            w(0),
            w(0),
            w(0),
        ]
        .concat(),
    );
    parc.extend(&sllz_bytes);

    let mut out = ShaderCollector::new(Default::default());
    scan_blob(&parc, "/data/shader/test.par", &mut out).unwrap();
    assert_eq!(out.seen_count(), 1);
}

#[test]
fn fenrir_gunzip_and_nsgz_stream_validation() {
    let payload = b"hello fenrir gzip verification payload 1234567890";
    let gz = build_gzip(payload);
    let dec = fenrir::gunzip_with_limit(&gz, "test.gz", DEFAULT_MAX_BLOB_BYTES).unwrap();
    assert_eq!(dec, payload);

    // Corrupt CRC must fail.
    let mut bad_gz = gz.clone();
    let last = bad_gz.len() - 5;
    bad_gz[last] ^= 0xff;
    assert!(fenrir::gunzip_with_limit(&bad_gz, "bad.gz", DEFAULT_MAX_BLOB_BYTES).is_err());
}

#[test]
fn monogame_zxnb_mgfx10_and_truesky_nvn_extract_shaders() {
    let code = build_nvn_gfx_code(ShaderStage::Ps, 0, &[15; 16]);
    let ctl = build_nvn_ctl(code.len() as u32, None, 0, 1);

    // trueSKY .nvn (8-byte aligned ctl >= 0x880 followed by code).
    let mut ctl_big = ctl.clone();
    if ctl_big.len() < 0x880 {
        ctl_big.resize(0x880, 0);
        ctl_big[0x20..0x24].copy_from_slice(&w(0x880));
    }
    let mut ts = vec![0u8; 0x10];
    ts.extend(&ctl_big);
    ts.extend(&code);
    let mut out_ts = ShaderCollector::new(Default::default());
    scan_blob(&ts, "/Engine/Plugins/TrueSkyPlugin/sky.nvn", &mut out_ts).unwrap();
    assert_eq!(out_ts.seen_count(), 1);

    // MonoGame MGFX10 inside raw-DEFLATE .zxnb.
    let mut mgfx = b"MGFX\x0a\x28\x01\x02\x03\x04".to_vec();
    mgfx.extend(w(0));
    mgfx.extend(w(1));
    let sh_size = 4 + ctl.len() + 4 + code.len();
    mgfx.push(0); // PS
    mgfx.extend(w(sh_size));
    mgfx.extend(w(ctl.len()));
    mgfx.extend(&ctl);
    mgfx.extend(w(code.len()));
    mgfx.extend(&code);

    let mut xnb = b"XNBS\x05\x00".to_vec();
    let xnb_body = [
        b"Microsoft.Xna.Framework.Content.EffectReader\0".as_slice(),
        &mgfx,
    ]
    .concat();
    let total_len = 10 + xnb_body.len();
    xnb.extend(w(total_len));
    xnb.extend(&xnb_body);
    let z = compress_to_vec(&xnb, 6);

    let mut out_mg = ShaderCollector::new(Default::default());
    scan_blob(&z, "/Content/Shaders/a.zxnb", &mut out_mg).unwrap();
    assert_eq!(out_mg.seen_count(), 1);
    let _ = monogame::extract_mgfx10(&xnb, 10 + 45, "direct").unwrap();
}

#[test]
fn saber_sdc_and_pk_pkh_extract_shaders() {
    let code = build_nvn_gfx_code(ShaderStage::Ps, 0, &[11; 16]);
    let ctl = build_nvn_ctl(code.len() as u32, None, 0, 1);

    let mut body = Vec::new();
    body.extend(w(saber::SDC_ENTRY_HEAD));
    body.extend(w(0));
    body.extend(w(ctl.len()));
    body.extend(w(0));
    body.extend(w(code.len()));
    body.extend(w(0));
    body.extend(w(saber::SDC_ENTRY_HEAD + ctl.len()));
    body.extend(w(0));
    body.extend(&ctl);
    body.extend(&code);
    // Level 1 produces 0x78 0x01 ("x\x01") zlib header.
    let z = compress_to_vec_zlib(&body, 1);
    assert!(z.starts_with(b"x\x01"));
    let mut sdc = Vec::new();
    sdc.extend(w(saber::SDC_CACHE_VERSION));
    sdc.extend(w(z.len()));
    sdc.extend(w(body.len()));
    sdc.extend(&z);

    let mut out_sdc = ShaderCollector::new(Default::default());
    scan_blob(&sdc, "/shader.pak/shadercachenx.sdc", &mut out_sdc).unwrap();
    assert_eq!(out_sdc.seen_count(), 1);

    // PK / PKH pair in reverse hash order.
    let g = build_glslc(ShaderStage::Vs, 9);
    let plain = b"not a shader".repeat(8);
    let mut pk = Vec::new();
    let mut rows: Vec<(u64, u32, u32, u32, u32)> = Vec::new();
    for (idx, raw) in [plain.as_slice(), g.as_slice(), &[] as &[u8]]
        .iter()
        .enumerate()
    {
        while pk.len() % 16 != 0 {
            pk.push(0);
        }
        let z = if raw.is_empty() {
            Vec::new()
        } else {
            compress_to_vec_zlib(raw, 6)
        };
        rows.push((
            pk.len() as u64,
            raw.len() as u32,
            z.len() as u32,
            0x1000 + 7 * idx as u32,
            0,
        ));
        pk.extend(&z);
    }
    rows.reverse();
    let mut pkh = b"PKH\0".to_vec();
    pkh.extend((rows.len() as u32).to_be_bytes());
    pkh.extend(5u32.to_be_bytes());
    pkh.extend(0u32.to_be_bytes());
    for (off, raw, stored, hash, zero) in rows {
        pkh.extend(off.to_be_bytes());
        pkh.extend(raw.to_be_bytes());
        pkh.extend(stored.to_be_bytes());
        pkh.extend(hash.to_be_bytes());
        pkh.extend(zero.to_be_bytes());
    }
    pkh.extend([0u8; 16]);

    let mut out_pk = ShaderCollector::new(Default::default());
    saber::scan_pk_pkh(&pk, &pkh, "/archive00.pk", &mut out_pk, DEFAULT_MAX_BLOB_BYTES).unwrap();
    assert_eq!(out_pk.seen_count(), 1);
}

#[test]
fn uepak_v3_footer_and_entry_read() {
    let payload = b"uepak-v3-payload";
    // Inline FPakEntry header (53 bytes) + payload at offset 0.
    let mut pak = vec![0u8; 53];
    pak.extend_from_slice(payload);

    let idx_off = pak.len() as u64;
    let mut idx = Vec::new();
    // Mount point FString "../../../\0"
    let mount = b"../../../\0";
    idx.extend_from_slice(&(mount.len() as i32).to_le_bytes());
    idx.extend_from_slice(mount);
    // 1 entry
    idx.extend_from_slice(&1i32.to_le_bytes());
    let name = b"test.bin\0";
    idx.extend_from_slice(&(name.len() as i32).to_le_bytes());
    idx.extend_from_slice(name);
    idx.extend_from_slice(&0i64.to_le_bytes()); // off
    idx.extend_from_slice(&(payload.len() as i64).to_le_bytes()); // stored
    idx.extend_from_slice(&(payload.len() as i64).to_le_bytes()); // raw
    idx.extend_from_slice(&0i32.to_le_bytes()); // method = none
    idx.extend_from_slice(&[0u8; 20]); // sha1
    idx.push(0); // encrypted = false
    idx.extend_from_slice(&0u32.to_le_bytes()); // block_size
    let idx_len = idx.len() as u64;
    pak.extend_from_slice(&idx);

    // 44-byte v3 footer: magic + ver(3) + idx_off + idx_len + sha1(20)
    pak.extend_from_slice(&archives::uepak::UE_PAK_MAGIC.to_le_bytes());
    pak.extend_from_slice(&3u32.to_le_bytes());
    pak.extend_from_slice(&idx_off.to_le_bytes());
    pak.extend_from_slice(&idx_len.to_le_bytes());
    pak.extend_from_slice(&[0u8; 20]);

    let mut reader = UePakReader::open(Cursor::new(&pak)).unwrap();
    assert_eq!(reader.version(), 3);
    assert_eq!(reader.mount_point(), "../../../");
    assert_eq!(reader.read_entry_bounded("test.bin", 1024).unwrap(), payload);
}
