//! macOS `.app` bundle builder (cross-platform `.app` assembly + native `codesign` on macOS).

use std::fs;
use std::path::{Path, PathBuf};

use draki_runtime::PluginBundleMetadata;
use plist::{Dictionary, Value};

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::macos::icon::build_icns_bytes;

const ICON_FILE_NAME: &str = "AppIcon.icns";

/// Builds `<Product>.app` under `parent_dir`, returning the `.app` bundle path and raw `.icns` bytes.
pub fn build_app_bundle(options: &BundleOptions, parent_dir: &Path) -> Result<(PathBuf, Vec<u8>)> {
    let product_name = options.config.resolved_product_name(&options.binary_name);
    let app_dir = parent_dir.join(format!("{product_name}.app"));
    let contents_dir = app_dir.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let resources_dir = contents_dir.join("Resources");

    if app_dir.exists() {
        fs::remove_dir_all(&app_dir).map_err(|err| BundlerError::io(&app_dir, err))?;
    }

    fs::create_dir_all(&macos_dir).map_err(|err| BundlerError::io(&macos_dir, err))?;
    fs::create_dir_all(&resources_dir).map_err(|err| BundlerError::io(&resources_dir, err))?;

    // Copy executable and enforce 0o755 permissions on Unix hosts.
    let exec_dest = macos_dir.join(&options.binary_name);
    fs::copy(&options.binary_path, &exec_dest)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;
    set_executable_permissions(&exec_dest)?;

    // Generate and write Contents/Resources/AppIcon.icns.
    let icns_bytes = build_icns_bytes(&options.project_dir, options.config.icon.as_deref())?;
    let icns_path = resources_dir.join(ICON_FILE_NAME);
    fs::write(&icns_path, &icns_bytes).map_err(|err| BundlerError::io(&icns_path, err))?;

    // Copy configured extra resources into Contents/Resources/.
    for res in &options.config.resources {
        let src = resolve_project_path(&options.project_dir, res);
        let file_name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("resource path has no file name: {}", src.display()),
        })?;
        copy_path_recursive(&src, &resources_dir.join(file_name))?;
    }

    // Copy configured frameworks into Contents/Frameworks/ when present.
    if !options.config.macos.frameworks.is_empty() {
        let frameworks_dir = contents_dir.join("Frameworks");
        fs::create_dir_all(&frameworks_dir)
            .map_err(|err| BundlerError::io(&frameworks_dir, err))?;
        for fw in &options.config.macos.frameworks {
            let src = resolve_project_path(&options.project_dir, fw);
            let file_name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
                message: format!("framework path has no file name: {}", src.display()),
            })?;
            copy_path_recursive(&src, &frameworks_dir.join(file_name))?;
        }
    }

    // Write Contents/Info.plist with merged plugin & user metadata.
    let plist_dict = build_info_plist(options, &product_name);
    let plist_path = contents_dir.join("Info.plist");
    plist::to_file_xml(&plist_path, &Value::Dictionary(plist_dict))?;

    // Sign the `.app` bundle on macOS hosts unless `--no-sign` was requested.
    if !options.no_sign {
        sign_app_bundle(&app_dir, options)?;
    }

    Ok((app_dir, icns_bytes))
}

/// Builds the `Info.plist` dictionary, merging `PluginBundleMetadata`, file associations,
/// URL schemes, and explicit user `macos.infoPlist` overrides.
pub fn build_info_plist(options: &BundleOptions, product_name: &str) -> Dictionary {
    let cfg = &options.config;
    let identifier = cfg.resolved_identifier(&options.binary_name);
    let version = cfg.resolved_version();
    let min_sys_ver = cfg
        .macos
        .minimum_system_version
        .clone()
        .unwrap_or_else(|| "11.0".to_string());

    let mut dict = Dictionary::new();
    dict.insert(
        "CFBundleDevelopmentRegion".to_string(),
        Value::String("en".to_string()),
    );
    dict.insert(
        "CFBundleDisplayName".to_string(),
        Value::String(product_name.to_string()),
    );
    dict.insert(
        "CFBundleExecutable".to_string(),
        Value::String(options.binary_name.clone()),
    );
    dict.insert(
        "CFBundleIconFile".to_string(),
        Value::String(ICON_FILE_NAME.to_string()),
    );
    dict.insert(
        "CFBundleIdentifier".to_string(),
        Value::String(identifier.clone()),
    );
    dict.insert(
        "CFBundleInfoDictionaryVersion".to_string(),
        Value::String("6.0".to_string()),
    );
    dict.insert(
        "CFBundleName".to_string(),
        Value::String(product_name.to_string()),
    );
    dict.insert(
        "CFBundlePackageType".to_string(),
        Value::String("APPL".to_string()),
    );
    dict.insert(
        "CFBundleShortVersionString".to_string(),
        Value::String(version.clone()),
    );
    dict.insert("CFBundleVersion".to_string(), Value::String(version));
    dict.insert(
        "LSMinimumSystemVersion".to_string(),
        Value::String(min_sys_ver),
    );
    dict.insert("NSHighResolutionCapable".to_string(), Value::Boolean(true));

    if let Some(category) = &cfg.macos.category {
        dict.insert(
            "LSApplicationCategoryType".to_string(),
            Value::String(category.clone()),
        );
    }
    if let Some(copyright) = &cfg.copyright {
        dict.insert(
            "NSHumanReadableCopyright".to_string(),
            Value::String(copyright.clone()),
        );
    }

    // Merge plugin-contributed Info.plist keys (e.g. NSScreenCaptureUsageDescription).
    for (key, value) in &options.plugin_metadata.macos_info_plist {
        dict.insert(key.clone(), Value::String(value.clone()));
    }

    // Merge URL schemes from both plugin metadata and bundle config.
    let schemes = collect_macos_url_schemes(&options.plugin_metadata, &cfg.url_schemes);
    if !schemes.is_empty() {
        let mut url_type = Dictionary::new();
        url_type.insert("CFBundleURLName".to_string(), Value::String(identifier));
        url_type.insert(
            "CFBundleURLSchemes".to_string(),
            Value::Array(schemes.into_iter().map(Value::String).collect()),
        );
        dict.insert(
            "CFBundleURLTypes".to_string(),
            Value::Array(vec![Value::Dictionary(url_type)]),
        );
    }

    // Merge document file associations into CFBundleDocumentTypes.
    if !cfg.file_associations.is_empty() {
        let doc_types: Vec<Value> = cfg
            .file_associations
            .iter()
            .map(|assoc| {
                let mut doc = Dictionary::new();
                let name = assoc
                    .name
                    .clone()
                    .or_else(|| assoc.description.clone())
                    .unwrap_or_else(|| format!("{product_name} Document"));
                let role = assoc.role.clone().unwrap_or_else(|| "Editor".to_string());
                let extensions: Vec<Value> = assoc
                    .ext
                    .iter()
                    .map(|ext| Value::String(ext.trim_start_matches('.').to_string()))
                    .collect();

                doc.insert("CFBundleTypeName".to_string(), Value::String(name));
                doc.insert("CFBundleTypeRole".to_string(), Value::String(role));
                doc.insert(
                    "CFBundleTypeExtensions".to_string(),
                    Value::Array(extensions),
                );
                if let Some(mime) = &assoc.mime_type {
                    doc.insert(
                        "CFBundleTypeMIMETypes".to_string(),
                        Value::Array(vec![Value::String(mime.clone())]),
                    );
                }
                Value::Dictionary(doc)
            })
            .collect();
        dict.insert("CFBundleDocumentTypes".to_string(), Value::Array(doc_types));
    }

    // User-provided macos.infoPlist overrides take highest priority.
    for (key, value) in &cfg.macos.info_plist {
        dict.insert(key.clone(), Value::String(value.clone()));
    }

    dict
}

