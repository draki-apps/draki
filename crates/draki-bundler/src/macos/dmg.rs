//! Pure-Rust UDIF `.dmg` packager wrapping an HFS+ disk image via `fstool` + `udif`.

use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use udif::{CompressionMethod, DmgWriter};

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::macos::ds_store::{DmgWindowLayout, generate_ds_store};
use crate::macos::hfs::{HfsImageRequest, build_hfs_image};
use crate::runner::arch_from_triple;

/// Packages an existing `.app` bundle into a compressed, mountable UDIF `.dmg` image.
///
/// Works identically on macOS, Linux, and Windows hosts without invoking `hdiutil`.
pub fn build_dmg_bundle(
    options: &BundleOptions,
    app_dir: &Path,
    volume_icon_icns: Option<&[u8]>,
) -> Result<PathBuf> {
    let product_name = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);
    let volume_name = options
        .config
        .macos
        .volume_name
        .clone()
        .unwrap_or_else(|| product_name.clone());

    let app_entry_name = app_dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("invalid .app bundle path: {}", app_dir.display()),
        })?
        .to_string();

    let layout = DmgWindowLayout::standard(
        &app_entry_name,
        options.config.macos.dmg_window_width.unwrap_or(600),
        options.config.macos.dmg_window_height.unwrap_or(400),
        options.config.macos.dmg_icon_size.unwrap_or(128),
    );
    let ds_store_bytes = generate_ds_store(&layout)?;

    let hfs_dir = TempDir::new().map_err(|err| BundlerError::io("hfs-temp", err))?;
    let hfs_path = hfs_dir.path().join("volume.hfs");
    let volume_seed = format!(
        "{}:{}:{}",
        options.config.resolved_identifier(&options.binary_name),
        version,
        arch
    );

    build_hfs_image(
        &HfsImageRequest {
            volume_name: &volume_name,
            app_dir,
            app_entry_name: &app_entry_name,
            ds_store_bytes: &ds_store_bytes,
            volume_icon_icns,
            volume_seed: &volume_seed,
        },
        &hfs_path,
    )?;

    let raw_hfs = fs::read(&hfs_path).map_err(|err| BundlerError::io(&hfs_path, err))?;

    let dmg_dir = options.out_dir.join("dmg");
    fs::create_dir_all(&dmg_dir).map_err(|err| BundlerError::io(&dmg_dir, err))?;
    let dmg_path = dmg_dir.join(format!("{product_name}_{version}_{arch}.dmg"));

    let mut writer = DmgWriter::create(&dmg_path)?
        .compression(CompressionMethod::Zlib)
        .compression_level(6);
    writer.add_partition("Apple_HFS", &raw_hfs)?;
    writer.finish()?;

    Ok(dmg_path)
}
