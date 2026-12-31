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

    crate::paths::remove_dir_within(parent_dir, &app_dir)?;

    fs::create_dir_all(&macos_dir).map_err(|err| BundlerError::io(&macos_dir, err))?;
    fs::create_dir_all(&resources_dir).map_err(|err| BundlerError::io(&resources_dir, err))?;

    let exec_dest = macos_dir.join(&options.binary_name);
    fs::copy(&options.binary_path, &exec_dest)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;
    set_executable_permissions(&exec_dest)?;

    let icns_bytes = build_icns_bytes(&options.project_dir, options.config.icon.as_deref())?;
    let icns_path = resources_dir.join(ICON_FILE_NAME);
    fs::write(&icns_path, &icns_bytes).map_err(|err| BundlerError::io(&icns_path, err))?;

    for res in &options.config.resources {
        let src = resolve_project_path(&options.project_dir, res);
        let file_name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("resource path has no file name: {}", src.display()),
        })?;
        copy_path_recursive(&src, &resources_dir.join(file_name))?;
    }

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

    let plist_dict = build_info_plist(options, &product_name);
    let plist_path = contents_dir.join("Info.plist");
    plist::to_file_xml(&plist_path, &Value::Dictionary(plist_dict))?;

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

    if let Some(category) = cfg.resolved_macos_category() {
        dict.insert(
            "LSApplicationCategoryType".to_string(),
            Value::String(category),
        );
    }
    if let Some(copyright) = &cfg.copyright {
        dict.insert(
            "NSHumanReadableCopyright".to_string(),
            Value::String(copyright.clone()),
        );
    }

    for (key, value) in &options.plugin_metadata.macos_info_plist {
        dict.insert(key.clone(), Value::String(value.clone()));
    }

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

    // Apply user overrides last so explicit config takes precedence over plugin defaults.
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

#[cfg(any(target_os = "macos", test))]
fn merge_entitlements_dict(options: &BundleOptions) -> Result<Option<Dictionary>> {
    let has_plugin_ents = !options.plugin_metadata.entitlements.is_empty();
    let user_path = options
        .config
        .macos
        .entitlements
        .as_deref()
        .map(|path| resolve_project_path(&options.project_dir, path));

    if user_path.is_none() && !has_plugin_ents {
        return Ok(None);
    }

    let mut dict = Dictionary::new();
    let mut keychain_groups: Vec<String> = Vec::new();
    for raw_entry in &options.plugin_metadata.entitlements {
        let entry = raw_entry.trim();
        if entry.is_empty() {
            continue;
        }
        if let Some(raw_group) = entry.strip_prefix("keychain-access-groups:") {
            let group = raw_group.trim();
            if !group.is_empty() && !keychain_groups.iter().any(|g| g == group) {
                keychain_groups.push(group.to_string());
            }
        } else {
            dict.insert(entry.to_string(), Value::Boolean(true));
        }
    }
    if !keychain_groups.is_empty() {
        dict.insert(
            "keychain-access-groups".to_string(),
            Value::Array(keychain_groups.into_iter().map(Value::String).collect()),
        );
    }

    if let Some(path) = user_path {
        let user_val = Value::from_file(&path)?;
        let user_dict = user_val
            .into_dictionary()
            .ok_or_else(|| BundlerError::InvalidConfig {
                message: format!(
                    "macOS entitlements plist at {} must have a root dictionary",
                    path.display()
                ),
            })?;
        // User keys overwrite plugin defaults when both specify the same entitlement.
        for (key, val) in user_dict {
            dict.insert(key, val);
        }
    }

    Ok(Some(dict))
}

