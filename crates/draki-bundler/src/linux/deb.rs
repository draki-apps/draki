//! Pure-Rust Debian `.deb` archive builder using `ar`, `tar`, and rsyncable gzip.

use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use flate2::Compression;

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::linux::{LinuxPackageAssets, deb_arch_from_triple, sanitize_linux_package_name};
use crate::rsyncable::RsyncableGzipWriter;

/// Builds a Debian `.deb` package (`debian-binary`, `control.tar.gz`, `data.tar.gz`) in pure Rust.
pub fn build_deb_package(
    options: &BundleOptions,
    assets: &LinuxPackageAssets<'_>,
) -> Result<PathBuf> {
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;

    let pkg_name = sanitize_linux_package_name(&options.binary_name);
    let identifier = options.config.resolved_identifier(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = deb_arch_from_triple(&options.target_triple);

    let binary_bytes = fs::read(&options.binary_path)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;

    let (data_tar_gz, installed_bytes) =
        build_data_tar_gz(options, &identifier, &binary_bytes, assets)?;
    let installed_kib = installed_bytes.div_ceil(1024).max(1);

    let control_text = render_control_file(options, &pkg_name, &version, arch, installed_kib);
    let control_tar_gz = build_control_tar_gz(&control_text)?;

    let deb_dir = options.out_dir.join("deb");
    fs::create_dir_all(&deb_dir).map_err(|err| BundlerError::io(&deb_dir, err))?;
    let deb_path = deb_dir.join(format!("{pkg_name}_{version}_{arch}.deb"));

    let out_file = File::create(&deb_path).map_err(|err| BundlerError::io(&deb_path, err))?;
    let mut ar_builder = ar::Builder::new(out_file);

    append_ar_entry(&mut ar_builder, b"debian-binary", b"2.0\n", &deb_path)?;
    append_ar_entry(
        &mut ar_builder,
        b"control.tar.gz",
        &control_tar_gz,
        &deb_path,
    )?;
    append_ar_entry(&mut ar_builder, b"data.tar.gz", &data_tar_gz, &deb_path)?;

    Ok(deb_path)
}

fn append_ar_entry<W: std::io::Write>(
    builder: &mut ar::Builder<W>,
    name: &[u8],
    data: &[u8],
    path_for_err: &Path,
) -> Result<()> {
    let mut header = ar::Header::new(name.to_vec(), data.len() as u64);
    header.set_mode(0o100644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    builder
        .append(&header, Cursor::new(data))
        .map_err(|err| BundlerError::io(path_for_err, err))
}

fn build_control_tar_gz(control_text: &str) -> Result<Vec<u8>> {
    let encoder = RsyncableGzipWriter::new(Vec::new(), Compression::default());
    let mut tar = tar::Builder::new(encoder);
    append_tar_file(&mut tar, "./control", control_text.as_bytes(), 0o644)?;
    let encoder = tar
        .into_inner()
        .map_err(|err| BundlerError::io("control.tar.gz", err))?;
    encoder
        .finish()
        .map_err(|err| BundlerError::io("control.tar.gz", err))
}

fn build_data_tar_gz(
    options: &BundleOptions,
    identifier: &str,
    binary_bytes: &[u8],
    assets: &LinuxPackageAssets<'_>,
) -> Result<(Vec<u8>, u64)> {
    let encoder = RsyncableGzipWriter::new(Vec::new(), Compression::default());
    let mut tar = tar::Builder::new(encoder);
    let mut total_bytes: u64 = 0;

    let bin = &options.binary_name;

    // Directory entries for static assets first (`./usr/share/**`), placing changing
    // `./usr/bin/{bin}` at the tail of `data.tar.gz` to maximize FastCDC prefix reuse.
    for dir in [
        "./usr/",
        "./usr/share/",
        "./usr/share/applications/",
        "./usr/share/icons/",
        "./usr/share/icons/hicolor/",
        "./usr/share/icons/hicolor/256x256/",
        "./usr/share/icons/hicolor/256x256/apps/",
        "./usr/share/icons/hicolor/512x512/",
        "./usr/share/icons/hicolor/512x512/apps/",
    ] {
        append_tar_dir(&mut tar, dir)?;
    }

    let desktop_bytes = assets.desktop_entry.as_bytes();
    append_tar_file(
        &mut tar,
        &format!("./usr/share/applications/{identifier}.desktop"),
        desktop_bytes,
        0o644,
    )?;
    total_bytes += desktop_bytes.len() as u64;

    append_tar_file(
        &mut tar,
        &format!("./usr/share/icons/hicolor/256x256/apps/{bin}.png"),
        assets.icon_256,
        0o644,
    )?;
    total_bytes += assets.icon_256.len() as u64;

    append_tar_file(
        &mut tar,
        &format!("./usr/share/icons/hicolor/512x512/apps/{bin}.png"),
        assets.icon_512,
        0o644,
    )?;
    total_bytes += assets.icon_512.len() as u64;

    if !options.config.resources.is_empty() {
        let mut sorted_resources: Vec<(String, PathBuf)> =
            Vec::with_capacity(options.config.resources.len());
        for res in &options.config.resources {
            let src = if res.is_absolute() {
                res.clone()
            } else {
                options.project_dir.join(res)
            };
            let name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
                message: format!("resource path has no file name: {}", src.display()),
            })?;
            if crate::paths::is_macos_metadata_junk(name) {
                continue;
            }
            sorted_resources.push((format!("./usr/share/{bin}/{}", name.to_string_lossy()), src));
        }
        sorted_resources.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        if !sorted_resources.is_empty() {
            append_tar_dir(&mut tar, &format!("./usr/share/{bin}/"))?;
            for (tar_path, src) in sorted_resources {
                total_bytes += append_host_path_to_tar(&mut tar, &src, &tar_path)?;
            }
        }
    }

    append_tar_dir(&mut tar, "./usr/bin/")?;
    append_tar_file(&mut tar, &format!("./usr/bin/{bin}"), binary_bytes, 0o755)?;
    total_bytes += binary_bytes.len() as u64;

    let encoder = tar
        .into_inner()
        .map_err(|err| BundlerError::io("data.tar.gz", err))?;
    let bytes = encoder
        .finish()
        .map_err(|err| BundlerError::io("data.tar.gz", err))?;

    Ok((bytes, total_bytes))
}

