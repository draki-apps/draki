//! Content-defined rsyncable DEFLATE and RFC 1952 GZIP writers for differential updates.
//!
//! Traditional continuous DEFLATE compression cascades a single byte change through the
//! remainder of the compressed stream because LZ77 back-references and Huffman trees depend
//! on all prior bytes. [`RsyncableDeflateWriter`] and [`RsyncableGzipWriter`] bound that
//! cascade by using a 64-byte Gear rolling hash to detect deterministic content-defined
//! boundaries, compressing each segment with a fresh [`Compress`] state and closing the
//! segment on a byte boundary via [`FlushCompress::Sync`].

use std::io::{self, Write};

use flate2::{Compress, Compression, Crc, FlushCompress, Status};

/// Minimum uncompressed segment length before content-defined boundary detection begins.
pub const MIN_WINDOW: usize = 4 * 1024;
/// Target average uncompressed segment length where the boundary mask relaxes.
pub const AVG_WINDOW: usize = 8 * 1024;
/// Maximum uncompressed segment length before forcing a compression reset.
pub const MAX_WINDOW: usize = 32 * 1024;

const STRICT_MASK_BITS: u32 = 14;
const RELAXED_MASK_BITS: u32 = 12;
const MASK_STRICT: u64 = ((1u64 << STRICT_MASK_BITS) - 1) << (64 - STRICT_MASK_BITS);
const MASK_RELAXED: u64 = ((1u64 << RELAXED_MASK_BITS) - 1) << (64 - RELAXED_MASK_BITS);
const OUT_BUF_CAPACITY: usize = 64 * 1024;

const GEAR_TABLE: [u64; 256] = build_gear_table();

const fn build_gear_table() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut state = 0x4452_414B_495F_475Au64;
    let mut idx = 0;
    while idx < 256 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        table[idx] = z ^ (z >> 31);
        idx += 1;
    }
    table
}

/// Raw RFC 1951 DEFLATE writer that resets compression state at content-defined Gear boundaries.
///
/// Buffers at most [`MAX_WINDOW`] uncompressed bytes per segment so that identical content
/// segments always produce byte-for-byte identical DEFLATE output regardless of caller
/// [`Write::write`] chunking.
pub struct RsyncableDeflateWriter<W: Write> {
    inner: Option<W>,
    level: Compression,
    segment_buf: Vec<u8>,
    out_buf: Vec<u8>,
    fingerprint: u64,
    finished: bool,
}

impl<W: Write> RsyncableDeflateWriter<W> {
    /// Creates a new rsyncable raw DEFLATE writer at the given compression `level`.
    pub fn new(inner: W, level: Compression) -> Self {
        Self {
            inner: Some(inner),
            level,
            segment_buf: Vec::with_capacity(MAX_WINDOW),
            out_buf: Vec::with_capacity(OUT_BUF_CAPACITY),
            fingerprint: 0,
            finished: false,
        }
    }

    /// Returns a shared reference to the underlying writer.
    pub fn get_ref(&self) -> &W {
        self.inner
            .as_ref()
            .expect("inner writer present until consumed by finish")
    }

    /// Returns a mutable reference to the underlying writer.
    pub fn get_mut(&mut self) -> &mut W {
        self.inner
            .as_mut()
            .expect("inner writer present until consumed by finish")
    }

    /// Completes the DEFLATE stream with a final `BFINAL=1` block without taking ownership.
    pub fn try_finish(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;

        let mut compress = Compress::new(self.level, false);
        self.compress_segment(&mut compress, FlushCompress::Finish)?;
        self.segment_buf.clear();
        self.fingerprint = 0;
        Ok(())
    }

    /// Finishes the DEFLATE stream, flushes the underlying writer, and returns it.
    pub fn finish(mut self) -> io::Result<W> {
        self.try_finish()?;
        self.flush_inner()?;
        Ok(self.take_inner())
    }

    fn flush_segment(&mut self) -> io::Result<()> {
        let mut compress = Compress::new(self.level, false);
        self.compress_segment(&mut compress, FlushCompress::Sync)?;
        self.segment_buf.clear();
        self.fingerprint = 0;
        Ok(())
    }