#[cfg(target_os = "macos")]
fn sign_app_bundle(app_dir: &Path, options: &BundleOptions) -> Result<()> {
    use crate::runner::find_tool;

    let Some(codesign) = find_tool("codesign", options.tool_search_paths.as_deref()) else {
        return Err(BundlerError::MissingExternalTool {
            tool: "codesign".to_string(),
            purpose: "signing macOS .app bundle".to_string(),
        });
    };

    let identity = options
        .config
        .macos
        .signing_identity
        .as_deref()
        .unwrap_or("-");

    let (_temp_entitlements_dir, entitlements_path) =
        if options.plugin_metadata.entitlements.is_empty() {
            (
                None,
                options
                    .config
                    .macos
                    .entitlements
                    .as_deref()
                    .map(|path| resolve_project_path(&options.project_dir, path)),
            )
        } else if let Some(merged_dict) = merge_entitlements_dict(options)? {
            let dir = tempfile::TempDir::new()
                .map_err(|err| BundlerError::io("entitlements-temp", err))?;
            let path = dir.path().join("entitlements.plist");
            plist::to_file_xml(&path, &Value::Dictionary(merged_dict))?;
            (Some(dir), Some(path))
        } else {
            (None, None)
        };

    for target in collect_codesign_targets(app_dir) {
        let entitlements = if target == app_dir {
            entitlements_path.as_deref()
        } else {
            None
        };
        run_codesign(&codesign, &target, identity, entitlements)?;
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn run_codesign(
    codesign: &Path,
    target: &Path,
    identity: &str,
    entitlements: Option<&Path>,
) -> Result<()> {
    use std::process::Command;
    let mut cmd = Command::new(codesign);
    cmd.args(["--force", "--sign", identity]);
    if identity != "-" {
        cmd.args(["--options", "runtime", "--timestamp"]);
    }
    if let Some(ent_path) = entitlements {
        cmd.arg("--entitlements").arg(ent_path);
    }
    cmd.arg(target);
    let output = cmd
        .output()
        .map_err(|err| BundlerError::io(codesign, err))?;
    if !output.status.success() {
        return Err(BundlerError::CommandFailed {
            program: format!("codesign --force --sign {identity} {}", target.display()),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(())
}

pub(crate) fn sign_path(path: &Path, options: &BundleOptions) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        use crate::runner::find_tool;
        let Some(codesign) = find_tool("codesign", options.tool_search_paths.as_deref()) else {
            return Err(BundlerError::MissingExternalTool {
                tool: "codesign".to_string(),
                purpose: "signing macOS bundle artifact".to_string(),
            });
        };
        let identity = options
            .config
            .macos
            .signing_identity
            .as_deref()
            .unwrap_or("-");
        run_codesign(&codesign, path, identity, None)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, options);
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn collect_codesign_targets(app_dir: &Path) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    collect_signable(app_dir, &mut targets);
    targets.sort_by(|left, right| {
        right
            .components()
            .count()
            .cmp(&left.components().count())
            .then_with(|| left.cmp(right))
    });
    targets.retain(|path| path != app_dir);
    targets.push(app_dir.to_path_buf());
    targets
}

#[cfg(target_os = "macos")]
fn collect_signable(path: &Path, out: &mut Vec<PathBuf>) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let bundle = name.ends_with(".framework")
        || name.ends_with(".app")
        || name.ends_with(".xpc")
        || name.ends_with(".appex");
    if meta.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                collect_signable(&entry.path(), out);
            }
        }
        if bundle {
            out.push(path.to_path_buf());
        }
        return;
    }
    let executable = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            false
        }
    };
    if executable || name.ends_with(".dylib") || name.ends_with(".so") {
        out.push(path.to_path_buf());
    }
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
    let root = match fs::symlink_metadata(src) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => src.to_path_buf(),
        _ => src.parent().unwrap_or(src).to_path_buf(),
    };
    copy_path_recursive_inner(src, dst, &root, &mut Vec::new())
}

