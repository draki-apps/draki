//! macOS `.icns` multi-resolution icon encoding backed by [`crate::assets`].

use std::fs;
use std::path::Path;

use image::RgbaImage;
use image::imageops::FilterType;
use tauri_icns::{IconFamily, IconType, Image as IcnsImage, PixelFormat};

pub use crate::assets::{
    encode_png_resized, generate_default_icon_rgba, load_or_generate_icon_rgba,
};
use crate::error::{BundlerError, Result};

const ICNS_SIZES: &[(u32, IconType)] = &[
    (16, IconType::RGBA32_16x16),
    (32, IconType::RGBA32_32x32),
    (64, IconType::RGBA32_64x64),
    (128, IconType::RGBA32_128x128),
    (256, IconType::RGBA32_256x256),
    (512, IconType::RGBA32_512x512),
];

/// Builds a multi-resolution Apple `.icns` file from `icon_path` (or the procedural fallback).
///
/// If `icon_path` already points to an `.icns` file, its bytes are validated and reused verbatim.
pub fn build_icns_bytes(project_dir: &Path, icon_path: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(raw_path) = icon_path {
        let resolved = crate::assets::resolve_project_path(project_dir, raw_path);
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
