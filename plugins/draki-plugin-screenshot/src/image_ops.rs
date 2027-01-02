use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ColorType, DynamicImage, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::{MAX_CAPTURE_DIMENSION, MAX_CAPTURE_RGBA_BYTES, ScreenshotError};

/// Metadata describing an attached physical or virtual display monitor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

/// Metadata describing a capturable desktop window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowCaptureInfo {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    pub width: u32,
    pub height: u32,
}

/// Raw 8-bit-per-channel RGBA image buffer produced by a screen or window capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl CapturedImage {
    /// Creates a [`CapturedImage`] after verifying dimensions, max capture bounds, and RGBA byte length.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, ScreenshotError> {
        let expected = expected_rgba_len(width, height)?;
        if rgba.len() != expected {
            return Err(ScreenshotError::CaptureFailed(format!(
                "RGBA buffer length mismatch for {width}x{height} image: expected {expected} bytes, got {}",
                rgba.len()
            )));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Validates internal buffer invariants before encoding or pixel operations.
    pub fn validate(&self) -> Result<(), ScreenshotError> {
        let expected = expected_rgba_len(self.width, self.height)?;
        if self.rgba.len() != expected {
            return Err(ScreenshotError::CaptureFailed(format!(
                "RGBA buffer length mismatch for {}x{} image: expected {expected} bytes, got {}",
                self.width,
                self.height,
                self.rgba.len()
            )));
        }
        Ok(())
    }

    /// Encodes this RGBA buffer as PNG bytes.
    pub fn to_png_bytes(&self) -> Result<Vec<u8>, ScreenshotError> {
        self.validate()?;
        let mut out = Vec::new();
        let encoder = PngEncoder::new(&mut out);
        encoder
            .write_image(&self.rgba, self.width, self.height, ColorType::Rgba8.into())
            .map_err(|err| ScreenshotError::EncodeFailed(err.to_string()))?;
        Ok(out)
    }

    /// Encodes this image as RGB JPEG bytes with the given quality (`1..=100`).
    pub fn to_jpeg_bytes(&self, quality: u8) -> Result<Vec<u8>, ScreenshotError> {
        self.validate()?;
        let rgba_img =
            RgbaImage::from_raw(self.width, self.height, self.rgba.clone()).ok_or_else(|| {
                ScreenshotError::EncodeFailed("failed to construct RGBA image buffer".to_string())
            })?;
        let rgb_img = DynamicImage::ImageRgba8(rgba_img).to_rgb8();
        let mut out = Cursor::new(Vec::new());
        let mut encoder = JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
        encoder
            .encode(
                rgb_img.as_raw(),
                self.width,
                self.height,
                ColorType::Rgb8.into(),
            )
            .map_err(|err| ScreenshotError::EncodeFailed(err.to_string()))?;
        Ok(out.into_inner())
    }

    /// Encodes this image as PNG and writes it atomically to `path` with RAII staging cleanup
    /// so neither partial/orphaned PNG files nor symlink overwrites can occur.
    pub fn save_png(&self, path: impl AsRef<Path>) -> Result<(), ScreenshotError> {
        let bytes = self.to_png_bytes()?;
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (path, bytes);
            Err(ScreenshotError::CaptureFailed(
                "saving screenshots to the filesystem is unsupported on wasm32; use to_png_bytes() instead".to_string(),
            ))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            crate::save_png_atomic_existing_parent(path.as_ref(), &bytes)
        }
    }

    /// Extracts a rectangular sub-region `(x, y, width, height)` with strict bounds validation.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Result<Self, ScreenshotError> {
        self.validate()?;
        let right = x.checked_add(width);
        let bottom = y.checked_add(height);
        let in_bounds = width > 0
            && height > 0
            && right.is_some_and(|r| r <= self.width)
            && bottom.is_some_and(|b| b <= self.height);

        if !in_bounds {
            return Err(ScreenshotError::InvalidCropRegion {
                x,
                y,
                width,
                height,
                image_width: self.width,
                image_height: self.height,
            });
        }

        let src_stride = (self.width as usize) * 4;
        let dst_row_bytes = (width as usize) * 4;
        let x_offset = (x as usize) * 4;
        let mut cropped = Vec::with_capacity(dst_row_bytes * (height as usize));

        for row in y..(y + height) {
            let row_start = (row as usize) * src_stride + x_offset;
            cropped.extend_from_slice(&self.rgba[row_start..row_start + dst_row_bytes]);
        }

        Ok(Self {
            width,
            height,
            rgba: cropped,
        })
    }
}

fn expected_rgba_len(width: u32, height: u32) -> Result<usize, ScreenshotError> {
    if width == 0 || height == 0 {
        return Err(ScreenshotError::CaptureFailed(format!(
            "captured image dimensions must be non-zero, got {width}x{height}"
        )));
    }
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| {
            ScreenshotError::CaptureFailed(format!(
                "image dimensions {width}x{height} overflow RGBA buffer size"
            ))
        })?;
    if width > MAX_CAPTURE_DIMENSION
        || height > MAX_CAPTURE_DIMENSION
        || bytes > MAX_CAPTURE_RGBA_BYTES
    {
        return Err(ScreenshotError::CaptureFailed(format!(
            "captured image {width}x{height} ({bytes} bytes) exceeds maximum allowed bounds ({MAX_CAPTURE_DIMENSION}px / {MAX_CAPTURE_RGBA_BYTES} bytes)"
        )));
    }
    Ok(bytes)
}
