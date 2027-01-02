//! Linux AppImage builder: constructs a compliant `<Product>.AppDir`, invokes
//! `appimagetool` or `uruntime` when available on PATH, and falls back cleanly
//! to a self-contained, static-first `.AppDir.tar.gz` archive on non-Linux hosts.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use draki_runtime::BundleFormat;
use flate2::Compression;

use crate::assets::{copy_file_clean, copy_path_recursive};
use crate::error::{BundlerError, Result};
use crate::linux::LinuxPackageAssets;
use crate::rsyncable::RsyncableGzipWriter;
use crate::runner::{arch_from_triple, find_tool};
use crate::{BundleArtifact, BundleOptions};

/// Builds a Linux `.AppImage` (or `.AppDir` + `.AppDir.tar.gz` when `appimagetool`/`uruntime` is absent).
pub fn build_appimage(
    options: &BundleOptions,
    assets: &LinuxPackageAssets<'_>,
) -> Result<BundleArtifact> {
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
    let resolved_resources = crate::assets::resolve_bundle_entries(
        &options.project_dir,
        &options.config.resources,
        "resource",
    )?;

    if !options.binary_path.is_file() {
        return Err(BundlerError::MissingBinary {
            path: options.binary_path.clone(),
        });
    }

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
    copy_file_clean(&options.binary_path, &bin_dest)?;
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

    for (name, src) in &resolved_resources {
        copy_path_recursive(src, &app_dir.join("usr").join("share").join(bin).join(name))?;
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
    let encoder = RsyncableGzipWriter::new(
        BufWriter::with_capacity(64 * 1024, file),
        Compression::default(),
    );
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

fn appdir_entry_tier(is_root: bool, is_usr_dir: bool, name: &str) -> u8 {
    if is_root {
        // Place `usr/` last so root icons, `.desktop`, and `AppRun` precede `usr/bin/<bin>`.
        u8::from(name == "usr")
    } else if is_usr_dir {
        // Inside `usr/`, place static `share/**` before changing `bin/<bin>`.
        match name {
            "share" => 0,
            "bin" => 2,
            _ => 1,
        }
    } else {
        0
    }
}

fn append_appdir_path_sorted<W: io::Write>(
    tar: &mut tar::Builder<W>,
    src: &Path,
    tar_path: &str,
    tarball_path: &Path,
    root: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, classify_within, cmp_os_str_deterministic};

    match classify_within(root, src, stack)? {
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                return Ok(());
            }
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_mode(0o777);
            header.set_size(0);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_cksum();
            tar.append_link(&mut header, tar_path, &link_target)
                .map_err(|err| BundlerError::io(tarball_path, err))
        }
        ClassifiedPath::Dir => {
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
            tar.append_data(&mut header, &dir_path, io::empty())
                .map_err(|err| BundlerError::io(tarball_path, err))?;

            let is_root = src == root;
            let is_usr_dir = src.parent() == Some(root)
                && src.file_name().and_then(|s| s.to_str()) == Some("usr");

            let mut entries: Vec<_> = fs::read_dir(src)
                .map_err(|err| BundlerError::io(src, err))?
                .collect::<io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(src, err))?;
            entries.sort_by(|a, b| {
                let a_name = a.file_name();
                let b_name = b.file_name();
                let a_lossy = a_name.to_string_lossy();
                let b_lossy = b_name.to_string_lossy();
                appdir_entry_tier(is_root, is_usr_dir, &a_lossy)
                    .cmp(&appdir_entry_tier(is_root, is_usr_dir, &b_lossy))
                    .then_with(|| cmp_os_str_deterministic(&a_name, &b_name))
            });
            for entry in entries {
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                let child_tar = format!("{dir_path}{}", entry.file_name().to_string_lossy());
                append_appdir_path_sorted(tar, &child_src, &child_tar, tarball_path, root, stack)?;
            }
            stack.pop();
            Ok(())
        }
        ClassifiedPath::File => {
            stack.pop();
            let file = File::open(src).map_err(|err| BundlerError::io(src, err))?;
            let opened_meta = file.metadata().map_err(|err| BundlerError::io(src, err))?;
            let len = opened_meta.len();
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(normalized_file_mode(tar_path, &opened_meta));
            header.set_size(len);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_cksum();
            tar.append_data(&mut header, tar_path, file.take(len))
                .map_err(|err| BundlerError::io(tarball_path, err))
        }
    }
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
