//! Color conversion, alpha glass helpers, smooth interpolation, and image decoding for GPUI.

use std::sync::Arc;

use gpui::{Hsla, Image, ImageFormat, Rgba};

/// Converts opaque 8-bit RGB channels into a GPUI [`Hsla`] color.
#[inline]
pub fn rgb_u8(r: u8, g: u8, b: u8) -> Hsla {
    rgba_f32(r, g, b, 1.0)
}

/// Converts 8-bit RGBA channels (`0..=255`) into a GPUI [`Hsla`] color via packed `u32`.
#[inline]
pub fn rgba_u32(r: u8, g: u8, b: u8, a: u8) -> Hsla {
    let packed = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | (a as u32);
    gpui::rgba(packed).into()
}

/// Converts 8-bit RGB channels and a floating-point alpha (`0.0..=1.0`) into a GPUI [`Hsla`] color.
#[inline]
pub fn rgba_f32(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: if a.is_finite() {
            a.clamp(0.0, 1.0)
        } else {
            0.0
        },
    }
    .into()
}

/// Smoothly interpolates between two GPUI [`Hsla`] colors in RGBA space.
///
/// Interpolating in RGBA space prevents spurious hue rotations across neutral
/// grayscale and translucent Liquid Glass surfaces.
#[inline]
pub fn draki_lerp_color(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ca = Rgba::from(a);
    let cb = Rgba::from(b);
    Rgba {
        r: ca.r + (cb.r - ca.r) * t,
        g: ca.g + (cb.g - ca.g) * t,
        b: ca.b + (cb.b - ca.b) * t,
        a: ca.a + (cb.a - ca.a) * t,
    }
    .into()
}

/// Builds an embedded GPUI [`Image`] from raw bytes, inferring [`ImageFormat`] from `file_name`.
pub fn image_from_bytes(file_name: &str, bytes: &[u8]) -> Arc<Image> {
    let format = match file_name.rsplit('.').next() {
        Some(ext) if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") => {
            ImageFormat::Jpeg
        }
        Some(ext) if ext.eq_ignore_ascii_case("webp") => ImageFormat::Webp,
        Some(ext) if ext.eq_ignore_ascii_case("gif") => ImageFormat::Gif,
        Some(ext) if ext.eq_ignore_ascii_case("svg") => ImageFormat::Svg,
        Some(ext) if ext.eq_ignore_ascii_case("bmp") => ImageFormat::Bmp,
        Some(ext) if ext.eq_ignore_ascii_case("tif") || ext.eq_ignore_ascii_case("tiff") => {
            ImageFormat::Tiff
        }
        Some(ext) if ext.eq_ignore_ascii_case("ico") => ImageFormat::Ico,
        _ => ImageFormat::Png,
    };
    Arc::new(Image::from_bytes(format, bytes.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_u8_rgba_u32_and_rgba_f32_preserve_distinct_channels_and_alpha() {
        let opaque = Rgba::from(rgb_u8(0x12, 0x34, 0x56));
        assert!((opaque.r - 0x12 as f32 / 255.0).abs() < 0.005);
        assert!((opaque.g - 0x34 as f32 / 255.0).abs() < 0.005);
        assert!((opaque.b - 0x56 as f32 / 255.0).abs() < 0.005);
        assert!((opaque.a - 1.0).abs() < f32::EPSILON);

        let packed = Rgba::from(rgba_u32(0x12, 0x34, 0x56, 0x80));
        assert!((packed.r - 0x12 as f32 / 255.0).abs() < 0.005);
        assert!((packed.g - 0x34 as f32 / 255.0).abs() < 0.005);
        assert!((packed.b - 0x56 as f32 / 255.0).abs() < 0.005);
        assert!((packed.a - 0x80 as f32 / 255.0).abs() < 0.005);

        let tinted = Rgba::from(rgba_f32(59, 130, 246, 0.45));
        assert!((tinted.r - 59.0 / 255.0).abs() < 0.005);
        assert!((tinted.g - 130.0 / 255.0).abs() < 0.005);
        assert!((tinted.b - 246.0 / 255.0).abs() < 0.005);
        assert!((tinted.a - 0.45).abs() < 0.001);

        assert!((Rgba::from(rgba_f32(0, 0, 0, -2.0)).a - 0.0).abs() < f32::EPSILON);
        assert!((Rgba::from(rgba_f32(0, 0, 0, 4.0)).a - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn lerp_color_interpolates_in_rgba_space_asymmetrically_and_clamps() {
        let red = rgba_f32(255, 0, 0, 0.2);
        let blue = rgba_f32(0, 0, 255, 0.8);

        let at_start = Rgba::from(draki_lerp_color(red, blue, -0.5));
        assert!((at_start.r - 1.0).abs() < 0.005);
        assert!(at_start.g.abs() < 0.005);
        assert!(at_start.b.abs() < 0.005);
        assert!((at_start.a - 0.2).abs() < 0.005);

        let at_quarter = Rgba::from(draki_lerp_color(red, blue, 0.25));
        assert!((at_quarter.r - 0.75).abs() < 0.005);
        assert!(at_quarter.g.abs() < 0.005);
        assert!((at_quarter.b - 0.25).abs() < 0.005);
        assert!((at_quarter.a - 0.35).abs() < 0.005);

        let at_end = Rgba::from(draki_lerp_color(red, blue, 1.5));
        assert!(at_end.r.abs() < 0.005);
        assert!(at_end.g.abs() < 0.005);
        assert!((at_end.b - 1.0).abs() < 0.005);
        assert!((at_end.a - 0.8).abs() < 0.005);
    }

    #[test]
    fn image_from_bytes_infers_all_supported_formats_and_png_fallback() {
        let cases = [
            ("logo.png", ImageFormat::Png),
            ("hero.jpg", ImageFormat::Jpeg),
            ("hero.JPEG", ImageFormat::Jpeg),
            ("banner.webp", ImageFormat::Webp),
            ("anim.gif", ImageFormat::Gif),
            ("icon.svg", ImageFormat::Svg),
            ("raw.bmp", ImageFormat::Bmp),
            ("scan.tif", ImageFormat::Tiff),
            ("scan.TIFF", ImageFormat::Tiff),
            ("favicon.ico", ImageFormat::Ico),
            ("avatar", ImageFormat::Png),
            ("photo.unknown", ImageFormat::Png),
        ];
        for (name, expected) in cases {
            assert_eq!(
                image_from_bytes(name, &[1, 2, 3]).format,
                expected,
                "file {name}"
            );
        }
    }

    #[test]
    fn non_finite_alpha_and_lerp_t_do_not_propagate_nan() {
        let color = Rgba::from(rgba_f32(255, 0, 0, f32::NAN));
        assert!(color.a.is_finite());
        assert!(color.a.abs() < 0.001);
        let lerped = Rgba::from(draki_lerp_color(
            rgba_f32(255, 0, 0, 1.0),
            rgba_f32(0, 0, 255, 1.0),
            f32::NAN,
        ));
        assert!(lerped.r.is_finite() && lerped.g.is_finite() && lerped.b.is_finite());
        assert!((lerped.r - 1.0).abs() < 0.01);
    }
}
