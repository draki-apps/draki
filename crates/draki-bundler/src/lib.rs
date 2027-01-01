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
    /// Optional explicit directories to search for external packaging tools.
    /// When `None`, tools are looked up on ambient `PATH`; when `Some(dirs)`,
    /// only those directories are searched.
    pub tool_search_paths: Option<Vec<PathBuf>>,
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

fn validate_bundle_identity(options: &BundleOptions) -> Result<()> {
    let product = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let identifier = options.config.resolved_identifier(&options.binary_name);
    paths::validate_bundle_component("productName", &product)?;
    paths::validate_bundle_component("version", &version)?;
    paths::validate_bundle_component("binary_name", &options.binary_name)?;
    paths::validate_bundle_component("identifier", &identifier)?;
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
