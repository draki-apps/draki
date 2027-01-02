//! Software RGBA pointer overlay compositor, PNG codec helpers, and FFmpeg MP4/GIF video export.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;

use crate::export::ExportCancelToken;
use crate::recorder::{
    DrakiTraceBundle, LivePointerTrailState, PointerButton, RIPPLE_LIFETIME_MS, TRAIL_LIFETIME_MS,
    build_overlay_at_time,
};
use crate::sync::lock_or_recover;

const MAX_EXPORT_VIDEO_FRAMES: usize = 3_600;
const MAX_EXPORT_VIDEO_DIM: u32 = 4_096;
const MAX_DECODED_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_FFMPEG_STDERR_BYTES: usize = 64 * 1024;
const TRAIL_COLOR: (u8, u8, u8) = (0x38, 0xbd, 0xf8); // #38bdf8 cyan
const LEFT_RIPPLE_COLOR: (u8, u8, u8) = (0x38, 0xbd, 0xf8); // #38bdf8 cyan
const RIGHT_RIPPLE_COLOR: (u8, u8, u8) = (0xf5, 0x9e, 0x0b); // #f59e0b amber
const MIDDLE_RIPPLE_COLOR: (u8, u8, u8) = (0xa7, 0x8b, 0xfa); // #a78bfa violet
const OTHER_RIPPLE_COLOR: (u8, u8, u8) = (0x34, 0xd3, 0x99); // #34d399 emerald
const CURSOR_OUTLINE_COLOR: (u8, u8, u8) = (0x0f, 0x17, 0x2a);
const CURSOR_FILL_COLOR: (u8, u8, u8) = (0xf8, 0xfa, 0xfc);

struct FfmpegProbeCache {
    value: OnceLock<bool>,
    in_flight: AtomicBool,
}

impl FfmpegProbeCache {
    const fn new() -> Self {
        Self {
            value: OnceLock::new(),
            in_flight: AtomicBool::new(false),
        }
    }

    fn get_or_probe(&self, probe: impl FnOnce() -> bool) -> bool {
        *self.value.get_or_init(probe)
    }

    fn cached(&self) -> Option<bool> {
        self.value.get().copied()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn try_begin_probe(&self) -> bool {
        if self.value.get().is_some() {
            return false;
        }
        self.in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn finish_probe(&self, available: bool) {
        let _ = self.value.set(available);
        self.in_flight.store(false, Ordering::Release);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn abort_probe(&self) {
        self.in_flight.store(false, Ordering::Release);
    }
}

static FFMPEG_PROBE: FfmpegProbeCache = FfmpegProbeCache::new();

/// Output container/codec formats supported by FFmpeg video export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoFormat {
    Mp4,
    Gif,
}

impl VideoFormat {
    pub fn from_str_label(label: &str) -> Option<Self> {
        match label.trim().to_ascii_lowercase().as_str() {
            "mp4" | "h264" => Some(Self::Mp4),
            "gif" => Some(Self::Gif),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }
}

fn checked_rgba_len(width: u32, height: u32) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err("RGBA dimensions must be greater than zero".to_string());
    }
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| format!("RGBA dimensions {width}x{height} overflow buffer size"))
}

/// Encodes an RGBA8888 pixel buffer into PNG bytes.
pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let expected_len = checked_rgba_len(width, height)?;
    if rgba.len() != expected_len {
        return Err(format!(
            "RGBA buffer size mismatch: expected {expected_len} bytes for {width}x{height}, got {}",
            rgba.len()
        ));
    }

    let mut out = Vec::with_capacity(rgba.len() / 4);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|err| format!("failed to write PNG header: {err}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|err| format!("failed to write PNG data: {err}"))?;
    }
    Ok(out)
}