fn append_tar_dir<W: std::io::Write>(tar: &mut tar::Builder<W>, path: &str) -> Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Directory);
    header.set_mode(0o755);
    header.set_size(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_cksum();
    tar.append_data(&mut header, path, std::io::empty())
        .map_err(|err| BundlerError::io(path, err))
}

fn append_tar_file<W: std::io::Write>(
    tar: &mut tar::Builder<W>,
    path: &str,
    data: &[u8],
    mode: u32,
) -> Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(mode);
    header.set_size(data.len() as u64);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_cksum();
    tar.append_data(&mut header, path, Cursor::new(data))
        .map_err(|err| BundlerError::io(path, err))
}

fn append_host_path_to_tar<W: std::io::Write>(
    tar: &mut tar::Builder<W>,
    src: &Path,
    tar_path: &str,
) -> Result<u64> {
    let root = if fs::symlink_metadata(src)
        .map(|meta| meta.is_dir() && !meta.file_type().is_symlink())
        .unwrap_or(false)
    {
        src.to_path_buf()
    } else {
        src.parent().unwrap_or(src).to_path_buf()
    };
    append_host_path_to_tar_inner(tar, src, tar_path, &root, &mut Vec::new())
}

fn append_host_path_to_tar_inner<W: std::io::Write>(
    tar: &mut tar::Builder<W>,
    src: &Path,
    tar_path: &str,
    root: &Path,
    stack: &mut Vec<std::path::PathBuf>,
) -> Result<u64> {
    use crate::paths::{ClassifiedPath, bundled_file_mode, classify_within};
    match classify_within(root, src, stack)? {
        ClassifiedPath::Dir => {
            let dir_path = if tar_path.ends_with('/') {
                tar_path.to_string()
            } else {
                format!("{tar_path}/")
            };
            append_tar_dir(tar, &dir_path)?;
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
            let mut total = 0u64;
            for entry in entries {
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                let child_tar = format!("{dir_path}{}", entry.file_name().to_string_lossy());
                total += append_host_path_to_tar_inner(tar, &child_src, &child_tar, root, stack)?;
            }
            stack.pop();
            Ok(total)
        }
        ClassifiedPath::File => {
            stack.pop();
            let meta = fs::symlink_metadata(src).map_err(|err| BundlerError::io(src, err))?;
            let data = fs::read(src).map_err(|err| BundlerError::io(src, err))?;
            append_tar_file(tar, tar_path, &data, bundled_file_mode(&meta))?;
            Ok(data.len() as u64)
        }
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                return Ok(0);
            }
            append_host_path_to_tar_inner(tar, &resolved, tar_path, root, stack)
        }
    }
}