    fn compress_segment(
        &mut self,
        compress: &mut Compress,
        final_flush: FlushCompress,
    ) -> io::Result<()> {
        let mut offset = 0;
        while offset < self.segment_buf.len() {
            self.out_buf.clear();
            let before_in = compress.total_in();
            let status = compress
                .compress_vec(
                    &self.segment_buf[offset..],
                    &mut self.out_buf,
                    FlushCompress::None,
                )
                .map_err(io::Error::other)?;
            let consumed = (compress.total_in() - before_in) as usize;
            if !self.out_buf.is_empty() {
                self.flush_out_buf()?;
            }
            offset += consumed;
            if consumed == 0 && self.out_buf.is_empty() {
                return Err(io::Error::other(format!(
                    "deflate compressor stalled with status {status:?}"
                )));
            }
        }

        loop {
            self.out_buf.clear();
            let before_out = compress.total_out();
            let status = compress
                .compress_vec(&[], &mut self.out_buf, final_flush)
                .map_err(io::Error::other)?;
            let emitted = self.out_buf.len();
            if emitted > 0 {
                self.flush_out_buf()?;
            }
            match final_flush {
                FlushCompress::Finish => {
                    if status == Status::StreamEnd || compress.total_out() == before_out {
                        break;
                    }
                }
                _ => {
                    if emitted < self.out_buf.capacity() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn flush_out_buf(&mut self) -> io::Result<()> {
        let writer = self
            .inner
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "writer already consumed"))?;
        writer.write_all(&self.out_buf)
    }

    pub(crate) fn write_raw_to_inner(&mut self, bytes: &[u8]) -> io::Result<()> {
        let writer = self
            .inner
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "writer already consumed"))?;
        writer.write_all(bytes)
    }

    pub(crate) fn flush_inner(&mut self) -> io::Result<()> {
        if let Some(writer) = self.inner.as_mut() {
            writer.flush()?;
        }
        Ok(())
    }

    pub(crate) fn has_inner(&self) -> bool {
        self.inner.is_some()
    }

    pub(crate) fn take_inner(&mut self) -> W {
        self.inner
            .take()
            .expect("inner writer present until consumed by finish")
    }
}

impl<W: Write> Write for RsyncableDeflateWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.finished {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "cannot write to finished rsyncable deflate writer",
            ));
        }
        if buf.is_empty() {
            return Ok(0);
        }

        let mut segment_start = 0;
        let mut segment_len = self.segment_buf.len();

        for (idx, &byte) in buf.iter().enumerate() {
            self.fingerprint = (self.fingerprint << 1).wrapping_add(GEAR_TABLE[usize::from(byte)]);
            segment_len += 1;

            let should_cut = if segment_len >= MAX_WINDOW {
                true
            } else if segment_len >= AVG_WINDOW {
                (self.fingerprint & MASK_RELAXED) == 0
            } else if segment_len >= MIN_WINDOW {
                (self.fingerprint & MASK_STRICT) == 0
            } else {
                false
            };

            if should_cut {
                let end = idx + 1;
                self.segment_buf.extend_from_slice(&buf[segment_start..end]);
                self.flush_segment()?;
                segment_start = end;
                segment_len = 0;
            }
        }

        if segment_start < buf.len() {
            self.segment_buf.extend_from_slice(&buf[segment_start..]);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // Flush only the underlying sink so callers like `tar::Builder` cannot inject
        // artificial DEFLATE sync markers that break content-defined determinism.
        self.flush_inner()
    }
}

impl<W: Write> Drop for RsyncableDeflateWriter<W> {
    fn drop(&mut self) {
        if !self.finished && self.inner.is_some() {
            let _ = self.try_finish();
        }
    }
}

/// Deterministic RFC 1952 GZIP writer backed by [`RsyncableDeflateWriter`].
///
/// Emits a fixed 10-byte RFC 1952 header with `MTIME = 0` and `OS = 3` (Unix),
/// rsyncable DEFLATE body segments, and the standard 8-byte CRC32 + ISIZE trailer.
pub struct RsyncableGzipWriter<W: Write> {
    deflate: RsyncableDeflateWriter<W>,
    crc: Crc,
    level: Compression,
    header_written: bool,
    finished: bool,
}

impl<W: Write> RsyncableGzipWriter<W> {
    /// Creates a new deterministic rsyncable GZIP writer at the given compression `level`.
    pub fn new(inner: W, level: Compression) -> Self {
        Self {
            deflate: RsyncableDeflateWriter::new(inner, level),
            crc: Crc::new(),
            level,
            header_written: false,
            finished: false,
        }
    }

