//! Sidecar DevTools CodeMap validation, path-stripping, symbol packaging, and
//! fail-closed bundle resource denylist helpers.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tempfile::NamedTempFile;

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::paths::{ensure_strictly_inside, validate_bundle_component};
use crate::updater::sha256_bytes;

/// Maximum permitted raw CodeMap input size (32 MiB).
pub const MAX_CODEMAP_BYTES: u64 = 32 * 1024 * 1024;

const FORBIDDEN_DIR_SEGMENT: &str = ".draki";
const FORBIDDEN_CODEMAP_SUFFIX: &str = ".draki-codemap.json";
const FORBIDDEN_SHA256_SUFFIX: &str = ".draki-codemap.json.sha256";

/// Emitted sidecar symbol artifact and adjacent `.sha256` checksum file under `<out_dir>/symbols/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolArtifact {
    pub path: PathBuf,
    pub sha256_path: PathBuf,
    pub sha256: String,
    pub build_id: String,
    pub stripped_abs_paths: usize,
}

pub(crate) struct PreparedCodemap {
    canonical_bytes: Vec<u8>,
    build_id: String,
    stripped_abs_paths: usize,
}

/// Returns `true` if `path` contains a `.draki` path component or ends with
/// `.draki-codemap.json` / `.draki-codemap.json.sha256` (case-insensitive).
pub fn is_forbidden_bundle_resource(path: &Path) -> bool {
    for component in path.components() {
        let Component::Normal(os_segment) = component else {
            continue;
        };
        let text = os_segment.to_string_lossy();
        for segment in text.split('\\').filter(|seg| !seg.is_empty()) {
            if is_forbidden_segment(segment) {
                return true;
            }
        }
    }
    false
}

fn is_forbidden_segment(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    lower == FORBIDDEN_DIR_SEGMENT
        || lower.ends_with(FORBIDDEN_CODEMAP_SUFFIX)
        || lower.ends_with(FORBIDDEN_SHA256_SUFFIX)
}

/// Fail-closed check rejecting explicit `.draki` or `*.draki-codemap.json` entries in `resources`.
pub fn validate_bundle_resources(project_dir: &Path, resources: &[PathBuf]) -> Result<()> {
    for res in resources {
        let candidate = if res.is_absolute() {
            res.strip_prefix(project_dir).unwrap_or(res)
        } else {
            res.as_path()
        };
        if is_forbidden_bundle_resource(candidate) {
            return Err(forbidden_resource_error(res));
        }

        if has_forbidden_symlink_along_resource(project_dir, res) {
            return Err(forbidden_resource_error(res));
        }
    }
    Ok(())
}