fn render_control_file(
    options: &BundleOptions,
    pkg_name: &str,
    version: &str,
    arch: &str,
    installed_kib: u64,
) -> String {
    let maintainer = options.config.linux.maintainer.clone().unwrap_or_else(|| {
        format!(
            "{} <maintainers@draki.dev>",
            options.config.resolved_publisher()
        )
    });
    let section = options.config.linux.section.as_deref().unwrap_or("utils");
    let priority = options
        .config
        .linux
        .priority
        .as_deref()
        .unwrap_or("optional");
    let description = control_field(&options.config.resolved_description(&options.binary_name));
    let pkg_name = control_field(pkg_name);
    let version = control_field(version);
    let arch = control_field(arch);
    let maintainer = control_field(&maintainer);
    let section = control_field(section);
    let priority = control_field(priority);

    let mut out = format!(
        "Package: {pkg_name}\n\
         Version: {version}\n\
         Architecture: {arch}\n\
         Maintainer: {maintainer}\n\
         Installed-Size: {installed_kib}\n\
         Section: {section}\n\
         Priority: {priority}\n"
    );

    if !options.config.linux.depends.is_empty() {
        let depends = options
            .config
            .linux
            .depends
            .iter()
            .map(|dep| control_field(dep))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str("Depends: ");
        out.push_str(&depends);
        out.push('\n');
    }
    if let Some(homepage) = &options.config.homepage {
        let homepage = control_field(homepage);
        out.push_str(&format!("Homepage: {homepage}\n"));
    }

    out.push_str(&format!("Description: {description}\n"));
    out
}

fn control_field(value: &str) -> String {
    crate::paths::strip_line_breaks(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BundleConfig, BundleOptions, LinuxBundleConfig};
    use draki_runtime::{PluginBundleMetadata, TargetPlatform};

    #[test]
    fn every_control_field_strips_line_breaks() {
        let options = BundleOptions {
            project_dir: PathBuf::from("."),
            binary_path: PathBuf::from("bin"),
            binary_name: "demo".to_string(),
            out_dir: PathBuf::from("out"),
            target_triple: "x86_64-unknown-linux-gnu".to_string(),
            target_platform: TargetPlatform::Linux,
            formats: Vec::new(),
            config: BundleConfig {
                homepage: Some("https://example.test\nInjected: yes".to_string()),
                linux: LinuxBundleConfig {
                    maintainer: Some("Mallory\n <evil@example.test>".to_string()),
                    section: Some("utils\nextra".to_string()),
                    priority: Some("optional\rhigh".to_string()),
                    depends: vec!["libc6\nmalicious".to_string()],
                    ..LinuxBundleConfig::default()
                },
                ..BundleConfig::default()
            },
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: None,
        };
        let control = render_control_file(&options, "demo\napp", "1.2.3\r\n0", "amd64", 12);
        assert!(!control.contains('\r'));
        assert!(control.contains("Package: demo app\n"));
        assert!(control.contains("Version: 1.2.3  0\n"));
        assert!(control.contains("Maintainer: Mallory  <evil@example.test>\n"));
        assert!(control.contains("Section: utils extra\n"));
        assert!(control.contains("Priority: optional high\n"));
        assert!(control.contains("Depends: libc6 malicious\n"));
        assert!(control.contains("Homepage: https://example.test Injected: yes\n"));
        assert!(
            !control
                .lines()
                .any(|line| line.contains("Injected:") && !line.starts_with("Homepage:"))
        );
    }
}
