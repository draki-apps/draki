//! Cross-platform application icon loading, procedural fallback generation, and `.icns` encoding.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::imageops::FilterType;
use image::{ImageFormat, Rgba, RgbaImage};
use tauri_icns::{IconFamily, IconType, Image as IcnsImage, PixelFormat};

use crate::error::{BundlerError, Result};

const ICNS_SIZES: &[(u32, IconType)] = &[
    (16, IconType::RGBA32_16x16),
    (32, IconType::RGBA32_32x32),
    (64, IconType::RGBA32_64x64),
    (128, IconType::RGBA32_128x128),
    (256, IconType::RGBA32_256x256),
    (512, IconType::RGBA32_512x512),
];

/// Loads an application icon from `icon_path` (relative to `project_dir` if not absolute)
/// or synthesizes a clean 512x512 fallback RGBA icon when no icon file is configured.
pub(crate) fn load_or_generate_icon_rgba(
    project_dir: &Path,
    icon_path: Option<&Path>,
) -> Result<RgbaImage> {
    let Some(raw_path) = icon_path else {
        return Ok(generate_default_icon_rgba(512));
    };

    let resolved = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        project_dir.join(raw_path)
    };

    if resolved
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("icns"))
    {
        return decode_icns_to_rgba(&resolved);
    }

    let dyn_img = image::open(&resolved)?;
    Ok(dyn_img.to_rgba8())
}

/// Encodes an RGBA image resized to `size x size` as PNG bytes.
pub(crate) fn encode_png_resized(rgba: &RgbaImage, size: u32) -> Result<Vec<u8>> {
    let resized = if rgba.width() == size && rgba.height() == size {
        rgba.clone()
    } else {
        image::imageops::resize(rgba, size, size, FilterType::Lanczos3)
    };

    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(resized).write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// Builds a multi-resolution Apple `.icns` file from `icon_path` (or the procedural fallback).
///
/// If `icon_path` already points to an `.icns` file, its bytes are validated and reused verbatim.
pub fn build_icns_bytes(project_dir: &Path, icon_path: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(raw_path) = icon_path {
        let resolved = if raw_path.is_absolute() {
            raw_path.to_path_buf()
        } else {
            project_dir.join(raw_path)
        };
        if resolved
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("icns"))
        {
            let bytes = fs::read(&resolved).map_err(|err| BundlerError::io(&resolved, err))?;
            if bytes.len() < 8 || &bytes[..4] != b"icns" {
                return Err(BundlerError::InvalidConfig {
                    message: format!("invalid .icns header in {}", resolved.display()),
                });
            }
            return Ok(bytes);
        }
    }

    let base = load_or_generate_icon_rgba(project_dir, icon_path)?;
    encode_rgba_to_icns(&base)
}

/// Encodes an RGBA image into an `.icns` family containing 16..=512 px RGBA icon entries.
pub fn encode_rgba_to_icns(base: &RgbaImage) -> Result<Vec<u8>> {
    let mut family = IconFamily::new();

    for &(size, icon_type) in ICNS_SIZES {
        let resized = if base.width() == size && base.height() == size {
            base.clone()
        } else {
            image::imageops::resize(base, size, size, FilterType::Lanczos3)
        };
        let icns_img = IcnsImage::from_data(PixelFormat::RGBA, size, size, resized.into_raw())
            .map_err(|err| BundlerError::io("AppIcon.icns", err))?;
        family
            .add_icon_with_type(&icns_img, icon_type)
            .map_err(|err| BundlerError::io("AppIcon.icns", err))?;
    }

    let mut out = Vec::new();
    family
        .write(&mut out)
        .map_err(|err| BundlerError::io("AppIcon.icns", err))?;
    Ok(out)
}

fn decode_icns_to_rgba(path: &Path) -> Result<RgbaImage> {
    let bytes = fs::read(path).map_err(|err| BundlerError::io(path, err))?;
    let family = IconFamily::read(Cursor::new(bytes)).map_err(|err| BundlerError::io(path, err))?;
    let best = family
        .available_icons()
        .into_iter()
        .max_by_key(|icon_type| icon_type.pixel_width())
        .ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("no decodable icons found inside {}", path.display()),
        })?;
    let decoded = family
        .get_icon_with_type(best)
        .map_err(|err| BundlerError::io(path, err))?
        .convert_to(PixelFormat::RGBA);

    RgbaImage::from_raw(
        decoded.width(),
        decoded.height(),
        decoded.into_data().into_vec(),
    )
    .ok_or_else(|| BundlerError::InvalidConfig {
        message: format!("corrupt RGBA icon buffer in {}", path.display()),
    })
}

/// Synthesizes a crisp, rounded-square gradient badge icon so bundling succeeds with zero setup.
pub fn generate_default_icon_rgba(size: u32) -> RgbaImage {
    let mut img = RgbaImage::new(size, size);
    let dim = size as f32;
    let margin = dim * 0.08;
    let inner = dim - 2.0 * margin;
    let radius = inner * 0.22;
    let cx = dim * 0.5;
    let cy = dim * 0.5;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            // Signed distance to a rounded rectangle centered in the canvas.
            let rx = (px - cx).abs() - (inner * 0.5 - radius);
            let ry = (py - cy).abs() - (inner * 0.5 - radius);
            let outside = rx.max(0.0).hypot(ry.max(0.0)) + rx.max(ry).min(0.0) - radius;

            if outside > 1.0 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }

            let alpha = ((1.0 - outside).clamp(0.0, 1.0) * 255.0) as u8;
            let t = ((px + py) / (2.0 * dim)).clamp(0.0, 1.0);

            // Deep indigo-to-cyan gradient background.
            let mut r = (28.0 + t * 24.0) as u8;
            let mut g = (38.0 + t * 112.0) as u8;
            let mut b = (92.0 + t * 136.0) as u8;

            // Geometric white diamond emblem in the center.
            let dx = (px - cx).abs() / (inner * 0.30);
            let dy = (py - cy).abs() / (inner * 0.30);
            let diamond = dx + dy;
            if (0.58..=1.0).contains(&diamond) {
                r = 246;
                g = 249;
                b = 255;
            }

            img.put_pixel(x, y, Rgba([r, g, b, alpha]));
        }
    }

    img
}
