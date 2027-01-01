//! Linux AppImage builder: constructs a compliant `<Product>.AppDir`, invokes
//! `appimagetool` or `uruntime` when available on PATH, and falls back cleanly
//! to a self-contained `.AppDir.tar.gz` archive on non-Linux hosts.

use std::fs::{self, File};
use std::io::Cursor;
use std::path::Path;
use std::process::Command;

use draki_runtime::BundleFormat;
use flate2::Compression;

use crate::error::{BundlerError, Result};
use crate::linux::LinuxPackageAssets;
use crate::macos::app::copy_path_recursive;
use crate::rsyncable::RsyncableGzipWriter;
use crate::runner::{arch_from_triple, find_tool};
use crate::{BundleArtifact, BundleOptions};

/// Builds a Linux `.AppImage` (or `.AppDir` + `.AppDir.tar.gz` when `appimagetool`/`uruntime` is absent).
pub fn build_appimage(
    options: &BundleOptions,
    assets: &LinuxPackageAssets<'_>,
) -> Result<BundleArtifact> {
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;

    let product_name = options.config.resolved_product_name(&options.binary_name);
    let identifier = options.config.resolved_identifier(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);
    let bin = &options.binary_name;

    let appimage_dir = options.out_dir.join("appimage");
    let app_dir = appimage_dir.join(format!("{product_name}.AppDir"));
    crate::paths::remove_dir_within(&appimage_dir, &app_dir)?;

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

    let bin_dest = usr_bin.join(bin);
    fs::copy(&options.binary_path, &bin_dest)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;
    set_exec_mode(&bin_dest)?;

    let app_run_path = app_dir.join("AppRun");
    let quoted_bin = crate::paths::shell_single_quote(bin);
    let app_run_script = format!(
        "#!/bin/sh\n\
         HERE=\"$(dirname \"$(readlink -f \"${{0}}\")\")\"\n\
         export PATH=\"${{HERE}}/usr/bin:${{PATH}}\"\n\
         exec \"${{HERE}}/usr/bin/\"{quoted_bin} \"$@\"\n"
    );
    fs::write(&app_run_path, app_run_script).map_err(|err| BundlerError::io(&app_run_path, err))?;
    set_exec_mode(&app_run_path)?;

    let root_desktop = app_dir.join(format!("{bin}.desktop"));
    fs::write(&root_desktop, assets.desktop_entry)
        .map_err(|err| BundlerError::io(&root_desktop, err))?;
    let usr_desktop = usr_apps.join(format!("{identifier}.desktop"));
    fs::write(&usr_desktop, assets.desktop_entry)
        .map_err(|err| BundlerError::io(&usr_desktop, err))?;

    for icon_path in [
        app_dir.join(format!("{bin}.png")),
        app_dir.join(".DirIcon"),
        usr_icons.join(format!("{bin}.png")),
    ] {
        fs::write(&icon_path, assets.icon_256).map_err(|err| BundlerError::io(&icon_path, err))?;
    }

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
    let search_paths = options.tool_search_paths.as_deref();
    if let Some(tool) = find_tool("appimagetool", search_paths) {
        run_appimage_tool(&tool, &app_dir, &appimage_out, arch, false)?;
        return Ok(BundleArtifact {
            format: BundleFormat::AppImage,
            path: appimage_out,
            notes: Vec::new(),
        });
    }
    if let Some(tool) = find_tool("uruntime", search_paths) {
        run_appimage_tool(&tool, &app_dir, &appimage_out, arch, true)?;
        return Ok(BundleArtifact {
            format: BundleFormat::AppImage,
            path: appimage_out,
            notes: Vec::new(),
        });
    }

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
        cmd.arg("--appimage-mkdwarfs").arg(app_dir).arg(out_path);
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
    let encoder = RsyncableGzipWriter::new(file, Compression::default());
    let mut tar = tar::Builder::new(encoder);
    append_appdir_path_sorted(
        &mut tar,
        app_dir,
        root_name,
        tarball_path,
        app_dir,
        &mut Vec::new(),
    )?;
    let encoder = tar
        .into_inner()
        .map_err(|err| BundlerError::io(tarball_path, err))?;
    encoder
        .finish()
        .map_err(|err| BundlerError::io(tarball_path, err))?;
    Ok(())
}

fn append_appdir_path_sorted<W: std::io::Write>(
    tar: &mut tar::Builder<W>,
    src: &Path,
    tar_path: &str,
    tarball_path: &Path,
    root: &Path,
    stack: &mut Vec<std::path::PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, classify_within};
    let meta = fs::symlink_metadata(src).map_err(|err| BundlerError::io(src, err))?;
    if meta.file_type().is_symlink() {
        let ClassifiedPath::Symlink { link_target, .. } = classify_within(root, src, stack)? else {
            return Err(BundlerError::InvalidConfig {
                message: format!("expected symlink at {}", src.display()),
            });
        };
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_mode(0o777);
        header.set_size(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_cksum();
        tar.append_link(&mut header, tar_path, &link_target)
            .map_err(|err| BundlerError::io(tarball_path, err))?;
        return Ok(());
    }

    if meta.is_dir() {
        let dir_path = if tar_path.ends_with('/') {
            tar_path.to_string()
        } else {
            format!("{tar_path}/")
        };
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_mode(0o755);
        header.set_size(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_cksum();
        tar.append_data(&mut header, &dir_path, std::io::empty())
            .map_err(|err| BundlerError::io(tarball_path, err))?;

        let mut entries: Vec<_> = fs::read_dir(src)
            .map_err(|err| BundlerError::io(src, err))?
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|err| BundlerError::io(src, err))?;
        entries.sort_by(|a, b| {
            a.file_name()
                .to_string_lossy()
                .cmp(&b.file_name().to_string_lossy())
                .then_with(|| a.file_name().cmp(&b.file_name()))
        });
        for entry in entries {
            if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                continue;
            }
            let child_tar = format!("{dir_path}{}", entry.file_name().to_string_lossy());
            append_appdir_path_sorted(tar, &entry.path(), &child_tar, tarball_path, root, stack)?;
        }
        return Ok(());
    }

    let data = fs::read(src).map_err(|err| BundlerError::io(src, err))?;
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(normalized_file_mode(tar_path, &meta));
    header.set_size(data.len() as u64);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_cksum();
    tar.append_data(&mut header, tar_path, Cursor::new(&data))
        .map_err(|err| BundlerError::io(tarball_path, err))
}

#[cfg(unix)]
fn normalized_file_mode(_tar_path: &str, meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    if meta.permissions().mode() & 0o111 != 0 {
        0o755
    } else {
        0o644
    }
}

#[cfg(not(unix))]
fn normalized_file_mode(tar_path: &str, _meta: &fs::Metadata) -> u32 {
    if tar_path.ends_with("/AppRun") || tar_path.contains("/usr/bin/") {
        0o755
    } else {
        0o644
    }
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
