//! macOS `.dmg` disk image packager: native `hdiutil create -format UDZO` on macOS hosts
//! with a pure-Rust `fstool` + `udif` cross-compilation fallback.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use memmap2::MmapOptions;
use tempfile::TempDir;
use udif::{CompressionMethod, DmgWriter};

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::macos::ds_store::{DmgWindowLayout, generate_ds_store};
use crate::macos::hfs::{HfsImageRequest, build_hfs_image};
use crate::runner::arch_from_triple;

const UDIF_KOLY_TRAILER_LEN: u64 = 512;
const UDIF_KOLY_IMAGE_VARIANT_OFFSET: usize = 488;
/// `kUDIFPartitionImageType` (2): single unpartitioned filesystem volume (`blkx` ID `0`),
/// matching `hdiutil create -layout NONE -format UDZO`. `udif` writes `1` (`kUDIFDeviceImageType`),
/// which causes macOS `CUDIFDiskImage` to look up `blkx` ID `-1` and fail with `Error -192`.
const UDIF_PARTITION_IMAGE_VARIANT: u32 = 2;

#[cfg(target_os = "macos")]
const HDIUTIL_MAX_ATTEMPTS: u32 = 5;
#[cfg(target_os = "macos")]
const HDIUTIL_INITIAL_BACKOFF_MS: u64 = 200;

/// Packages an existing `.app` bundle into a compressed, mountable UDIF `.dmg` image.
///
/// On macOS hosts when `hdiutil` is available on the configured tool search path, prefers native
/// `hdiutil create -format UDZO` over an xattr-free staging folder containing `<Product>.app`,
/// `/Applications`, `.DS_Store`, and `.VolumeIcon.icns`. Otherwise (Linux/Windows cross-builds or
/// hermetic builds without external tools), builds a pure-Rust HFS+ + UDIF `.dmg` with
/// `kUDIFPartitionImageType` trailer metadata.
pub fn build_dmg_bundle(
    options: &BundleOptions,
    app_dir: &Path,
    volume_icon_icns: Option<&[u8]>,
) -> Result<PathBuf> {
    let spec = DmgBuildSpec::resolve(options, app_dir)?;
    fs::create_dir_all(&spec.dmg_dir).map_err(|err| BundlerError::io(&spec.dmg_dir, err))?;

    #[cfg(target_os = "macos")]
    if let Some(hdiutil) = crate::runner::find_tool("hdiutil", options.tool_search_paths.as_deref())
    {
        match build_dmg_with_hdiutil(&hdiutil, options, app_dir, volume_icon_icns, &spec) {
            Ok(HdiutilOutcome::Created) => return Ok(spec.dmg_path),
            Ok(HdiutilOutcome::DeviceUnavailableFallback) => {}
            Err(err) => return Err(err),
        }
    }

    build_dmg_pure_rust_with_spec(options, app_dir, volume_icon_icns, &spec)?;
    Ok(spec.dmg_path)
}

/// Builds a compressed `.dmg` using only pure-Rust HFS+ (`fstool`) and UDIF (`udif`) writers,
/// patching the UDIF `koly` trailer `image_variant` to `kUDIFPartitionImageType` (`2`) so macOS
/// `hdiutil verify` and `hdiutil attach` mount cross-compiled images without `Error -192`.
pub fn build_dmg_pure_rust(
    options: &BundleOptions,
    app_dir: &Path,
    volume_icon_icns: Option<&[u8]>,
) -> Result<PathBuf> {
    let spec = DmgBuildSpec::resolve(options, app_dir)?;
    fs::create_dir_all(&spec.dmg_dir).map_err(|err| BundlerError::io(&spec.dmg_dir, err))?;
    build_dmg_pure_rust_with_spec(options, app_dir, volume_icon_icns, &spec)?;
    Ok(spec.dmg_path)
}

struct DmgBuildSpec {
    version: String,
    arch: String,
    volume_name: String,
    app_entry_name: String,
    dmg_dir: PathBuf,
    dmg_path: PathBuf,
}

