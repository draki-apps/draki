//! macOS `.app` bundle builder, inside-out Mach-O code signer, and clean `.app.tar.gz` archiver.

#[cfg(any(target_os = "macos", test))]
use std::ffi::OsString;
use std::fs::{self, File};
#[cfg(test)]
use std::io::Cursor;
use std::io::{self, BufWriter, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use draki_runtime::PluginBundleMetadata;
use flate2::Compression;
use plist::{Dictionary, Value};

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::macos::icon::build_icns_bytes;
use crate::rsyncable::RsyncableGzipWriter;

const ICON_FILE_NAME: &str = "AppIcon.icns";

const MH_MAGIC: u32 = 0xFEED_FACE;
const MH_CIGAM: u32 = 0xCEFA_EDFE;
const MH_MAGIC_64: u32 = 0xFEED_FACF;
const MH_CIGAM_64: u32 = 0xCFFA_EDFE;
const FAT_MAGIC: u32 = 0xCAFE_BABE;
const FAT_CIGAM: u32 = 0xBEBA_FECA;
const FAT_MAGIC_64: u32 = 0xCAFE_BABF;
const FAT_CIGAM_64: u32 = 0xBFBA_FECA;

const MH_EXECUTE: u32 = 2;
const MAX_FAT_ARCH_COUNT: u32 = 20;

/// Builds `<Product>.app` under `parent_dir`, returning the `.app` bundle path and raw `.icns` bytes.
pub fn build_app_bundle(options: &BundleOptions, parent_dir: &Path) -> Result<(PathBuf, Vec<u8>)> {
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
    crate::codemap::validate_bundle_resources(
        &options.project_dir,
        &options.config.macos.frameworks,
    )?;
    let resolved_resources = crate::assets::resolve_bundle_entries(
        &options.project_dir,
        &options.config.resources,
        "resource",
    )?;
    let resolved_frameworks = crate::assets::resolve_bundle_entries(
        &options.project_dir,
        &options.config.macos.frameworks,
        "macos.frameworks",
    )?;
    if let Some(ent_path) = options.config.macos.entitlements.as_deref() {
        crate::paths::resolve_within_project(&options.project_dir, ent_path, "macos.entitlements")?;
    }

    let product_name = options.config.resolved_product_name(&options.binary_name);
    let app_dir = parent_dir.join(format!("{product_name}.app"));
    let contents_dir = app_dir.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let resources_dir = contents_dir.join("Resources");

    crate::paths::remove_dir_within(parent_dir, &app_dir)?;

    fs::create_dir_all(&macos_dir).map_err(|err| BundlerError::io(&macos_dir, err))?;
    fs::create_dir_all(&resources_dir).map_err(|err| BundlerError::io(&resources_dir, err))?;

    let exec_dest = macos_dir.join(&options.binary_name);
    copy_file_clean(&options.binary_path, &exec_dest)?;
    set_executable_permissions(&exec_dest)?;

    let icns_bytes = build_icns_bytes(&options.project_dir, options.config.icon.as_deref())?;
    let icns_path = resources_dir.join(ICON_FILE_NAME);
    fs::write(&icns_path, &icns_bytes).map_err(|err| BundlerError::io(&icns_path, err))?;

    for (file_name, src) in &resolved_resources {
        copy_path_recursive(src, &resources_dir.join(file_name))?;
    }

    if !resolved_frameworks.is_empty() {
        let frameworks_dir = contents_dir.join("Frameworks");
        fs::create_dir_all(&frameworks_dir)
            .map_err(|err| BundlerError::io(&frameworks_dir, err))?;
        for (file_name, src) in &resolved_frameworks {
            copy_path_recursive(src, &frameworks_dir.join(file_name))?;
        }
    }

    let plist_dict = build_info_plist(options, &product_name);
    let plist_path = contents_dir.join("Info.plist");
    plist::to_file_xml(&plist_path, &Value::Dictionary(plist_dict))?;

    scrub_macos_metadata_junk(&app_dir)?;
    ensure_nested_macho_executables_chmod(&app_dir)?;

    if !options.no_sign {
        sign_app_bundle(&app_dir, &exec_dest, options)?;
    }

    Ok((app_dir, icns_bytes))
}

/// Archives a `.app` bundle into a deterministic, rsyncable `.app.tar.gz` updater tarball.
///
/// Preserves bundle-internal relative symlinks (such as `Frameworks/*.framework/Versions/Current`)
/// and executable permissions while omitting `.DS_Store`, AppleDouble `._*` sidecars, and
/// extended attributes so extracted signed `.app` bundles pass `codesign --verify --deep --strict`.
pub fn pack_app_tarball(app_dir: &Path, tarball_path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(app_dir).map_err(|err| BundlerError::io(app_dir, err))?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(BundlerError::InvalidConfig {
            message: format!(".app path must be a directory: {}", app_dir.display()),
        });
    }
    let root_name = app_dir
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("invalid .app directory name: {}", app_dir.display()),
        })?;

    if let Some(parent) = tarball_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| BundlerError::io(parent, err))?;
    }

    let file = File::create(tarball_path).map_err(|err| BundlerError::io(tarball_path, err))?;
    let encoder = RsyncableGzipWriter::new(
        BufWriter::with_capacity(64 * 1024, file),
        Compression::default(),
    );
    let mut tar = tar::Builder::new(encoder);
    append_app_path_sorted(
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

fn contents_entry_tier(name: &str) -> u8 {
    match name {
        "Resources" => 0,
        "Info.plist" => 2,
        "MacOS" => 3,
        "_CodeSignature" => 4,
        _ => 1,
    }
}

fn append_app_path_sorted<W: io::Write>(
    tar: &mut tar::Builder<W>,
    src: &Path,
    tar_path: &str,
    tarball_path: &Path,
    root: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, classify_within};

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

            let is_contents_dir = src.parent() == Some(root)
                && src.file_name().and_then(|s| s.to_str()) == Some("Contents");
            let mut entries: Vec<_> = fs::read_dir(src)
                .map_err(|err| BundlerError::io(src, err))?
                .collect::<io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(src, err))?;
            entries.sort_by(|a, b| {
                let a_name = a.file_name();
                let b_name = b.file_name();
                let a_lossy = a_name.to_string_lossy();
                let b_lossy = b_name.to_string_lossy();
                let tier_cmp = if is_contents_dir {
                    contents_entry_tier(&a_lossy).cmp(&contents_entry_tier(&b_lossy))
                } else {
                    std::cmp::Ordering::Equal
                };
                tier_cmp.then_with(|| crate::paths::cmp_os_str_deterministic(&a_name, &b_name))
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
                append_app_path_sorted(tar, &child_src, &child_tar, tarball_path, root, stack)?;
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
            header.set_mode(normalized_macos_bundle_file_mode(
                &opened_meta,
                src,
                tar_path,
            ));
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

/// Normalizes Unix permission bits for regular files inside a macOS `.app` bundle cross-platform:
/// - Main and nested bundle executables under `.../Contents/MacOS/...` and `MH_EXECUTE` Mach-O
///   binaries always normalize to `0o755` (including on Windows hosts where `fs::Metadata` lacks
///   Unix mode bits, or when archiving a read-only `0o444` staging tree).
/// - All other regular files normalize via [`crate::paths::bundled_file_mode`] (`0o755` if `+x` on
///   Unix, otherwise `0o644`).
pub(crate) fn normalized_macos_bundle_file_mode(
    meta: &fs::Metadata,
    host_path: &Path,
    bundle_path: &str,
) -> u32 {
    if bundle_path.contains("/Contents/MacOS/")
        || inspect_macho_file(host_path).is_some_and(|info| info.is_executable)
    {
        0o755
    } else {
        crate::paths::bundled_file_mode(meta)
    }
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
fn normalize_keychain_access_groups_value(
    val: Value,
    default_group: &str,
    source_context: &str,
) -> Result<Value> {
    match val {
        Value::Boolean(true) => Ok(Value::Array(vec![Value::String(default_group.to_string())])),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(BundlerError::InvalidConfig {
                    message: format!(
                        "macOS `keychain-access-groups` entitlement in {source_context} must not be empty"
                    ),
                });
            }
            Ok(Value::Array(vec![Value::String(trimmed.to_string())]))
        }
        Value::Array(items) => {
            if items.is_empty() {
                return Err(BundlerError::InvalidConfig {
                    message: format!(
                        "macOS `keychain-access-groups` entitlement in {source_context} must be a non-empty array of strings"
                    ),
                });
            }
            let mut normalized = Vec::with_capacity(items.len());
            for item in items {
                let Some(group) = item.as_string().map(str::trim).filter(|s| !s.is_empty()) else {
                    return Err(BundlerError::InvalidConfig {
                        message: format!(
                            "macOS `keychain-access-groups` entitlement in {source_context} must contain only non-empty strings"
                        ),
                    });
                };
                if !normalized.iter().any(|existing| existing == group) {
                    normalized.push(group.to_string());
                }
            }
            Ok(Value::Array(
                normalized.into_iter().map(Value::String).collect(),
            ))
        }
        Value::Boolean(false) => Err(BundlerError::InvalidConfig {
            message: format!(
                "macOS `keychain-access-groups` entitlement in {source_context} cannot be boolean `false`; omit the key or provide an `<array><string>...</string></array>`"
            ),
        }),
        _ => Err(BundlerError::InvalidConfig {
            message: format!(
                "macOS `keychain-access-groups` entitlement in {source_context} must be `<array><string>...</string></array>`"
            ),
        }),
    }
}

#[cfg(any(target_os = "macos", test))]
fn merge_entitlements_dict(options: &BundleOptions) -> Result<Option<Dictionary>> {
    let has_plugin_ents = !options.plugin_metadata.entitlements.is_empty();
    let user_path = options
        .config
        .macos
        .entitlements
        .as_deref()
        .map(|path| {
            crate::paths::resolve_within_project(&options.project_dir, path, "macos.entitlements")
        })
        .transpose()?;

    if user_path.is_none() && !has_plugin_ents {
        return Ok(None);
    }

    let default_keychain_group = format!(
        "$(AppIdentifierPrefix){}",
        options.config.resolved_identifier(&options.binary_name)
    );
    let mut dict = Dictionary::new();
    let mut keychain_groups: Vec<String> = Vec::new();
    for raw_entry in &options.plugin_metadata.entitlements {
        let entry = raw_entry.trim();
        if entry.is_empty() {
            continue;
        }
        if entry == "keychain-access-groups" {
            if !keychain_groups.iter().any(|g| g == &default_keychain_group) {
                keychain_groups.push(default_keychain_group.clone());
            }
        } else if let Some(raw_group) = entry.strip_prefix("keychain-access-groups:") {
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
        let ctx = path.display().to_string();
        // User keys overwrite plugin defaults when both specify the same entitlement.
        for (key, val) in user_dict {
            let normalized = if key == "keychain-access-groups" {
                normalize_keychain_access_groups_value(val, &default_keychain_group, &ctx)?
            } else {
                val
            };
            dict.insert(key, normalized);
        }
    }

    Ok(Some(dict))
}

/// Normalizes an optional signing identity string, defaulting `None` or blank strings to ad-hoc `"-"`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_signing_identity(configured: Option<&str>) -> &str {
    configured
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("-")
}

/// Builds the exact `codesign` argument vector for `target`.
///
/// - Ad-hoc (`identity == "-"`): `--force --sign - [--entitlements <plist>] <target>` (offline-safe).
/// - Non-adhoc code/bundle (`hardened_runtime == true`): adds `--options runtime --timestamp`.
/// - Non-adhoc disk image (`hardened_runtime == false`): adds `--timestamp`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn build_codesign_args(
    target: &Path,
    identity: &str,
    entitlements: Option<&Path>,
    hardened_runtime: bool,
) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("--force"),
        OsString::from("--sign"),
        OsString::from(identity),
    ];
    if identity != "-" {
        if hardened_runtime {
            args.push(OsString::from("--options"));
            args.push(OsString::from("runtime"));
        }
        args.push(OsString::from("--timestamp"));
    }
    if let Some(ent_path) = entitlements {
        args.push(OsString::from("--entitlements"));
        args.push(ent_path.as_os_str().to_os_string());
    }
    args.push(target.as_os_str().to_os_string());
    args
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MachoInfo {
    pub is_executable: bool,
}

