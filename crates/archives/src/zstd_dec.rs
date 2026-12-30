// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//
// Bounded Zstandard slice decompressor backed by the vendored single-file
// `third_party/zstd/zstddeclib.c` streaming decoder.

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};

use crate::error::ArchiveError;

/// Zstandard frame magic (`0xFD2FB528` little-endian).
pub const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

const ZSTD_D_WINDOW_LOG_MAX: c_int = 100;
const ZSTD_ERR_WINDOW_TOO_LARGE: c_uint = 16;

#[repr(C)]
struct ZstdDStream {
    _private: [u8; 0],
}

#[repr(C)]
struct ZstdInBuffer {
    src: *const c_void,
    size: usize,
    pos: usize,
}

#[repr(C)]
struct ZstdOutBuffer {
    dst: *mut c_void,
    size: usize,
    pos: usize,
}

unsafe extern "C" {
    fn ZSTD_createDStream() -> *mut ZstdDStream;
    fn ZSTD_freeDStream(zds: *mut ZstdDStream) -> usize;
    fn ZSTD_initDStream(zds: *mut ZstdDStream) -> usize;
    fn ZSTD_DCtx_setParameter(dctx: *mut ZstdDStream, param: c_int, value: c_int) -> usize;
    fn ZSTD_decompressStream(
        zds: *mut ZstdDStream,
        output: *mut ZstdOutBuffer,
        input: *mut ZstdInBuffer,
    ) -> usize;
    fn ZSTD_isError(code: usize) -> c_uint;
    fn ZSTD_getErrorCode(code: usize) -> c_uint;
    fn ZSTD_getErrorName(code: usize) -> *const c_char;
    fn ZSTD_DStreamOutSize() -> usize;
}

/// Reusable streaming Zstandard decoder with optional `windowLogMax` cap.
pub(crate) struct ZstdDecoder(DStreamGuard);

// SAFETY: Each `ZstdDecoder` owns an independent `ZSTD_DCtx` instance and requires `&mut self`
// for all decoding calls.
unsafe impl Send for ZstdDecoder {}

impl ZstdDecoder {
    pub(crate) fn new(window_log_max: Option<i32>) -> Result<Self, ArchiveError> {
        let guard = DStreamGuard::new()?;
        if let Some(wlog) = window_log_max {
            // SAFETY: `guard.0` is a valid initialized `ZSTD_DCtx`.
            let rc = unsafe { ZSTD_DCtx_setParameter(guard.0, ZSTD_D_WINDOW_LOG_MAX, wlog) };
            if unsafe { ZSTD_isError(rc) } != 0 {
                return Err(ArchiveError::CorruptData {
                    format: "Zstd",
                    detail: format!("ZSTD_DCtx_setParameter failed: {}", zstd_error_name(rc)),
                });
            }
        }
        Ok(Self(guard))
    }

    /// Runs one streaming decompress step. Returns `(bytes_consumed, bytes_produced, hint)` where
    /// `hint == 0` signals the exact end of a Zstandard frame.
    pub(crate) fn decompress_chunk(
        &mut self,
        src: &[u8],
        dst: &mut [u8],
    ) -> Result<(usize, usize, usize), ArchiveError> {
        let mut in_buf = ZstdInBuffer {
            src: src.as_ptr().cast::<c_void>(),
            size: src.len(),
            pos: 0,
        };
        let mut out_buf = ZstdOutBuffer {
            dst: dst.as_mut_ptr().cast::<c_void>(),
            size: dst.len(),
            pos: 0,
        };
        // SAFETY: `self.0.0` is valid; buffers match `src` and `dst` extents.
        let ret = unsafe { ZSTD_decompressStream(self.0.0, &mut out_buf, &mut in_buf) };
        if unsafe { ZSTD_isError(ret) } != 0 {
            let err_code = unsafe { ZSTD_getErrorCode(ret) };
            let detail = if err_code == ZSTD_ERR_WINDOW_TOO_LARGE {
                "frame requires a window larger than the configured maximum".to_string()
            } else {
                zstd_error_name(ret)
            };
            return Err(ArchiveError::CorruptData {
                format: "Zstd",
                detail,
            });
        }
        Ok((in_buf.pos, out_buf.pos, ret))
    }
}