fn collect_macos_url_schemes(
    plugin_metadata: &PluginBundleMetadata,
    config_schemes: &[String],
) -> Vec<String> {
    let mut merged = Vec::new();
    for scheme in plugin_metadata
        .macos_url_schemes
        .iter()
        .chain(config_schemes.iter())
    {
        let cleaned = scheme.trim().trim_end_matches("://").to_string();
        if !cleaned.is_empty() && !merged.contains(&cleaned) {
            merged.push(cleaned);
        }
    }
    merged
}

#[cfg(target_os = "macos")]
fn sign_app_bundle(app_dir: &Path, options: &BundleOptions) -> Result<()> {
    use std::process::Command;

    let identity = options
        .config
        .macos
        .signing_identity
        .as_deref()
        .unwrap_or("-");

    let mut temp_entitlements: Option<tempfile::NamedTempFile> = None;
    let entitlements_path: Option<PathBuf> = if let Some(path) = &options.config.macos.entitlements {
        Some(resolve_project_path(&options.project_dir, path))
    } else if !options.plugin_metadata.entitlements.is_empty() {
        let mut dict = Dictionary::new();
        for key in &options.plugin_metadata.entitlements {
            dict.insert(key.clone(), Value::Boolean(true));
        }
        let file = tempfile::NamedTempFile::new()
            .map_err(|err| BundlerError::io("entitlements.plist", err))?;
        plist::to_file_xml(file.path(), &Value::Dictionary(dict))?;
        let path = file.path().to_path_buf();
        temp_entitlements = Some(file);
        Some(path)
    } else {
        None
    };

    let mut cmd = Command::new("codesign");
    cmd.args(["--force", "--deep", "--sign", identity]);
    if let Some(ent_path) = &entitlements_path {
        cmd.arg("--entitlements").arg(ent_path);
    }
    cmd.arg(app_dir);

    let output = cmd.output().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            BundlerError::MissingExternalTool {
                tool: "codesign".to_string(),
                purpose: "signing macOS .app bundle".to_string(),
            }
        } else {
            BundlerError::io(app_dir, err)
        }
    })?;

    drop(temp_entitlements);

    if !output.status.success() {
        return Err(BundlerError::CommandFailed {
            program: format!("codesign --force --deep --sign {identity}"),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn sign_app_bundle(_app_dir: &Path, _options: &BundleOptions) -> Result<()> {
    // Signing requires Apple's `codesign` tool on macOS; cross-host builds emit unsigned `.app`.
    Ok(())
}

#[cfg(unix)]
fn set_executable_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|err| BundlerError::io(path, err))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).map_err(|err| BundlerError::io(path, err))
}

#[cfg(not(unix))]
fn set_executable_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

fn resolve_project_path(project_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        project_dir.join(path)
    }
}

pub(crate) fn copy_path_recursive(src: &Path, dst: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(src).map_err(|err| BundlerError::io(src, err))?;
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|err| BundlerError::io(dst, err))?;
        for entry in fs::read_dir(src).map_err(|err| BundlerError::io(src, err))? {
            let entry = entry.map_err(|err| BundlerError::io(src, err))?;
            copy_path_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|err| BundlerError::io(parent, err))?;
        }
        fs::copy(src, dst).map_err(|err| BundlerError::io(src, err))?;
    }
    Ok(())
}