impl DmgBuildSpec {
    fn resolve(options: &BundleOptions, app_dir: &Path) -> Result<Self> {
        crate::validate_bundle_identity(options)?;
        let product_name = options.config.resolved_product_name(&options.binary_name);
        let version = options.config.resolved_version();
        let arch = arch_from_triple(&options.target_triple).to_string();
        let volume_name = options
            .config
            .macos
            .volume_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| product_name.clone());
        crate::paths::validate_macos_volume_name(&volume_name)?;
        let app_entry_name = app_dir
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| BundlerError::InvalidConfig {
                message: format!("invalid .app bundle path: {}", app_dir.display()),
            })?
            .to_string();
        crate::paths::validate_bundle_component("app_entry_name", &app_entry_name)?;
        let dmg_dir = options.out_dir.join("dmg");
        let dmg_path = dmg_dir.join(format!("{product_name}_{version}_{arch}.dmg"));

        Ok(Self {
            version,
            arch,
            volume_name,
            app_entry_name,
            dmg_dir,
            dmg_path,
        })
    }
}

fn build_dmg_window_ds_store(options: &BundleOptions, app_entry_name: &str) -> Result<Vec<u8>> {
    let layout = DmgWindowLayout::standard(
        app_entry_name,
        options.config.macos.dmg_window_width.unwrap_or(600),
        options.config.macos.dmg_window_height.unwrap_or(400),
        options.config.macos.dmg_icon_size.unwrap_or(128),
    );
    generate_ds_store(&layout)
}

fn build_dmg_pure_rust_with_spec(
    options: &BundleOptions,
    app_dir: &Path,
    volume_icon_icns: Option<&[u8]>,
    spec: &DmgBuildSpec,
) -> Result<()> {
    let ds_store_bytes = build_dmg_window_ds_store(options, &spec.app_entry_name)?;

    let hfs_dir = TempDir::new().map_err(|err| BundlerError::io("hfs-temp", err))?;
    let hfs_path = hfs_dir.path().join("volume.hfs");
    let volume_seed = format!(
        "{}:{}:{}",
        options.config.resolved_identifier(&options.binary_name),
        spec.version,
        spec.arch
    );

    build_hfs_image(
        &HfsImageRequest {
            volume_name: &spec.volume_name,
            app_dir,
            app_entry_name: &spec.app_entry_name,
            ds_store_bytes: &ds_store_bytes,
            volume_icon_icns,
            volume_seed: &volume_seed,
        },
        &hfs_path,
    )?;

    let hfs_file = File::open(&hfs_path).map_err(|err| BundlerError::io(&hfs_path, err))?;
    let hfs_len = hfs_file
        .metadata()
        .map_err(|err| BundlerError::io(&hfs_path, err))?
        .len();
    // SAFETY: `hfs_file` is a freshly finalized private temp image inside `hfs_dir` that is not
    // modified while UDIF compresses its 1 MiB blocks; read-only mmap avoids multi-hundred-MiB heap spikes.
    let hfs_mmap = if hfs_len > 0 {
        Some(
            unsafe { MmapOptions::new().map(&hfs_file) }
                .map_err(|err| BundlerError::io(&hfs_path, err))?,
        )
    } else {
        None
    };

    let mut writer = DmgWriter::create(&spec.dmg_path)?
        .compression(CompressionMethod::Zlib)
        .compression_level(6);
    writer.add_partition("Apple_HFS", hfs_mmap.as_deref().unwrap_or(&[]))?;
    writer.finish()?;

    patch_udif_single_volume_variant(&spec.dmg_path)?;
    Ok(())
}