fn zstd_error_name(code: usize) -> String {
    // SAFETY: `ZSTD_getErrorName` always returns a valid static NUL-terminated C string.
    let ptr = unsafe { ZSTD_getErrorName(code) };
    if ptr.is_null() {
        return format!("error code {code}");
    }
    // SAFETY: `ptr` is non-null and NUL-terminated.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

struct DStreamGuard(*mut ZstdDStream);

impl DStreamGuard {
    fn new() -> Result<Self, ArchiveError> {
        // SAFETY: `ZSTD_createDStream` takes no pointers and returns null only on OOM.
        let ptr = unsafe { ZSTD_createDStream() };
        if ptr.is_null() {
            return Err(ArchiveError::CorruptData {
                format: "Zstd",
                detail: "ZSTD_createDStream allocation failed".to_string(),
            });
        }
        let guard = Self(ptr);
        // SAFETY: `guard.0` is non-null and freshly created.
        let init_res = unsafe { ZSTD_initDStream(guard.0) };
        if unsafe { ZSTD_isError(init_res) } != 0 {
            return Err(ArchiveError::CorruptData {
                format: "Zstd",
                detail: format!("ZSTD_initDStream failed: {}", zstd_error_name(init_res)),
            });
        }
        Ok(guard)
    }
}

impl Drop for DStreamGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was created by `ZSTD_createDStream` and is freed once here.
            unsafe {
                ZSTD_freeDStream(self.0);
            }
        }
    }
}