    /// Returns a shared reference to the underlying writer.
    pub fn get_ref(&self) -> &W {
        self.deflate.get_ref()
    }

    /// Returns a mutable reference to the underlying writer.
    pub fn get_mut(&mut self) -> &mut W {
        self.deflate.get_mut()
    }

    /// Completes the GZIP stream (header if empty, final DEFLATE block, and CRC32/ISIZE trailer).
    pub fn try_finish(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        self.ensure_header()?;
        self.deflate.try_finish()?;

        let mut trailer = [0u8; 8];
        trailer[..4].copy_from_slice(&self.crc.sum().to_le_bytes());
        trailer[4..8].copy_from_slice(&self.crc.amount().to_le_bytes());
        self.deflate.write_raw_to_inner(&trailer)?;
        self.deflate.flush_inner()?;
        Ok(())
    }

    /// Finishes the GZIP stream and returns the underlying writer.
    pub fn finish(mut self) -> io::Result<W> {
        self.try_finish()?;
        Ok(self.deflate.take_inner())
    }

    fn ensure_header(&mut self) -> io::Result<()> {
        if !self.header_written {
            let header = rfc1952_header(self.level);
            self.deflate.write_raw_to_inner(&header)?;
            self.header_written = true;
        }
        Ok(())
    }
}

impl<W: Write> Write for RsyncableGzipWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.finished {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "cannot write to finished rsyncable gzip writer",
            ));
        }
        self.ensure_header()?;
        let written = self.deflate.write(buf)?;
        self.crc.update(&buf[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.deflate.flush()
    }
}

impl<W: Write> Drop for RsyncableGzipWriter<W> {
    fn drop(&mut self) {
        if !self.finished && self.deflate.has_inner() {
            let _ = self.try_finish();
        }
    }
}