fn copy_path_recursive_inner(
    src: &Path,
    dst: &Path,
    root: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, classify_within};
    match classify_within(root, src, stack)? {
        ClassifiedPath::Symlink { link_target, .. } => {
            #[cfg(unix)]
            {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent).map_err(|err| BundlerError::io(parent, err))?;
                }
                if let Ok(dst_meta) = fs::symlink_metadata(dst) {
                    if dst_meta.is_dir() && !dst_meta.file_type().is_symlink() {
                        fs::remove_dir_all(dst).map_err(|err| BundlerError::io(dst, err))?;
                    } else {
                        fs::remove_file(dst).map_err(|err| BundlerError::io(dst, err))?;
                    }
                }
                std::os::unix::fs::symlink(&link_target, dst)
                    .map_err(|err| BundlerError::io(dst, err))?;
                Ok(())
            }
            #[cfg(not(unix))]
            {
                let _ = link_target;
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent).map_err(|err| BundlerError::io(parent, err))?;
                }
                fs::copy(src, dst).map_err(|err| BundlerError::io(src, err))?;
                Ok(())
            }
        }
        ClassifiedPath::Dir => {
            fs::create_dir_all(dst).map_err(|err| BundlerError::io(dst, err))?;
            let mut entries: Vec<_> = fs::read_dir(src)
                .map_err(|err| BundlerError::io(src, err))?
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(src, err))?;
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                copy_path_recursive_inner(
                    &entry.path(),
                    &dst.join(entry.file_name()),
                    root,
                    stack,
                )?;
            }
            stack.pop();
            Ok(())
        }
        ClassifiedPath::File => {
            stack.pop();
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|err| BundlerError::io(parent, err))?;
            }
            fs::copy(src, dst).map_err(|err| BundlerError::io(src, err))?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BundleConfig;
    use draki_runtime::{BundleFormat, TargetPlatform};
    use tempfile::TempDir;

    #[test]
    fn merges_plugin_and_user_entitlements_with_user_precedence() {
        let tmp = TempDir::new().expect("temp dir");
        let ent_path = tmp.path().join("custom.entitlements.plist");

        let mut user_dict = Dictionary::new();
        user_dict.insert(
            "com.apple.security.network.client".to_string(),
            Value::Boolean(false),
        );
        user_dict.insert(
            "com.apple.security.app-sandbox".to_string(),
            Value::Boolean(true),
        );
        plist::to_file_xml(&ent_path, &Value::Dictionary(user_dict)).unwrap();

        let mut config = BundleConfig::default();
        config.macos.entitlements = Some(PathBuf::from("custom.entitlements.plist"));

        let options = BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("bin"),
            binary_name: "demo".to_string(),
            out_dir: tmp.path().join("out"),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App],
            config,
            plugin_metadata: PluginBundleMetadata {
                entitlements: vec![
                    "com.apple.security.network.client".to_string(),
                    "com.apple.security.device.audio-input".to_string(),
                ],
                ..PluginBundleMetadata::default()
            },
            no_sign: true,
            emit_updater_manifest: false,
            tool_search_paths: Some(Vec::new()),
        };

        let merged = merge_entitlements_dict(&options)
            .expect("merge entitlements")
            .expect("merged dictionary present");

        assert_eq!(
            merged
                .get("com.apple.security.network.client")
                .and_then(Value::as_boolean),
            Some(false),
            "user entitlement value must override plugin default"
        );
        assert_eq!(
            merged
                .get("com.apple.security.device.audio-input")
                .and_then(Value::as_boolean),
            Some(true),
            "plugin-only entitlements must be retained when user entitlements are present"
        );
        assert_eq!(
            merged
                .get("com.apple.security.app-sandbox")
                .and_then(Value::as_boolean),
            Some(true),
            "user-only entitlements must be retained"
        );
    }

    #[test]
    fn parses_keychain_access_groups_into_plist_string_array_with_user_precedence() {
        let tmp = TempDir::new().expect("temp dir");

        let plugin_metadata = PluginBundleMetadata {
            entitlements: vec![
                "com.apple.security.network.client".to_string(),
                "keychain-access-groups: $(AppIdentifierPrefix)dev.draki.app ".to_string(),
                "keychain-access-groups:$(AppIdentifierPrefix)dev.draki.app".to_string(),
                "keychain-access-groups: TEAMID.dev.draki.shared".to_string(),
                "keychain-access-groups:   ".to_string(),
            ],
            ..PluginBundleMetadata::default()
        };

        let options = BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("bin"),
            binary_name: "demo".to_string(),
            out_dir: tmp.path().join("out"),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App],
            config: BundleConfig::default(),
            plugin_metadata: plugin_metadata.clone(),
            no_sign: true,
            emit_updater_manifest: false,
            tool_search_paths: Some(Vec::new()),
        };

        let merged = merge_entitlements_dict(&options)
            .expect("merge entitlements")
            .expect("merged dictionary present");

        assert_eq!(
            merged
                .get("com.apple.security.network.client")
                .and_then(Value::as_boolean),
            Some(true),
            "boolean entitlements must remain booleans"
        );
        assert!(
            !merged
                .keys()
                .any(|k| k.starts_with("keychain-access-groups:")),
            "prefixed keychain-access-groups entries must not be inserted as boolean keys"
        );
        assert_eq!(
            merged.get("keychain-access-groups"),
            Some(&Value::Array(vec![
                Value::String("$(AppIdentifierPrefix)dev.draki.app".to_string()),
                Value::String("TEAMID.dev.draki.shared".to_string()),
            ]))
        );

        let mut xml = Vec::new();
        plist::to_writer_xml(&mut xml, &Value::Dictionary(merged)).expect("serialize xml");
        let xml_str = String::from_utf8(xml).expect("utf-8 plist xml");
        assert!(xml_str.contains("<key>keychain-access-groups</key>"));
        assert!(xml_str.contains("<string>$(AppIdentifierPrefix)dev.draki.app</string>"));
        assert!(xml_str.contains("<string>TEAMID.dev.draki.shared</string>"));

        // Explicit user plist keychain-access-groups must override plugin defaults.
        let ent_path = tmp.path().join("user.entitlements.plist");
        let mut user_dict = Dictionary::new();
        user_dict.insert(
            "keychain-access-groups".to_string(),
            Value::Array(vec![Value::String("USER.custom.group".to_string())]),
        );
        plist::to_file_xml(&ent_path, &Value::Dictionary(user_dict)).unwrap();

        let mut user_cfg = BundleConfig::default();
        user_cfg.macos.entitlements = Some(PathBuf::from("user.entitlements.plist"));
        let overridden = merge_entitlements_dict(&BundleOptions {
            config: user_cfg,
            plugin_metadata,
            ..options
        })
        .expect("merge with user keychain override")
        .expect("merged dictionary present");

        assert_eq!(
            overridden.get("keychain-access-groups"),
            Some(&Value::Array(vec![Value::String(
                "USER.custom.group".to_string()
            )]))
        );
        assert_eq!(
            overridden
                .get("com.apple.security.network.client")
                .and_then(Value::as_boolean),
            Some(true)
        );
    }
}