/// Downsamples an RGBA8888 image from `(src_w, src_h)` to `(dst_w, dst_h)`.
///
/// Uses an exact 2x2 box average when `src_w == dst_w * 2 && src_h == dst_h * 2` (Retina 2x),
/// and bilinear interpolation for arbitrary fractional DPI scales (e.g. 1.25x or 1.5x).
pub fn downsample_rgba(
    src_w: u32,
    src_h: u32,
    rgba: &[u8],
    dst_w: u32,
    dst_h: u32,
) -> Result<Vec<u8>, String> {
    let src_len = checked_rgba_len(src_w, src_h)?;
    if rgba.len() < src_len {
        return Err(format!(
            "RGBA buffer too small: expected at least {src_len} bytes for {src_w}x{src_h}, got {}",
            rgba.len()
        ));
    }
    let dst_len = checked_rgba_len(dst_w, dst_h)?;
    if src_w == dst_w && src_h == dst_h {
        return Ok(rgba[..dst_len].to_vec());
    }

    let mut out = vec![0u8; dst_len];
    let src_stride = (src_w as usize) * 4;
    let dst_stride = (dst_w as usize) * 4;

    if src_w == dst_w.saturating_mul(2) && src_h == dst_h.saturating_mul(2) {
        for dy in 0..(dst_h as usize) {
            let row0 = (dy * 2) * src_stride;
            let row1 = row0 + src_stride;
            let dst_row = dy * dst_stride;
            for dx in 0..(dst_w as usize) {
                let s0 = row0 + dx * 8;
                let s1 = row1 + dx * 8;
                let d = dst_row + dx * 4;
                for c in 0..4 {
                    let sum = u32::from(rgba[s0 + c])
                        + u32::from(rgba[s0 + 4 + c])
                        + u32::from(rgba[s1 + c])
                        + u32::from(rgba[s1 + 4 + c]);
                    out[d + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        return Ok(out);
    }

    let scale_x = src_w as f32 / dst_w as f32;
    let scale_y = src_h as f32 / dst_h as f32;
    let max_sx = (src_w - 1) as usize;
    let max_sy = (src_h - 1) as usize;

    for dy in 0..(dst_h as usize) {
        let sy_f = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, max_sy as f32);
        let y0 = (sy_f.floor() as usize).min(max_sy);
        let y1 = (y0 + 1).min(max_sy);
        let fy = sy_f - y0 as f32;
        let iy = 1.0 - fy;
        let dst_row = dy * dst_stride;
        for dx in 0..(dst_w as usize) {
            let sx_f = ((dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, max_sx as f32);
            let x0 = (sx_f.floor() as usize).min(max_sx);
            let x1 = (x0 + 1).min(max_sx);
            let fx = sx_f - x0 as f32;
            let ix = 1.0 - fx;

            let i00 = y0 * src_stride + x0 * 4;
            let i10 = y0 * src_stride + x1 * 4;
            let i01 = y1 * src_stride + x0 * 4;
            let i11 = y1 * src_stride + x1 * 4;
            let d = dst_row + dx * 4;

            let w00 = ix * iy;
            let w10 = fx * iy;
            let w01 = ix * fy;
            let w11 = fx * fy;
            for c in 0..4 {
                let v = f32::from(rgba[i00 + c]) * w00
                    + f32::from(rgba[i10 + c]) * w10
                    + f32::from(rgba[i01 + c]) * w01
                    + f32::from(rgba[i11 + c]) * w11;
                out[d + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    Ok(out)
}

fn peek_png_ihdr_dimensions(png_bytes: &[u8]) -> Option<(u32, u32)> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if png_bytes.len() < 24 || &png_bytes[..8] != SIG || &png_bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(png_bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(png_bytes[20..24].try_into().ok()?);
    Some((width, height))
}

fn validate_png_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("PNG dimensions must be greater than zero".to_string());
    }
    if width > MAX_EXPORT_VIDEO_DIM || height > MAX_EXPORT_VIDEO_DIM {
        return Err(format!(
            "PNG dimensions {width}x{height} exceed maximum {MAX_EXPORT_VIDEO_DIM}x{MAX_EXPORT_VIDEO_DIM}"
        ));
    }
    let bytes = (width as u64)
        .saturating_mul(height as u64)
        .saturating_mul(4);
    if bytes > MAX_DECODED_IMAGE_BYTES as u64 {
        return Err(format!(
            "PNG decoded size exceeds {MAX_DECODED_IMAGE_BYTES} bytes"
        ));
    }
    Ok(())
}

/// Decodes PNG bytes (RGB, RGBA, Grayscale, Grayscale+Alpha, or Palette) into normalized RGBA8888.
pub fn decode_png_to_rgba(png_bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if let Some((width, height)) = peek_png_ihdr_dimensions(png_bytes) {
        validate_png_dimensions(width, height)?;
    }
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|err| format!("failed to read PNG header: {err}"))?;
    let header = reader.info();
    validate_png_dimensions(header.width, header.height)?;
    let out_size = reader.output_buffer_size();
    if out_size == 0 || out_size > MAX_DECODED_IMAGE_BYTES {
        return Err(format!(
            "PNG decoded buffer {out_size} bytes exceeds limit {MAX_DECODED_IMAGE_BYTES}"
        ));
    }
    let mut raw = Vec::new();
    raw.try_reserve_exact(out_size)
        .map_err(|err| format!("PNG buffer reservation failed: {err}"))?;
    raw.resize(out_size, 0);
    let info = reader
        .next_frame(&mut raw)
        .map_err(|err| format!("failed to decode PNG frame: {err}"))?;
    let bytes = &raw[..info.buffer_size()];

    let expected_len = checked_rgba_len(info.width, info.height)?;

    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(expected_len);
            for &[r, g, b] in bytes.as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(expected_len);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(expected_len);
            for &[g, a] in bytes.as_chunks::<2>().0 {
                out.extend_from_slice(&[g, g, g, a]);
            }
            out
        }
        other => {
            return Err(format!("unsupported decoded PNG color type: {other:?}"));
        }
    };

    if rgba.len() != expected_len {
        return Err(format!(
            "decoded PNG RGBA size mismatch: expected {expected_len} bytes for {}x{}, got {}",
            info.width,
            info.height,
            rgba.len()
        ));
    }

    Ok((info.width, info.height, rgba))
}

#[cfg(not(target_arch = "wasm32"))]
fn probe_ffmpeg_binary() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_arch = "wasm32")]
fn probe_ffmpeg_binary() -> bool {
    false
}

/// Probes whether `ffmpeg` is executable on `PATH`, caching the result for process lifetime.
pub fn is_ffmpeg_available() -> bool {
    FFMPEG_PROBE.get_or_probe(probe_ffmpeg_binary)
}

/// Returns the cached `ffmpeg` availability without spawning a subprocess.
///
/// Returns `None` if probing has not completed yet.
pub fn cached_ffmpeg_available() -> Option<bool> {
    FFMPEG_PROBE.cached()
}

/// Starts a one-time background probe of `ffmpeg` availability so render threads reading
/// [`cached_ffmpeg_available`] never block on subprocess execution.
pub fn warm_ffmpeg_availability_async() {
    #[cfg(target_arch = "wasm32")]
    {
        FFMPEG_PROBE.finish_probe(false);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if !FFMPEG_PROBE.try_begin_probe() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("draki-ffmpeg-probe".to_string())
            .spawn(|| {
                let available = probe_ffmpeg_binary();
                FFMPEG_PROBE.finish_probe(available);
            });
        if spawned.is_err() {
            FFMPEG_PROBE.abort_probe();
        }
    }
}

/// Draws the fading mouse trail, expanding click ripples, and crisp pointer cursor onto an RGBA buffer.
pub fn composite_pointer_overlay(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    overlay: &LivePointerTrailState,
) {
    let expected = match (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
    {
        Some(len) if len > 0 && rgba.len() >= len => len,
        _ => return,
    };

    let mut canvas = RgbaCanvas {
        rgba: &mut rgba[..expected],
        width,
        height,
    };

    draw_mouse_trail(&mut canvas, overlay);
    draw_click_ripples(&mut canvas, overlay);
    if let Some((x, y)) = overlay.cursor
        && x.is_finite()
        && y.is_finite()
    {
        canvas.draw_cursor(x, y);
    }
}

const FFMPEG_STREAM_CHUNK_BYTES: usize = 64 * 1024;
const FFMPEG_WAIT_POLL_INTERVAL: Duration = Duration::from_millis(5);

struct FfmpegChildGuard {
    slot: Arc<Mutex<Option<Child>>>,
    cancel: Option<ExportCancelToken>,
}

impl FfmpegChildGuard {
    fn new(
        mut child: Child,
        cancel: Option<&ExportCancelToken>,
    ) -> (Self, Option<std::process::ChildStdin>, Option<ChildStderr>) {
        let stdin = child.stdin.take();
        let stderr = child.stderr.take();
        let slot = Arc::new(Mutex::new(Some(child)));
        let attached_cancel = cancel.cloned();
        if let Some(ref token) = attached_cancel {
            token.attach_child_process(Arc::clone(&slot));
        }
        (
            Self {
                slot,
                cancel: attached_cancel,
            },
            stdin,
            stderr,
        )
    }

    fn is_cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(ExportCancelToken::is_cancelled)
    }

    fn wait_cancellable(mut self) -> Result<ExitStatus, WriteFailure> {
        let result = loop {
            if self.is_cancelled() {
                self.kill_and_reap();
                break Err(WriteFailure::Cancelled);
            }
            {
                let mut guard = lock_or_recover(&self.slot);
                match guard.as_mut() {
                    Some(child) => match child.try_wait() {
                        Ok(Some(status)) => {
                            let _ = guard.take();
                            break Ok(status);
                        }
                        Ok(None) => {}
                        Err(err) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = guard.take();
                            break Err(WriteFailure::Wait(format!(
                                "failed waiting on ffmpeg process: {err}"
                            )));
                        }
                    },
                    None => {
                        break Err(WriteFailure::Wait(
                            "ffmpeg child already waited".to_string(),
                        ));
                    }
                }
            }
            std::thread::sleep(FFMPEG_WAIT_POLL_INTERVAL);
        };
        if let Some(ref token) = self.cancel.take() {
            token.detach_child_process();
        }
        result
    }

    fn kill_and_reap(&mut self) {
        if let Some(ref token) = self.cancel.take() {
            token.detach_child_process();
        }
        let child = lock_or_recover(&self.slot).take();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for FfmpegChildGuard {
    fn drop(&mut self) {
        self.kill_and_reap();
    }
}

enum WriteFailure {
    Cancelled,
    Decode(String),
    Pipe(String),
    Wait(String),
}

fn drain_bounded_stderr(mut stderr: ChildStderr) -> Vec<u8> {
    let mut captured = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stderr.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if captured.len() < MAX_FFMPEG_STDERR_BYTES {
                    let keep = (MAX_FFMPEG_STDERR_BYTES - captured.len()).min(n);
                    captured.extend_from_slice(&chunk[..keep]);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    captured
}

struct StagingFileGuard {
    path: PathBuf,
    armed: bool,
}

impl StagingFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagingFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Resamples `trace` onto a fixed-FPS timeline and pipes raw RGBA frames into `ffmpeg` to produce MP4 or GIF.
pub fn export_video_with_ffmpeg(
    trace: &DrakiTraceBundle,
    output_path: &Path,
    format: VideoFormat,
    draw_cursor: bool,
) -> Result<PathBuf, String> {
    export_video_with_ffmpeg_cancellable(trace, output_path, format, draw_cursor, None)
}

/// Cancellable variant of [`export_video_with_ffmpeg`] integrated with [`ExportCancelToken`].
///
/// Cancelling `cancel` immediately delivers a non-blocking `kill()` signal to the `ffmpeg` child
/// (unblocking any saturated stdin/stderr pipes), reaps the process on the export worker thread,
/// and deletes the private staging file before returning `Err`.
pub fn export_video_with_ffmpeg_cancellable(
    trace: &DrakiTraceBundle,
    output_path: &Path,
    format: VideoFormat,
    draw_cursor: bool,
    cancel: Option<&ExportCancelToken>,
) -> Result<PathBuf, String> {
    if cancel.is_some_and(ExportCancelToken::is_cancelled) {
        return Err("video export cancelled".to_string());
    }
    crate::security::validate_output_path_syntax_and_target(output_path)?;
    if !is_ffmpeg_available() {
        return Err("ffmpeg executable not found on PATH".to_string());
    }
    if trace.frames.is_empty() {
        return Err("cannot export video: trace contains no recorded frames".to_string());
    }

    let first_decoded = decode_recorded_frame(&trace.frames[0])?;
    let base_w = if trace.viewport.0 > 0 {
        trace.viewport.0
    } else {
        first_decoded.0
    };
    let base_h = if trace.viewport.1 > 0 {
        trace.viewport.1
    } else {
        first_decoded.1
    };
    if base_w == 0 || base_h == 0 {
        return Err("cannot export video: invalid zero frame dimensions".to_string());
    }

    // Pad odd dimensions by 1px so H.264 yuv420p encoding never fails.
    let out_w = if base_w % 2 == 1 {
        base_w
            .checked_add(1)
            .ok_or_else(|| "cannot export video: frame width overflow".to_string())?
    } else {
        base_w
    };
    let out_h = if base_h % 2 == 1 {
        base_h
            .checked_add(1)
            .ok_or_else(|| "cannot export video: frame height overflow".to_string())?
    } else {
        base_h
    };
    if out_w > MAX_EXPORT_VIDEO_DIM || out_h > MAX_EXPORT_VIDEO_DIM {
        return Err(format!(
            "cannot export video: dimensions {out_w}x{out_h} exceed maximum {MAX_EXPORT_VIDEO_DIM}x{MAX_EXPORT_VIDEO_DIM}"
        ));
    }
    let _ = checked_rgba_len(out_w, out_h)?;

    let mut cached_rgba = fit_rgba_to_canvas(
        &first_decoded.2,
        first_decoded.0,
        first_decoded.1,
        out_w,
        out_h,
    )?;

    let fps = trace.fps.clamp(1, 60);
    let max_frame_t = trace.frames.last().map_or(0, |f| f.t_ms);
    let max_event_t = trace.events.last().map_or(0, |e| e.t_ms);
    let total_ms = trace.duration_ms.max(max_frame_t).max(max_event_t);
    let raw_ticks = (((total_ms as f64 * fps as f64) / 1000.0).ceil() as usize).saturating_add(1);
    let total_ticks = raw_ticks.clamp(1, MAX_EXPORT_VIDEO_FRAMES);

    let abs_output = crate::security::prepare_canonical_output_path(output_path)?;
    let staging_parent = abs_output
        .parent()
        .ok_or_else(|| "resolved export path missing parent directory".to_string())?;
    let mut staging_guard = StagingFileGuard::new(
        crate::security::create_private_staging_file(staging_parent)
            .map_err(|err| format!("failed to create private staging file: {err}"))?,
    );

    if cancel.is_some_and(ExportCancelToken::is_cancelled) {
        return Err("video export cancelled".to_string());
    }

    let mut cmd = build_ffmpeg_command(out_w, out_h, fps, staging_guard.path(), format);
    let child = cmd
        .spawn()
        .map_err(|err| format!("failed to spawn ffmpeg: {err}"))?;
    let (mut guard, stdin_opt, stderr_opt) = FfmpegChildGuard::new(child, cancel);
    let stdin = stdin_opt.ok_or_else(|| "failed to open ffmpeg stdin pipe".to_string())?;
    let stderr = stderr_opt.ok_or_else(|| "failed to open ffmpeg stderr pipe".to_string())?;

    let mut cached_idx: usize = 0;
    let mut frame_buf = Vec::with_capacity(cached_rgba.len());
    let mut frame_cursor: usize = 0;

    let encode_result: Result<(), String> = std::thread::scope(|scope| {
        // Drain stderr concurrently so ffmpeg never deadlocks waiting on a full OS stderr pipe.
        let stderr_handle = scope.spawn(move || drain_bounded_stderr(stderr));

        let write_result: Result<(), WriteFailure> = {
            let mut stdin = stdin;
            (|| {
                for tick in 0..total_ticks {
                    if guard.is_cancelled() {
                        return Err(WriteFailure::Cancelled);
                    }
                    let t_ms = ((tick as u64) * 1000) / (fps as u64);
                    while frame_cursor + 1 < trace.frames.len()
                        && trace.frames[frame_cursor + 1].t_ms <= t_ms
                    {
                        frame_cursor += 1;
                    }

                    if frame_cursor != cached_idx {
                        let (fw, fh, rgba) = decode_recorded_frame(&trace.frames[frame_cursor])
                            .map_err(WriteFailure::Decode)?;
                        cached_rgba = fit_rgba_to_canvas(&rgba, fw, fh, out_w, out_h)
                            .map_err(WriteFailure::Decode)?;
                        cached_idx = frame_cursor;
                    }

                    let slice_to_write: &[u8] = if draw_cursor {
                        frame_buf.clear();
                        frame_buf.extend_from_slice(&cached_rgba);
                        let overlay = build_overlay_at_time(&trace.events, t_ms);
                        composite_pointer_overlay(&mut frame_buf, out_w, out_h, &overlay);
                        &frame_buf
                    } else {
                        &cached_rgba
                    };

                    for chunk in slice_to_write.chunks(FFMPEG_STREAM_CHUNK_BYTES) {
                        if guard.is_cancelled() {
                            return Err(WriteFailure::Cancelled);
                        }
                        if let Err(err) = stdin.write_all(chunk) {
                            if guard.is_cancelled() {
                                return Err(WriteFailure::Cancelled);
                            }
                            return Err(WriteFailure::Pipe(format!(
                                "failed writing frame {tick} to ffmpeg: {err}"
                            )));
                        }
                    }
                }
                stdin.flush().map_err(|err| {
                    if guard.is_cancelled() {
                        WriteFailure::Cancelled
                    } else {
                        WriteFailure::Pipe(format!("failed flushing ffmpeg stdin: {err}"))
                    }
                })
            })()
        };

        match write_result {
            Err(WriteFailure::Cancelled) => {
                guard.kill_and_reap();
                let _ = stderr_handle.join();
                return Err("video export cancelled".to_string());
            }
            Err(WriteFailure::Decode(decode_err)) => {
                guard.kill_and_reap();
                let _ = stderr_handle.join();
                return Err(decode_err);
            }
            Err(WriteFailure::Wait(wait_err)) => {
                guard.kill_and_reap();
                let _ = stderr_handle.join();
                return Err(wait_err);
            }
            Ok(()) | Err(WriteFailure::Pipe(_)) => {}
        }

        let status = match guard.wait_cancellable() {
            Ok(status) => status,
            Err(WriteFailure::Cancelled) => {
                let _ = stderr_handle.join();
                return Err("video export cancelled".to_string());
            }
            Err(WriteFailure::Wait(err) | WriteFailure::Decode(err) | WriteFailure::Pipe(err)) => {
                let _ = stderr_handle.join();
                return Err(err);
            }
        };
        let stderr_bytes = stderr_handle.join().unwrap_or_default();

        if cancel.is_some_and(ExportCancelToken::is_cancelled) {
            return Err("video export cancelled".to_string());
        }

        if !status.success() {
            let stderr_text = String::from_utf8_lossy(&stderr_bytes);
            return Err(format!(
                "ffmpeg exited with {status}: {}",
                stderr_text.trim()
            ));
        }

        if let Err(WriteFailure::Pipe(pipe_err)) = write_result {
            return Err(pipe_err);
        }

        Ok(())
    });

    // All ffmpeg pipes and child handles are closed before finalizing or cleaning staging.
    encode_result?;
    if cancel.is_some_and(ExportCancelToken::is_cancelled) {
        return Err("video export cancelled".to_string());
    }
    crate::security::reject_existing_symlink_or_dir(&abs_output)?;
    std::fs::rename(staging_guard.path(), &abs_output)
        .map_err(|err| format!("failed to finalize exported video: {err}"))?;
    staging_guard.disarm();
    Ok(abs_output)
}

fn build_ffmpeg_command(
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
    format: VideoFormat,
) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{width}x{height}"),
        "-r",
        &fps.to_string(),
        "-i",
        "-",
    ]);

    match format {
        VideoFormat::Mp4 => {
            cmd.args([
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ]);
        }
        VideoFormat::Gif => {
            cmd.args([
                "-vf",
                "split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer",
                "-f",
                "gif",
            ]);
        }
    }

    cmd.arg(crate::security::strip_windows_verbatim_prefix(output_path))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd
}

