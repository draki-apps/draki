//! Shared cross-platform asset, icon, and xattr-clean recursive copy utilities.
//!
//! Extracted from `crate::macos` so Linux, Windows, and WebAssembly packagers share a
//! platform-neutral SSOT without importing `crate::macos::*`.

use std::fs::{self, File};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::{ImageFormat, Rgba, RgbaImage};
use tauri_icns::{IconFamily, PixelFormat};

use crate::error::{BundlerError, Result};

/// Loads an application icon from `icon_path` (relative to `project_dir` if not absolute)
/// or synthesizes a clean 512x512 fallback RGBA icon when no icon file is configured.
pub fn load_or_generate_icon_rgba(
    project_dir: &Path,
    icon_path: Option<&Path>,
) -> Result<RgbaImage> {
    let Some(raw_path) = icon_path else {
        return Ok(generate_default_icon_rgba(512));
    };

    let resolved = resolve_project_path(project_dir, raw_path);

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
pub fn encode_png_resized(rgba: &RgbaImage, size: u32) -> Result<Vec<u8>> {
    let resized = if rgba.width() == size && rgba.height() == size {
        rgba.clone()
    } else {
        image::imageops::resize(rgba, size, size, FilterType::Lanczos3)
    };

    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(resized).write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// Builds a Windows `.ico` file from `icon_path` (or the procedural fallback when `None`).
///
/// If `icon_path` already points to a valid `.ico` file, its bytes are validated and reused verbatim;
/// otherwise the decoded RGBA icon is resized to `<= 256x256` and encoded as `.ico`.
pub fn build_ico_bytes(project_dir: &Path, icon_path: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(raw_path) = icon_path {
        let resolved = resolve_project_path(project_dir, raw_path);
        if resolved
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ico"))
        {
            let bytes = fs::read(&resolved).map_err(|err| BundlerError::io(&resolved, err))?;
            validate_ico_header(&bytes, &resolved)?;
            return Ok(bytes);
        }
    }

    let base = load_or_generate_icon_rgba(project_dir, icon_path)?;
    let target_dim = base.width().max(base.height()).clamp(16, 256);
    let resized = if base.width() == target_dim && base.height() == target_dim {
        base
    } else {
        image::imageops::resize(&base, target_dim, target_dim, FilterType::Lanczos3)
    };

    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(resized).write_to(&mut out, ImageFormat::Ico)?;
    Ok(out.into_inner())
}

fn validate_ico_header(bytes: &[u8], path: &Path) -> Result<()> {
    let valid = bytes.len() >= 6
        && bytes[0..4] == [0x00, 0x00, 0x01, 0x00]
        && u16::from_le_bytes([bytes[4], bytes[5]]) >= 1;
    if !valid {
        return Err(BundlerError::InvalidConfig {
            message: format!("invalid .ico header in {}", path.display()),
        });
    }
    Ok(())
}

pub(crate) fn decode_icns_to_rgba(path: &Path) -> Result<RgbaImage> {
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

            let rx = (px - cx).abs() - (inner * 0.5 - radius);
            let ry = (py - cy).abs() - (inner * 0.5 - radius);
            let outside = rx.max(0.0).hypot(ry.max(0.0)) + rx.max(ry).min(0.0) - radius;

            if outside > 1.0 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }

            let alpha = ((1.0 - outside).clamp(0.0, 1.0) * 255.0) as u8;
            let t = ((px + py) / (2.0 * dim)).clamp(0.0, 1.0);

            let mut r = (28.0 + t * 24.0) as u8;
            let mut g = (38.0 + t * 112.0) as u8;
            let mut b = (92.0 + t * 136.0) as u8;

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

pub(crate) fn resolve_project_path(project_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        project_dir.join(path)
    }
}

/// Copies a regular file's data stream and Unix execute permission without copying macOS
/// extended attributes (`com.apple.FinderInfo`, `com.apple.ResourceFork`, `com.apple.quarantine`)
/// that would cause `codesign` to reject bundles with `"detritus not allowed"`.
pub(crate) fn copy_file_clean(src: &Path, dst: &Path) -> Result<()> {
    let meta = fs::metadata(src).map_err(|err| BundlerError::io(src, err))?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|err| BundlerError::io(parent, err))?;
    }
    let mut reader = File::open(src).map_err(|err| BundlerError::io(src, err))?;
    let mut writer = File::create(dst).map_err(|err| BundlerError::io(dst, err))?;
    io::copy(&mut reader, &mut writer).map_err(|err| BundlerError::io(dst, err))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = crate::paths::bundled_file_mode(&meta);
        fs::set_permissions(dst, fs::Permissions::from_mode(mode))
            .map_err(|err| BundlerError::io(dst, err))?;
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
    }
    Ok(())
}

/// Recursively copies `src` to `dst`, validating bundle-contained symlinks via
/// [`crate::paths::classify_within`] and filtering `.DS_Store`, AppleDouble `._*` sidecars,
/// and `.draki` / CodeMap symbol artifacts.
pub(crate) fn copy_path_recursive(src: &Path, dst: &Path) -> Result<()> {
    let root = match fs::symlink_metadata(src) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => src.to_path_buf(),
        _ => src.parent().unwrap_or(src).to_path_buf(),
    };
    copy_path_recursive_inner(src, dst, &root, &mut Vec::new())
}

