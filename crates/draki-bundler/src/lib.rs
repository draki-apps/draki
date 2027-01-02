//! Cross-platform native and WebAssembly application bundler for Draki.
//!
//! Supports packaging across host operating systems:
//! - macOS: `.app` bundles (with inside-out Mach-O `codesign` on macOS hosts), clean `.app.tar.gz`
//!   updater archives, and compressed UDIF `.dmg` images (native `hdiutil create -format UDZO` on
//!   macOS hosts with a pure-Rust `fstool` + `udif` `kUDIFPartitionImageType` cross-compile fallback)
//! - Linux: `.deb`, `.rpm`, and `.AppImage` / `.AppDir`
//! - Windows: portable `.zip`, NSIS `.nsi` (`makensis`), and WiX v4 `.wxs` (`wix`)
//! - WebAssembly: static web distribution (`bundle/wasm/`)
//! - Optional updater manifest (`update-manifest.json`) hashed with `aws-lc-rs::digest::SHA256`

pub mod assets;
pub mod codemap;
pub mod config;
pub mod error;
pub mod linux;
pub mod macos;
pub mod paths;
pub mod rsyncable;
pub mod runner;
pub mod updater;
pub mod wasm;
pub mod windows;

use std::path::{Path, PathBuf};

use draki_runtime::{BundleFormat, EngineKind, PluginBundleMetadata, TargetPlatform};

pub use codemap::{
    MAX_CODEMAP_BYTES, SymbolArtifact, is_forbidden_bundle_resource, package_codemap_sidecar,
    validate_bundle_resources,
};
pub use config::{
    BuildRunner, BundleConfig, FileAssociation, LinuxBundleConfig, MacosBundleConfig,
    UpdaterBundleConfig, UpdaterSigningConfig, WasmBundleConfig, WindowsBundleConfig,
};
pub use error::{BundlerError, Result};
pub use macos::pack_app_tarball;
pub use rsyncable::{RsyncableDeflateWriter, RsyncableGzipWriter};
pub use runner::{
    BuildCommandSpec, BuildPlanInput, arch_from_triple, execute_build_step,
    execute_build_step_with_env, find_tool, host_target_triple, plan_build_command,
    resolve_built_binary_path, resolve_runner, resolve_target_triple,
};
pub use updater::{UpdateArtifactEntry, UpdateManifest, sha256_bytes, sha256_file};
pub use updater_plus::{BlockMap, BlockMapArtifact, ChunkerConfig, DownloadPlan, PlanOptions};

/// Request parameters for planning a compile + bundle pipeline via [`plan_bundle`].
#[derive(Debug, Clone)]
pub struct BundlePlanRequest {
    pub engine: EngineKind,
    pub target_dir: PathBuf,
    pub binary_name: String,
    pub host_triple: String,
    pub target: Option<String>,
    pub requested_formats: Option<Vec<BundleFormat>>,
    pub configured_formats: Vec<BundleFormat>,
    pub runner: BuildRunner,
    pub out_dir: Option<PathBuf>,
    pub explicit_binary: Option<PathBuf>,
    /// Project root containing `Cargo.toml`. Used to decide WASM `--lib` and the cdylib filename.
    pub project_dir: Option<PathBuf>,
    pub release: bool,
    /// Optional explicit Cargo profile override (e.g. `"wasm-release"`).
    pub profile: Option<String>,
    pub emit_updater_manifest: bool,
}

/// Validated execution plan produced by [`plan_bundle`] before compiling or packaging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundlePlan {
    pub engine: EngineKind,
    pub target_triple: String,
    pub target_platform: TargetPlatform,
    pub formats: Vec<BundleFormat>,
    pub build_command: Option<BuildCommandSpec>,
    pub binary_path: PathBuf,
    pub out_dir: PathBuf,
    pub emit_updater_manifest: bool,
}