fn decode_recorded_frame(
    frame: &crate::recorder::RecordedFrame,
) -> Result<(u32, u32, Vec<u8>), String> {
    let png_bytes = BASE64_STANDARD
        .decode(frame.png_base64.trim())
        .map_err(|err| format!("invalid base64 in frame #{}: {err}", frame.seq))?;
    decode_png_to_rgba(&png_bytes)
}

fn fit_rgba_to_canvas(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Result<Vec<u8>, String> {
    let src_len = checked_rgba_len(src_w, src_h)?;
    if src.len() < src_len {
        return Err(format!(
            "source RGBA buffer too small: expected at least {src_len} bytes for {src_w}x{src_h}, got {}",
            src.len()
        ));
    }
    let dst_len = checked_rgba_len(dst_w, dst_h)?;
    if src_w == dst_w && src_h == dst_h {
        return Ok(src[..dst_len].to_vec());
    }
    let mut out = vec![0u8; dst_len];
    for px in out.as_chunks_mut::<4>().0 {
        *px = [13, 16, 22, 255];
    }
    let copy_w = src_w.min(dst_w) as usize;
    let copy_h = src_h.min(dst_h) as usize;
    let src_stride = (src_w as usize) * 4;
    let dst_stride = (dst_w as usize) * 4;
    let row_bytes = copy_w * 4;
    for y in 0..copy_h {
        let s0 = y * src_stride;
        let d0 = y * dst_stride;
        out[d0..d0 + row_bytes].copy_from_slice(&src[s0..s0 + row_bytes]);
    }
    Ok(out)
}

fn draw_mouse_trail(canvas: &mut RgbaCanvas<'_>, overlay: &LivePointerTrailState) {
    if overlay.trail.len() < 2 {
        return;
    }
    for pair in overlay.trail.windows(2) {
        let p0 = pair[0];
        let p1 = pair[1];
        if !p0.x.is_finite() || !p0.y.is_finite() || !p1.x.is_finite() || !p1.y.is_finite() {
            continue;
        }
        let avg_age = (p0.age_ms.saturating_add(p1.age_ms)) / 2;
        if avg_age > TRAIL_LIFETIME_MS {
            continue;
        }
        let life = 1.0 - (avg_age as f32 / TRAIL_LIFETIME_MS as f32).clamp(0.0, 1.0);
        let alpha = life * life * 0.85;
        let radius = 1.5 * (0.45 + 0.55 * life);
        canvas.draw_aa_segment((p0.x, p0.y), (p1.x, p1.y), radius, TRAIL_COLOR, alpha);
    }
}

fn draw_click_ripples(canvas: &mut RgbaCanvas<'_>, overlay: &LivePointerTrailState) {
    for ripple in &overlay.ripples {
        if !ripple.x.is_finite() || !ripple.y.is_finite() || ripple.age_ms > RIPPLE_LIFETIME_MS {
            continue;
        }
        let progress = (ripple.age_ms as f32 / RIPPLE_LIFETIME_MS as f32).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        let color = match ripple.button {
            PointerButton::Left => LEFT_RIPPLE_COLOR,
            PointerButton::Right => RIGHT_RIPPLE_COLOR,
            PointerButton::Middle => MIDDLE_RIPPLE_COLOR,
            PointerButton::Other => OTHER_RIPPLE_COLOR,
        };

        let outer_radius = 6.0 + 26.0 * eased;
        let outer_stroke = 2.6 * (1.0 - 0.35 * progress);
        let outer_alpha = 0.9 * (1.0 - progress);
        canvas.draw_ring(
            ripple.x,
            ripple.y,
            outer_radius,
            outer_stroke,
            color,
            outer_alpha,
        );

        let inner_radius = 4.5 * (1.0 - 0.55 * progress);
        let inner_alpha = 0.95 * (1.0 - progress);
        canvas.draw_filled_circle(ripple.x, ripple.y, inner_radius, color, inner_alpha);
    }
}

struct RgbaCanvas<'a> {
    rgba: &'a mut [u8],
    width: u32,
    height: u32,
}