/// Inspects a regular file's header to determine whether it is a signable thin or Universal
/// (Fat) Mach-O binary, distinguishing Universal `0xCAFEBABE` headers from Java `.class` files.
pub(crate) fn inspect_macho_file(path: &Path) -> Option<MachoInfo> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() < 16 {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 32];
    let read_len = read_up_to(&mut file, &mut header).ok()?;
    if read_len < 16 {
        return None;
    }
    if let Some(info) = parse_thin_macho_header(&header[..16]) {
        return Some(info);
    }
    parse_fat_macho_header(&mut file, &header[..read_len], meta.len())
}

fn read_up_to<R: Read>(reader: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

fn parse_thin_macho_header(hdr: &[u8]) -> Option<MachoInfo> {
    if hdr.len() < 16 {
        return None;
    }
    let magic = u32::from_be_bytes(hdr[0..4].try_into().ok()?);
    let filetype = match magic {
        MH_MAGIC | MH_MAGIC_64 => u32::from_be_bytes(hdr[12..16].try_into().ok()?),
        MH_CIGAM | MH_CIGAM_64 => u32::from_le_bytes(hdr[12..16].try_into().ok()?),
        _ => return None,
    };
    is_signable_macho_filetype(filetype).then_some(MachoInfo {
        is_executable: filetype == MH_EXECUTE,
    })
}

fn parse_fat_macho_header(file: &mut File, hdr: &[u8], file_len: u64) -> Option<MachoInfo> {
    if hdr.len() < 28 {
        return None;
    }
    let magic = u32::from_be_bytes(hdr[0..4].try_into().ok()?);
    let (is_64, little_endian) = match magic {
        FAT_MAGIC => (false, false),
        FAT_CIGAM => (false, true),
        FAT_MAGIC_64 => (true, false),
        FAT_CIGAM_64 => (true, true),
        _ => return None,
    };
    let read_u32 = |slice: &[u8]| -> Option<u32> {
        let bytes: [u8; 4] = slice.try_into().ok()?;
        Some(if little_endian {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let read_u64 = |slice: &[u8]| -> Option<u64> {
        let bytes: [u8; 8] = slice.try_into().ok()?;
        Some(if little_endian {
            u64::from_le_bytes(bytes)
        } else {
            u64::from_be_bytes(bytes)
        })
    };

    let nfat_arch = read_u32(&hdr[4..8])?;
    if !(1..=MAX_FAT_ARCH_COUNT).contains(&nfat_arch) {
        return None;
    }
    let cputype = read_u32(&hdr[8..12])?;
    if !is_apple_macho_cputype(cputype) {
        return None;
    }
    let slice_offset = if is_64 {
        read_u64(&hdr[16..24])?
    } else {
        u64::from(read_u32(&hdr[16..20])?)
    };
    if slice_offset < 28 || slice_offset.saturating_add(16) > file_len {
        return None;
    }

    file.seek(SeekFrom::Start(slice_offset)).ok()?;
    let mut slice_hdr = [0u8; 16];
    file.read_exact(&mut slice_hdr).ok()?;
    parse_thin_macho_header(&slice_hdr)
}

const fn is_signable_macho_filetype(filetype: u32) -> bool {
    // MH_EXECUTE (2), MH_FVMLIB (3), MH_PRELOAD (5), MH_DYLIB (6),
    // MH_DYLINKER (7), MH_BUNDLE (8), MH_DYLIB_STUB (9), MH_KEXT_BUNDLE (11).
    // Excludes MH_OBJECT (1), MH_CORE (4), and MH_DSYM (10).
    matches!(filetype, 2 | 3 | 5 | 6 | 7 | 8 | 9 | 11)
}

const fn is_apple_macho_cputype(cputype: u32) -> bool {
    // CPU_TYPE_I386 (7), CPU_TYPE_X86_64 (0x0100_0007), CPU_TYPE_ARM (12),
    // CPU_TYPE_ARM64 (0x0100_000C), CPU_TYPE_ARM64_32 (0x0200_000C),
    // CPU_TYPE_POWERPC (18), CPU_TYPE_POWERPC64 (0x0100_0012).
    matches!(
        cputype,
        7 | 0x0100_0007 | 12 | 0x0100_000C | 0x0200_000C | 18 | 0x0100_0012
    )
}

#[cfg(any(target_os = "macos", test))]
fn is_signable_bundle_dir(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if ext.eq_ignore_ascii_case("framework") {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        return path.join("Versions").is_dir()
            || path.join("Resources/Info.plist").is_file()
            || path.join("Info.plist").is_file()
            || (!stem.is_empty() && path.join(stem).exists());
    }
    let is_code_bundle_ext = matches!(
        ext.to_ascii_lowercase().as_str(),
        "app" | "xpc" | "appex" | "bundle" | "plugin" | "qlgenerator" | "prefpane" | "saver"
    );
    is_code_bundle_ext
        && (path.join("Contents/Info.plist").is_file()
            || path.join("Info.plist").is_file()
            || path.join("Contents/MacOS").is_dir())
}

/// Ensures nested `MH_EXECUTE` Mach-O binaries (such as `Contents/Resources/bin/rg` unpacked
/// without `+x`) carry `0o755` executable permissions inside the staged `.app` bundle.
fn ensure_nested_macho_executables_chmod(path: &Path) -> Result<()> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        if path.file_name().and_then(|s| s.to_str()) == Some("_CodeSignature") {
            return Ok(());
        }
        for entry in fs::read_dir(path).map_err(|err| BundlerError::io(path, err))? {
            let entry = entry.map_err(|err| BundlerError::io(path, err))?;
            ensure_nested_macho_executables_chmod(&entry.path())?;
        }
        return Ok(());
    }
    if inspect_macho_file(path).is_some_and(|info| info.is_executable) {
        set_executable_permissions(path)?;
    }
    Ok(())
}

/// Collects all nested Mach-O binaries and code bundles inside `app_dir` ordered strictly
/// inside-out (deepest component depth first), ending with `app_dir` itself.
///
/// `main_executable` (the outer bundle's `Contents/MacOS/<CFBundleExecutable>`) is omitted from
/// the nested pre-pass so it is signed once as part of `app_dir` with the outer entitlements.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn collect_codesign_targets(
    app_dir: &Path,
    main_executable: Option<&Path>,
) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    collect_signable(app_dir, app_dir, &mut targets);
    targets.sort_by(|left, right| {
        right
            .components()
            .count()
            .cmp(&left.components().count())
            .then_with(|| left.cmp(right))
    });
    targets.retain(|path| path != app_dir && Some(path.as_path()) != main_executable);
    targets.push(app_dir.to_path_buf());
    targets
}