/// Full input options for [`bundle_project`].
#[derive(Debug, Clone)]
pub struct BundleOptions {
    pub project_dir: PathBuf,
    pub binary_path: PathBuf,
    pub binary_name: String,
    pub out_dir: PathBuf,
    pub target_triple: String,
    pub target_platform: TargetPlatform,
    pub formats: Vec<BundleFormat>,
    pub config: BundleConfig,
    pub plugin_metadata: PluginBundleMetadata,
    pub no_sign: bool,
    pub emit_updater_manifest: bool,
    /// Optional explicit Ed25519 signing private key override (populated by CLI from
    /// `DRAKI_SIGNING_PRIVATE_KEY` rather than reading ambient env vars inside library code).
    pub signing_private_key: Option<String>,
    /// Optional explicit flat-asset-URL override (populated by CLI from
    /// `DRAKI_UPDATER_FLAT_URLS` rather than reading ambient env vars inside library code).
    pub flat_asset_urls: Option<bool>,
    /// Optional explicit directories to search for external packaging tools.
    /// When `None`, tools are looked up on ambient `PATH`; when `Some(dirs)`,
    /// only those directories are searched.
    pub tool_search_paths: Option<Vec<PathBuf>>,
}

impl Default for BundleOptions {
    fn default() -> Self {
        let triple = host_target_triple().to_string();
        let platform = TargetPlatform::from_triple(&triple).unwrap_or_else(TargetPlatform::current);
        Self {
            project_dir: PathBuf::new(),
            binary_path: PathBuf::new(),
            binary_name: String::new(),
            out_dir: PathBuf::new(),
            target_triple: triple,
            target_platform: platform,
            formats: Vec::new(),
            config: BundleConfig::default(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: false,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: None,
        }
    }
}

/// A single distributable artifact produced by [`bundle_project`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleArtifact {
    pub format: BundleFormat,
    pub path: PathBuf,
    pub notes: Vec<String>,
}

/// Complete output of [`bundle_project`] and [`bundle_project_with_codemap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleOutput {
    pub artifacts: Vec<BundleArtifact>,
    pub updater_manifest: Option<PathBuf>,
    pub symbol_artifact: Option<SymbolArtifact>,
}

/// Validates engine target/bundle capabilities and plans the exact compile + bundle pipeline.
pub fn plan_bundle(req: &BundlePlanRequest) -> Result<BundlePlan> {
    let (target_triple, target_platform) = resolve_target_triple(req.target.as_deref())?;

    if !req.engine.supports_target(target_platform) {
        return Err(BundlerError::EngineUnsupportedTarget {
            engine: req.engine,
            target: target_platform,
        });
    }

    let raw_formats = if let Some(explicit) = &req.requested_formats {
        explicit.clone()
    } else if !req.configured_formats.is_empty() {
        req.configured_formats
            .iter()
            .copied()
            .filter(|f| f.platform() == target_platform)
            .collect()
    } else {
        req.engine.default_bundles(target_platform).to_vec()
    };

    let formats = if raw_formats.is_empty() {
        req.engine.default_bundles(target_platform).to_vec()
    } else {
        dedup_preserve_order(raw_formats)
    };

    let supported = req.engine.supported_bundles(target_platform);
    for &format in &formats {
        if format.platform() != target_platform {
            return Err(BundlerError::IncompatibleBundleFormat {
                format,
                target: target_platform,
            });
        }
        if !supported.contains(&format) {
            return Err(BundlerError::EngineUnsupportedBundle {
                engine: req.engine,
                format,
                target: target_platform,
            });
        }
    }

    let (build_command, binary_path) = if let Some(explicit_bin) = &req.explicit_binary {
        (None, explicit_bin.clone())
    } else {
        let (build_lib, artifact_name) = wasm_build_layout(req, target_platform, &req.binary_name);
        let cmd = plan_build_command(&BuildPlanInput {
            target_dir: &req.target_dir,
            binary_name: &artifact_name,
            host_triple: &req.host_triple,
            target_triple: &target_triple,
            target_platform,
            requested_runner: req.runner,
            release: req.release,
            profile: req.profile.as_deref(),
            build_lib,
        });
        let expected_bin = cmd.expected_binary_path.clone();
        (Some(cmd), expected_bin)
    };

    let out_dir = req
        .out_dir
        .clone()
        .unwrap_or_else(|| req.target_dir.join("bundle").join(&target_triple));

    Ok(BundlePlan {
        engine: req.engine,
        target_triple,
        target_platform,
        formats,
        build_command,
        binary_path,
        out_dir,
        emit_updater_manifest: req.emit_updater_manifest,
    })
}

