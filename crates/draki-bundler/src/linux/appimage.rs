//! Linux AppImage builder: constructs a compliant `<Product>.AppDir`, invokes
//! `appimagetool` or `uruntime` when available on PATH, and falls back cleanly
//! to a self-contained `.AppDir.tar.gz` archive on non-Linux hosts.

use std::fs::{self, File};
use std::path::Path;
use std::process::Command;

use draki_runtime::BundleFormat;
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::error::{BundlerError, Result};
use crate::linux::LinuxPackageAssets;
use crate::macos::app::copy_path_recursive;
use crate::runner::{arch_from_triple, find_tool_on_path};
use crate::{BundleArtifact, BundleOptions};

/// Builds a Linux `.AppImage` (or `.AppDir` + `.AppDir.tar.gz` when `appimagetool`/`uruntime` is absent).
pub fn build_appimage(
    options: &BundleOptions,
    assets: &LinuxPackageAssets<'_>,
) -> Result<BundleArtifact> {
    let product_name = options.config.resolved_product_name(&options.binary_name);
    let identifier = options.config.resolved_identifier(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);
    let bin = &options.binary_name;

    let appimage_dir = options.out_dir.join("appimage");
    let app_dir = appimage_dir.join(format!("{product_name}.AppDir"));
    if app_dir.exists() {
        fs::remove_dir_all(&app_dir).map_err(|err| BundlerError::io(&app_dir, err))?;
    }

    let usr_bin = app_dir.join("usr").join("bin");
    let usr_apps = app_dir.join("usr").join("share").join("applications");
    let usr_icons = app_dir
        .join("usr")
        .join("share")
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps");

    for dir in [&usr_bin, &usr_apps, &usr_icons] {
        fs::create_dir_all(dir).map_err(|err| BundlerError::io(dir, err))?;
    }

    // Binary inside usr/bin/<bin>.
    let bin_dest = usr_bin.join(bin);
    fs::copy(&options.binary_path, &bin_dest)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;
    set_exec_mode(&bin_dest)?;

    // AppRun launcher script at AppDir root.
    let app_run_path = app_dir.join("AppRun");
    let app_run_script = format!(
        "#!/bin/sh\n\
         HERE=\"$(dirname \"$(readlink -f \"${{0}}\")\")\"\n\
         export PATH=\"${{HERE}}/usr/bin:${{PATH}}\"\n\
         exec \"${{HERE}}/usr/bin/{bin}\" \"$@\"\n"
    );
    fs::write(&app_run_path, app_run_script)
        .map_err(|err| BundlerError::io(&app_run_path, err))?;
    set_exec_mode(&app_run_path)?;

    // Desktop file at both AppDir root and usr/share/applications/.
    let root_desktop = app_dir.join(format!("{bin}.desktop"));
    fs::write(&root_desktop, assets.desktop_entry)
        .map_err(|err| BundlerError::io(&root_desktop, err))?;
    let usr_desktop = usr_apps.join(format!("{identifier}.desktop"));
    fs::write(&usr_desktop, assets.desktop_entry)
        .map_err(|err| BundlerError::io(&usr_desktop, err))?;

    // Icon PNGs + `.DirIcon`.
    for icon_path in [
        app_dir.join(format!("{bin}.png")),
        app_dir.join(".DirIcon"),
        usr_icons.join(format!("{bin}.png")),
    ] {
        fs::write(&icon_path, assets.icon_256)
            .map_err(|err| BundlerError::io(&icon_path, err))?;
    }

    // Copy configured extra resources into usr/share/<bin>/.
    for res in &options.config.resources {
        let src = if res.is_absolute() {
            res.clone()
        } else {
            options.project_dir.join(res)
        };
        let name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("resource path has no file name: {}", src.display()),
        })?;
        copy_path_recursive(
            &src,
            &app_dir.join("usr").join("share").join(bin).join(name),
        )?;
    }

    let appimage_out = appimage_dir.join(format!("{product_name}_{version}_{arch}.AppImage"));
    if let Some(tool) = find_tool_on_path("appimagetool") {
        run_appimage_tool(&tool, &app_dir, &appimage_out, arch, false)?;
        return Ok(BundleArtifact {
            format: BundleFormat::AppImage,
            path: appimage_out,
            notes: Vec::new(),
        });
    }
    if let Some(tool) = find_tool_on_path("uruntime") {
        run_appimage_tool(&tool, &app_dir, &appimage_out, arch, true)?;
        return Ok(BundleArtifact {
            format: BundleFormat::AppImage,
            path: appimage_out,
            notes: Vec::new(),
        });
    }

    // Pack `<Product>.AppDir` into a self-contained tarball when no AppImage runtime tool is installed.
    let tarball_path = appimage_dir.join(format!("{product_name}_{version}_{arch}.AppDir.tar.gz"));
    pack_appdir_tarball(&app_dir, &format!("{product_name}.AppDir"), &tarball_path)?;

    Ok(BundleArtifact {
        format: BundleFormat::AppImage,
        path: tarball_path,
        notes: vec![format!(
            "appimagetool/uruntime not found on PATH; emitted staged AppDir at {} and packed AppDir.tar.gz",
            app_dir.display()
        )],
    })
}

fn run_appimage_tool(
    tool: &Path,
    app_dir: &Path,
    out_path: &Path,
    arch: &str,
    is_uruntime: bool,
) -> Result<()> {
    let mut cmd = Command::new(tool);
    if is_uruntime {
        cmd.arg("--appimage-mkdwarfs")
            .arg(app_dir)
            .arg(out_path);
    } else {
        cmd.env("ARCH", arch).arg(app_dir).arg(out_path);
    }

    let output = cmd.output().map_err(|err| BundlerError::io(tool, err))?;
    if !output.status.success() {
        return Err(BundlerError::CommandFailed {
            program: tool.display().to_string(),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(())
}

fn pack_appdir_tarball(app_dir: &Path, root_name: &str, tarball_path: &Path) -> Result<()> {
    let file = File::create(tarball_path).map_err(|err| BundlerError::io(tarball_path, err))?;
    let encoder = GzEncoder::new(file, Compression::default());
    let mut tar = tar::Builder::new(encoder);
    tar.append_dir_all(root_name, app_dir)
        .map_err(|err| BundlerError::io(tarball_path, err))?;
    let encoder = tar
        .into_inner()
        .map_err(|err| BundlerError::io(tarball_path, err))?;
    encoder
        .finish()
        .map_err(|err| BundlerError::io(tarball_path, err))?;
    Ok(())
}

#[cfg(unix)]
fn set_exec_mode(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|err| BundlerError::io(path, err))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).map_err(|err| BundlerError::io(path, err))
}

#[cfg(not(unix))]
fn set_exec_mode(_path: &Path) -> Result<()> {
    Ok(())
}