#[cfg(any(target_os = "macos", test))]
fn collect_signable(root_app: &Path, path: &Path, out: &mut Vec<PathBuf>) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if let Some(file_name) = path.file_name()
        && (crate::paths::is_macos_metadata_junk(file_name) || file_name == "_CodeSignature")
    {
        return;
    }
    if meta.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                collect_signable(root_app, &entry.path(), out);
            }
        }
        if path != root_app && is_signable_bundle_dir(path) {
            out.push(path.to_path_buf());
        }
        return;
    }
    if inspect_macho_file(path).is_some() {
        out.push(path.to_path_buf());
    }
}

#[cfg(target_os = "macos")]
fn sign_app_bundle(app_dir: &Path, main_executable: &Path, options: &BundleOptions) -> Result<()> {
    use crate::runner::find_tool;

    let Some(codesign) = find_tool("codesign", options.tool_search_paths.as_deref()) else {
        return Err(BundlerError::MissingExternalTool {
            tool: "codesign".to_string(),
            purpose: "signing macOS .app bundle".to_string(),
        });
    };

    let identity = resolve_signing_identity(options.config.macos.signing_identity.as_deref());

    let (_temp_entitlements_dir, entitlements_path) =
        if let Some(merged_dict) = merge_entitlements_dict(options)? {
            let dir = tempfile::TempDir::new()
                .map_err(|err| BundlerError::io("entitlements-temp", err))?;
            let path = dir.path().join("entitlements.plist");
            plist::to_file_xml(&path, &Value::Dictionary(merged_dict))?;
            (Some(dir), Some(path))
        } else {
            (None, None)
        };

    for target in collect_codesign_targets(app_dir, Some(main_executable)) {
        let entitlements = if target == app_dir {
            entitlements_path.as_deref()
        } else {
            None
        };
        run_codesign(&codesign, &target, identity, entitlements, true)?;
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn sign_app_bundle(
    _app_dir: &Path,
    _main_executable: &Path,
    _options: &BundleOptions,
) -> Result<()> {
    // Signing requires Apple's `codesign` tool on macOS; cross-host builds emit unsigned `.app`.
    Ok(())
}

#[cfg(target_os = "macos")]
fn run_codesign(
    codesign: &Path,
    target: &Path,
    identity: &str,
    entitlements: Option<&Path>,
    hardened_runtime: bool,
) -> Result<()> {
    use std::process::Command;

    let args = build_codesign_args(target, identity, entitlements, hardened_runtime);
    let output = Command::new(codesign)
        .args(&args)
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
        let identity = resolve_signing_identity(options.config.macos.signing_identity.as_deref());
        run_codesign(&codesign, path, identity, None, false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, options);
        Ok(())
    }
}

/// Recursively deletes any `.DS_Store` or AppleDouble `._*` sidecar files under `root`
/// without following symlinks.
pub(crate) fn scrub_macos_metadata_junk(root: &Path) -> Result<()> {
    let meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(BundlerError::io(root, err)),
    };
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if !meta.is_dir() {
        if root
            .file_name()
            .is_some_and(crate::paths::is_macos_metadata_junk)
        {
            fs::remove_file(root).map_err(|err| BundlerError::io(root, err))?;
        }
        return Ok(());
    }
    for entry in fs::read_dir(root).map_err(|err| BundlerError::io(root, err))? {
        let entry = entry.map_err(|err| BundlerError::io(root, err))?;
        let child = entry.path();
        if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
            let child_meta =
                fs::symlink_metadata(&child).map_err(|err| BundlerError::io(&child, err))?;
            if child_meta.is_dir() && !child_meta.file_type().is_symlink() {
                fs::remove_dir_all(&child).map_err(|err| BundlerError::io(&child, err))?;
            } else {
                fs::remove_file(&child).map_err(|err| BundlerError::io(&child, err))?;
            }
        } else {
            scrub_macos_metadata_junk(&child)?;
        }
    }
    Ok(())
}