/// Packages a compiled binary into the requested platform bundles and optional updater manifest.
pub fn bundle_project(options: &BundleOptions) -> Result<BundleOutput> {
    bundle_project_with_codemap(options, None, true)
}

/// Packages a compiled binary into the requested platform bundles, optional sidecar CodeMap
/// symbol artifact (`<out_dir>/symbols/*.draki-codemap.json`), and optional updater manifest.
pub fn bundle_project_with_codemap(
    options: &BundleOptions,
    codemap_path: Option<&Path>,
    strip_abs_paths: bool,
) -> Result<BundleOutput> {
    validate_bundle_identity(options)?;
    codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
    codemap::validate_bundle_resources(&options.project_dir, &options.config.macos.frameworks)?;
    if let Some(public_dir) = &options.config.wasm.public_dir {
        codemap::validate_bundle_resources(&options.project_dir, std::slice::from_ref(public_dir))?;
    }
    if !options.binary_path.is_file() {
        return Err(BundlerError::MissingBinary {
            path: options.binary_path.clone(),
        });
    }

    let formats = dedup_preserve_order(options.formats.clone());
    if formats.is_empty() {
        return Err(BundlerError::InvalidConfig {
            message: "at least one bundle format must be requested".to_string(),
        });
    }

    for &format in &formats {
        if format.platform() != options.target_platform {
            return Err(BundlerError::IncompatibleBundleFormat {
                format,
                target: options.target_platform,
            });
        }
    }

    let prepared_codemap = codemap_path
        .map(|path| codemap::prepare_codemap_sidecar(path, &options.project_dir, strip_abs_paths))
        .transpose()?;

    let artifacts = match options.target_platform {
        TargetPlatform::Macos => macos::bundle_macos(options, &formats)?,
        TargetPlatform::Linux => linux::bundle_linux(options, &formats)?,
        TargetPlatform::Windows => windows::bundle_windows(options, &formats)?,
        TargetPlatform::Wasm => vec![wasm::bundle_wasm(options)?],
    };

    let symbol_artifact = prepared_codemap
        .map(|prepared| codemap::emit_prepared_codemap(prepared, options))
        .transpose()?;

    let updater_manifest = if options.emit_updater_manifest || options.config.updater.is_enabled() {
        Some(updater::write_update_manifest(options, &artifacts)?)
    } else {
        None
    };

    Ok(BundleOutput {
        artifacts,
        updater_manifest,
        symbol_artifact,
    })
}

fn dedup_preserve_order<T: Eq + Copy>(items: Vec<T>) -> Vec<T> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn wasm_build_layout(
    req: &BundlePlanRequest,
    target_platform: TargetPlatform,
    fallback_name: &str,
) -> (bool, String) {
    if target_platform != TargetPlatform::Wasm {
        return (false, fallback_name.to_string());
    }
    if let Some(project_dir) = req.project_dir.as_deref()
        && let Some(layout) = runner::inspect_wasm_cargo_layout(project_dir)
        && layout.build_lib
    {
        return (true, layout.artifact_name);
    }
    (false, fallback_name.to_string())
}