fn has_forbidden_symlink_along_resource(project_dir: &Path, res: &Path) -> bool {
    let rel = if res.is_absolute() {
        match res.strip_prefix(project_dir) {
            Ok(stripped) => stripped,
            Err(_) => {
                return fs::read_link(res)
                    .ok()
                    .is_some_and(|target| is_forbidden_bundle_resource(&target));
            }
        }
    } else {
        res
    };

    let mut current = project_dir.to_path_buf();
    for component in rel.components() {
        if let Component::Normal(segment) = component {
            current.push(segment);
            if let Ok(link_target) = fs::read_link(&current)
                && is_forbidden_bundle_resource(&link_target)
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_forbidden_nested_entry(root: &Path, entry_path: &Path) -> bool {
    let rel = entry_path.strip_prefix(root).unwrap_or(entry_path);
    is_forbidden_bundle_resource(rel)
}

pub(crate) fn is_forbidden_symlink_within(
    root: &Path,
    link_target: &Path,
    resolved: &Path,
) -> bool {
    is_forbidden_bundle_resource(link_target) || is_forbidden_nested_entry(root, resolved)
}

fn forbidden_resource_error(resource: &Path) -> BundlerError {
    BundlerError::InvalidConfig {
        message: format!(
            "refusing to embed DevTools CodeMap resource `{}` into distributable bundle; emit sidecar symbols to `symbols/` instead",
            resource.display()
        ),
    }
}

/// Validates `codemap_path`, optionally strips every `absFile` source path, and atomically writes
/// `<out_dir>/symbols/<product>-<version>-<target_triple>-<build_id>.draki-codemap.json` plus `.sha256`.
pub fn package_codemap_sidecar(
    codemap_path: &Path,
    options: &BundleOptions,
    strip_abs_paths: bool,
) -> Result<SymbolArtifact> {
    let prepared = prepare_codemap_sidecar(codemap_path, &options.project_dir, strip_abs_paths)?;
    emit_prepared_codemap(prepared, options)
}

pub(crate) fn prepare_codemap_sidecar(
    codemap_path: &Path,
    project_dir: &Path,
    strip_abs_paths: bool,
) -> Result<PreparedCodemap> {
    validate_codemap_path_syntax(codemap_path)?;
    let resolved = resolve_and_guard_codemap_path(project_dir, codemap_path)?;
    let raw_json = read_validated_codemap_utf8(&resolved)?;
    parse_and_canonicalize_codemap(&raw_json, &resolved, strip_abs_paths)
}

pub(crate) fn emit_prepared_codemap(
    prepared: PreparedCodemap,
    options: &BundleOptions,
) -> Result<SymbolArtifact> {
    let raw_product = options.config.resolved_product_name(&options.binary_name);
    let raw_version = options.config.resolved_version();
    validate_bundle_component("productName", &raw_product)?;
    validate_bundle_component("version", &raw_version)?;
    validate_bundle_component("target_triple", &options.target_triple)?;

    let sanitized_product = sanitize_symbol_identifier(&raw_product, "draki-app");
    let sanitized_version = sanitize_symbol_version(&raw_version);
    let sanitized_triple = sanitize_symbol_identifier(&options.target_triple, "unknown-target");

    let symbols_dir = options.out_dir.join("symbols");
    ensure_strictly_inside(&options.out_dir, &symbols_dir)?;
    reject_symlink_dir(&symbols_dir)?;
    fs::create_dir_all(&symbols_dir).map_err(|err| BundlerError::io(&symbols_dir, err))?;

    let file_name = format!(
        "{sanitized_product}-{sanitized_version}-{sanitized_triple}-{}.draki-codemap.json",
        prepared.build_id
    );
    let symbol_path = symbols_dir.join(&file_name);
    let sha256_path = symbols_dir.join(format!("{file_name}.sha256"));

    let sha256 = sha256_bytes(&prepared.canonical_bytes);
    let sha256_line = format!("{sha256}  {file_name}\n");

    write_file_atomic(&symbols_dir, &symbol_path, &prepared.canonical_bytes)?;
    write_file_atomic(&symbols_dir, &sha256_path, sha256_line.as_bytes())?;

    Ok(SymbolArtifact {
        path: symbol_path,
        sha256_path,
        sha256,
        build_id: prepared.build_id,
        stripped_abs_paths: prepared.stripped_abs_paths,
    })
}

fn validate_codemap_path_syntax(codemap_path: &Path) -> Result<()> {
    let raw = codemap_path.to_string_lossy();
    if codemap_path.as_os_str().is_empty() || raw.contains('\0') {
        return Err(BundlerError::InvalidConfig {
            message: "codemap path must not be empty or contain NUL bytes".to_string(),
        });
    }
    if codemap_path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
        || raw.split(['/', '\\']).any(|segment| segment == "..")
    {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "refusing codemap path `{}` containing `..` traversal",
                codemap_path.display()
            ),
        });
    }
    let has_json_ext = codemap_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    if !has_json_ext {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "codemap path `{}` must have a `.json` extension",
                codemap_path.display()
            ),
        });
    }
    Ok(())
}

fn resolve_and_guard_codemap_path(project_dir: &Path, codemap_path: &Path) -> Result<PathBuf> {
    let relative = if codemap_path.is_absolute() {
        match codemap_path.strip_prefix(project_dir) {
            Ok(rel) => rel,
            Err(_) => return Ok(codemap_path.to_path_buf()),
        }
    } else {
        codemap_path
    };

    let mut current = project_dir.to_path_buf();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        if let Component::Normal(segment) = component {
            current.push(segment);
            let is_intermediate = components.peek().is_some();
            if is_intermediate
                && let Ok(meta) = fs::symlink_metadata(&current)
                && meta.file_type().is_symlink()
            {
                return Err(BundlerError::InvalidConfig {
                    message: format!("refusing symlink in codemap path at {}", current.display()),
                });
            }
        }
    }
    Ok(current)
}