fn patch_udif_single_volume_variant(dmg_path: &Path) -> Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(dmg_path)
        .map_err(|err| BundlerError::io(dmg_path, err))?;
    let len = file
        .metadata()
        .map_err(|err| BundlerError::io(dmg_path, err))?
        .len();
    if len < UDIF_KOLY_TRAILER_LEN {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "UDIF image too short ({len} bytes) at {}",
                dmg_path.display()
            ),
        });
    }
    let trailer_start = len - UDIF_KOLY_TRAILER_LEN;
    file.seek(SeekFrom::Start(trailer_start))
        .map_err(|err| BundlerError::io(dmg_path, err))?;
    let mut koly = [0u8; 4];
    file.read_exact(&mut koly)
        .map_err(|err| BundlerError::io(dmg_path, err))?;
    if &koly != b"koly" {
        return Err(BundlerError::InvalidConfig {
            message: format!("missing UDIF koly trailer in {}", dmg_path.display()),
        });
    }
    file.seek(SeekFrom::Start(
        trailer_start + UDIF_KOLY_IMAGE_VARIANT_OFFSET as u64,
    ))
    .map_err(|err| BundlerError::io(dmg_path, err))?;
    file.write_all(&UDIF_PARTITION_IMAGE_VARIANT.to_be_bytes())
        .map_err(|err| BundlerError::io(dmg_path, err))?;
    file.sync_all()
        .map_err(|err| BundlerError::io(dmg_path, err))?;
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HdiutilOutcome {
    Created,
    DeviceUnavailableFallback,
}

#[cfg(target_os = "macos")]
fn build_dmg_with_hdiutil(
    hdiutil: &Path,
    options: &BundleOptions,
    app_dir: &Path,
    volume_icon_icns: Option<&[u8]>,
    spec: &DmgBuildSpec,
) -> Result<HdiutilOutcome> {
    use std::time::Duration;

    let stage_dir = TempDir::new().map_err(|err| BundlerError::io(&spec.dmg_dir, err))?;
    prepare_hdiutil_stage_dir(options, app_dir, volume_icon_icns, spec, stage_dir.path())?;

    run_hdiutil_create_with_retries(
        hdiutil,
        stage_dir.path(),
        spec,
        Duration::from_millis(HDIUTIL_INITIAL_BACKOFF_MS),
    )
}