pub(crate) fn validate_bundle_identity(options: &BundleOptions) -> Result<()> {
    let product = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let identifier = options.config.resolved_identifier(&options.binary_name);
    paths::validate_bundle_component("productName", &product)?;
    paths::validate_bundle_component("version", &version)?;
    paths::validate_bundle_component("binary_name", &options.binary_name)?;
    paths::validate_bundle_component("identifier", &identifier)?;
    if let Some(volume_name) = options.config.macos.volume_name.as_deref() {
        paths::validate_macos_volume_name(volume_name)?;
    }
    for scheme in options
        .config
        .url_schemes
        .iter()
        .chain(options.plugin_metadata.macos_url_schemes.iter())
        .chain(options.plugin_metadata.windows_url_schemes.iter())
    {
        paths::validate_url_scheme(scheme)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::io::{Cursor, Read};

    use flate2::read::GzDecoder;
    use tempfile::TempDir;

    fn pseudo_payload(len: usize, seed: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut state = seed;
        let mut block = 0usize;
        while out.len() < len {
            if block.is_multiple_of(4) {
                let tag = format!("DRAKI_ASSET_SEGMENT_{block:06}_PIPELINE\0");
                out.extend_from_slice(tag.as_bytes());
            } else {
                for _ in 0..96 {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    out.push((state >> 56) as u8);
                }
            }
            block += 1;
        }
        out.truncate(len);
        out
    }

    #[test]
    fn static_first_changing_last_archive_ordering_across_macos_linux_and_windows() {
        let tmp = TempDir::new().expect("temp dir");
        let project_dir = tmp.path().join("project");
        let assets_dir = project_dir.join("assets");
        fs::create_dir_all(&assets_dir).unwrap();
        fs::write(
            assets_dir.join("01-fonts.bin"),
            pseudo_payload(16 * 1024, 0x1111),
        )
        .unwrap();
        fs::write(
            assets_dir.join("02-icons.svg"),
            b"<svg viewBox=\"0 0 24 24\"/>",
        )
        .unwrap();

        let bin_unix = project_dir.join("draki-order");
        let bin_win = project_dir.join("draki-order.exe");
        fs::write(&bin_unix, pseudo_payload(32 * 1024, 0x2222)).unwrap();
        fs::write(&bin_win, pseudo_payload(32 * 1024, 0x3333)).unwrap();

        let base_cfg = BundleConfig {
            identifier: Some("dev.draki.order".to_string()),
            product_name: Some("Draki Order".to_string()),
            version: Some("1.0.0".to_string()),
            resources: vec![PathBuf::from("assets")],
            updater: UpdaterBundleConfig {
                enabled: Some(true),
                pub_date: Some("2027-01-01T00:00:00Z".to_string()),
                ..UpdaterBundleConfig::default()
            },
            ..BundleConfig::default()
        };

        // 1. macOS: App + AppTarGz + Dmg via `bundle_project`, plus explicit `_CodeSignature` check.
        let mac_out = tmp.path().join("out-macos");
        let mac_res = bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: bin_unix.clone(),
            binary_name: "draki-order".to_string(),
            out_dir: mac_out.clone(),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg],
            config: base_cfg.clone(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .expect("macOS bundle with AppTarGz");

        assert_eq!(
            mac_res
                .artifacts
                .iter()
                .map(|a| a.format)
                .collect::<Vec<_>>(),
            vec![BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg,]
        );
        let manifest: UpdateManifest = serde_json::from_str(
            &fs::read_to_string(mac_res.updater_manifest.as_ref().unwrap()).unwrap(),
        )
        .unwrap();
        let primary = &manifest.platforms["aarch64-apple-darwin"];
        assert!(
            primary.url.ends_with(".app.tar.gz"),
            "AppTarGz must rank above Dmg in update-manifest.json: {}",
            primary.url
        );
        assert!(
            mac_out
                .join("macos/Draki Order_1.0.0_aarch64.app.tar.gz.blockmap")
                .is_file()
        );
        assert!(
            mac_out
                .join("dmg/Draki Order_1.0.0_aarch64.dmg.blockmap")
                .is_file()
        );

        // Inject synthetic `_CodeSignature/CodeResources` so cross-platform runs also verify
        // `_CodeSignature/**` is placed strictly last inside `.app.tar.gz`.
        let app_dir = &mac_res.artifacts[0].path;
        fs::create_dir_all(app_dir.join("Contents/_CodeSignature")).unwrap();
        fs::write(
            app_dir.join("Contents/_CodeSignature/CodeResources"),
            b"<plist><dict/></plist>",
        )
        .unwrap();
        let signed_tar = tmp.path().join("signed-order.app.tar.gz");
        pack_app_tarball(app_dir, &signed_tar).expect("pack_app_tarball with _CodeSignature");
        let mut mac_tar =
            tar::Archive::new(GzDecoder::new(File::open(&signed_tar).expect("open tar")));
        let mac_entries: Vec<String> = mac_tar
            .entries()
            .unwrap()
            .map(|e| {
                e.unwrap()
                    .path()
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        let last_res_idx = mac_entries
            .iter()
            .rposition(|p| p.contains("/Contents/Resources/"))
            .expect("Resources entries present");
        let plist_idx = mac_entries
            .iter()
            .position(|p| p.ends_with("/Contents/Info.plist"))
            .expect("Info.plist entry present");
        let macos_bin_idx = mac_entries
            .iter()
            .position(|p| p.ends_with("/Contents/MacOS/draki-order"))
            .expect("Contents/MacOS/<bin> entry present");
        let codesig_dir_idx = mac_entries
            .iter()
            .position(|p| p.contains("/Contents/_CodeSignature"))
            .expect("Contents/_CodeSignature entry present");
        assert!(
            last_res_idx < plist_idx
                && plist_idx < macos_bin_idx
                && macos_bin_idx < codesig_dir_idx,
            "expected Resources ({last_res_idx}) < Info.plist ({plist_idx}) < MacOS/<bin> ({macos_bin_idx}) < _CodeSignature ({codesig_dir_idx}) in {mac_entries:?}"
        );

        // 2. Linux `.deb` & `.rpm`: `/usr/share/{bin}/**` resources precede `/usr/bin/{bin}`.
        let linux_out = tmp.path().join("out-linux");
        let linux_res = bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: bin_unix,
            binary_name: "draki-order".to_string(),
            out_dir: linux_out,
            target_triple: "x86_64-unknown-linux-gnu".to_string(),
            target_platform: TargetPlatform::Linux,
            formats: vec![BundleFormat::Deb, BundleFormat::Rpm],
            config: base_cfg.clone(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .expect("Linux deb + rpm");

        let deb_bytes = fs::read(&linux_res.artifacts[0].path).unwrap();
        let mut ar_archive = ar::Archive::new(Cursor::new(&deb_bytes));
        let mut deb_paths = Vec::new();
        while let Some(entry_res) = ar_archive.next_entry() {
            let mut entry = entry_res.unwrap();
            if entry.header().identifier() == b"data.tar.gz" {
                let mut gz = Vec::new();
                entry.read_to_end(&mut gz).unwrap();
                let mut data_tar = tar::Archive::new(GzDecoder::new(Cursor::new(gz)));
                for t in data_tar.entries().unwrap() {
                    deb_paths.push(
                        t.unwrap()
                            .path()
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let deb_last_res = deb_paths
            .iter()
            .rposition(|p| p.contains("usr/share/draki-order/"))
            .expect("deb resources present");
        let deb_bin_idx = deb_paths
            .iter()
            .position(|p| p.ends_with("usr/bin/draki-order"))
            .expect("deb binary present");
        assert!(
            deb_last_res < deb_bin_idx,
            ".deb resources ({deb_last_res}) must precede ./usr/bin/draki-order ({deb_bin_idx}): {deb_paths:?}"
        );

        let mut parsed_rpm = rpm::Package::open(&linux_res.artifacts[1].path).expect("open rpm");
        parsed_rpm
            .check_digests()
            .expect("check repacked rpm digests")
            .result()
            .expect("repacked .rpm header and compressed payload SHA-256 digests must verify");
        assert_eq!(
            parsed_rpm
                .metadata
                .header
                .get_entry_data_as_string(rpm::IndexTag::RPMTAG_PAYLOADFLAGS)
                .expect("RPMTAG_PAYLOADFLAGS present"),
            "6"
        );

        let rpm_extract_dir = tmp.path().join("extracted-rpm");
        parsed_rpm
            .extract(&rpm_extract_dir)
            .expect("rpm::Package::extract must unpack repacked CPIO archive cleanly");
        assert_eq!(
            fs::read(rpm_extract_dir.join("usr/bin/draki-order")).unwrap(),
            pseudo_payload(32 * 1024, 0x2222)
        );
        assert_eq!(
            fs::read(rpm_extract_dir.join("usr/share/draki-order/assets/02-icons.svg")).unwrap(),
            b"<svg viewBox=\"0 0 24 24\"/>"
        );

        // Also verify uncompressed ALT payload digest (`RPMTAG_PAYLOADSHA256ALT`) and real SVR4
        // `070701` CPIO record structure + ordering.
        parsed_rpm
            .decompress_payload()
            .expect("decompress repacked rpm payload");
        parsed_rpm
            .check_digests()
            .expect("check decompressed rpm ALT digests")
            .result()
            .expect("repacked .rpm uncompressed payload ALT SHA-256 digest must verify");

        let cpio_bytes = &parsed_rpm.payload;
        let mut cpio_paths = Vec::new();
        let mut off = 0usize;
        let mut saw_trailer = false;
        while off < cpio_bytes.len() {
            let rem = &cpio_bytes[off..];
            if saw_trailer && rem.iter().all(|&b| b == 0) {
                break;
            }
            assert_eq!(
                &rem[..6],
                b"070701",
                "expected SVR4 newc CPIO magic at {off}"
            );
            let file_size =
                usize::from_str_radix(std::str::from_utf8(&rem[54..62]).unwrap(), 16).unwrap();
            let name_len =
                usize::from_str_radix(std::str::from_utf8(&rem[94..102]).unwrap(), 16).unwrap();
            let hdr_end = (110 + name_len + 3) & !3;
            let rec_end = hdr_end + ((file_size + 3) & !3);
            let name = std::str::from_utf8(&rem[110..110 + name_len - 1]).unwrap();
            off += rec_end;
            if name == "TRAILER!!!" {
                saw_trailer = true;
                break;
            }
            cpio_paths.push(name.to_string());
        }
        assert!(
            saw_trailer,
            "repacked RPM CPIO stream must end with TRAILER!!!"
        );
        let rpm_res_idx = cpio_paths
            .iter()
            .rposition(|p| p.contains("usr/share/draki-order/"))
            .expect("rpm cpio resource entry");
        let rpm_bin_idx = cpio_paths
            .iter()
            .position(|p| p.ends_with("usr/bin/draki-order"))
            .expect("rpm cpio binary entry");
        assert!(
            rpm_res_idx < rpm_bin_idx,
            ".rpm CPIO resources ({rpm_res_idx}) must precede /usr/bin/draki-order ({rpm_bin_idx}): {cpio_paths:?}"
        );

        // 3. Windows portable `.zip` (rsyncable DEFLATE) & NSIS `.nsi`: resources precede `.exe`.
        let win_out = tmp.path().join("out-win");
        let win_opts = BundleOptions {
            project_dir,
            binary_path: bin_win,
            binary_name: "draki-order".to_string(),
            out_dir: win_out.clone(),
            target_triple: "x86_64-pc-windows-msvc".to_string(),
            target_platform: TargetPlatform::Windows,
            formats: vec![BundleFormat::PortableZip],
            config: base_cfg,
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        };
        let win_res = bundle_project(&win_opts).expect("Windows portable zip");
        let mut zip_archive =
            zip::ZipArchive::new(File::open(&win_res.artifacts[0].path).unwrap()).unwrap();
        let mut zip_names = Vec::new();
        for idx in 0..zip_archive.len() {
            let entry = zip_archive.by_index(idx).unwrap();
            assert_eq!(entry.compression(), zip::CompressionMethod::Deflated);
            assert_eq!(entry.last_modified(), Some(zip::DateTime::default()));
            zip_names.push(entry.name().unwrap().into_owned());
        }
        assert_eq!(
            zip_names,
            vec![
                "Draki Order/assets/01-fonts.bin",
                "Draki Order/assets/02-icons.svg",
                "Draki Order/draki-order.exe",
            ]
        );

        let nsi = windows::generate_nsis_script(&win_opts, &win_out.join("nsis/setup.exe"));
        let nsi_res_pos = nsi.find("assets\"").expect("NSIS resource line");
        let nsi_exe_pos = nsi
            .find("File \"/oname=draki-order.exe\"")
            .expect("NSIS main executable line");
        assert!(
            nsi_res_pos < nsi_exe_pos,
            "NSIS resources ({nsi_res_pos}) must precede main executable ({nsi_exe_pos})"
        );
    }

    #[test]
    fn app_tar_gz_binary_only_update_exceeds_85_percent_fastcdc_chunk_reuse() {
        let tmp = TempDir::new().expect("temp dir");
        let project_dir = tmp.path().join("project");
        let assets_dir = project_dir.join("assets");
        fs::create_dir_all(&assets_dir).unwrap();

        // 2 MiB of static externalized resources + 128 KiB native binary.
        fs::write(
            assets_dir.join("hero-wallpaper.bin"),
            pseudo_payload(1024 * 1024, 0xA11C_E001),
        )
        .unwrap();
        fs::write(
            assets_dir.join("ui-font-pack.bin"),
            pseudo_payload(1024 * 1024, 0xB22D_F002),
        )
        .unwrap();

        let bin_v1 = project_dir.join("draki-app-v1");
        let bin_v2 = project_dir.join("draki-app-v2");
        fs::write(&bin_v1, pseudo_payload(128 * 1024, 0x1000_0001)).unwrap();
        // Completely recompiled main binary (different size + different bytes).
        fs::write(&bin_v2, pseudo_payload(132 * 1024, 0x2000_0002)).unwrap();

        let build_version = |ver: &str, bin: &Path, out_name: &str| -> (PathBuf, BlockMap) {
            let out_dir = tmp.path().join(out_name);
            let output = bundle_project(&BundleOptions {
                project_dir: project_dir.clone(),
                binary_path: bin.to_path_buf(),
                binary_name: "draki-app".to_string(),
                out_dir: out_dir.clone(),
                target_triple: "aarch64-apple-darwin".to_string(),
                target_platform: TargetPlatform::Macos,
                formats: vec![BundleFormat::App, BundleFormat::AppTarGz],
                config: BundleConfig {
                    identifier: Some("dev.draki.reuse".to_string()),
                    product_name: Some("Draki Reuse".to_string()),
                    version: Some(ver.to_string()),
                    resources: vec![PathBuf::from("assets")],
                    updater: UpdaterBundleConfig {
                        enabled: Some(true),
                        pub_date: Some("2027-01-01T00:00:00Z".to_string()),
                        ..UpdaterBundleConfig::default()
                    },
                    ..BundleConfig::default()
                },
                plugin_metadata: PluginBundleMetadata::default(),
                no_sign: true,
                emit_updater_manifest: true,
                signing_private_key: None,
                flat_asset_urls: None,
                tool_search_paths: Some(Vec::new()),
            })
            .expect("bundle macOS AppTarGz");

            // Stamp a synthetic version-dependent `_CodeSignature/CodeResources` seal
            // and repack so the test exercises changing Info.plist + MacOS/<bin> + _CodeSignature.
            let app_dir = &output.artifacts[0].path;
            fs::create_dir_all(app_dir.join("Contents/_CodeSignature")).unwrap();
            fs::write(
                app_dir.join("Contents/_CodeSignature/CodeResources"),
                format!("<plist><string>seal-{ver}</string></plist>"),
            )
            .unwrap();
            let tarball_path = output.artifacts[1].path.clone();
            pack_app_tarball(app_dir, &tarball_path).expect("repack signed .app.tar.gz");
            let bm = BlockMap::generate_from_path(&tarball_path, ChunkerConfig::default())
                .expect("generate blockmap")
                .blockmap;
            (tarball_path, bm)
        };

        let (_tar_v1, bm_v1) = build_version("1.0.0", &bin_v1, "v1");
        let (_tar_v2, bm_v2) = build_version("1.0.1", &bin_v2, "v2");

        let plan = DownloadPlan::build(&bm_v1, &bm_v2, PlanOptions::default())
            .expect("build differential DownloadPlan");
        println!(
            "APP_TAR_GZ_REUSE: saved={:.2}% reused_bytes={} download_bytes={} total_size={}",
            plan.saved_percent(),
            plan.reused_bytes,
            plan.download_bytes,
            plan.total_size
        );
        assert!(plan.download_bytes > 0, "v1 and v2 archives must differ");
        assert!(
            plan.saved_percent() > 85.0,
            "expected >85% FastCDC chunk reuse on .app.tar.gz when only binary/plist/codesign change, got {:.2}% (reused={}/{})",
            plan.saved_percent(),
            plan.reused_bytes,
            plan.total_size
        );

        // Also prove RsyncableDeflateWriter inside a single large Windows `.zip` entry
        // resynchronizes DEFLATE streams after an early 137-byte edit!
        let mut big_exe_v1 = pseudo_payload(1024 * 1024, 0x7777_8888);
        let mut big_exe_v2 = Vec::with_capacity(big_exe_v1.len() + 137);
        big_exe_v2.extend_from_slice(&big_exe_v1[..32 * 1024]);
        big_exe_v2.extend_from_slice(&[0x5A; 137]);
        big_exe_v2.extend_from_slice(&big_exe_v1[32 * 1024..]);
        big_exe_v1[0] = b'M';
        big_exe_v1[1] = b'Z';
        big_exe_v2[0] = b'M';
        big_exe_v2[1] = b'Z';

        let win_exe_1 = project_dir.join("big-v1.exe");
        let win_exe_2 = project_dir.join("big-v2.exe");
        fs::write(&win_exe_1, &big_exe_v1).unwrap();
        fs::write(&win_exe_2, &big_exe_v2).unwrap();

        let build_win_zip = |ver: &str, exe: &Path, out_name: &str| -> BlockMap {
            let out_dir = tmp.path().join(out_name);
            let output = bundle_project(&BundleOptions {
                project_dir: project_dir.clone(),
                binary_path: exe.to_path_buf(),
                binary_name: "draki-win".to_string(),
                out_dir,
                target_triple: "x86_64-pc-windows-msvc".to_string(),
                target_platform: TargetPlatform::Windows,
                formats: vec![BundleFormat::PortableZip],
                config: BundleConfig {
                    identifier: Some("dev.draki.winreuse".to_string()),
                    product_name: Some("Draki Win Reuse".to_string()),
                    version: Some(ver.to_string()),
                    resources: vec![PathBuf::from("assets")],
                    ..BundleConfig::default()
                },
                plugin_metadata: PluginBundleMetadata::default(),
                no_sign: true,
                emit_updater_manifest: false,
                signing_private_key: None,
                flat_asset_urls: None,
                tool_search_paths: Some(Vec::new()),
            })
            .expect("bundle Windows rsyncable zip");
            BlockMap::generate_from_path(&output.artifacts[0].path, ChunkerConfig::default())
                .expect("generate zip blockmap")
                .blockmap
        };

        let zip_bm_v1 = build_win_zip("1.0.0", &win_exe_1, "win-v1");
        let zip_bm_v2 = build_win_zip("1.0.1", &win_exe_2, "win-v2");
        let zip_plan = DownloadPlan::build(&zip_bm_v1, &zip_bm_v2, PlanOptions::default()).unwrap();
        println!(
            "WIN_ZIP_REUSE: saved={:.2}% reused_bytes={} download_bytes={} total_size={}",
            zip_plan.saved_percent(),
            zip_plan.reused_bytes,
            zip_plan.download_bytes,
            zip_plan.total_size
        );
        assert!(
            zip_plan.saved_percent() > 80.0,
            "expected >80% FastCDC reuse on rsyncable Windows .zip with static-first resources + intra-exe resync, got {:.2}%",
            zip_plan.saved_percent()
        );
    }
}