/// Decompresses single or concatenated Zstandard frames from `src`, strictly enforcing
/// `max_bytes` before/while growing the output buffer.
pub fn decompress_slice_with_limit(
    src: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, ArchiveError> {
    decompress_reader_with_limit(src, max_bytes)
}

/// Decode one or more frames without retaining the compressed extent.
pub fn decompress_reader_with_limit(
    mut reader: impl std::io::BufRead,
    max_bytes: usize,
) -> Result<Vec<u8>, ArchiveError> {
    if reader.fill_buf()?.is_empty() {
        return Err(ArchiveError::TruncatedHeader {
            format: "Zstd",
            expected: 4,
            actual: 0,
        });
    }

    let stream = DStreamGuard::new()?;
    // SAFETY: `ZSTD_DStreamOutSize` is a pure query returning the recommended block size.
    let chunk_cap = unsafe { ZSTD_DStreamOutSize() }.clamp(4096, 128 * 1024);
    let mut chunk = vec![0u8; chunk_cap.min(max_bytes.max(1))];
    let mut out = Vec::new();

    let mut last_ret = 1;
    loop {
        let src = reader.fill_buf()?;
        if src.is_empty() && last_ret == 0 {
            break;
        }
        let mut in_buf = ZstdInBuffer {
            src: src.as_ptr().cast::<c_void>(),
            size: src.len(),
            pos: 0,
        };
        let remaining = max_bytes.saturating_sub(out.len());
        let mut probe = [0u8; 1];
        let (dst_ptr, dst_cap) = if remaining > 0 {
            let cap = remaining.min(chunk.len());
            (chunk.as_mut_ptr().cast::<c_void>(), cap)
        } else {
            (probe.as_mut_ptr().cast::<c_void>(), 1)
        };

        let mut out_buf = ZstdOutBuffer {
            dst: dst_ptr,
            size: dst_cap,
            pos: 0,
        };

        // SAFETY: `stream.0` is valid; `in_buf` points into `src` for `src.len()` bytes;
        // `out_buf` points to either `chunk` or `probe` for `dst_cap` writable bytes.
        last_ret = unsafe { ZSTD_decompressStream(stream.0, &mut out_buf, &mut in_buf) };
        if unsafe { ZSTD_isError(last_ret) } != 0 {
            return Err(ArchiveError::CorruptData {
                format: "Zstd",
                detail: zstd_error_name(last_ret),
            });
        }

        if remaining == 0 {
            if out_buf.pos > 0 {
                return Err(ArchiveError::SizeLimitExceeded {
                    format: "Zstd",
                    claimed: (out.len() as u64).saturating_add(out_buf.pos as u64),
                    limit: max_bytes as u64,
                });
            }
        } else if out_buf.pos > 0 {
            out.extend_from_slice(&chunk[..out_buf.pos]);
        }

        if in_buf.pos == 0 && out_buf.pos == 0 {
            return Err(ArchiveError::CorruptData {
                format: "Zstd",
                detail: if src.is_empty() { "truncated Zstd frame" } else { "Zstd decoder made no progress" }.into(),
            });
        }
        reader.consume(in_buf.pos);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes `payload` into a valid RFC 8878 Zstd frame using raw uncompressed blocks.
    fn encode_zstd_raw_frame(payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(payload.len() + 16);
        out.extend_from_slice(&ZSTD_MAGIC);
        // Frame_Header_Descriptor = 0x00 (Window_Descriptor follows), Window_Descriptor = 0x40 (256 KiB).
        out.push(0x00);
        out.push(0x40);

        let max_block = 128 * 1024;
        if payload.is_empty() {
            // Single empty last raw block: Last_Block=1, Block_Type=0 (Raw), Block_Size=0.
            out.extend_from_slice(&[0x01, 0x00, 0x00]);
            return out;
        }
        let mut off = 0usize;
        while off < payload.len() {
            let len = (payload.len() - off).min(max_block);
            let is_last = u32::from(off + len == payload.len());
            let hdr = is_last | ((len as u32) << 3);
            out.extend_from_slice(&hdr.to_le_bytes()[..3]);
            out.extend_from_slice(&payload[off..off + len]);
            off += len;
        }
        out
    }

    /// Encodes `byte` repeated `count` times as an RLE Zstd frame.
    fn encode_zstd_rle_frame(byte: u8, count: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        out.extend_from_slice(&ZSTD_MAGIC);
        out.push(0x00);
        out.push(0x40);
        let max_block = 128 * 1024;
        let mut left = count.max(1);
        while left > 0 {
            let len = left.min(max_block);
            let is_last = u32::from(len == left);
            let hdr = is_last | (1 << 1) | ((len as u32) << 3);
            out.extend_from_slice(&hdr.to_le_bytes()[..3]);
            out.push(byte);
            left -= len;
        }
        out
    }

    #[test]
    fn fragmented_frames() {
        let mut data = encode_zstd_raw_frame(b"first");
        data.extend(encode_zstd_raw_frame(b"second"));
        let run = |bytes: &[u8], limit| decompress_reader_with_limit(std::io::BufReader::with_capacity(2, bytes), limit);
        assert_eq!(run(&data,11).unwrap(), b"firstsecond");
        assert!(run(&data,10).is_err());
        assert!(run(&data[..data.len()-1],11).is_err());
    }

    #[test]
    fn decompresses_single_and_empty_frames() {
        let empty = encode_zstd_raw_frame(b"");
        assert_eq!(decompress_slice_with_limit(&empty, 0).unwrap(), b"");

        let msg = b"Super Mario Bros. Wonder SARC/BNSH Zstd test payload";
        let frame = encode_zstd_raw_frame(msg);
        assert_eq!(decompress_slice_with_limit(&frame, msg.len()).unwrap(), msg);
    }

    #[test]
    fn decompresses_concatenated_frames() {
        let part1 = b"first-frame-";
        let part2 = b"second-frame";
        let mut combined = encode_zstd_raw_frame(part1);
        combined.extend_from_slice(&encode_zstd_raw_frame(part2));

        let out = decompress_slice_with_limit(&combined, 4096).unwrap();
        assert_eq!(out, b"first-frame-second-frame");
    }

    #[test]
    fn rejects_zip_bomb_beyond_max_bytes() {
        let bomb = encode_zstd_rle_frame(0x41, 256 * 1024);
        let err = decompress_slice_with_limit(&bomb, 1024).unwrap_err();
        assert!(matches!(
            err,
            ArchiveError::SizeLimitExceeded { format: "Zstd", limit: 1024, .. }
        ));
    }

    #[test]
    fn rejects_truncated_and_corrupt_frames() {
        assert!(matches!(
            decompress_slice_with_limit(b"", 1024),
            Err(ArchiveError::TruncatedHeader { format: "Zstd", .. })
        ));

        let full = encode_zstd_raw_frame(b"hello world");
        let truncated = &full[..full.len() - 3];
        assert!(matches!(
            decompress_slice_with_limit(truncated, 1024),
            Err(ArchiveError::CorruptData { format: "Zstd", .. })
        ));

        assert!(matches!(
            decompress_slice_with_limit(b"NOTZSTD!", 1024),
            Err(ArchiveError::CorruptData { format: "Zstd", .. })
        ));
    }
}