use crate::assets::{copy_file_clean, copy_path_recursive};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BundleConfig;
    use draki_runtime::{BundleFormat, TargetPlatform};
    use tempfile::TempDir;

    fn synthetic_thin_macho_64_le(filetype: u32) -> Vec<u8> {
        let mut buf = vec![0u8; 32];
        buf[0..4].copy_from_slice(&MH_CIGAM_64.to_be_bytes());
        buf[4..8].copy_from_slice(&0x0100_000Cu32.to_le_bytes()); // CPU_TYPE_ARM64
        buf[12..16].copy_from_slice(&filetype.to_le_bytes());
        buf
    }

    fn synthetic_fat_macho(filetype: u32) -> Vec<u8> {
        let mut buf = vec![0u8; 96];
        buf[0..4].copy_from_slice(&FAT_MAGIC.to_be_bytes());
        buf[4..8].copy_from_slice(&1u32.to_be_bytes()); // nfat_arch = 1
        buf[8..12].copy_from_slice(&0x0100_000Cu32.to_be_bytes()); // CPU_TYPE_ARM64
        buf[16..20].copy_from_slice(&64u32.to_be_bytes()); // slice offset = 64
        buf[20..24].copy_from_slice(&32u32.to_be_bytes()); // slice size = 32
        buf[64..96].copy_from_slice(&synthetic_thin_macho_64_le(filetype));
        buf
    }

    #[test]
    fn inspect_macho_recognizes_thin_and_fat_binaries_and_rejects_java_class_and_scripts() {
        let tmp = TempDir::new().expect("temp dir");

        let exec_path = tmp.path().join("rg");
        fs::write(&exec_path, synthetic_thin_macho_64_le(MH_EXECUTE)).unwrap();
        assert_eq!(
            inspect_macho_file(&exec_path),
            Some(MachoInfo {
                is_executable: true
            })
        );

        let dylib_path = tmp.path().join("libdemo.dylib");
        fs::write(&dylib_path, synthetic_thin_macho_64_le(6)).unwrap();
        assert_eq!(
            inspect_macho_file(&dylib_path),
            Some(MachoInfo {
                is_executable: false
            })
        );

        let fat_path = tmp.path().join("universal-helper");
        fs::write(&fat_path, synthetic_fat_macho(MH_EXECUTE)).unwrap();
        assert_eq!(
            inspect_macho_file(&fat_path),
            Some(MachoInfo {
                is_executable: true
            })
        );

        // Relocatable .o object file (MH_OBJECT == 1) must not be treated as signable code.
        let obj_path = tmp.path().join("chunk.o");
        fs::write(&obj_path, synthetic_thin_macho_64_le(1)).unwrap();
        assert_eq!(inspect_macho_file(&obj_path), None);

        // Java .class file also starts with 0xCAFEBABE (minor=0, major=61 for Java 17).
        let java_path = tmp.path().join("Main.class");
        let mut java_bytes = vec![0u8; 64];
        java_bytes[0..4].copy_from_slice(&0xCAFE_BABEu32.to_be_bytes());
        java_bytes[4..8].copy_from_slice(&0x0000_003Du32.to_be_bytes());
        fs::write(&java_path, java_bytes).unwrap();
        assert_eq!(inspect_macho_file(&java_path), None);

        let script_path = tmp.path().join("run.sh");
        fs::write(&script_path, b"#!/bin/sh\necho hello world from script\n").unwrap();
        assert_eq!(inspect_macho_file(&script_path), None);
    }

    #[test]
    fn collect_codesign_targets_orders_nested_macho_and_bundles_strictly_inside_out() {
        let tmp = TempDir::new().expect("temp dir");
        let app = tmp.path().join("Spark.app");
        let main_exec = app.join("Contents/MacOS/spark");
        let sibling_exec = app.join("Contents/MacOS/spark-helper");
        let rg_bin = app.join("Contents/Resources/bin/rg");
        let script = app.join("Contents/Resources/bin/env.sh");
        let fw_dir = app.join("Contents/Frameworks/Demo.framework");
        let fw_bin = fw_dir.join("Versions/A/Demo");
        let plugin_dir = app.join("Contents/PlugIns/Preview.bundle");
        let plugin_bin = plugin_dir.join("Contents/MacOS/Preview");

        for file in [&main_exec, &sibling_exec, &rg_bin] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, synthetic_thin_macho_64_le(MH_EXECUTE)).unwrap();
        }
        fs::write(&script, b"#!/bin/sh\nexit 0\n").unwrap();

        fs::create_dir_all(fw_bin.parent().unwrap()).unwrap();
        fs::write(&fw_bin, synthetic_thin_macho_64_le(6)).unwrap();

        fs::create_dir_all(plugin_bin.parent().unwrap()).unwrap();
        fs::write(&plugin_bin, synthetic_thin_macho_64_le(8)).unwrap();
        fs::write(plugin_dir.join("Contents/Info.plist"), b"<plist/>").unwrap();

        // Exclusions: data-only .bundle without Info.plist, _CodeSignature contents,
        // AppleDouble sidecar with Mach-O bytes, and framework relative symlinks.
        let asset_bundle = app.join("Contents/Resources/Themes.bundle");
        fs::create_dir_all(&asset_bundle).unwrap();
        fs::write(asset_bundle.join("theme.json"), b"{}").unwrap();
        fs::create_dir_all(app.join("Contents/_CodeSignature")).unwrap();
        fs::write(
            app.join("Contents/_CodeSignature/CodeResources"),
            synthetic_thin_macho_64_le(MH_EXECUTE),
        )
        .unwrap();
        fs::write(
            app.join("Contents/MacOS/._spark"),
            synthetic_thin_macho_64_le(MH_EXECUTE),
        )
        .unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("A", fw_dir.join("Versions/Current")).unwrap();
            std::os::unix::fs::symlink("Versions/Current/Demo", fw_dir.join("Demo")).unwrap();
        }

        let targets = collect_codesign_targets(&app, Some(&main_exec));
        assert_eq!(
            targets.len(),
            7,
            "must include only real nested Mach-O files, real code bundles, and outer .app: {targets:?}"
        );
        assert_eq!(targets.last(), Some(&app), "outer .app must be signed last");
        assert!(
            !targets.contains(&main_exec),
            "main CFBundleExecutable is signed once with outer .app and entitlements"
        );
        assert!(
            !targets.contains(&script),
            "non-Mach-O scripts are sealed via CodeResources, not standalone codesign"
        );
        assert!(
            !targets.contains(&asset_bundle),
            "data-only .bundle without Info.plist must not be signed"
        );
        assert!(
            targets.contains(&rg_bin),
            "Resources/bin/rg Mach-O must be signed"
        );
        assert!(
            targets.contains(&sibling_exec),
            "sibling MacOS helper must be signed"
        );

        let pos = |p: &Path| targets.iter().position(|x| x == p).expect("target present");
        assert!(
            pos(&fw_bin) < pos(&fw_dir),
            "framework binary before .framework"
        );
        assert!(
            pos(&plugin_bin) < pos(&plugin_dir),
            "plugin binary before .bundle"
        );
        assert!(pos(&fw_dir) < pos(&app), ".framework before outer .app");
        assert!(pos(&plugin_dir) < pos(&app), ".bundle before outer .app");
        assert!(
            pos(&rg_bin) < pos(&app),
            "Resources/bin/rg before outer .app"
        );
    }

    #[test]
    fn resolve_signing_identity_and_codesign_args_handle_adhoc_and_developer_id() {
        assert_eq!(resolve_signing_identity(None), "-");
        assert_eq!(resolve_signing_identity(Some("")), "-");
        assert_eq!(resolve_signing_identity(Some("   ")), "-");
        assert_eq!(resolve_signing_identity(Some(" - ")), "-");
        assert_eq!(
            resolve_signing_identity(Some("  Developer ID Application: Acme (TEAM123)  ")),
            "Developer ID Application: Acme (TEAM123)"
        );

        let app_path = Path::new("Spark.app");
        let ent_path = Path::new("entitlements.plist");
        let dmg_path = Path::new("Spark.dmg");

        let adhoc_args = build_codesign_args(app_path, "-", Some(ent_path), true);
        assert_eq!(
            adhoc_args,
            vec![
                OsString::from("--force"),
                OsString::from("--sign"),
                OsString::from("-"),
                OsString::from("--entitlements"),
                OsString::from("entitlements.plist"),
                OsString::from("Spark.app"),
            ]
        );

        let dev_app_args = build_codesign_args(
            app_path,
            "Developer ID Application: Acme (TEAM123)",
            Some(ent_path),
            true,
        );
        assert_eq!(
            dev_app_args,
            vec![
                OsString::from("--force"),
                OsString::from("--sign"),
                OsString::from("Developer ID Application: Acme (TEAM123)"),
                OsString::from("--options"),
                OsString::from("runtime"),
                OsString::from("--timestamp"),
                OsString::from("--entitlements"),
                OsString::from("entitlements.plist"),
                OsString::from("Spark.app"),
            ]
        );

        let dev_dmg_args = build_codesign_args(
            dmg_path,
            "Developer ID Application: Acme (TEAM123)",
            None,
            false,
        );
        assert_eq!(
            dev_dmg_args,
            vec![
                OsString::from("--force"),
                OsString::from("--sign"),
                OsString::from("Developer ID Application: Acme (TEAM123)"),
                OsString::from("--timestamp"),
                OsString::from("Spark.dmg"),
            ]
        );
    }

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
            signing_private_key: None,
            flat_asset_urls: None,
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
            signing_private_key: None,
            flat_asset_urls: None,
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

    #[test]
    fn merge_entitlements_handles_empty_none_and_rejects_non_dictionary_plist() {
        let tmp = TempDir::new().expect("temp dir");
        let base_opts = BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("bin"),
            binary_name: "demo".to_string(),
            out_dir: tmp.path().join("out"),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App],
            config: BundleConfig::default(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        };

        assert_eq!(merge_entitlements_dict(&base_opts).unwrap(), None);

        let bad_plist = tmp.path().join("array.entitlements.plist");
        plist::to_file_xml(&bad_plist, &Value::Array(vec![Value::Boolean(true)])).unwrap();
        let mut bad_cfg = BundleConfig::default();
        bad_cfg.macos.entitlements = Some(PathBuf::from("array.entitlements.plist"));
        let err = merge_entitlements_dict(&BundleOptions {
            config: bad_cfg,
            ..base_opts.clone()
        })
        .expect_err("non-dictionary entitlements plist must fail");
        assert!(matches!(
            err,
            BundlerError::InvalidConfig { ref message } if message.contains("root dictionary")
        ));

        // Bare `"keychain-access-groups"` in plugin metadata converts to `<array><string>$(AppIdentifierPrefix)<id></string></array>`
        // and never serializes as `<true/>`.
        let id_cfg = BundleConfig {
            identifier: Some("dev.draki.vault".to_string()),
            ..BundleConfig::default()
        };
        let bare_plugin_merged = merge_entitlements_dict(&BundleOptions {
            config: id_cfg.clone(),
            plugin_metadata: PluginBundleMetadata {
                entitlements: vec!["keychain-access-groups".to_string()],
                ..PluginBundleMetadata::default()
            },
            ..base_opts.clone()
        })
        .expect("bare keychain-access-groups converts cleanly")
        .expect("dictionary present");
        let mut bare_xml = Vec::new();
        plist::to_writer_xml(&mut bare_xml, &Value::Dictionary(bare_plugin_merged)).unwrap();
        let bare_xml_str = String::from_utf8(bare_xml).unwrap();
        assert!(
            bare_xml_str.contains("<key>keychain-access-groups</key>")
                && bare_xml_str.contains("<array>")
                && bare_xml_str.contains("<string>$(AppIdentifierPrefix)dev.draki.vault</string>")
                && !bare_xml_str.contains("<true/>"),
            "expected array-valued keychain-access-groups XML plist, got:\n{bare_xml_str}"
        );

        // User plist with `<key>keychain-access-groups</key><true/>` converts to `<array><string>...</string></array>`.
        let bool_true_plist = tmp.path().join("bool-true.entitlements.plist");
        let mut bool_true_dict = Dictionary::new();
        bool_true_dict.insert("keychain-access-groups".to_string(), Value::Boolean(true));
        plist::to_file_xml(&bool_true_plist, &Value::Dictionary(bool_true_dict)).unwrap();
        let mut bool_true_cfg = id_cfg.clone();
        bool_true_cfg.macos.entitlements = Some(PathBuf::from("bool-true.entitlements.plist"));
        let converted = merge_entitlements_dict(&BundleOptions {
            config: bool_true_cfg,
            ..base_opts.clone()
        })
        .expect("boolean true keychain-access-groups in user plist converts to array")
        .expect("dictionary present");
        let mut conv_xml = Vec::new();
        plist::to_writer_xml(&mut conv_xml, &Value::Dictionary(converted)).unwrap();
        let conv_xml_str = String::from_utf8(conv_xml).unwrap();
        assert!(
            conv_xml_str.contains("<array>")
                && conv_xml_str.contains("<string>$(AppIdentifierPrefix)dev.draki.vault</string>")
                && !conv_xml_str.contains("<true/>"),
            "expected converted array XML plist, got:\n{conv_xml_str}"
        );

        // Invalid user `keychain-access-groups` values (`false`, empty array, non-string element) fail closed.
        for (file_name, invalid_val) in [
            ("bool-false.plist", Value::Boolean(false)),
            ("empty-array.plist", Value::Array(Vec::new())),
            (
                "non-string-item.plist",
                Value::Array(vec![Value::Boolean(true)]),
            ),
        ] {
            let invalid_path = tmp.path().join(file_name);
            let mut d = Dictionary::new();
            d.insert("keychain-access-groups".to_string(), invalid_val);
            plist::to_file_xml(&invalid_path, &Value::Dictionary(d)).unwrap();
            let mut cfg = id_cfg.clone();
            cfg.macos.entitlements = Some(PathBuf::from(file_name));
            let err = merge_entitlements_dict(&BundleOptions {
                config: cfg,
                ..base_opts.clone()
            })
            .expect_err("invalid keychain-access-groups type must fail");
            assert!(
                matches!(err, BundlerError::InvalidConfig { ref message } if message.contains("keychain-access-groups")),
                "unexpected error for {file_name}: {err:?}"
            );
        }
    }

    #[test]
    fn pack_app_tarball_rejects_non_directory_and_strips_metadata_junk_cross_platform() {
        use flate2::read::GzDecoder;

        let tmp = TempDir::new().expect("temp dir");
        let not_a_dir = tmp.path().join("plain-file.app");
        fs::write(&not_a_dir, b"not a directory").unwrap();
        let err = pack_app_tarball(&not_a_dir, &tmp.path().join("bad.tar.gz"))
            .expect_err("regular file must be rejected");
        assert!(matches!(
            err,
            BundlerError::InvalidConfig { ref message } if message.contains("must be a directory")
        ));

        let app_dir = tmp.path().join("Sample.app");
        fs::create_dir_all(app_dir.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(app_dir.join("Contents/Resources/bin")).unwrap();
        fs::create_dir_all(app_dir.join("Contents/Frameworks")).unwrap();
        fs::write(app_dir.join("Contents/MacOS/sample"), b"bin").unwrap();
        fs::write(
            app_dir.join("Contents/Resources/bin/helper"),
            synthetic_thin_macho_64_le(MH_EXECUTE),
        )
        .unwrap();
        fs::write(
            app_dir.join("Contents/Frameworks/libdemo.dylib"),
            synthetic_thin_macho_64_le(6),
        )
        .unwrap();
        fs::write(app_dir.join("Contents/Info.plist"), b"<plist/>").unwrap();
        fs::write(app_dir.join(".DS_Store"), b"junk").unwrap();
        fs::write(app_dir.join("Contents/._Info.plist"), b"appledouble").unwrap();

        let tar_path = tmp.path().join("dist/Sample.app.tar.gz");
        pack_app_tarball(&app_dir, &tar_path).expect("pack clean .app.tar.gz");

        let gz_bytes = fs::read(&tar_path).unwrap();
        let mut archive = tar::Archive::new(GzDecoder::new(Cursor::new(&gz_bytes)));
        let mut modes = std::collections::BTreeMap::new();
        for entry in archive.entries().unwrap() {
            let entry = entry.unwrap();
            let name = entry.path().unwrap().to_string_lossy().replace('\\', "/");
            let mode = entry.header().mode().unwrap() & 0o777;
            modes.insert(name, mode);
        }
        assert_eq!(
            modes.get("Sample.app/Contents/MacOS/sample"),
            Some(&0o755),
            "Contents/MacOS executable without Unix +x bit must still normalize to 0o755"
        );
        assert_eq!(
            modes.get("Sample.app/Contents/Resources/bin/helper"),
            Some(&0o755),
            "MH_EXECUTE Mach-O helper without Unix +x bit must normalize to 0o755"
        );
        assert_eq!(
            modes.get("Sample.app/Contents/Frameworks/libdemo.dylib"),
            Some(&0o644),
            "non-executable MH_DYLIB without Unix +x bit must remain 0o644"
        );
        assert_eq!(modes.get("Sample.app/Contents/Info.plist"), Some(&0o644));
        assert!(
            !modes
                .keys()
                .any(|n| n.ends_with(".DS_Store") || n.contains("/._")),
            "tarball must exclude .DS_Store and ._* sidecars: {modes:?}"
        );
    }
}