fn read_validated_codemap_utf8(resolved: &Path) -> Result<String> {
    let link_meta = match fs::symlink_metadata(resolved) {
        Ok(meta) => meta,
        Err(err) => return Err(BundlerError::io(resolved, err)),
    };
    if link_meta.file_type().is_symlink() {
        return Err(BundlerError::InvalidConfig {
            message: format!("refusing symlinked codemap at {}", resolved.display()),
        });
    }
    if !link_meta.file_type().is_file() {
        return Err(BundlerError::InvalidConfig {
            message: format!("codemap at {} must be a regular file", resolved.display()),
        });
    }
    if link_meta.len() > MAX_CODEMAP_BYTES {
        return Err(oversized_codemap_error(resolved, link_meta.len()));
    }

    let file = File::open(resolved).map_err(|err| BundlerError::io(resolved, err))?;
    let opened_meta = file
        .metadata()
        .map_err(|err| BundlerError::io(resolved, err))?;
    if !opened_meta.file_type().is_file() {
        return Err(BundlerError::InvalidConfig {
            message: format!("codemap at {} must be a regular file", resolved.display()),
        });
    }
    verify_same_inode(&link_meta, &opened_meta, resolved)?;
    if opened_meta.len() > MAX_CODEMAP_BYTES {
        return Err(oversized_codemap_error(resolved, opened_meta.len()));
    }

    let initial_cap = usize::try_from(opened_meta.len())
        .unwrap_or(0)
        .min(32 * 1024 * 1024);
    let mut bytes = Vec::with_capacity(initial_cap);
    file.take(MAX_CODEMAP_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| BundlerError::io(resolved, err))?;
    if bytes.len() as u64 > MAX_CODEMAP_BYTES {
        return Err(oversized_codemap_error(resolved, bytes.len() as u64));
    }

    String::from_utf8(bytes).map_err(|_| BundlerError::InvalidConfig {
        message: format!("codemap at {} is not valid UTF-8", resolved.display()),
    })
}

fn oversized_codemap_error(path: &Path, actual: u64) -> BundlerError {
    BundlerError::InvalidConfig {
        message: format!(
            "codemap at {} exceeds maximum size of {} bytes (got {} bytes)",
            path.display(),
            MAX_CODEMAP_BYTES,
            actual
        ),
    }
}

#[cfg(unix)]
fn verify_same_inode(
    link_meta: &fs::Metadata,
    opened_meta: &fs::Metadata,
    path: &Path,
) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if (link_meta.dev(), link_meta.ino()) != (opened_meta.dev(), opened_meta.ino()) {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "codemap at {} changed during open (refusing potential symlink swap)",
                path.display()
            ),
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn verify_same_inode(
    _link_meta: &fs::Metadata,
    _opened_meta: &fs::Metadata,
    _path: &Path,
) -> Result<()> {
    Ok(())
}

fn parse_and_canonicalize_codemap(
    raw_json: &str,
    path: &Path,
    strip_abs_paths: bool,
) -> Result<PreparedCodemap> {
    let parsed: Value =
        serde_json::from_str(raw_json).map_err(|err| BundlerError::InvalidConfig {
            message: format!("invalid codemap JSON at {}: {err}", path.display()),
        })?;
    let Value::Object(mut root) = parsed else {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "codemap at {} must have a JSON object at top level",
                path.display()
            ),
        });
    };

    let version_ok = root
        .get("version")
        .and_then(Value::as_u64)
        .is_some_and(|ver| ver == 1);
    if !version_ok {
        return Err(BundlerError::InvalidConfig {
            message: format!("codemap at {} must have `version == 1`", path.display()),
        });
    }

    let build_id = normalize_build_id(root.get("buildId"), path)?;
    root.insert("buildId".to_string(), Value::String(build_id.clone()));

    let mut root_value = Value::Object(root);
    let stripped_abs_paths = if strip_abs_paths {
        strip_abs_file_keys(&mut root_value)
    } else {
        0
    };

    let canonical = canonicalize_json_value(root_value);
    let mut canonical_bytes = serde_json::to_vec(&canonical)?;
    canonical_bytes.push(b'\n');

    Ok(PreparedCodemap {
        canonical_bytes,
        build_id,
        stripped_abs_paths,
    })
}

fn normalize_build_id(raw: Option<&Value>, path: &Path) -> Result<String> {
    let Some(value) = raw else {
        return Err(BundlerError::InvalidConfig {
            message: format!("codemap at {} is missing `buildId`", path.display()),
        });
    };

    let parsed_u64 = match value {
        Value::String(text)
            if text.len() == 16 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            u64::from_str_radix(text, 16).map_err(|_| invalid_build_id_error(path))?
        }
        Value::Number(num) => num.as_u64().ok_or_else(|| invalid_build_id_error(path))?,
        _ => return Err(invalid_build_id_error(path)),
    };

    if parsed_u64 == 0 {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "codemap at {} has zero `buildId`; expected non-zero 64-bit build ID",
                path.display()
            ),
        });
    }

    Ok(format!("{parsed_u64:016x}"))
}