impl RgbaCanvas<'_> {
    fn blend_pixel(&mut self, x: i32, y: i32, color: (u8, u8, u8), alpha: f32) {
        if x < 0 || y < 0 || (x as u32) >= self.width || (y as u32) >= self.height {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.001 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let inv = 1.0 - a;
        let dst_r = self.rgba[idx] as f32;
        let dst_g = self.rgba[idx + 1] as f32;
        let dst_b = self.rgba[idx + 2] as f32;
        let dst_a = self.rgba[idx + 3] as f32 / 255.0;

        self.rgba[idx] = (color.0 as f32 * a + dst_r * inv).round().clamp(0.0, 255.0) as u8;
        self.rgba[idx + 1] = (color.1 as f32 * a + dst_g * inv).round().clamp(0.0, 255.0) as u8;
        self.rgba[idx + 2] = (color.2 as f32 * a + dst_b * inv).round().clamp(0.0, 255.0) as u8;
        self.rgba[idx + 3] = ((a + dst_a * inv) * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    fn bounds(&self, min_x: f32, max_x: f32, min_y: f32, max_y: f32) -> (i32, i32, i32, i32) {
        let max_col = i32::try_from(self.width).unwrap_or(i32::MAX) - 1;
        let max_row = i32::try_from(self.height).unwrap_or(i32::MAX) - 1;
        let x0 = (min_x.floor() as i32).max(0);
        let x1 = (max_x.ceil() as i32).min(max_col);
        let y0 = (min_y.floor() as i32).max(0);
        let y1 = (max_y.ceil() as i32).min(max_row);
        (x0, x1, y0, y1)
    }

    fn draw_aa_segment(
        &mut self,
        p0: (f32, f32),
        p1: (f32, f32),
        radius: f32,
        color: (u8, u8, u8),
        alpha: f32,
    ) {
        if alpha <= 0.001 || radius <= 0.0 {
            return;
        }
        let (x0, y0) = p0;
        let (x1, y1) = p1;
        let pad = radius + 1.0;
        let (bx0, bx1, by0, by1) = self.bounds(
            x0.min(x1) - pad,
            x0.max(x1) + pad,
            y0.min(y1) - pad,
            y0.max(y1) + pad,
        );
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = dx * dx + dy * dy;

        for py in by0..=by1 {
            let cy = py as f32 + 0.5;
            for px in bx0..=bx1 {
                let cx = px as f32 + 0.5;
                let t = if len_sq > 1e-6 {
                    (((cx - x0) * dx + (cy - y0) * dy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let proj_x = x0 + t * dx;
                let proj_y = y0 + t * dy;
                let dist = ((cx - proj_x).powi(2) + (cy - proj_y).powi(2)).sqrt();
                let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(px, py, color, alpha * cov);
                }
            }
        }
    }

    fn draw_filled_circle(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        color: (u8, u8, u8),
        alpha: f32,
    ) {
        if alpha <= 0.001 || radius <= 0.0 {
            return;
        }
        let pad = radius + 1.0;
        let (bx0, bx1, by0, by1) = self.bounds(cx - pad, cx + pad, cy - pad, cy + pad);
        for py in by0..=by1 {
            let y = py as f32 + 0.5;
            for px in bx0..=bx1 {
                let x = px as f32 + 0.5;
                let dist = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
                let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(px, py, color, alpha * cov);
                }
            }
        }
    }

    fn draw_ring(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke: f32,
        color: (u8, u8, u8),
        alpha: f32,
    ) {
        if alpha <= 0.001 || stroke <= 0.0 {
            return;
        }
        let half = stroke * 0.5;
        let pad = radius + half + 1.0;
        let (bx0, bx1, by0, by1) = self.bounds(cx - pad, cx + pad, cy - pad, cy + pad);
        for py in by0..=by1 {
            let y = py as f32 + 0.5;
            for px in bx0..=bx1 {
                let x = px as f32 + 0.5;
                let dist = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
                let ring_dist = (dist - radius).abs();
                let cov = (half + 0.5 - ring_dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(px, py, color, alpha * cov);
                }
            }
        }
    }

    fn draw_cursor(&mut self, x: f32, y: f32) {
        // Subtle halo around hotspot for instant visual tracking.
        self.draw_ring(x, y, 10.5, 1.6, TRAIL_COLOR, 0.55);

        // Crisp pointer triangle with dark outline and bright fill anchored at (x, y).
        let tip = (x, y);
        let left_tail = (x + 1.0, y + 15.0);
        let right_wing = (x + 11.5, y + 10.5);
        self.draw_triangle_with_outline(tip, left_tail, right_wing);
    }

    fn draw_triangle_with_outline(&mut self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) {
        let min_x = p0.0.min(p1.0).min(p2.0) - 3.0;
        let max_x = p0.0.max(p1.0).max(p2.0) + 3.0;
        let min_y = p0.1.min(p1.1).min(p2.1) - 3.0;
        let max_y = p0.1.max(p1.1).max(p2.1) + 3.0;
        let (bx0, bx1, by0, by1) = self.bounds(min_x, max_x, min_y, max_y);

        for py in by0..=by1 {
            let cy = py as f32 + 0.5;
            for px in bx0..=bx1 {
                let cx = px as f32 + 0.5;
                let inside = point_in_triangle((cx, cy), p0, p1, p2);
                let edge_dist = dist_to_segment((cx, cy), p0, p1)
                    .min(dist_to_segment((cx, cy), p1, p2))
                    .min(dist_to_segment((cx, cy), p2, p0));
                let signed_dist = if inside { -edge_dist } else { edge_dist };

                // Dark outline extends ~1.6px outside the triangle edge.
                let outline_cov = (1.6 - signed_dist).clamp(0.0, 1.0);
                if outline_cov > 0.0 {
                    self.blend_pixel(px, py, CURSOR_OUTLINE_COLOR, 0.92 * outline_cov);
                }
                // Crisp light interior fill.
                let fill_cov = (0.35 - signed_dist).clamp(0.0, 1.0);
                if fill_cov > 0.0 {
                    self.blend_pixel(px, py, CURSOR_FILL_COLOR, 0.98 * fill_cov);
                }
            }
        }
    }
}

fn point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let cross = |u: (f32, f32), v: (f32, f32), w: (f32, f32)| -> f32 {
        (u.0 - w.0) * (v.1 - w.1) - (v.0 - w.0) * (u.1 - w.1)
    };
    let d1 = cross(p, a, b);
    let d2 = cross(p, b, c);
    let d3 = cross(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 1e-6 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let proj_x = a.0 + t * dx;
    let proj_y = a.1 + t * dy;
    ((p.0 - proj_x).powi(2) + (p.1 - proj_y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::{
        ClickRipple, RecordedFrame, RecordedInputEvent, RecordedInputKind, TRACE_BUNDLE_VERSION,
        TrailPoint,
    };
    use crate::test_support::TempDirGuard;

    fn make_solid_rgba(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let mut buf = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for _ in 0..(width * height) {
            buf.extend_from_slice(&color);
        }
        buf
    }

    fn encode_png_with_color_type(
        width: u32,
        height: u32,
        color_type: png::ColorType,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, width, height);
            enc.set_color(color_type);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().expect("png header");
            writer.write_image_data(data).expect("png data");
        }
        out
    }

    #[test]
    fn png_encode_and_decode_roundtrip_normalizes_color_types_and_validates_inputs() {
        let mut rgba = make_solid_rgba(16, 12, [18, 24, 38, 255]);
        let idx = (3 * 16 + 5) * 4;
        rgba[idx..idx + 4].copy_from_slice(&[56, 189, 248, 200]);

        let encoded = encode_rgba_to_png(16, 12, &rgba).expect("encode png");
        assert!(encoded.starts_with(&[0x89, b'P', b'N', b'G']));

        let (w, h, decoded) = decode_png_to_rgba(&encoded).expect("decode png");
        assert_eq!((w, h), (16, 12));
        assert_eq!(decoded, rgba);

        // RGB, Grayscale, and GrayscaleAlpha normalize cleanly to RGBA8888.
        let rgb_png =
            encode_png_with_color_type(2, 1, png::ColorType::Rgb, &[10, 20, 30, 40, 50, 60]);
        assert_eq!(
            decode_png_to_rgba(&rgb_png).expect("decode rgb"),
            (2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255])
        );

        let gray_png = encode_png_with_color_type(2, 1, png::ColorType::Grayscale, &[77, 199]);
        assert_eq!(
            decode_png_to_rgba(&gray_png).expect("decode gray"),
            (2, 1, vec![77, 77, 77, 255, 199, 199, 199, 255])
        );

        let ga_png = encode_png_with_color_type(1, 1, png::ColorType::GrayscaleAlpha, &[88, 128]);
        assert_eq!(
            decode_png_to_rgba(&ga_png).expect("decode gray-alpha"),
            (1, 1, vec![88, 88, 88, 128])
        );

        // Specific error causes for invalid inputs.
        let zero_w = encode_rgba_to_png(0, 10, &[]).expect_err("zero width");
        assert!(zero_w.contains("greater than zero"), "unexpected: {zero_w}");
        let zero_h = encode_rgba_to_png(10, 0, &[]).expect_err("zero height");
        assert!(zero_h.contains("greater than zero"), "unexpected: {zero_h}");
        let mismatch = encode_rgba_to_png(4, 4, &[0u8; 12]).expect_err("size mismatch");
        assert!(
            mismatch.contains("buffer size mismatch"),
            "unexpected: {mismatch}"
        );
        let corrupt = decode_png_to_rgba(b"not-a-png").expect_err("corrupt png");
        assert!(
            corrupt.contains("failed to read PNG header"),
            "unexpected: {corrupt}"
        );

        // VideoFormat label parsing & extension.
        assert_eq!(VideoFormat::from_str_label("MP4"), Some(VideoFormat::Mp4));
        assert_eq!(VideoFormat::from_str_label("h264"), Some(VideoFormat::Mp4));
        assert_eq!(VideoFormat::from_str_label("gif"), Some(VideoFormat::Gif));
        assert_eq!(VideoFormat::from_str_label("avi"), None);
        assert_eq!(VideoFormat::Mp4.extension(), "mp4");
        assert_eq!(VideoFormat::Gif.extension(), "gif");
    }

    #[test]
    fn composite_pointer_overlay_draws_trail_ripple_and_cursor_safely_on_edges_and_odd_sizes() {
        let bg = [15u8, 20, 30, 255];
        let mut rgba = make_solid_rgba(63, 47, bg); // Odd dimensions.
        let overlay = LivePointerTrailState {
            overlay_enabled: true,
            recording: true,
            cursor: Some((30.0, 22.0)),
            trail: vec![
                TrailPoint {
                    x: 8.0,
                    y: 10.0,
                    age_ms: 200,
                },
                TrailPoint {
                    x: 20.0,
                    y: 16.0,
                    age_ms: 80,
                },
                TrailPoint {
                    x: 30.0,
                    y: 22.0,
                    age_ms: 10,
                },
            ],
            ripples: vec![
                // Isolated Right-click amber ripple away from the trail so it cannot be masked.
                ClickRipple {
                    x: 48.0,
                    y: 12.0,
                    button: PointerButton::Right,
                    click_index: 1,
                    age_ms: 80,
                },
                // Edge-clipped ripple should never panic out-of-bounds.
                ClickRipple {
                    x: 62.0,
                    y: 46.0,
                    button: PointerButton::Middle,
                    click_index: 2,
                    age_ms: 50,
                },
            ],
            recent_keys: Vec::new(),
        };

        composite_pointer_overlay(&mut rgba, 63, 47, &overlay);

        let pixel_at = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * 63 + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };

        // Cursor interior near (32, 26) should render bright opaque fill.
        let cursor_px = pixel_at(32, 26);
        assert!(
            cursor_px[0] > 200 && cursor_px[1] > 200 && cursor_px[2] > 200 && cursor_px[3] == 255,
            "expected bright cursor interior fill, got {cursor_px:?}"
        );

        // Trail midpoint near (14, 13) should be tinted by cyan trail (B boosted over R).
        let trail_px = pixel_at(14, 13);
        assert!(
            trail_px[2] > bg[2] && trail_px[2] > trail_px[0] && trail_px[3] == 255,
            "expected cyan trail pixel at (14, 13), got {trail_px:?}"
        );

        // Isolated Right-click amber ripple at (48, 12) should boost R above B.
        let ripple_px = pixel_at(48, 12);
        assert!(
            ripple_px[0] > bg[0] && ripple_px[0] > ripple_px[2] && ripple_px[3] == 255,
            "expected amber right-click ripple at (48, 12), got {ripple_px:?}"
        );

        // Far corner (0, 46) remains untouched.
        assert_eq!(pixel_at(0, 46), bg);

        // Edge-clipped diagonal trail on a tiny 3x3 canvas must blend onto center (1, 1) safely.
        let mut tiny = make_solid_rgba(3, 3, bg);
        let edge_overlay = LivePointerTrailState {
            overlay_enabled: true,
            recording: false,
            cursor: Some((-5.0, 10.0)),
            trail: vec![
                TrailPoint {
                    x: -10.0,
                    y: -10.0,
                    age_ms: 20,
                },
                TrailPoint {
                    x: 10.0,
                    y: 10.0,
                    age_ms: 10,
                },
            ],
            ripples: vec![],
            recent_keys: vec![],
        };
        composite_pointer_overlay(&mut tiny, 3, 3, &edge_overlay);
        let c = (3 + 1) * 4;
        assert!(
            tiny[c + 2] > bg[2] && tiny[c + 3] == 255,
            "expected clipped trail to tint (1, 1), got {:?}",
            &tiny[c..c + 4]
        );
    }

    #[test]
    fn composite_pointer_overlay_ignores_zero_undersized_and_nan_inputs() {
        let bg = [20u8, 25, 35, 255];
        let mut short = vec![0xAAu8; 4];
        let nan_overlay = LivePointerTrailState {
            overlay_enabled: true,
            recording: false,
            cursor: Some((f32::NAN, 10.0)),
            trail: vec![
                TrailPoint {
                    x: f32::NAN,
                    y: 5.0,
                    age_ms: 10,
                },
                TrailPoint {
                    x: 10.0,
                    y: f32::INFINITY,
                    age_ms: 5,
                },
            ],
            ripples: vec![ClickRipple {
                x: f32::NAN,
                y: f32::NAN,
                button: PointerButton::Left,
                click_index: 1,
                age_ms: 20,
            }],
            recent_keys: vec![],
        };

        // Zero-size and undersized buffers must return cleanly without mutation or panic.
        composite_pointer_overlay(&mut short, 0, 4, &nan_overlay);
        composite_pointer_overlay(&mut short, 4, 0, &nan_overlay);
        composite_pointer_overlay(&mut short, 4, 4, &nan_overlay);
        assert_eq!(short, vec![0xAAu8; 4]);

        // Valid buffer with NaN/Inf coordinates must remain completely untouched.
        let mut buf = make_solid_rgba(8, 8, bg);
        let original = buf.clone();
        composite_pointer_overlay(&mut buf, 8, 8, &nan_overlay);
        assert_eq!(buf, original);

        // fit_rgba_to_canvas rejects undersized source buffers.
        let fit_err = fit_rgba_to_canvas(&[0u8; 4], 4, 4, 4, 4).expect_err("undersized src");
        assert!(fit_err.contains("too small"), "unexpected error: {fit_err}");
    }

    #[test]
    fn ffmpeg_exports_valid_mp4_and_gif_from_synthetic_trace() {
        let dir = TempDirGuard::new("ffmpeg-export");

        // Empty frame bundle must always fail cleanly with the expected cause.
        let empty_trace = DrakiTraceBundle {
            version: TRACE_BUNDLE_VERSION,
            engine: "iced".into(),
            app_title: "Empty".into(),
            fps: 10,
            duration_ms: 0,
            viewport: (0, 0),
            events: Vec::new(),
            actions: Vec::new(),
            frames: Vec::new(),
        };
        let empty_err = export_video_with_ffmpeg(
            &empty_trace,
            &dir.path().join("empty.mp4"),
            VideoFormat::Mp4,
            true,
        )
        .expect_err("empty trace must fail");
        if is_ffmpeg_available() {
            assert!(
                empty_err.contains("no recorded frames"),
                "expected no recorded frames error, got: {empty_err}"
            );
        } else {
            assert!(
                empty_err.contains("ffmpeg"),
                "expected missing ffmpeg error, got: {empty_err}"
            );
            return;
        }

        // Use odd dimensions (65x49) to exercise even-padding for H.264 yuv420p.
        let width = 65u32;
        let height = 49u32;
        let colors = [
            [18u8, 24, 38, 255],
            [24, 34, 54, 255],
            [30, 42, 68, 255],
            [16, 28, 44, 255],
        ];
        let mut frames = Vec::new();
        for (i, color) in colors.iter().enumerate() {
            let rgba = make_solid_rgba(width, height, *color);
            let png = encode_rgba_to_png(width, height, &rgba).expect("encode synthetic frame");
            frames.push(RecordedFrame {
                seq: (i + 1) as u64,
                t_ms: (i as u64) * 150,
                width,
                height,
                route: "/".into(),
                png_base64: BASE64_STANDARD.encode(png),
            });
        }

        let trace = DrakiTraceBundle {
            version: TRACE_BUNDLE_VERSION,
            engine: "iced".into(),
            app_title: "FFmpeg Test".into(),
            fps: 10,
            duration_ms: 500,
            viewport: (width, height),
            events: vec![
                RecordedInputEvent {
                    t_ms: 50,
                    event: RecordedInputKind::PointerMove { x: 12.0, y: 12.0 },
                    route: "/".into(),
                    target_node: None,
                },
                RecordedInputEvent {
                    t_ms: 150,
                    event: RecordedInputKind::PointerMove { x: 32.0, y: 24.0 },
                    route: "/".into(),
                    target_node: None,
                },
                RecordedInputEvent {
                    t_ms: 200,
                    event: RecordedInputKind::PointerDown {
                        x: 32.0,
                        y: 24.0,
                        button: PointerButton::Left,
                        click_index: 1,
                    },
                    route: "/".into(),
                    target_node: Some("btn-ok".into()),
                },
            ],
            actions: Vec::new(),
            frames,
        };

        let mp4_path = dir.path().join("out.mp4");
        let saved_mp4 = export_video_with_ffmpeg(&trace, &mp4_path, VideoFormat::Mp4, true)
            .expect("export mp4");
        let mp4_bytes = std::fs::read(&saved_mp4).expect("read mp4");
        assert!(
            mp4_bytes.len() > 128,
            "mp4 unexpectedly tiny: {}",
            mp4_bytes.len()
        );
        assert!(
            mp4_bytes.windows(4).take(16).any(|w| w == b"ftyp"),
            "expected MP4 ftyp box header"
        );
        assert!(
            mp4_bytes.windows(4).any(|w| w == b"moov"),
            "expected finalized MP4 moov atom"
        );

        let gif_path = dir.path().join("out.gif");
        let saved_gif = export_video_with_ffmpeg(&trace, &gif_path, VideoFormat::Gif, true)
            .expect("export gif");
        let gif_bytes = std::fs::read(&saved_gif).expect("read gif");
        assert!(
            gif_bytes.len() > 64,
            "gif unexpectedly tiny: {}",
            gif_bytes.len()
        );
        assert!(gif_bytes.starts_with(b"GIF89a"), "expected GIF89a header");
        assert_eq!(gif_bytes.last(), Some(&0x3B), "expected GIF trailer byte");

        // Oversized viewport dimensions exceed MAX_EXPORT_VIDEO_DIM cleanly before spawn.
        let mut huge_trace = trace.clone();
        huge_trace.viewport = (MAX_EXPORT_VIDEO_DIM + 2, 16);
        let huge_err = export_video_with_ffmpeg(
            &huge_trace,
            &dir.path().join("huge.mp4"),
            VideoFormat::Mp4,
            false,
        )
        .expect_err("oversized viewport must fail");
        assert!(
            huge_err.contains("exceed maximum"),
            "unexpected: {huge_err}"
        );

        // Mid-stream decode error must kill/reap ffmpeg, clean staging, and preserve pre-existing files.
        let mut corrupt_trace = trace;
        corrupt_trace.frames[1].png_base64 = "!!!not-base64!!!".into();
        let corrupt_out = dir.path().join("corrupt.mp4");
        let decode_err =
            export_video_with_ffmpeg(&corrupt_trace, &corrupt_out, VideoFormat::Mp4, false)
                .expect_err("corrupt second frame must fail");
        assert!(
            decode_err.contains("invalid base64 in frame #2"),
            "expected mid-stream decode error, got: {decode_err}"
        );
        assert!(
            !corrupt_out.exists(),
            "output file must not be created on mid-stream decode failure"
        );

        let preserved_out = dir.path().join("existing-valid.mp4");
        std::fs::write(&preserved_out, b"existing-valid-video").expect("seed existing file");
        let preserve_err =
            export_video_with_ffmpeg(&corrupt_trace, &preserved_out, VideoFormat::Mp4, false)
                .expect_err("corrupt export over existing file must fail");
        assert!(preserve_err.contains("invalid base64 in frame #2"));
        assert_eq!(
            std::fs::read(&preserved_out).expect("read preserved"),
            b"existing-valid-video",
            "failed export must leave pre-existing target file untouched"
        );

        let leftover_staging: Vec<String> = std::fs::read_dir(dir.path())
            .expect("read export dir")
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.starts_with(".draki-export-tmp-"))
            .collect();
        assert!(
            leftover_staging.is_empty(),
            "leftover staging files after ffmpeg errors: {leftover_staging:?}"
        );
    }

    #[test]
    fn build_ffmpeg_command_pins_explicit_muxer_formats() {
        let mp4_cmd = build_ffmpeg_command(
            64,
            48,
            15,
            Path::new("/tmp/frame_%03d.png"),
            VideoFormat::Mp4,
        );
        let mp4_args: Vec<String> = mp4_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            mp4_args.windows(2).any(|w| w == ["-f", "mp4"]),
            "expected explicit -f mp4 muxer in args: {mp4_args:?}"
        );

        let gif_cmd =
            build_ffmpeg_command(64, 48, 15, Path::new("/tmp/stream.m3u8"), VideoFormat::Gif);
        let gif_args: Vec<String> = gif_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            gif_args.windows(2).any(|w| w == ["-f", "gif"]),
            "expected explicit -f gif muxer in args: {gif_args:?}"
        );

        let win_cmd = build_ffmpeg_command(
            64,
            48,
            15,
            Path::new(r"\\?\D:\ci-artifacts\videos\clip.mp4"),
            VideoFormat::Mp4,
        );
        let win_last = win_cmd
            .get_args()
            .last()
            .expect("ffmpeg output arg")
            .to_string_lossy()
            .into_owned();
        assert_eq!(win_last, r"D:\ci-artifacts\videos\clip.mp4");
    }

    #[test]
    fn export_video_rejects_option_injection_control_chars_dirs_and_symlinks() {
        let dir = TempDirGuard::new("ffmpeg-path-guard");
        let empty_trace = DrakiTraceBundle {
            version: TRACE_BUNDLE_VERSION,
            engine: "iced".into(),
            app_title: "Guard".into(),
            fps: 10,
            duration_ms: 0,
            viewport: (0, 0),
            events: Vec::new(),
            actions: Vec::new(),
            frames: Vec::new(),
        };

        let bad_cases: &[(PathBuf, &str)] = &[
            (PathBuf::from("-y.mp4"), "must not start with '-'"),
            (PathBuf::from(" -loglevel.mp4"), "must not start with '-'"),
            (dir.path().join("-flag.mp4"), "must not start with '-'"),
            (
                dir.path().join("-dir").join("out.mp4"),
                "must not start with '-'",
            ),
            (dir.path().join("bad\0name.mp4"), "control characters"),
            (dir.path().join("bad\nname.mp4"), "control characters"),
            (dir.path().to_path_buf(), "not a directory"),
        ];
        for (bad, expected_substr) in bad_cases {
            let err = export_video_with_ffmpeg(&empty_trace, bad, VideoFormat::Mp4, false)
                .expect_err("unsafe output path must be rejected before spawning ffmpeg");
            assert!(
                err.contains(expected_substr),
                "expected {expected_substr:?} for {bad:?}, got: {err}"
            );
        }

        #[cfg(unix)]
        {
            let link = dir.path().join("symlink.mp4");
            std::os::unix::fs::symlink(dir.path().join("target.mp4"), &link)
                .expect("create symlink");
            let err = export_video_with_ffmpeg(&empty_trace, &link, VideoFormat::Mp4, false)
                .expect_err("symlink output must be rejected");
            assert!(
                err.contains("must not be a symlink"),
                "unexpected error: {err}"
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn ffmpeg_probe_cache_deduplicates_async_probes_and_recovers_from_spawn_failure() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::{Arc, mpsc};

        let cache = Arc::new(FfmpegProbeCache::new());
        assert_eq!(cache.cached(), None);

        // Simulated transient spawn failure resets in_flight so a retry can begin.
        assert!(cache.try_begin_probe());
        assert!(
            !cache.try_begin_probe(),
            "concurrent probe while in-flight must deduplicate"
        );
        cache.abort_probe();
        assert_eq!(cache.cached(), None);

        // Retry succeeds and deduplicates a second concurrent warm call.
        let probe_calls = Arc::new(AtomicUsize::new(0));
        let (started_tx, started_rx) = mpsc::sync_channel::<()>(1);
        let (release_tx, release_rx) = mpsc::sync_channel::<()>(1);
        let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);

        assert!(cache.try_begin_probe());
        assert!(
            !cache.try_begin_probe(),
            "second caller must not spawn duplicate probe"
        );

        let worker_cache = Arc::clone(&cache);
        let worker_calls = Arc::clone(&probe_calls);
        let handle = std::thread::spawn(move || {
            worker_calls.fetch_add(1, Ordering::SeqCst);
            started_tx.send(()).expect("signal probe started");
            release_rx.recv().expect("wait for release");
            worker_cache.finish_probe(true);
            done_tx.send(()).expect("signal probe finished");
        });

        started_rx.recv().expect("probe thread entered");
        assert_eq!(
            cache.cached(),
            None,
            "cache stays None until probe finishes"
        );
        assert!(
            !cache.try_begin_probe(),
            "probe still deduplicated while running"
        );

        release_tx.send(()).expect("release probe");
        done_rx.recv().expect("probe completed");
        handle.join().expect("join probe thread");

        assert_eq!(cache.cached(), Some(true));
        assert_eq!(probe_calls.load(Ordering::SeqCst), 1);
        assert!(
            !cache.try_begin_probe(),
            "completed cache must never start another probe"
        );
    }

    #[test]
    fn ffmpeg_probe_cache_finish_probe_short_circuits_get_or_probe_and_is_idempotent() {
        use std::sync::atomic::AtomicUsize;

        // Direct `finish_probe(false)` (used on wasm32 without `try_begin_probe`) populates the
        // cache, stays idempotent on subsequent calls, and short-circuits `get_or_probe`.
        let pre_finished = FfmpegProbeCache::new();
        assert_eq!(pre_finished.cached(), None);
        pre_finished.finish_probe(false);
        assert_eq!(pre_finished.cached(), Some(false));
        pre_finished.finish_probe(true);
        assert_eq!(
            pre_finished.cached(),
            Some(false),
            "first finish_probe value must stick across repeated calls"
        );

        let probe_calls = AtomicUsize::new(0);
        let available = pre_finished.get_or_probe(|| {
            probe_calls.fetch_add(1, Ordering::SeqCst);
            true
        });
        assert!(!available);
        assert_eq!(
            probe_calls.load(Ordering::SeqCst),
            0,
            "get_or_probe must not invoke probe closure once cached"
        );

        // Cold cache invokes the probe closure exactly once across repeated `get_or_probe` calls.
        let cold = FfmpegProbeCache::new();
        let cold_calls = AtomicUsize::new(0);
        let first = cold.get_or_probe(|| {
            cold_calls.fetch_add(1, Ordering::SeqCst);
            true
        });
        let second = cold.get_or_probe(|| {
            cold_calls.fetch_add(1, Ordering::SeqCst);
            false
        });
        assert!(first);
        assert!(second);
        assert_eq!(cold.cached(), Some(true));
        assert_eq!(cold_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn downsample_rgba_handles_identity_retina_2x_fractional_and_invalid_inputs() {
        let solid = make_solid_rgba(4, 3, [20, 40, 60, 255]);
        assert_eq!(
            downsample_rgba(4, 3, &solid, 4, 3).expect("identity"),
            solid
        );

        // 2x2 Retina box filter: populate all 4 quadrants to verify X/Y strides and rounding.
        let mut retina = vec![0u8; 4 * 4 * 4];
        let set_px = |buf: &mut [u8], w: usize, x: usize, y: usize, px: [u8; 4]| {
            let i = (y * w + x) * 4;
            buf[i..i + 4].copy_from_slice(&px);
        };
        set_px(&mut retina, 4, 0, 0, [0, 100, 200, 255]);
        set_px(&mut retina, 4, 1, 0, [100, 100, 200, 255]);
        set_px(&mut retina, 4, 0, 1, [100, 200, 200, 255]);
        set_px(&mut retina, 4, 1, 1, [200, 200, 200, 255]);
        set_px(&mut retina, 4, 2, 0, [1, 0, 2, 255]);
        set_px(&mut retina, 4, 3, 0, [0, 1, 0, 255]);
        set_px(&mut retina, 4, 2, 1, [1, 0, 0, 255]);
        set_px(&mut retina, 4, 3, 1, [0, 0, 1, 255]);
        for (qx, qy, color) in [
            (0usize, 2usize, [10u8, 20, 30, 128]),
            (2usize, 2usize, [40u8, 80, 120, 200]),
        ] {
            for dy in 0..2 {
                for dx in 0..2 {
                    set_px(&mut retina, 4, qx + dx, qy + dy, color);
                }
            }
        }
        let half = downsample_rgba(4, 4, &retina, 2, 2).expect("2x downsample");
        assert_eq!(
            half,
            vec![
                100, 150, 200, 255, 1, 0, 1, 255, //
                10, 20, 30, 128, 40, 80, 120, 200,
            ]
        );

        // Non-square fractional 1.5x (6x3 -> 4x2) linear ramp verifies bilinear weights on both axes.
        let mut ramp = vec![0u8; 6 * 3 * 4];
        for y in 0..3 {
            for x in 0..6 {
                set_px(
                    &mut ramp,
                    6,
                    x,
                    y,
                    [(x * 40) as u8, (y * 100) as u8, 10, 255],
                );
            }
        }
        let frac = downsample_rgba(6, 3, &ramp, 4, 2).expect("1.5x non-square bilinear");
        assert_eq!(
            frac,
            vec![
                10, 25, 10, 255, 70, 25, 10, 255, 130, 25, 10, 255, 190, 25, 10, 255, //
                10, 175, 10, 255, 70, 175, 10, 255, 130, 175, 10, 255, 190, 175, 10, 255,
            ]
        );

        for (sw, sh, dw, dh) in [(0, 4, 2, 2), (4, 0, 2, 2), (4, 4, 0, 2), (4, 4, 2, 0)] {
            let err = downsample_rgba(sw, sh, &retina, dw, dh).expect_err("zero dim");
            assert!(err.contains("greater than zero"), "unexpected error: {err}");
        }
        let short_err = downsample_rgba(4, 4, &[0u8; 4], 2, 2).expect_err("undersized buffer");
        assert!(
            short_err.contains("RGBA buffer too small"),
            "unexpected error: {short_err}"
        );
        let ovf_err = downsample_rgba(u32::MAX, u32::MAX, &solid, 1, 1).expect_err("overflow dims");
        assert!(ovf_err.contains("overflow"), "unexpected error: {ovf_err}");
    }

    #[test]
    fn decode_png_rejects_oversized_ihdr_before_allocating() {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = 0xFFFF_FFFFu32;
            for &byte in data {
                crc ^= u32::from(byte);
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            !crc
        }
        fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let mut body = tag.to_vec();
            body.extend_from_slice(data);
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(&body);
            out.extend_from_slice(&crc32(&body).to_be_bytes());
            out
        }
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&100_000u32.to_be_bytes());
        ihdr.extend_from_slice(&80_000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];
        png.extend(chunk(b"IHDR", &ihdr));
        png.extend(chunk(b"IEND", &[]));
        let err = decode_png_to_rgba(&png).expect_err("huge png must fail");
        assert!(
            err.contains("exceed maximum") || err.contains("exceeds"),
            "unexpected error: {err}"
        );
    }
}