#[cfg(any(target_os = "macos", test))]
fn scrub_stray_volume_icons(root: &Path) -> Result<()> {
    let meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(BundlerError::io(root, err)),
    };
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if !meta.is_dir() {
        if root
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name == ".VolumeIcon.icns")
        {
            fs::remove_file(root).map_err(|err| BundlerError::io(root, err))?;
        }
        return Ok(());
    }
    for entry in fs::read_dir(root).map_err(|err| BundlerError::io(root, err))? {
        let entry = entry.map_err(|err| BundlerError::io(root, err))?;
        let child = entry.path();
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name == ".VolumeIcon.icns")
        {
            let child_meta =
                fs::symlink_metadata(&child).map_err(|err| BundlerError::io(&child, err))?;
            if child_meta.is_dir() && !child_meta.file_type().is_symlink() {
                fs::remove_dir_all(&child).map_err(|err| BundlerError::io(&child, err))?;
            } else {
                fs::remove_file(&child).map_err(|err| BundlerError::io(&child, err))?;
            }
        } else {
            scrub_stray_volume_icons(&child)?;
        }
    }
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn prepare_hdiutil_stage_dir(
    options: &BundleOptions,
    app_dir: &Path,
    volume_icon_icns: Option<&[u8]>,
    spec: &DmgBuildSpec,
    stage_dir: &Path,
) -> Result<()> {
    let staged_app = stage_dir.join(&spec.app_entry_name);

    stage_app_for_dmg(options, app_dir, &staged_app)?;
    crate::macos::app::scrub_macos_metadata_junk(stage_dir)?;
    scrub_stray_volume_icons(&staged_app)?;

    #[cfg(unix)]
    {
        let apps_link = stage_dir.join("Applications");
        std::os::unix::fs::symlink("/Applications", &apps_link)
            .map_err(|err| BundlerError::io(&apps_link, err))?;
    }

    let ds_store_bytes = build_dmg_window_ds_store(options, &spec.app_entry_name)?;
    let ds_store_path = stage_dir.join(".DS_Store");
    fs::write(&ds_store_path, &ds_store_bytes)
        .map_err(|err| BundlerError::io(&ds_store_path, err))?;

    if let Some(icns) = volume_icon_icns
        && !icns.is_empty()
    {
        let vol_icon_path = stage_dir.join(".VolumeIcon.icns");
        fs::write(&vol_icon_path, icns).map_err(|err| BundlerError::io(&vol_icon_path, err))?;

        #[cfg(target_os = "macos")]
        if let Some(setfile) =
            crate::runner::find_tool("SetFile", options.tool_search_paths.as_deref())
        {
            use std::process::Command;
            let _ = Command::new(&setfile)
                .args(["-a", "V"])
                .arg(&vol_icon_path)
                .status();
            let _ = Command::new(&setfile)
                .args(["-a", "C"])
                .arg(stage_dir)
                .status();
        }
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn run_hdiutil_create_with_retries(
    hdiutil: &Path,
    stage_dir: &Path,
    spec: &DmgBuildSpec,
    initial_backoff: std::time::Duration,
) -> Result<HdiutilOutcome> {
    use std::process::Command;
    use std::thread;

    let mut backoff = initial_backoff;
    let mut attempt = 1u32;
    loop {
        if spec.dmg_path.exists() {
            fs::remove_file(&spec.dmg_path).map_err(|err| BundlerError::io(&spec.dmg_path, err))?;
        }

        let output = Command::new(hdiutil)
            .env("COPYFILE_DISABLE", "1")
            .env("COPY_EXTENDED_ATTRIBUTES_DISABLE", "1")
            .arg("create")
            .arg("-volname")
            .arg(&spec.volume_name)
            .arg("-srcfolder")
            .arg(stage_dir)
            .args([
                "-fs",
                "HFS+",
                "-format",
                "UDZO",
                "-imagekey",
                "zlib-level=9",
                "-ov",
            ])
            .arg(&spec.dmg_path)
            .output()
            .map_err(|err| BundlerError::io(hdiutil, err))?;

        if output.status.success() && spec.dmg_path.is_file() {
            return Ok(HdiutilOutcome::Created);
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        if is_hdiutil_device_unavailable(&stderr, &stdout) {
            let _ = fs::remove_file(&spec.dmg_path);
            return Ok(HdiutilOutcome::DeviceUnavailableFallback);
        }
        if attempt < HDIUTIL_MAX_ATTEMPTS && is_transient_hdiutil_busy(&stderr, &stdout) {
            if !backoff.is_zero() {
                thread::sleep(backoff);
            }
            backoff = backoff.saturating_mul(2);
            attempt += 1;
            continue;
        }

        let detail = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            stderr.trim().to_string()
        };
        return Err(BundlerError::CommandFailed {
            program: format!(
                "hdiutil create -volname {} -format UDZO {}",
                spec.volume_name,
                spec.dmg_path.display()
            ),
            status: output.status.to_string(),
            stderr: detail,
        });
    }
}

#[cfg(any(target_os = "macos", test))]
fn stage_app_for_dmg(options: &BundleOptions, app_dir: &Path, staged_app: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    if let Some(ditto) = crate::runner::find_tool("ditto", options.tool_search_paths.as_deref()) {
        use std::process::Command;
        let output = Command::new(&ditto)
            .env("COPYFILE_DISABLE", "1")
            .env("COPY_EXTENDED_ATTRIBUTES_DISABLE", "1")
            .args(["--noextattr", "--norsrc"])
            .arg(app_dir)
            .arg(staged_app)
            .output()
            .map_err(|err| BundlerError::io(&ditto, err))?;
        if !output.status.success() {
            return Err(BundlerError::CommandFailed {
                program: format!(
                    "ditto --noextattr --norsrc {} {}",
                    app_dir.display(),
                    staged_app.display()
                ),
                status: output.status.to_string(),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        return Ok(());
    }

    let _ = options;
    crate::assets::copy_path_recursive(app_dir, staged_app)
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn is_transient_hdiutil_busy(stderr: &str, stdout: &str) -> bool {
    let combined = format!("{stderr}\n{stdout}");
    let lower = combined.to_ascii_lowercase();
    lower.contains("resource busy")
        || lower.contains("device busy")
        || lower.contains("ebusy")
        || lower.contains("eagain")
        || lower.contains("try again")
        || lower.contains("couldn't eject")
        || lower.contains("could not eject")
        || lower.contains("49168")
        || lower.contains("-5341")
        || combined.contains('忙')
}

/// Detects sandboxed / container environments (such as `sandbox-exec`, Nix, or Bazel) where
/// macOS kernel `IOHDIXController` virtual disk creation returns `ENXIO` (`Device not configured`)
/// or `EPERM` (`Operation not permitted`), allowing clean fallback to pure-Rust HFS+ + UDIF.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn is_hdiutil_device_unavailable(stderr: &str, stdout: &str) -> bool {
    let combined = format!("{stderr}\n{stdout}");
    let lower = combined.to_ascii_lowercase();
    lower.contains("device not configured")
        || lower.contains("enxio")
        || lower.contains("operation not permitted")
        || combined.contains("设备未配置")
        || combined.contains("不允许的操作")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BundleConfig;
    use draki_runtime::{BundleFormat, PluginBundleMetadata, TargetPlatform};

    #[test]
    fn classifies_transient_hdiutil_resource_busy_errors_across_stderr_and_stdout() {
        assert!(is_transient_hdiutil_busy(
            "hdiutil: create failed - Resource busy",
            ""
        ));
        assert!(is_transient_hdiutil_busy(
            "",
            "hdiutil: couldn't eject \"disk4\" - error 49168"
        ));
        assert!(is_transient_hdiutil_busy("", "error -5341 (EBUSY)"));
        assert!(is_transient_hdiutil_busy(
            "hdiutil: create failed - 资源忙",
            ""
        ));
        assert!(!is_transient_hdiutil_busy(
            "hdiutil: create failed - No such file or directory",
            "exit 1"
        ));
    }

    #[test]
    fn patch_udif_single_volume_variant_rewrites_koly_offset_488_and_rejects_invalid_trailers() {
        let tmp = TempDir::new().expect("temp dir");

        let short_path = tmp.path().join("short.dmg");
        fs::write(&short_path, vec![0u8; 511]).unwrap();
        assert!(matches!(
            patch_udif_single_volume_variant(&short_path),
            Err(BundlerError::InvalidConfig { ref message }) if message.contains("too short")
        ));

        let bad_magic_path = tmp.path().join("bad-magic.dmg");
        fs::write(&bad_magic_path, vec![0xAAu8; 600]).unwrap();
        assert!(matches!(
            patch_udif_single_volume_variant(&bad_magic_path),
            Err(BundlerError::InvalidConfig { ref message })
                if message.contains("missing UDIF koly trailer")
        ));

        let valid_path = tmp.path().join("valid.dmg");
        let mut buf = vec![0x5Au8; 128 + 512];
        let trailer = &mut buf[128..];
        trailer[..4].copy_from_slice(b"koly");
        trailer[488..492].copy_from_slice(&1u32.to_be_bytes());
        let expected_before = trailer[..488].to_vec();
        let expected_after = trailer[492..].to_vec();
        fs::write(&valid_path, &buf).unwrap();

        patch_udif_single_volume_variant(&valid_path).unwrap();
        let patched = fs::read(&valid_path).unwrap();
        assert_eq!(&patched[..128], &[0x5Au8; 128]);
        assert_eq!(&patched[128..128 + 488], expected_before.as_slice());
        assert_eq!(&patched[128 + 488..128 + 492], &2u32.to_be_bytes());
        assert_eq!(&patched[128 + 492..], expected_after.as_slice());
    }

    #[test]
    fn hdiutil_staging_scrubs_app_detritus_and_stages_root_ds_store_and_volume_icon() {
        let tmp = TempDir::new().expect("temp dir");
        let app_src = tmp.path().join("Spark.app");
        fs::create_dir_all(app_src.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(app_src.join("Contents/Resources")).unwrap();
        fs::write(app_src.join("Contents/MacOS/spark"), b"bin").unwrap();
        fs::write(app_src.join("Contents/Info.plist"), b"<plist/>").unwrap();
        fs::write(
            app_src.join("Contents/Resources/AppIcon.icns"),
            b"icns\0\0\0\x08",
        )
        .unwrap();

        // Inject stray Finder / volume metadata inside `.app` that must be scrubbed.
        fs::write(app_src.join(".DS_Store"), b"stray-ds").unwrap();
        fs::write(app_src.join("Contents/._Info.plist"), b"appledouble").unwrap();
        fs::write(app_src.join(".VolumeIcon.icns"), b"stray-vol-icon").unwrap();

        let options = BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("spark"),
            binary_name: "spark".to_string(),
            out_dir: tmp.path().join("out"),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::Dmg],
            config: BundleConfig {
                product_name: Some("Spark".to_string()),
                version: Some("1.0.0".to_string()),
                ..BundleConfig::default()
            },
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        };
        let spec = DmgBuildSpec::resolve(&options, &app_src).unwrap();
        let stage_dir = tmp.path().join("stage");
        fs::create_dir_all(&stage_dir).unwrap();

        let icns_payload = b"icns\x00\x00\x00\x0cDATA";
        prepare_hdiutil_stage_dir(&options, &app_src, Some(icns_payload), &spec, &stage_dir)
            .expect("prepare hdiutil stage dir");

        assert!(!stage_dir.join("Spark.app/.DS_Store").exists());
        assert!(!stage_dir.join("Spark.app/Contents/._Info.plist").exists());
        assert!(!stage_dir.join("Spark.app/.VolumeIcon.icns").exists());
        assert!(
            stage_dir
                .join("Spark.app/Contents/Resources/AppIcon.icns")
                .is_file()
        );

        let root_ds = fs::read(stage_dir.join(".DS_Store")).expect("root .DS_Store staged");
        assert_eq!(&root_ds[..8], b"\x00\x00\x00\x01Bud1");
        assert_eq!(
            fs::read(stage_dir.join(".VolumeIcon.icns")).expect("root .VolumeIcon.icns staged"),
            icns_payload
        );
        #[cfg(unix)]
        assert_eq!(
            fs::read_link(stage_dir.join("Applications")).unwrap(),
            Path::new("/Applications")
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn hdiutil_retry_exhaustion_fails_after_max_attempts_without_sleeping() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::Duration;

        let tmp = TempDir::new().expect("temp dir");
        let stage = tmp.path().join("stage");
        fs::create_dir_all(&stage).unwrap();
        let attempts_file = tmp.path().join("attempts.txt");
        let mock_hdiutil = tmp.path().join("hdiutil");
        fs::write(
            &mock_hdiutil,
            format!(
                "#!/bin/sh\n\
                 n=0\n\
                 if [ -f '{}' ]; then n=$(cat '{}'); fi\n\
                 n=$((n + 1))\n\
                 printf '%s' \"$n\" > '{}'\n\
                 echo 'hdiutil: create failed - Resource busy' >&2\n\
                 exit 1\n",
                attempts_file.display(),
                attempts_file.display(),
                attempts_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&mock_hdiutil, fs::Permissions::from_mode(0o755)).unwrap();

        let spec = DmgBuildSpec {
            version: "0.3.0".to_string(),
            arch: "aarch64".to_string(),
            volume_name: "Draki Spark".to_string(),
            app_entry_name: "Draki Spark.app".to_string(),
            dmg_dir: tmp.path().to_path_buf(),
            dmg_path: tmp.path().join("out.dmg"),
        };

        let err = run_hdiutil_create_with_retries(&mock_hdiutil, &stage, &spec, Duration::ZERO)
            .expect_err("exhausted transient retries must return CommandFailed");
        assert!(matches!(
            err,
            BundlerError::CommandFailed { ref stderr, .. } if stderr.contains("Resource busy")
        ));
        assert_eq!(
            fs::read_to_string(&attempts_file).unwrap(),
            HDIUTIL_MAX_ATTEMPTS.to_string()
        );
    }
}