fn invalid_build_id_error(path: &Path) -> BundlerError {
    BundlerError::InvalidConfig {
        message: format!(
            "codemap at {} has malformed `buildId`; expected non-zero 16-hex-char string or u64",
            path.display()
        ),
    }
}

fn strip_abs_file_keys(value: &mut Value) -> usize {
    match value {
        Value::Array(items) => items.iter_mut().map(strip_abs_file_keys).sum(),
        Value::Object(map) => {
            let mut removed = usize::from(map.remove("absFile").is_some());
            for child in map.values_mut() {
                removed += strip_abs_file_keys(child);
            }
            removed
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => 0,
    }
}

fn canonicalize_json_value(value: Value) -> Value {
    match value {
        Value::Array(items) => {
            Value::Array(items.into_iter().map(canonicalize_json_value).collect())
        }
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .into_iter()
                .map(|(key, val)| (key, canonicalize_json_value(val)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut sorted = serde_json::Map::with_capacity(entries.len());
            for (key, val) in entries {
                sorted.insert(key, val);
            }
            Value::Object(sorted)
        }
        primitive => primitive,
    }
}

fn sanitize_symbol_identifier(raw: &str, fallback: &str) -> String {
    sanitize_symbol_chars(raw, fallback, |ch| {
        let lower = ch.to_ascii_lowercase();
        (
            lower,
            lower.is_ascii_alphanumeric() || matches!(lower, '.' | '_' | '-'),
        )
    })
}

fn sanitize_symbol_version(raw: &str) -> String {
    sanitize_symbol_chars(raw, "0.1.0", |ch| {
        (
            ch,
            ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '+'),
        )
    })
}

fn sanitize_symbol_chars(
    raw: &str,
    fallback: &str,
    classify: impl Fn(char) -> (char, bool),
) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        let (mapped, keep) = classify(ch);
        if keep {
            if mapped == '-' {
                if !prev_dash {
                    out.push('-');
                    prev_dash = true;
                }
            } else {
                out.push(mapped);
                prev_dash = false;
            }
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches(['-', '.']);
    if trimmed.is_empty() || trimmed.contains("..") {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn reject_symlink_dir(dir: &Path) -> Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(BundlerError::InvalidConfig {
            message: format!("refusing symlinked symbols directory at {}", dir.display()),
        }),
        Ok(meta) if !meta.is_dir() => Err(BundlerError::InvalidConfig {
            message: format!(
                "symbols path {} exists and is not a directory",
                dir.display()
            ),
        }),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(BundlerError::io(dir, err)),
    }
}

fn write_file_atomic(parent_dir: &Path, dest_path: &Path, contents: &[u8]) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(dest_path)
        && meta.is_dir()
        && !meta.file_type().is_symlink()
    {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "refusing to overwrite directory {} with symbol file",
                dest_path.display()
            ),
        });
    }

    let mut temp =
        NamedTempFile::new_in(parent_dir).map_err(|err| BundlerError::io(parent_dir, err))?;
    temp.write_all(contents)
        .map_err(|err| BundlerError::io(dest_path, err))?;
    temp.flush()
        .map_err(|err| BundlerError::io(dest_path, err))?;
    temp.as_file()
        .sync_all()
        .map_err(|err| BundlerError::io(dest_path, err))?;
    set_readable_file_mode(temp.as_file(), dest_path)?;
    temp.persist(dest_path)
        .map_err(|err| BundlerError::io(dest_path, err.error))?;
    Ok(())
}

#[cfg(unix)]
fn set_readable_file_mode(file: &File, path_for_err: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(fs::Permissions::from_mode(0o644))
        .map_err(|err| BundlerError::io(path_for_err, err))
}

