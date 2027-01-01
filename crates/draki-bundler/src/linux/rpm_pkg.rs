//! Pure-Rust RPM package builder using `rpm` with gzip payload compression.

use std::fs;
use std::path::{Path, PathBuf};

use rpm::{BuildConfig, CompressionType, Dependency, FileOptions, PackageBuilder};

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::linux::{LinuxPackageAssets, rpm_arch_from_triple, sanitize_linux_package_name};

/// Builds an `.rpm` package containing the binary, `.desktop` file, and PNG icons in pure Rust.
pub fn build_rpm_package(
    options: &BundleOptions,
    assets: &LinuxPackageAssets<'_>,
) -> Result<PathBuf> {
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;

    let pkg_name = sanitize_linux_package_name(&options.binary_name);
    let identifier = options.config.resolved_identifier(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = rpm_arch_from_triple(&options.target_triple);
    let license = options.config.linux.license.as_deref().unwrap_or("MIT");
    let summary = options.config.resolved_description(&options.binary_name);

    let binary_bytes = fs::read(&options.binary_path)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;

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
        FileOptions::new(format!("/usr/share/applications/{identifier}.desktop"))
            .permissions(0o644),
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
    let root = if fs::symlink_metadata(src)
        .map(|meta| meta.is_dir() && !meta.file_type().is_symlink())
        .unwrap_or(false)
    {
        src.to_path_buf()
    } else {
        src.parent().unwrap_or(src).to_path_buf()
    };
    add_resource_recursive_inner(builder, src, dst, &root, &mut Vec::new())
}

fn add_resource_recursive_inner(
    builder: &mut PackageBuilder,
    src: &Path,
    dst: &str,
    root: &Path,
    stack: &mut Vec<std::path::PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, bundled_file_mode, classify_within};
    match classify_within(root, src, stack)? {
        ClassifiedPath::Dir => {
            let mut entries: Vec<_> = fs::read_dir(src)
                .map_err(|err| BundlerError::io(src, err))?
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(src, err))?;
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                let child_dst = format!("{dst}/{}", entry.file_name().to_string_lossy());
                add_resource_recursive_inner(builder, &child_src, &child_dst, root, stack)?;
            }
            stack.pop();
        }
        ClassifiedPath::File => {
            stack.pop();
            let meta = fs::symlink_metadata(src).map_err(|err| BundlerError::io(src, err))?;
            let data = fs::read(src).map_err(|err| BundlerError::io(src, err))?;
            builder.with_file_contents(
                data,
                FileOptions::new(dst).permissions(
                    u16::try_from(bundled_file_mode(&meta)).expect("file mode fits in u16"),
                ),
            )?;
        }
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if !crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                add_resource_recursive_inner(builder, &resolved, dst, root, stack)?;
            }
        }
    }
    Ok(())
}