fn copy_path_recursive_inner(
    src: &Path,
    dst: &Path,
    root: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, classify_within};
    if src
        .file_name()
        .is_some_and(crate::paths::is_macos_metadata_junk)
    {
        return Ok(());
    }
    match classify_within(root, src, stack)? {
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                return Ok(());
            }
            #[cfg(unix)]
            {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent).map_err(|err| BundlerError::io(parent, err))?;
                }
                if let Ok(dst_meta) = fs::symlink_metadata(dst) {
                    if dst_meta.is_dir() && !dst_meta.file_type().is_symlink() {
                        fs::remove_dir_all(dst).map_err(|err| BundlerError::io(dst, err))?;
                    } else {
                        fs::remove_file(dst).map_err(|err| BundlerError::io(dst, err))?;
                    }
                }
                std::os::unix::fs::symlink(&link_target, dst)
                    .map_err(|err| BundlerError::io(dst, err))?;
                Ok(())
            }
            #[cfg(not(unix))]
            {
                let _ = link_target;
                copy_file_clean(src, dst)
            }
        }
        ClassifiedPath::Dir => {
            fs::create_dir_all(dst).map_err(|err| BundlerError::io(dst, err))?;
            let mut entries: Vec<_> = fs::read_dir(src)
                .map_err(|err| BundlerError::io(src, err))?
                .collect::<io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(src, err))?;
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                copy_path_recursive_inner(&child_src, &dst.join(entry.file_name()), root, stack)?;
            }
            stack.pop();
            Ok(())
        }
        ClassifiedPath::File => {
            stack.pop();
            copy_file_clean(src, dst)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn build_ico_bytes_encodes_fallback_png_reuses_valid_ico_and_rejects_corrupt_ico() {
        let tmp = TempDir::new().expect("tempdir");

        // 1. Default procedural fallback (512x512) resizes to <= 256x256 and encodes valid ICO.
        let fallback_ico = build_ico_bytes(tmp.path(), None).expect("encode fallback .ico");
        assert_eq!(&fallback_ico[0..4], &[0x00, 0x00, 0x01, 0x00]);
        let decoded =
            image::load_from_memory_with_format(&fallback_ico, ImageFormat::Ico).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (256, 256));

        // 2. PNG source icon converts to valid ICO.
        let png_bytes = encode_png_resized(&generate_default_icon_rgba(128), 128).unwrap();
        let png_path = tmp.path().join("icon.png");
        fs::write(&png_path, png_bytes).unwrap();
        let from_png =
            build_ico_bytes(tmp.path(), Some(Path::new("icon.png"))).expect("png -> ico");
        let decoded_png =
            image::load_from_memory_with_format(&from_png, ImageFormat::Ico).expect("decode");
        assert_eq!((decoded_png.width(), decoded_png.height()), (128, 128));

        // 2b. Sub-16px non-square PNG clamps up to 16x16 ICO.
        let tiny_rgba = RgbaImage::from_pixel(8, 4, Rgba([20, 40, 80, 255]));
        let mut tiny_png = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(tiny_rgba)
            .write_to(&mut tiny_png, ImageFormat::Png)
            .unwrap();
        fs::write(tmp.path().join("tiny.png"), tiny_png.into_inner()).unwrap();
        let from_tiny = build_ico_bytes(tmp.path(), Some(Path::new("tiny.png")))
            .expect("tiny png -> 16x16 ico");
        let decoded_tiny =
            image::load_from_memory_with_format(&from_tiny, ImageFormat::Ico).expect("decode tiny");
        assert_eq!((decoded_tiny.width(), decoded_tiny.height()), (16, 16));

        // 3. Valid `.ICO` file (case-insensitive) is reused verbatim, preserving custom trailing bytes
        //    that a decode + re-encode cycle would strip.
        let mut custom_ico = from_png.clone();
        custom_ico.extend_from_slice(b"DRAKI_VERBATIM_TRAILER");
        let ico_path = tmp.path().join("app.ICO");
        fs::write(&ico_path, &custom_ico).unwrap();
        let reused =
            build_ico_bytes(tmp.path(), Some(Path::new("app.ICO"))).expect("reuse valid .ICO");
        assert_eq!(reused, custom_ico);

        // 4. Corrupt / truncated / zero-count / `.cur` `.ico` files fail closed with `InvalidConfig`.
        for (name, bad_bytes) in [
            ("empty.ico", &b""[..]),
            ("truncated.ico", &[0x00, 0x00, 0x01, 0x00, 0x01][..]),
            ("zero-count.ico", &[0x00, 0x00, 0x01, 0x00, 0x00, 0x00][..]),
            ("cursor.ico", &[0x00, 0x00, 0x02, 0x00, 0x01, 0x00][..]),
            ("bad.ico", &b"not-an-ico"[..]),
        ] {
            fs::write(tmp.path().join(name), bad_bytes).unwrap();
            let err = build_ico_bytes(tmp.path(), Some(Path::new(name)))
                .expect_err("corrupt .ico header must fail");
            assert!(
                matches!(
                    err,
                    BundlerError::InvalidConfig { ref message }
                        if message.contains("invalid .ico header")
                ),
                "expected invalid .ico header for {name}, got {err:?}"
            );
        }

        // 5. Missing `.ico` file surfaces `BundlerError::Io`.
        assert!(matches!(
            build_ico_bytes(tmp.path(), Some(Path::new("missing.ico"))),
            Err(BundlerError::Io { .. })
        ));
    }
}
