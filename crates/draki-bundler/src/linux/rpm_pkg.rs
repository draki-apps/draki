//! Pure-Rust RPM package builder using `rpm` with gzip payload compression.

use std::fs;
use std::path::{Path, PathBuf};

use rpm::{BuildConfig, CompressionType, Dependency, FileOptions, PackageBuilder};

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::linux::{LinuxPackageAssets, rpm_arch_from_triple, sanitize_linux_package_name};

/// Builds an `.rpm` package containing the binary, `.desktop` file, and PNG icons in pure Rust.
pub fn build_rpm_package(options: &BundleOptions, assets: &LinuxPackageAssets<'_>) -> Result<PathBuf> {
    let pkg_name = sanitize_linux_package_name(&options.binary_name);
    let identifier = options.config.resolved_identifier(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = rpm_arch_from_triple(&options.target_triple);
    let license = options
        .config
        .linux
        .license
        .as_deref()
        .unwrap_or("MIT");
    let summary = options.config.resolved_description(&options.binary_name);

    let binary_bytes =
        fs::read(&options.binary_path).map_err(|err| BundlerError::io(&options.binary_path, err))?;

    let build_config = BuildConfig::default().compression(CompressionType::Gzip);
    let mut builder = PackageBuilder::new(&pkg_name, &version, license, arch, &summary);
    builder
        .using_config(build_config)
        .release("1")
        .description(summary)
        .vendor(options.config.resolved_publisher());

    if let Some(homepage) = &options.config.homepage {
        builder.url(homepage.clone());
    }
    for dep in &options.config.linux.depends {
        builder.requires(Dependency::any(dep.clone()));
    }

    let bin = &options.binary_name;
    builder.with_file_contents(
        binary_bytes,
        FileOptions::new(format!("/usr/bin/{bin}")).permissions(0o755),
    )?;
    builder.with_file_contents(
        assets.desktop_entry.as_bytes(),
        FileOptions::new(format!("/usr/share/applications/{identifier}.desktop")).permissions(0o644),
    )?;
    builder.with_file_contents(
        assets.icon_256,
        FileOptions::new(format!("/usr/share/icons/hicolor/256x256/apps/{bin}.png"))
            .permissions(0o644),
    )?;
    builder.with_file_contents(
        assets.icon_512,
        FileOptions::new(format!("/usr/share/icons/hicolor/512x512/apps/{bin}.png"))
            .permissions(0o644),
    )?;

    for res in &options.config.resources {
        let src = if res.is_absolute() {
            res.clone()
        } else {
            options.project_dir.join(res)
        };
        let name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("resource path has no file name: {}", src.display()),
        })?;
        add_resource_recursive(
            &mut builder,
            &src,
            &format!("/usr/share/{bin}/{}", name.to_string_lossy()),
        )?;
    }

    let rpm_dir = options.out_dir.join("rpm");
    fs::create_dir_all(&rpm_dir).map_err(|err| BundlerError::io(&rpm_dir, err))?;
    let rpm_path = rpm_dir.join(format!("{pkg_name}-{version}-1.{arch}.rpm"));

    let pkg = builder.build()?;
    pkg.write_file(&rpm_path)?;

    Ok(rpm_path)
}

fn add_resource_recursive(builder: &mut PackageBuilder, src: &Path, dst: &str) -> Result<()> {
    let meta = fs::metadata(src).map_err(|err| BundlerError::io(src, err))?;
    if meta.is_dir() {
        for entry in fs::read_dir(src).map_err(|err| BundlerError::io(src, err))? {
            let entry = entry.map_err(|err| BundlerError::io(src, err))?;
            let child_dst = format!("{dst}/{}", entry.file_name().to_string_lossy());
            add_resource_recursive(builder, &entry.path(), &child_dst)?;
        }
    } else {
        let data = fs::read(src).map_err(|err| BundlerError::io(src, err))?;
        builder.with_file_contents(data, FileOptions::new(dst).permissions(0o644))?;
    }
    Ok(())
}