fn rfc1952_header(level: Compression) -> [u8; 10] {
    let xfl = if level == Compression::best() {
        2
    } else if level == Compression::fast() {
        4
    } else {
        0
    };
    [
        0x1f, 0x8b, // ID1, ID2
        0x08, // CM = DEFLATE
        0x00, // FLG = 0
        0x00, 0x00, 0x00, 0x00, // MTIME = 0 (deterministic)
        xfl,  // XFL
        0x03, // OS = Unix
    ]
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use flate2::read::{DeflateDecoder, GzDecoder};
    use flate2::write::GzEncoder;
    use updater_plus::{BlockMap, ChunkerConfig, DownloadPlan, PlanOptions};

    use super::*;

    fn synthetic_mixed_payload(len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut state = 0x1234_5678_9abc_def0u64;
        let mut block_idx = 0usize;

        while out.len() < len {
            if block_idx.is_multiple_of(3) {
                let record = format!(
                    "{{\"module\":\"draki.widget.{block_idx:04}\",\"flags\":[\"gpu\",\"compositor\"],\"stride\":4096,\"tag\":\"v1\"}}\n"
                );
                out.extend_from_slice(record.as_bytes());
            } else {
                for _ in 0..128 {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    out.push((state >> 56) as u8);
                }
            }
            block_idx += 1;
        }
        out.truncate(len);
        out
    }

    fn compress_rsyncable(data: &[u8]) -> Vec<u8> {
        let mut writer = RsyncableGzipWriter::new(Vec::new(), Compression::default());
        writer.write_all(data).unwrap();
        writer.finish().unwrap()
    }

    fn compress_continuous(data: &[u8]) -> Vec<u8> {
        let mut writer = GzEncoder::new(Vec::new(), Compression::default());
        writer.write_all(data).unwrap();
        writer.finish().unwrap()
    }

    #[test]
    fn raw_deflate_roundtrips_across_window_boundaries_and_rejects_post_finish_writes() {
        for &size in &[
            0usize,
            1,
            64,
            MIN_WINDOW - 1,
            MIN_WINDOW,
            MIN_WINDOW + 1,
            AVG_WINDOW - 1,
            AVG_WINDOW,
            AVG_WINDOW + 1,
            MAX_WINDOW - 1,
            MAX_WINDOW,
            MAX_WINDOW + 1,
            96 * 1024,
        ] {
            let input = synthetic_mixed_payload(size);
            let mut writer = RsyncableDeflateWriter::new(Vec::new(), Compression::default());
            writer.write_all(&input).unwrap();
            let compressed = writer.finish().unwrap();

            let mut decoded = Vec::new();
            DeflateDecoder::new(Cursor::new(&compressed))
                .read_to_end(&mut decoded)
                .expect("DeflateDecoder must decode rsyncable raw DEFLATE stream");
            assert_eq!(
                decoded, input,
                "raw deflate roundtrip mismatch at size {size}"
            );
        }

        let mut writer = RsyncableDeflateWriter::new(Vec::new(), Compression::default());
        writer.write_all(b"hello").unwrap();
        writer.try_finish().unwrap();
        writer.try_finish().unwrap();
        let err = writer
            .write(b"more")
            .expect_err("writing after try_finish must fail");
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn gzip_and_deflate_handle_idempotent_finish_drop_forced_max_window_and_io_errors() {
        // 1. Constant-byte run converges Gear hash to a fixed point, forcing MAX_WINDOW cuts.
        let zeros = vec![0u8; MAX_WINDOW * 2 + 17];
        let gz = compress_rsyncable(&zeros);
        let mut decoded = Vec::new();
        GzDecoder::new(Cursor::new(&gz))
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(decoded, zeros);

        // 2. Empty write(&[]), idempotent try_finish(), and post-finish BrokenPipe on GzipWriter.
        let mut gz_writer = RsyncableGzipWriter::new(Vec::new(), Compression::default());
        assert_eq!(gz_writer.write(&[]).unwrap(), 0);
        gz_writer.write_all(b"hello world").unwrap();
        gz_writer.try_finish().unwrap();
        gz_writer.try_finish().unwrap();
        let err = gz_writer
            .write(b"more")
            .expect_err("writing to finished gzip writer must fail");
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        let finished = gz_writer.finish().unwrap();
        assert_eq!(finished, compress_rsyncable(b"hello world"));

        // 3. Implicit Drop finalizes a valid gzip stream when finish() is not called.
        let mut drop_buf = Vec::new();
        {
            let mut w = RsyncableGzipWriter::new(&mut drop_buf, Compression::default());
            w.write_all(b"drop-finalized").unwrap();
        }
        let mut drop_decoded = Vec::new();
        GzDecoder::new(Cursor::new(&drop_buf))
            .read_to_end(&mut drop_decoded)
            .unwrap();
        assert_eq!(drop_decoded, b"drop-finalized");

        // 4. Underlying Write I/O errors propagate cleanly.
        struct FailWriter;
        impl Write for FailWriter {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "disk full"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut failing = RsyncableGzipWriter::new(FailWriter, Compression::default());
        let io_err = failing
            .write(b"data")
            .expect_err("inner write error must propagate");
        assert_eq!(io_err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn gzip_header_trailer_and_roundtrip_match_rfc1952() {
        for (level, expected_xfl) in [
            (Compression::fast(), 4u8),
            (Compression::default(), 0u8),
            (Compression::best(), 2u8),
        ] {
            let input = synthetic_mixed_payload(40 * 1024);
            let mut writer = RsyncableGzipWriter::new(Vec::new(), level);
            writer.write_all(&input).unwrap();
            let compressed = writer.finish().unwrap();

            assert_eq!(&compressed[..4], &[0x1f, 0x8b, 0x08, 0x00]);
            assert_eq!(&compressed[4..8], &[0, 0, 0, 0], "MTIME must be zeroed");
            assert_eq!(
                compressed[8], expected_xfl,
                "XFL must reflect compression level"
            );
            assert_eq!(compressed[9], 0x03, "OS must be Unix (3)");

            let mut decoded = Vec::new();
            GzDecoder::new(Cursor::new(&compressed))
                .read_to_end(&mut decoded)
                .expect("GzDecoder must decode rsyncable gzip cleanly");
            assert_eq!(decoded, input);
        }

        for &size in &[
            0usize,
            1,
            63,
            64,
            MIN_WINDOW - 1,
            MIN_WINDOW,
            MIN_WINDOW + 1,
            AVG_WINDOW - 1,
            AVG_WINDOW,
            AVG_WINDOW + 1,
            MAX_WINDOW - 1,
            MAX_WINDOW,
            MAX_WINDOW + 1,
            96 * 1024,
        ] {
            let input = synthetic_mixed_payload(size);
            let compressed = compress_rsyncable(&input);

            assert!(compressed.len() >= 18, "minimum RFC 1952 gzip length");
            assert_eq!(&compressed[..4], &[0x1f, 0x8b, 0x08, 0x00]);
            assert_eq!(&compressed[4..8], &[0, 0, 0, 0], "MTIME must be zeroed");
            assert_eq!(compressed[9], 0x03, "OS must be Unix (3)");

            let mut crc = Crc::new();
            crc.update(&input);
            let trailer = &compressed[compressed.len() - 8..];
            assert_eq!(
                &trailer[..4],
                &crc.sum().to_le_bytes(),
                "CRC32 trailer mismatch"
            );
            assert_eq!(
                &trailer[4..8],
                &crc.amount().to_le_bytes(),
                "ISIZE trailer mismatch"
            );

            let mut decoded = Vec::new();
            GzDecoder::new(Cursor::new(&compressed))
                .read_to_end(&mut decoded)
                .expect("GzDecoder must decode rsyncable gzip cleanly");
            assert_eq!(decoded, input, "roundtrip mismatch at size {size}");
        }
    }

    #[test]
    fn write_chunking_does_not_alter_compressed_output() {
        let payload = synthetic_mixed_payload(64 * 1024);
        let one_shot = compress_rsyncable(&payload);

        let mut chunked_writer = RsyncableGzipWriter::new(Vec::new(), Compression::default());
        for piece in payload.chunks(137) {
            chunked_writer.write_all(piece).unwrap();
            chunked_writer.flush().unwrap();
        }
        let chunked = chunked_writer.finish().unwrap();

        assert_eq!(
            one_shot, chunked,
            "rsyncable gzip output must be identical regardless of write() slice sizes"
        );
    }

    #[test]
    fn overhead_is_under_10_percent_and_4kib_edit_preserves_high_differential_reuse() {
        // 1. 256 KiB realistic mixed payload with a 4 KiB edit near the start (32 KiB offset).
        let original_256k = synthetic_mixed_payload(256 * 1024);
        let mut mutated_256k = original_256k.clone();
        for byte in &mut mutated_256k[32 * 1024..36 * 1024] {
            *byte ^= 0xA5;
        }

        let rsync_old_256k = compress_rsyncable(&original_256k);
        let rsync_new_256k = compress_rsyncable(&mutated_256k);
        let cont_old_256k = compress_continuous(&original_256k);
        let cont_new_256k = compress_continuous(&mutated_256k);

        let mut decoded_new = Vec::new();
        GzDecoder::new(Cursor::new(&rsync_new_256k))
            .read_to_end(&mut decoded_new)
            .unwrap();
        assert_eq!(decoded_new, mutated_256k);

        let overhead_ratio =
            (rsync_old_256k.len() as f64 - cont_old_256k.len() as f64) / cont_old_256k.len() as f64;
        assert!(
            overhead_ratio < 0.10,
            "rsyncable overhead {:.2}% must be <10% (rsync={} vs continuous={})",
            overhead_ratio * 100.0,
            rsync_old_256k.len(),
            cont_old_256k.len()
        );

        let fine_cfg = ChunkerConfig {
            min_size: 4 * 1024,
            avg_size: 16 * 1024,
            max_size: 64 * 1024,
        };
        let rsync_plan_256k = DownloadPlan::build(
            &BlockMap::generate(Cursor::new(&rsync_old_256k), "file", fine_cfg)
                .unwrap()
                .blockmap,
            &BlockMap::generate(Cursor::new(&rsync_new_256k), "file", fine_cfg)
                .unwrap()
                .blockmap,
            PlanOptions::default(),
        )
        .unwrap();
        let cont_plan_256k = DownloadPlan::build(
            &BlockMap::generate(Cursor::new(&cont_old_256k), "file", fine_cfg)
                .unwrap()
                .blockmap,
            &BlockMap::generate(Cursor::new(&cont_new_256k), "file", fine_cfg)
                .unwrap()
                .blockmap,
            PlanOptions::default(),
        )
        .unwrap();

        assert!(rsync_plan_256k.download_bytes > 0);
        assert!(
            rsync_plan_256k.saved_percent() > 50.0,
            "256 KiB rsyncable gzip reuse {:.2}% must exceed 50% (reused={}/{})",
            rsync_plan_256k.saved_percent(),
            rsync_plan_256k.reused_bytes,
            rsync_plan_256k.total_size,
        );
        assert!(
            cont_plan_256k.saved_percent() < 20.0,
            "continuous gzip reuse {:.2}% should remain low on an early-offset edit",
            cont_plan_256k.saved_percent()
        );

        // 2. 512 KiB realistic mixed payload with default 64 KiB FastCDC chunker and 4 KiB edit.
        let original_512k = synthetic_mixed_payload(512 * 1024);
        let mut mutated_512k = original_512k.clone();
        for byte in &mut mutated_512k[32 * 1024..36 * 1024] {
            *byte ^= 0x5A;
        }
        let rsync_old_512k = compress_rsyncable(&original_512k);
        let rsync_new_512k = compress_rsyncable(&mutated_512k);
        let cont_old_512k = compress_continuous(&original_512k);
        let cont_new_512k = compress_continuous(&mutated_512k);

        let default_cfg = ChunkerConfig::default();
        let rsync_old_512k_map =
            BlockMap::generate(Cursor::new(&rsync_old_512k), "file", default_cfg)
                .unwrap()
                .blockmap;
        let cont_old_512k_map =
            BlockMap::generate(Cursor::new(&cont_old_512k), "file", default_cfg)
                .unwrap()
                .blockmap;

        let rsync_plan_512k = DownloadPlan::build(
            &rsync_old_512k_map,
            &BlockMap::generate(Cursor::new(&rsync_new_512k), "file", default_cfg)
                .unwrap()
                .blockmap,
            PlanOptions::default(),
        )
        .unwrap();
        let cont_plan_512k = DownloadPlan::build(
            &cont_old_512k_map,
            &BlockMap::generate(Cursor::new(&cont_new_512k), "file", default_cfg)
                .unwrap()
                .blockmap,
            PlanOptions::default(),
        )
        .unwrap();

        assert!(rsync_plan_512k.download_bytes > 0);
        assert!(
            rsync_plan_512k.saved_percent() > 50.0,
            "512 KiB default-chunker rsyncable gzip reuse {:.2}% must exceed 50% (reused={}/{})",
            rsync_plan_512k.saved_percent(),
            rsync_plan_512k.reused_bytes,
            rsync_plan_512k.total_size,
        );
        assert!(
            cont_plan_512k.saved_percent() < 20.0,
            "512 KiB continuous gzip reuse {:.2}% should remain low",
            cont_plan_512k.saved_percent()
        );

        // 3. Unaligned 137-byte insertion at 32 KiB proves content-defined Gear resynchronization
        //    across shifted offsets (a fixed-window splitter would fail to resynchronize).
        let mut shifted_512k = Vec::with_capacity(original_512k.len() + 137);
        shifted_512k.extend_from_slice(&original_512k[..32 * 1024]);
        shifted_512k.extend_from_slice(&[0x3C; 137]);
        shifted_512k.extend_from_slice(&original_512k[32 * 1024..]);

        let rsync_shifted = compress_rsyncable(&shifted_512k);
        let cont_shifted = compress_continuous(&shifted_512k);
        let mut decoded_shifted = Vec::new();
        GzDecoder::new(Cursor::new(&rsync_shifted))
            .read_to_end(&mut decoded_shifted)
            .unwrap();
        assert_eq!(decoded_shifted, shifted_512k);

        let rsync_shift_plan = DownloadPlan::build(
            &rsync_old_512k_map,
            &BlockMap::generate(Cursor::new(&rsync_shifted), "file", default_cfg)
                .unwrap()
                .blockmap,
            PlanOptions::default(),
        )
        .unwrap();
        let cont_shift_plan = DownloadPlan::build(
            &cont_old_512k_map,
            &BlockMap::generate(Cursor::new(&cont_shifted), "file", default_cfg)
                .unwrap()
                .blockmap,
            PlanOptions::default(),
        )
        .unwrap();

        assert!(rsync_shift_plan.download_bytes > 0);
        assert!(
            rsync_shift_plan.saved_percent() > 50.0,
            "unaligned insertion reuse {:.2}% must exceed 50% (reused={}/{})",
            rsync_shift_plan.saved_percent(),
            rsync_shift_plan.reused_bytes,
            rsync_shift_plan.total_size,
        );
        assert!(
            cont_shift_plan.saved_percent() < 20.0,
            "continuous gzip reuse {:.2}% should collapse on unaligned insertion",
            cont_shift_plan.saved_percent()
        );
    }
}