#[cfg(not(unix))]
fn set_readable_file_mode(_file: &File, _path_for_err: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BundleConfig;
    use draki_runtime::{BundleFormat, PluginBundleMetadata, TargetPlatform};
    use tempfile::TempDir;

    fn sample_options(tmp: &TempDir) -> BundleOptions {
        let project_dir = tmp.path().join("project");
        let out_dir = tmp.path().join("out");
        fs::create_dir_all(&project_dir).expect("create project dir");
        let bin = project_dir.join("demo-bin");
        fs::write(&bin, b"binary").expect("write dummy bin");

        BundleOptions {
            project_dir,
            binary_path: bin,
            binary_name: "demo-bin".to_string(),
            out_dir,
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App],
            config: BundleConfig {
                product_name: Some("Draki Sample".to_string()),
                version: Some("1.4.2-rc.1".to_string()),
                ..BundleConfig::default()
            },
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: None,
        }
    }

    fn assert_invalid_config_msg<T: std::fmt::Debug>(result: Result<T>, expected_substring: &str) {
        let err = result.expect_err("expected BundlerError::InvalidConfig");
        match err {
            BundlerError::InvalidConfig { message } => assert!(
                message.contains(expected_substring),
                "expected InvalidConfig containing `{expected_substring}`, got `{message}`"
            ),
            other => panic!("expected BundlerError::InvalidConfig, got {other:?}"),
        }
    }

    fn independent_sha256_hex(bytes: &[u8]) -> String {
        aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes)
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn forbidden_resource_detector_matches_dot_draki_and_codemap_suffixes_case_insensitively() {
        assert!(is_forbidden_bundle_resource(Path::new(".draki")));
        assert!(is_forbidden_bundle_resource(Path::new(
            "assets/.draki/cache.json"
        )));
        assert!(is_forbidden_bundle_resource(Path::new(
            "assets/.DRAKI/map.json"
        )));
        assert!(is_forbidden_bundle_resource(Path::new(
            "app.draki-codemap.json"
        )));
        assert!(is_forbidden_bundle_resource(Path::new(
            "symbols/APP.DRAKI-CODEMAP.JSON"
        )));
        assert!(is_forbidden_bundle_resource(Path::new(
            "symbols/app.draki-codemap.json.sha256"
        )));
        assert!(is_forbidden_bundle_resource(Path::new(
            "symbols/APP.DRAKI-CODEMAP.JSON.SHA256"
        )));
        assert!(is_forbidden_bundle_resource(Path::new(
            r"assets\.draki\nested.json"
        )));

        assert!(!is_forbidden_bundle_resource(Path::new("assets/logo.png")));
        assert!(!is_forbidden_bundle_resource(Path::new(
            "assets/theme.draki.json"
        )));
        assert!(!is_forbidden_bundle_resource(Path::new(
            "assets/codemap.json"
        )));
    }

    #[test]
    fn validate_bundle_resources_rejects_absolute_in_project_and_top_level_or_intermediate_symlinks()
     {
        let tmp = TempDir::new().expect("tempdir");
        let opts = sample_options(&tmp);
        let dot_draki = opts.project_dir.join(".draki");
        fs::create_dir_all(&dot_draki).expect("create .draki");
        let secret_map = dot_draki.join("app.draki-codemap.json");
        fs::write(&secret_map, b"{}").expect("write secret map");

        assert_invalid_config_msg(
            validate_bundle_resources(&opts.project_dir, std::slice::from_ref(&secret_map)),
            "refusing to embed DevTools CodeMap resource",
        );

        #[cfg(unix)]
        {
            let benign_named_link = opts.project_dir.join("public-alias.json");
            std::os::unix::fs::symlink(".draki/app.draki-codemap.json", &benign_named_link)
                .expect("create top-level symlink to codemap");
            assert_invalid_config_msg(
                validate_bundle_resources(&opts.project_dir, &[PathBuf::from("public-alias.json")]),
                "refusing to embed DevTools CodeMap resource `public-alias.json`",
            );

            std::os::unix::fs::symlink(".draki", opts.project_dir.join("dir-alias"))
                .expect("create symlinked dir to .draki");
            assert_invalid_config_msg(
                validate_bundle_resources(
                    &opts.project_dir,
                    &[PathBuf::from("dir-alias/state.json")],
                ),
                "refusing to embed DevTools CodeMap resource `dir-alias/state.json`",
            );
        }
    }

    #[test]
    fn sidecar_packaging_strips_nested_abs_file_normalizes_build_id_and_emits_verified_sha256() {
        let tmp = TempDir::new().expect("tempdir");
        let opts = sample_options(&tmp);
        let codemap_dir = opts.project_dir.join(".draki");
        fs::create_dir_all(&codemap_dir).expect("create .draki");
        let codemap_file = codemap_dir.join("dev.draki-codemap.json");

        let raw_json = r#"{
            "nodes": [
                {
                    "id": "page:Home#0",
                    "source": {
                        "line": 14,
                        "absFile": "/workspace/secret-host/app/page.tsx",
                        "file": "app/page.tsx",
                        "col": 3
                    },
                    "children": [
                        {
                            "id": "page:Home#1",
                            "source": {
                                "file": "app/hero.tsx",
                                "absFile": "/workspace/secret-host/app/hero.tsx",
                                "line": 28
                            }
                        }
                    ]
                }
            ],
            "buildId": "DEADBEEFCAFEBABE",
            "version": 1
        }"#;
        fs::write(&codemap_file, raw_json).expect("write codemap");

        let symbol =
            package_codemap_sidecar(Path::new(".draki/dev.draki-codemap.json"), &opts, true)
                .expect("sidecar packaging must succeed");

        assert_eq!(symbol.build_id, "deadbeefcafebabe");
        assert_eq!(symbol.stripped_abs_paths, 2);
        assert_eq!(
            symbol.path,
            opts.out_dir.join(
                "symbols/draki-sample-1.4.2-rc.1-aarch64-apple-darwin-deadbeefcafebabe.draki-codemap.json"
            )
        );

        let emitted_bytes = fs::read(&symbol.path).expect("read emitted symbol");
        let emitted_text = std::str::from_utf8(&emitted_bytes).expect("valid utf8");
        assert!(
            !emitted_text.contains("absFile") && !emitted_text.contains("secret-host"),
            "emitted sidecar must strip all absFile entries: {emitted_text}"
        );
        let expected_sha = independent_sha256_hex(&emitted_bytes);
        assert_eq!(symbol.sha256.len(), 64);
        assert!(
            symbol
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        assert_eq!(symbol.sha256, expected_sha);

        let emitted_val: Value = serde_json::from_slice(&emitted_bytes).expect("parse emitted");
        assert_eq!(emitted_val["version"], 1);
        assert_eq!(emitted_val["buildId"], "deadbeefcafebabe");
        assert_eq!(emitted_val["nodes"][0]["source"]["file"], "app/page.tsx");
        assert_eq!(
            emitted_val["nodes"][0]["children"][0]["source"]["file"],
            "app/hero.tsx"
        );

        let sha256_text = fs::read_to_string(&symbol.sha256_path).expect("read sha256");
        let expected_name = symbol
            .path
            .file_name()
            .expect("symbol filename")
            .to_string_lossy();
        assert_eq!(sha256_text, format!("{expected_sha}  {expected_name}\n"));
    }

    #[test]
    fn sidecar_packaging_accepts_u64_build_id_and_preserves_abs_file_when_stripping_disabled() {
        let tmp = TempDir::new().expect("tempdir");
        let opts = sample_options(&tmp);
        let codemap_a = opts.project_dir.join("a.json");
        let codemap_b = opts.project_dir.join("b.json");

        fs::write(
            &codemap_a,
            r#"{"version":1,"buildId":255,"nodes":[{"source":{"file":"a.tsx","absFile":"/workspace/a.tsx","line":1}}]}"#,
        )
        .expect("write codemap_a");
        fs::write(
            &codemap_b,
            r#"{"nodes":[{"source":{"line":1,"absFile":"/workspace/a.tsx","file":"a.tsx"}}],"buildId":"00000000000000FF","version":1}"#,
        )
        .expect("write codemap_b");

        let sym_a = package_codemap_sidecar(&codemap_a, &opts, false).expect("u64 buildId");
        assert_eq!(sym_a.build_id, "00000000000000ff");
        assert_eq!(sym_a.stripped_abs_paths, 0);
        let bytes_a = fs::read(&sym_a.path).expect("read sym_a");
        assert_eq!(
            std::str::from_utf8(&bytes_a).expect("utf-8 canonical json"),
            "{\"buildId\":\"00000000000000ff\",\"nodes\":[{\"source\":{\"absFile\":\"/workspace/a.tsx\",\"file\":\"a.tsx\",\"line\":1}}],\"version\":1}\n",
            "canonical sidecar output must have sorted keys, compact JSON, and a single trailing newline"
        );
        assert_eq!(sym_a.sha256, independent_sha256_hex(&bytes_a));

        let sym_b = package_codemap_sidecar(&codemap_b, &opts, false).expect("hex buildId");
        let bytes_b = fs::read(&sym_b.path).expect("read sym_b");
        assert_eq!(
            bytes_a, bytes_b,
            "canonical JSON output must be deterministic across key orderings and buildId encodings"
        );
        assert_eq!(sym_a.sha256, sym_b.sha256);
    }

    #[test]
    fn sidecar_packaging_rejects_invalid_version_build_id_extension_traversal_utf8_and_non_regular()
    {
        let tmp = TempDir::new().expect("tempdir");
        let opts = sample_options(&tmp);

        assert_invalid_config_msg(
            package_codemap_sidecar(Path::new("../escape.json"), &opts, true),
            "containing `..` traversal",
        );

        let txt_path = opts.project_dir.join("codemap.txt");
        fs::write(&txt_path, r#"{"version":1,"buildId":1,"nodes":[]}"#).expect("write txt");
        assert_invalid_config_msg(
            package_codemap_sidecar(&txt_path, &opts, true),
            "must have a `.json` extension",
        );

        let dir_json = opts.project_dir.join("dir.json");
        fs::create_dir_all(&dir_json).expect("create dir.json");
        assert_invalid_config_msg(
            package_codemap_sidecar(&dir_json, &opts, true),
            "must be a regular file",
        );

        let bad_utf8 = opts.project_dir.join("bad_utf8.json");
        fs::write(&bad_utf8, [0xff, 0xfe, 0xfd]).expect("write invalid utf8");
        assert_invalid_config_msg(
            package_codemap_sidecar(&bad_utf8, &opts, true),
            "is not valid UTF-8",
        );

        let bad_ver = opts.project_dir.join("bad_ver.json");
        fs::write(
            &bad_ver,
            r#"{"version":2,"buildId":"0123456789abcdef","nodes":[]}"#,
        )
        .expect("write bad version");
        assert_invalid_config_msg(
            package_codemap_sidecar(&bad_ver, &opts, true),
            "must have `version == 1`",
        );

        for (idx, (payload, expected_reason)) in [
            (
                r#"{"version":1,"buildId":"0000000000000000","nodes":[]}"#,
                "has zero `buildId`",
            ),
            (
                r#"{"version":1,"buildId":0,"nodes":[]}"#,
                "has zero `buildId`",
            ),
            (
                r#"{"version":1,"buildId":"1234","nodes":[]}"#,
                "has malformed `buildId`",
            ),
            (
                r#"{"version":1,"buildId":"zzzzzzzzzzzzzzzz","nodes":[]}"#,
                "has malformed `buildId`",
            ),
            (r#"{"version":1,"nodes":[]}"#, "is missing `buildId`"),
        ]
        .into_iter()
        .enumerate()
        {
            let path = opts.project_dir.join(format!("bad_id_{idx}.json"));
            fs::write(&path, payload).expect("write bad buildId");
            assert_invalid_config_msg(package_codemap_sidecar(&path, &opts, true), expected_reason);
        }
    }

    #[test]
    fn sidecar_packaging_rejects_files_exceeding_32_mib() {
        let tmp = TempDir::new().expect("tempdir");
        let opts = sample_options(&tmp);
        let oversized = opts.project_dir.join("huge.json");
        let file = File::create(&oversized).expect("create huge.json");
        file.set_len(MAX_CODEMAP_BYTES + 1)
            .expect("set sparse length > 32 MiB");

        assert_invalid_config_msg(
            package_codemap_sidecar(&oversized, &opts, true),
            "exceeds maximum size of 33554432 bytes",
        );
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_packaging_rejects_direct_and_intermediate_symlinks() {
        let tmp = TempDir::new().expect("tempdir");
        let opts = sample_options(&tmp);

        let real = opts.project_dir.join("real.json");
        fs::write(
            &real,
            r#"{"version":1,"buildId":"0123456789abcdef","nodes":[]}"#,
        )
        .expect("write real codemap");

        let direct_link = opts.project_dir.join("link.json");
        std::os::unix::fs::symlink(&real, &direct_link).expect("create file symlink");
        assert_invalid_config_msg(
            package_codemap_sidecar(&direct_link, &opts, true),
            "refusing symlinked codemap at",
        );

        let real_dir = opts.project_dir.join("real_dir");
        fs::create_dir_all(&real_dir).expect("create real_dir");
        fs::write(
            real_dir.join("map.json"),
            r#"{"version":1,"buildId":"0123456789abcdef","nodes":[]}"#,
        )
        .expect("write nested codemap");
        std::os::unix::fs::symlink(&real_dir, opts.project_dir.join("sym_dir"))
            .expect("create dir symlink");

        assert_invalid_config_msg(
            package_codemap_sidecar(Path::new("sym_dir/map.json"), &opts, true),
            "refusing symlink in codemap path at",
        );
        assert_invalid_config_msg(
            package_codemap_sidecar(&opts.project_dir.join("sym_dir/map.json"), &opts, true),
            "refusing symlink in codemap path at",
        );
    }

    #[test]
    fn sidecar_packaging_covers_schema_extrema_semver_plus_and_symbols_dir_guards() {
        let tmp = TempDir::new().expect("tempdir");
        let mut opts = sample_options(&tmp);
        opts.config.version = Some("1.4.2+build.7".to_string());

        assert_invalid_config_msg(
            package_codemap_sidecar(Path::new(""), &opts, true),
            "must not be empty or contain NUL bytes",
        );
        assert_invalid_config_msg(
            package_codemap_sidecar(Path::new("bad\0name.json"), &opts, true),
            "must not be empty or contain NUL bytes",
        );

        let broken_json = opts.project_dir.join("broken.json");
        fs::write(&broken_json, "{not-valid-json").expect("write broken.json");
        assert_invalid_config_msg(
            package_codemap_sidecar(&broken_json, &opts, true),
            "invalid codemap JSON at",
        );

        let array_json = opts.project_dir.join("array.json");
        fs::write(&array_json, "[1, 2, 3]").expect("write array.json");
        assert_invalid_config_msg(
            package_codemap_sidecar(&array_json, &opts, true),
            "must have a JSON object at top level",
        );

        for (name, body, expected) in [
            (
                "no_ver.json",
                r#"{"buildId":1,"nodes":[]}"#,
                "must have `version == 1`",
            ),
            (
                "zero_ver.json",
                r#"{"version":0,"buildId":1,"nodes":[]}"#,
                "must have `version == 1`",
            ),
            (
                "str_ver.json",
                r#"{"version":"1","buildId":1,"nodes":[]}"#,
                "must have `version == 1`",
            ),
            (
                "neg_id.json",
                r#"{"version":1,"buildId":-1,"nodes":[]}"#,
                "has malformed `buildId`",
            ),
        ] {
            let p = opts.project_dir.join(name);
            fs::write(&p, body).expect("write schema edge case");
            assert_invalid_config_msg(package_codemap_sidecar(&p, &opts, true), expected);
        }

        let min_id_map = opts.project_dir.join("min_id.json");
        fs::write(&min_id_map, r#"{"version":1,"buildId":1,"nodes":[]}"#).expect("write min_id");
        let min_emitted =
            package_codemap_sidecar(&min_id_map, &opts, true).expect("buildId = 1 must succeed");
        assert_eq!(min_emitted.build_id, "0000000000000001");
        fs::remove_dir_all(&opts.out_dir).expect("clean out_dir");

        let max_id_map = opts.project_dir.join("max_id.json");
        fs::write(
            &max_id_map,
            format!(r#"{{"version":1,"buildId":{},"nodes":[]}}"#, u64::MAX),
        )
        .expect("write max_id.json");

        fs::create_dir_all(&opts.out_dir).expect("create out_dir");
        let symbols_path = opts.out_dir.join("symbols");
        fs::write(&symbols_path, b"not-a-dir").expect("write regular file at symbols");
        assert_invalid_config_msg(
            package_codemap_sidecar(&max_id_map, &opts, true),
            "exists and is not a directory",
        );
        fs::remove_file(&symbols_path).expect("remove symbols regular file");

        #[cfg(unix)]
        {
            let outside_dir = tmp.path().join("outside-symbols");
            fs::create_dir_all(&outside_dir).expect("create outside-symbols");
            std::os::unix::fs::symlink(&outside_dir, &symbols_path)
                .expect("create symlinked symbols dir");
            assert_invalid_config_msg(
                package_codemap_sidecar(&max_id_map, &opts, true),
                "refusing symlinked symbols directory at",
            );
            fs::remove_file(&symbols_path).expect("remove symlinked symbols dir");
        }

        let emitted = package_codemap_sidecar(&max_id_map, &opts, true)
            .expect("u64::MAX buildId with SemVer + metadata must succeed");
        assert_eq!(emitted.build_id, "ffffffffffffffff");
        assert!(
            emitted
                .path
                .file_name()
                .expect("file_name")
                .to_string_lossy()
                .contains("1.4.2+build.7"),
            "SemVer + metadata must be preserved in symbol filename: {}",
            emitted.path.display()
        );

        package_codemap_sidecar(&max_id_map, &opts, true).expect("idempotent atomic overwrite");
        let symbols_entries = fs::read_dir(&symbols_path)
            .expect("read symbols dir")
            .count();
        assert_eq!(
            symbols_entries, 2,
            "only .json and .sha256 files must exist"
        );

        fs::remove_file(&emitted.path).expect("remove symbol file");
        fs::create_dir_all(&emitted.path).expect("create colliding directory at symbol path");
        assert_invalid_config_msg(
            package_codemap_sidecar(&max_id_map, &opts, true),
            "refusing to overwrite directory",
        );
    }
}
