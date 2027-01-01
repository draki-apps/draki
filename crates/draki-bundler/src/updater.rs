//! Updater manifest and `.blockmap` generator powered by `aws-lc-rs::digest::SHA256`
//! and `updater-plus`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use aws_lc_rs::digest;
use aws_lc_rs::signature::Ed25519KeyPair;
use draki_runtime::{BundleFormat, TargetPlatform};
use serde::{Deserialize, Serialize};
use updater_plus::{BlockMap, ChunkerConfig};

use crate::error::{BundlerError, Result};
use crate::runner::arch_from_triple;
use crate::{BundleArtifact, BundleOptions};

const HASH_BUF_SIZE: usize = 64 * 1024;

/// Single artifact checksum and optional `.blockmap` entry inside `update-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateArtifactEntry {
    pub format: BundleFormat,
    pub file_name: String,
    pub relative_path: String,
    pub kind: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockmap_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockmap_sha256: Option<String>,
}

/// Per-platform downloadable release entry matching `draki-plugin-updater::PlatformRelease`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePlatformEntry {
    pub url: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockmap_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockmap_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// Ed25519 signature over the canonical `draki-update-manifest-v1` payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_signature: Option<String>,
}

/// Top-level `update-manifest.json` structure emitted by `draki bundle --updater`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub version: String,
    pub product_name: String,
    pub identifier: String,
    pub target: String,
    pub platform: TargetPlatform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(rename = "pub_date", default, skip_serializing_if = "Option::is_none")]
    pub pub_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pubkey: Option<String>,
    #[serde(default)]
    pub platforms: BTreeMap<String, UpdatePlatformEntry>,
    pub artifacts: Vec<UpdateArtifactEntry>,
}

/// Computes the lowercase hexadecimal SHA-256 digest of a byte slice using `aws-lc-rs`.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let hash = digest::digest(&digest::SHA256, bytes);
    encode_hex(hash.as_ref())
}

/// Computes the streaming SHA-256 digest and byte size of a single regular file using `aws-lc-rs`.
pub fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let mut file = File::open(path).map_err(|err| BundlerError::io(path, err))?;
    let mut ctx = digest::Context::new(&digest::SHA256);
    let mut buf = [0u8; HASH_BUF_SIZE];
    let mut total_size = 0u64;

    loop {
        let read = file
            .read(&mut buf)
            .map_err(|err| BundlerError::io(path, err))?;
        if read == 0 {
            break;
        }
        ctx.update(&buf[..read]);
        total_size += read as u64;
    }

    Ok((encode_hex(ctx.finish().as_ref()), total_size))
}

/// Computes a deterministic recursive SHA-256 digest and total byte size over a directory tree.
/// Symlinks contribute their target path bytes instead of being skipped.
pub fn sha256_directory(root: &Path) -> Result<(String, u64)> {
    let mut entries = Vec::new();
    collect_hash_entries(root, root, &mut entries)?;

    let mut ctx = digest::Context::new(&digest::SHA256);
    let mut buf = [0u8; HASH_BUF_SIZE];
    let mut total_size = 0u64;

    for entry in entries {
        match entry {
            HashEntry::File {
                rel_posix,
                abs_path,
            } => {
                let meta = fs::symlink_metadata(&abs_path)
                    .map_err(|err| BundlerError::io(&abs_path, err))?;
                ctx.update(rel_posix.as_bytes());
                ctx.update(&[0u8]);
                ctx.update(b"file");
                ctx.update(&[0u8]);
                ctx.update(&meta.len().to_le_bytes());
                let mut file =
                    File::open(&abs_path).map_err(|err| BundlerError::io(&abs_path, err))?;
                loop {
                    let read = file
                        .read(&mut buf)
                        .map_err(|err| BundlerError::io(&abs_path, err))?;
                    if read == 0 {
                        break;
                    }
                    ctx.update(&buf[..read]);
                    total_size += read as u64;
                }
            }
            HashEntry::Symlink { rel_posix, target } => {
                ctx.update(rel_posix.as_bytes());
                ctx.update(&[0u8]);
                ctx.update(b"link");
                ctx.update(&[0u8]);
                ctx.update(&target);
                total_size += target.len() as u64;
            }
        }
    }

    Ok((encode_hex(ctx.finish().as_ref()), total_size))
}

/// Generates the in-memory [`UpdateManifest`] describing every produced artifact, its SHA-256
/// digest, `.blockmap` metadata, and the primary downloadable entry in `platforms[target]`.
pub fn generate_update_manifest(
    options: &BundleOptions,
    artifacts: &[BundleArtifact],
) -> Result<UpdateManifest> {
    build_update_manifest(options, artifacts, false)
}

/// Writes `<out_dir>/update-manifest.json` describing every produced artifact, its SHA-256 hash,
/// `platforms[target]` release entry, and for regular file artifacts an adjacent
/// `updater-plus`-compatible `<artifact>.blockmap`.
pub fn write_update_manifest(
    options: &BundleOptions,
    artifacts: &[BundleArtifact],
) -> Result<PathBuf> {
    let manifest = build_update_manifest(options, artifacts, true)?;

    fs::create_dir_all(&options.out_dir).map_err(|err| BundlerError::io(&options.out_dir, err))?;
    let manifest_path = options.out_dir.join("update-manifest.json");
    let json = format!("{}\n", serde_json::to_string_pretty(&manifest)?);
    fs::write(&manifest_path, json).map_err(|err| BundlerError::io(&manifest_path, err))?;

    Ok(manifest_path)
}

fn format_manifest_rel_path(path: &Path, out_dir: &Path, flat_urls: bool) -> String {
    if flat_urls && let Some(name) = path.file_name().map(|s| s.to_string_lossy().into_owned()) {
        return name;
    }
    path.strip_prefix(out_dir)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn build_update_manifest(
    options: &BundleOptions,
    artifacts: &[BundleArtifact],
    write_blockmaps: bool,
) -> Result<UpdateManifest> {
    let flat_urls = options.config.updater.flat_asset_urls.unwrap_or(false)
        || std::env::var("DRAKI_UPDATER_FLAT_URLS")
            .ok()
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    let mut entries = Vec::with_capacity(artifacts.len());

    for artifact in artifacts {
        let (kind, (sha256, size), blockmap_file, blockmap_sha256) = if artifact.path.is_dir() {
            (
                "directory".to_string(),
                sha256_directory(&artifact.path)?,
                None,
                None,
            )
        } else {
            let file_hash = sha256_file(&artifact.path)?;
            let bm_artifact =
                BlockMap::generate_from_path(&artifact.path, ChunkerConfig::default())?;
            let bm_bytes = bm_artifact.blockmap.to_gzip_bytes()?;
            let bm_path = blockmap_path_for(&artifact.path);
            if write_blockmaps {
                fs::write(&bm_path, &bm_bytes).map_err(|err| BundlerError::io(&bm_path, err))?;
            }
            let bm_sha256 = sha256_bytes(&bm_bytes);
            let bm_rel = format_manifest_rel_path(&bm_path, &options.out_dir, flat_urls);
            ("file".to_string(), file_hash, Some(bm_rel), Some(bm_sha256))
        };

        let file_name = artifact
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        let relative_path = format_manifest_rel_path(&artifact.path, &options.out_dir, flat_urls);

        entries.push(UpdateArtifactEntry {
            format: artifact.format,
            file_name,
            relative_path,
            kind,
            size,
            sha256,
            blockmap_file,
            blockmap_sha256,
        });
    }

    let version = options.config.resolved_version();
    let endpoint_base = options
        .config
        .updater
        .endpoints
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(|ep| {
            resolve_endpoint_base_url(
                ep,
                &options.target_triple,
                options.target_platform,
                &version,
            )
        })
        .filter(|base| !base.is_empty());

    let pub_date = resolve_pub_date(options);
    let signing = load_signing_key(options)?;
    let mut platforms = BTreeMap::new();
    if let Some(primary) = select_primary_artifact(&entries) {
        let url = join_artifact_url(endpoint_base.as_deref(), &primary.relative_path);
        let blockmap_url = primary
            .blockmap_file
            .as_deref()
            .map(|rel| join_artifact_url(endpoint_base.as_deref(), rel));
        let signature = match &signing {
            Some(key) => {
                let path = artifact_path_for(options, artifacts, primary)?;
                Some(sign_artifact(key, &path)?)
            }
            None => None,
        };
        let manifest_signature = signing.as_ref().map(|key| {
            let payload = canonical_manifest_payload(
                &version,
                &options.target_triple,
                &url,
                &primary.sha256,
                primary.size,
                blockmap_url.as_deref().unwrap_or(""),
                primary.blockmap_sha256.as_deref().unwrap_or(""),
                pub_date.as_deref().unwrap_or(""),
            );
            encode_base64(key.sign(payload.as_bytes()).as_ref())
        });
        platforms.insert(
            options.target_triple.clone(),
            UpdatePlatformEntry {
                url,
                sha256: primary.sha256.clone(),
                size: primary.size,
                blockmap_url,
                blockmap_sha256: primary.blockmap_sha256.clone(),
                signature,
                manifest_signature,
            },
        );
    };

    Ok(UpdateManifest {
        version,
        product_name: options.config.resolved_product_name(&options.binary_name),
        identifier: options.config.resolved_identifier(&options.binary_name),
        target: options.target_triple.clone(),
        platform: options.target_platform,
        notes: None,
        pub_date,
        channel: options.config.updater.channel.clone(),
        endpoints: options.config.updater.endpoints.clone(),
        pubkey: options.config.updater.pubkey.clone(),
        platforms,
        artifacts: entries,
    })
}

fn select_primary_artifact(entries: &[UpdateArtifactEntry]) -> Option<&UpdateArtifactEntry> {
    entries
        .iter()
        .filter(|entry| entry.kind == "file")
        .min_by_key(|entry| primary_artifact_rank(entry))
}

fn primary_artifact_rank(entry: &UpdateArtifactEntry) -> u8 {
    match entry.format {
        BundleFormat::AppTarGz | BundleFormat::Nsis => 0,
        BundleFormat::AppImage if entry.file_name.ends_with(".AppImage") => 0,
        BundleFormat::Dmg | BundleFormat::Msi | BundleFormat::Deb => 1,
        BundleFormat::PortableZip | BundleFormat::Rpm => 2,
        BundleFormat::AppImage => 3,
        _ => 4,
    }
}

fn join_artifact_url(base: Option<&str>, relative_path: &str) -> String {
    let encoded_rel = encode_url_path(relative_path.trim_start_matches('/'));
    match base
        .map(|b| b.trim_end_matches('/'))
        .filter(|b| !b.is_empty())
    {
        Some(base) if encoded_rel.is_empty() => base.to_string(),
        Some(base) => format!("{base}/{encoded_rel}"),
        None => encoded_rel,
    }
}

fn resolve_endpoint_base_url(
    raw_endpoint: &str,
    target_triple: &str,
    target_platform: TargetPlatform,
    version: &str,
) -> String {
    let encoded_target = encode_url_segment(target_triple);
    let encoded_arch = encode_url_segment(arch_from_triple(target_triple));
    let encoded_platform = encode_url_segment(target_platform.as_str());
    let encoded_version = encode_url_segment(version);
    let expanded = raw_endpoint
        .replace("{{target}}", &encoded_target)
        .replace("{{arch}}", &encoded_arch)
        .replace("{{platform}}", &encoded_platform)
        .replace("{{version}}", &encoded_version);

    let without_suffix = expanded.split(['?', '#']).next().unwrap_or(&expanded);

    let path_start = without_suffix
        .find("://")
        .map(|scheme_end| {
            let after_scheme = scheme_end + 3;
            without_suffix[after_scheme..]
                .find('/')
                .map(|slash| after_scheme + slash)
                .unwrap_or(without_suffix.len())
        })
        .unwrap_or(0);

    let (origin, path) = without_suffix.split_at(path_start);
    if path.is_empty() || path == "/" {
        return origin.to_string();
    }

    let trimmed_path = if let Some(stripped) = path.strip_suffix('/') {
        stripped.trim_end_matches('/')
    } else {
        let last_segment = path.rsplit('/').next().unwrap_or("");
        if last_segment.to_ascii_lowercase().ends_with(".json") {
            match path.rfind('/') {
                Some(idx) => path[..idx].trim_end_matches('/'),
                None => "",
            }
        } else {
            path
        }
    };

    format!("{origin}{trimmed_path}")
}

fn encode_url_segment(segment: &str) -> String {
    percent_encode(segment, false)
}

fn encode_url_path(path: &str) -> String {
    percent_encode(path, true)
}

fn percent_encode(input: &str, allow_slash: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~')
            || (allow_slash && byte == b'/');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }
    out
}

enum HashEntry {
    File {
        rel_posix: String,
        abs_path: PathBuf,
    },
    Symlink {
        rel_posix: String,
        target: Vec<u8>,
    },
}

fn collect_hash_entries(root: &Path, current: &Path, out: &mut Vec<HashEntry>) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(current)
        .map_err(|err| BundlerError::io(current, err))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|err| BundlerError::io(current, err))?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|err| BundlerError::io(&path, err))?;
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path).map_err(|err| BundlerError::io(&path, err))?;
            out.push(HashEntry::Symlink {
                rel_posix: rel,
                target: symlink_target_bytes(&target),
            });
        } else if meta.is_dir() {
            collect_hash_entries(root, &path, out)?;
        } else if meta.is_file() {
            out.push(HashEntry::File {
                rel_posix: rel,
                abs_path: path,
            });
        }
    }
    Ok(())
}

fn symlink_target_bytes(target: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        target.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        target.to_string_lossy().as_bytes().to_vec()
    }
}

fn resolve_pub_date(options: &BundleOptions) -> Option<String> {
    if let Some(configured) = options
        .config
        .updater
        .pub_date
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(configured.to_string());
    }
    Some(utc_now_rfc3339())
}

fn artifact_path_for(
    options: &BundleOptions,
    artifacts: &[BundleArtifact],
    entry: &UpdateArtifactEntry,
) -> Result<PathBuf> {
    let flat_urls = options.config.updater.flat_asset_urls.unwrap_or(false)
        || std::env::var("DRAKI_UPDATER_FLAT_URLS")
            .ok()
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    artifacts
        .iter()
        .find(|artifact| {
            format_manifest_rel_path(&artifact.path, &options.out_dir, flat_urls)
                == entry.relative_path
        })
        .map(|artifact| artifact.path.clone())
        .ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("missing artifact for {}", entry.relative_path),
        })
}

fn sign_artifact(key: &Ed25519KeyPair, path: &Path) -> Result<String> {
    let bytes = fs::read(path).map_err(|err| BundlerError::io(path, err))?;
    Ok(encode_base64(key.sign(&bytes).as_ref()))
}

#[allow(clippy::too_many_arguments)]
pub fn canonical_manifest_payload(
    version: &str,
    platform_key: &str,
    url: &str,
    sha256: &str,
    size: u64,
    blockmap_url: &str,
    blockmap_sha256: &str,
    pub_date: &str,
) -> String {
    format!(
        "draki-update-manifest-v1\nversion={version}\nplatform={platform_key}\nurl={url}\nsha256={sha256}\nsize={size}\nblockmap_url={blockmap_url}\nblockmap_sha256={blockmap_sha256}\npub_date={pub_date}\n"
    )
}

fn load_signing_key(options: &BundleOptions) -> Result<Option<Ed25519KeyPair>> {
    let from_env = std::env::var("DRAKI_SIGNING_PRIVATE_KEY").ok();
    let configured = options.config.updater.signing.private_key.as_deref();
    let raw = from_env
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| configured.map(str::trim).filter(|value| !value.is_empty()));
    let Some(raw) = raw else {
        return Ok(None);
    };
    parse_ed25519_private_key(raw).map(Some)
}

fn parse_ed25519_private_key(raw: &str) -> Result<Ed25519KeyPair> {
    let trimmed = raw.trim();
    let der = if trimmed.contains("BEGIN") {
        let body: String = trimmed
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect::<String>()
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
        decode_base64(&body)?
    } else {
        decode_base64(trimmed)?
    };
    if der.len() == 32 {
        return Ed25519KeyPair::from_seed_unchecked(&der).map_err(|err| {
            BundlerError::InvalidConfig {
                message: format!("invalid Ed25519 seed: {err}"),
            }
        });
    }
    Ed25519KeyPair::from_pkcs8(&der)
        .or_else(|_| Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der))
        .map_err(|err| BundlerError::InvalidConfig {
            message: format!("invalid Ed25519 PKCS#8 private key: {err}"),
        })
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let chunk = ((bytes[index] as u32) << 16)
            | ((bytes[index + 1] as u32) << 8)
            | bytes[index + 2] as u32;
        out.push(TABLE[((chunk >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((chunk >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((chunk >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(chunk & 0x3F) as usize] as char);
        index += 3;
    }
    let rest = bytes.len() - index;
    if rest == 1 {
        let chunk = (bytes[index] as u32) << 16;
        out.push(TABLE[((chunk >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((chunk >> 12) & 0x3F) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rest == 2 {
        let chunk = ((bytes[index] as u32) << 16) | ((bytes[index + 1] as u32) << 8);
        out.push(TABLE[((chunk >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((chunk >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((chunk >> 6) & 0x3F) as usize] as char);
        out.push('=');
    }
    out
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let compact: String = input.chars().filter(|ch| !ch.is_whitespace()).collect();
    let url_safe = compact.contains('-') || compact.contains('_');
    let normalized: String = if url_safe {
        compact.replace('-', "+").replace('_', "/")
    } else {
        compact
    };
    let mut padded = normalized;
    while !padded.len().is_multiple_of(4) {
        padded.push('=');
    }
    fn val(ch: u8) -> Result<u8> {
        match ch {
            b'A'..=b'Z' => Ok(ch - b'A'),
            b'a'..=b'z' => Ok(ch - b'a' + 26),
            b'0'..=b'9' => Ok(ch - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(BundlerError::InvalidConfig {
                message: "invalid base64 private key".to_string(),
            }),
        }
    }
    let bytes = padded.as_bytes();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        if chunk.len() < 4 {
            break;
        }
        let (a, b, c, d) = (chunk[0], chunk[1], chunk[2], chunk[3]);
        let av = val(a)?;
        let bv = val(b)?;
        out.push((av << 2) | (bv >> 4));
        if c != b'=' {
            let cv = val(c)?;
            out.push((bv << 4) | (cv >> 2));
            if d != b'=' {
                let dv = val(d)?;
                out.push((cv << 6) | dv);
            }
        }
    }
    Ok(out)
}

fn utc_now_rfc3339() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format_rfc3339(secs)
}

fn format_rfc3339(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let secs_of_day = (unix_secs % 86_400) as u32;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn blockmap_path_for(artifact_path: &Path) -> PathBuf {
    let mut os = artifact_path.as_os_str().to_os_string();
    os.push(".blockmap");
    PathBuf::from(os)
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BundleArtifact, BundleConfig, BundleOptions, UpdaterBundleConfig, UpdaterSigningConfig,
    };
    use draki_runtime::{PluginBundleMetadata, TargetPlatform};
    use tempfile::TempDir;

    fn sample_entry(format: BundleFormat, file_name: &str, kind: &str) -> UpdateArtifactEntry {
        UpdateArtifactEntry {
            format,
            file_name: file_name.to_string(),
            relative_path: format!("{}/{file_name}", format.as_str()),
            kind: kind.to_string(),
            size: 128,
            sha256: "a".repeat(64),
            blockmap_file: (kind == "file")
                .then(|| format!("{}/{file_name}.blockmap", format.as_str())),
            blockmap_sha256: (kind == "file").then(|| "b".repeat(64)),
        }
    }

    #[test]
    fn selects_primary_downloadable_file_artifact_and_excludes_directories() {
        assert_eq!(select_primary_artifact(&[]), None);

        let app_only = vec![sample_entry(BundleFormat::App, "Sample.app", "directory")];
        assert_eq!(select_primary_artifact(&app_only), None);

        let wasm_only = vec![sample_entry(BundleFormat::Wasm, "wasm", "directory")];
        assert_eq!(select_primary_artifact(&wasm_only), None);

        let macos_dmg_only = vec![
            sample_entry(BundleFormat::App, "Sample.app", "directory"),
            sample_entry(BundleFormat::Dmg, "Sample_1.0.0_aarch64.dmg", "file"),
        ];
        assert_eq!(
            select_primary_artifact(&macos_dmg_only).map(|e| e.format),
            Some(BundleFormat::Dmg)
        );

        let macos_with_tarball = vec![
            sample_entry(BundleFormat::App, "Sample.app", "directory"),
            sample_entry(BundleFormat::Dmg, "Sample_1.0.0_aarch64.dmg", "file"),
            sample_entry(
                BundleFormat::AppTarGz,
                "Sample_1.0.0_aarch64.app.tar.gz",
                "file",
            ),
        ];
        assert_eq!(
            select_primary_artifact(&macos_with_tarball).map(|e| e.format),
            Some(BundleFormat::AppTarGz)
        );

        let linux_real_appimage = vec![
            sample_entry(BundleFormat::Deb, "sample_1.0.0_amd64.deb", "file"),
            sample_entry(BundleFormat::Rpm, "sample-1.0.0-1.x86_64.rpm", "file"),
            sample_entry(
                BundleFormat::AppImage,
                "Sample_1.0.0_x86_64.AppImage",
                "file",
            ),
        ];
        assert_eq!(
            select_primary_artifact(&linux_real_appimage).map(|e| e.format),
            Some(BundleFormat::AppImage)
        );

        let linux_appdir_fallback = vec![
            sample_entry(
                BundleFormat::AppImage,
                "Sample_1.0.0_x86_64.AppDir.tar.gz",
                "file",
            ),
            sample_entry(BundleFormat::Deb, "sample_1.0.0_amd64.deb", "file"),
        ];
        assert_eq!(
            select_primary_artifact(&linux_appdir_fallback).map(|e| e.format),
            Some(BundleFormat::Deb)
        );

        let windows_nsis = vec![
            sample_entry(BundleFormat::PortableZip, "Sample_1.0.0_x86_64.zip", "file"),
            sample_entry(BundleFormat::Msi, "Sample_1.0.0_x86_64.msi", "file"),
            sample_entry(BundleFormat::Nsis, "Sample_1.0.0_x86_64-setup.exe", "file"),
        ];
        assert_eq!(
            select_primary_artifact(&windows_nsis).map(|e| e.format),
            Some(BundleFormat::Nsis)
        );

        let windows_msi = vec![
            sample_entry(BundleFormat::PortableZip, "Sample_1.0.0_x86_64.zip", "file"),
            sample_entry(BundleFormat::Msi, "Sample_1.0.0_x86_64.msi", "file"),
        ];
        assert_eq!(
            select_primary_artifact(&windows_msi).map(|e| e.format),
            Some(BundleFormat::Msi)
        );
    }

    #[test]
    fn resolves_endpoint_bases_and_joins_percent_encoded_artifact_urls() {
        let base_from_template = resolve_endpoint_base_url(
            "https://updates.draki.dev/{{target}}/latest.json",
            "aarch64-apple-darwin",
            TargetPlatform::Macos,
            "1.4.2",
        );
        assert_eq!(
            base_from_template,
            "https://updates.draki.dev/aarch64-apple-darwin"
        );
        assert_eq!(
            join_artifact_url(
                Some(&base_from_template),
                "dmg/Draki Sample_1.4.2_aarch64.dmg"
            ),
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_1.4.2_aarch64.dmg"
        );

        // SemVer `+build` metadata and query/fragment suffixes encode and strip cleanly.
        let base_semver_build = resolve_endpoint_base_url(
            "https://releases.draki.dev/v{{version}}/{{platform}}/{{arch}}/update-manifest.json?channel=stable#latest",
            "x86_64-unknown-linux-gnu",
            TargetPlatform::Linux,
            "2.0.0+build.9",
        );
        assert_eq!(
            base_semver_build,
            "https://releases.draki.dev/v2.0.0%2Bbuild.9/linux/x86_64"
        );
        assert_eq!(
            join_artifact_url(Some(&base_semver_build), "deb/app_2.0.0_amd64.deb"),
            "https://releases.draki.dev/v2.0.0%2Bbuild.9/linux/x86_64/deb/app_2.0.0_amd64.deb"
        );

        // Root `.json`, origin without trailing slash, and scheme-less endpoints.
        assert_eq!(
            resolve_endpoint_base_url(
                "https://releases.draki.dev/latest.json",
                "x86_64-pc-windows-msvc",
                TargetPlatform::Windows,
                "1.4.2",
            ),
            "https://releases.draki.dev"
        );
        assert_eq!(
            resolve_endpoint_base_url(
                "https://releases.draki.dev",
                "x86_64-pc-windows-msvc",
                TargetPlatform::Windows,
                "1.4.2",
            ),
            "https://releases.draki.dev"
        );
        assert_eq!(
            resolve_endpoint_base_url(
                "https://releases.draki.dev/v1.4.2",
                "x86_64-pc-windows-msvc",
                TargetPlatform::Windows,
                "1.4.2",
            ),
            "https://releases.draki.dev/v1.4.2"
        );
        assert_eq!(
            resolve_endpoint_base_url(
                "latest.json",
                "x86_64-pc-windows-msvc",
                TargetPlatform::Windows,
                "1.4.2",
            ),
            ""
        );
        assert_eq!(
            resolve_endpoint_base_url(
                "/latest.json",
                "x86_64-pc-windows-msvc",
                TargetPlatform::Windows,
                "1.4.2",
            ),
            ""
        );
        assert_eq!(
            resolve_endpoint_base_url(
                "releases/latest.json",
                "x86_64-pc-windows-msvc",
                TargetPlatform::Windows,
                "1.4.2",
            ),
            "releases"
        );

        // `join_artifact_url` strips leading `/` and percent-encodes `#`, `?`, `%`, and UTF-8 bytes even without a base.
        assert_eq!(
            join_artifact_url(None, "/dmg/Café #1?v=100%.dmg"),
            "dmg/Caf%C3%A9%20%231%3Fv%3D100%25.dmg"
        );
        assert_eq!(join_artifact_url(Some(""), "/dmg/app.dmg"), "dmg/app.dmg");
        assert_eq!(
            join_artifact_url(Some("https://releases.draki.dev/"), "/zip/App.zip"),
            "https://releases.draki.dev/zip/App.zip"
        );
    }

    #[test]
    fn generate_update_manifest_populates_snake_case_platforms_and_handles_directory_only_and_whitespace_endpoints()
     {
        let tmp = TempDir::new().expect("temp dir");
        let out_dir = tmp.path().join("out");
        let dmg_dir = out_dir.join("dmg");
        let app_dir = out_dir.join("macos/Draki Sample.app");
        fs::create_dir_all(&dmg_dir).unwrap();
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("Info.plist"), b"plist").unwrap();

        let dmg_path = dmg_dir.join("Draki Sample_2.1.0_aarch64.dmg");
        let payload = b"deterministic dmg payload bytes for updater manifest test";
        fs::write(&dmg_path, payload).unwrap();

        let make_options = |endpoints: Vec<String>| BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("draki-sample"),
            binary_name: "draki-sample".to_string(),
            out_dir: out_dir.clone(),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::Dmg],
            config: BundleConfig {
                product_name: Some("Draki Sample".to_string()),
                identifier: Some("dev.draki.sample".to_string()),
                version: Some("2.1.0".to_string()),
                updater: UpdaterBundleConfig {
                    enabled: Some(true),
                    endpoints,
                    channel: Some("stable".to_string()),
                    pubkey: Some("ed25519:testkey".to_string()),
                    pub_date: Some("2026-12-26T00:00:00Z".to_string()),
                    flat_asset_urls: None,
                    signing: Default::default(),
                },
                ..BundleConfig::default()
            },
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            tool_search_paths: Some(Vec::new()),
        };

        let options = make_options(vec![
            "   ".to_string(),
            "https://updates.draki.dev/{{target}}/latest.json".to_string(),
        ]);
        let artifacts = vec![BundleArtifact {
            format: BundleFormat::Dmg,
            path: dmg_path.clone(),
            notes: Vec::new(),
        }];

        let generated = generate_update_manifest(&options, &artifacts)
            .expect("generate_update_manifest should succeed");
        assert!(
            !blockmap_path_for(&dmg_path).exists(),
            "generate_update_manifest must not write .blockmap side-effects to disk"
        );

        let written_path = write_update_manifest(&options, &artifacts)
            .expect("write_update_manifest should succeed");
        let bm_path = blockmap_path_for(&dmg_path);
        assert!(bm_path.is_file());
        let bm_bytes = fs::read(&bm_path).unwrap();
        let expected_bm_sha: String = digest::digest(&digest::SHA256, &bm_bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        let written_raw = fs::read_to_string(&written_path).unwrap();
        let written: UpdateManifest = serde_json::from_str(&written_raw).unwrap();
        assert_eq!(generated, written);

        let raw_json: serde_json::Value = serde_json::from_str(&written_raw).unwrap();
        let platform_obj = raw_json["platforms"]["aarch64-apple-darwin"]
            .as_object()
            .expect("platforms[target] object must exist");
        assert_eq!(
            platform_obj["url"],
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_2.1.0_aarch64.dmg"
        );
        assert_eq!(platform_obj["sha256"], sha256_bytes(payload));
        assert_eq!(platform_obj["size"], payload.len() as u64);
        assert_eq!(
            platform_obj["blockmap_url"],
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_2.1.0_aarch64.dmg.blockmap"
        );
        assert_eq!(platform_obj["blockmap_sha256"], expected_bm_sha);
        assert!(!platform_obj.contains_key("blockmapUrl"));
        assert!(!platform_obj.contains_key("blockmapSha256"));
        assert!(!platform_obj.contains_key("signature"));

        // Whitespace-only endpoints fall back to percent-encoded relative URLs without leading `/`.
        let relative_manifest =
            generate_update_manifest(&make_options(vec!["  ".to_string()]), &artifacts)
                .expect("relative manifest should succeed");
        let rel_entry = &relative_manifest.platforms["aarch64-apple-darwin"];
        assert_eq!(rel_entry.url, "dmg/Draki%20Sample_2.1.0_aarch64.dmg");
        assert_eq!(
            rel_entry.blockmap_url.as_deref(),
            Some("dmg/Draki%20Sample_2.1.0_aarch64.dmg.blockmap")
        );
        assert_eq!(
            rel_entry.blockmap_sha256.as_deref(),
            Some(expected_bm_sha.as_str())
        );

        // Directory-only artifacts must NOT populate `platforms`.
        let dir_only_manifest = generate_update_manifest(
            &options,
            &[BundleArtifact {
                format: BundleFormat::App,
                path: app_dir,
                notes: Vec::new(),
            }],
        )
        .expect("directory-only manifest should succeed");
        assert!(
            dir_only_manifest.platforms.is_empty(),
            "directory bundles must not emit single-file entries into platforms"
        );

        let mut with_optional = generated;
        with_optional.notes = Some("Release notes".to_string());
        with_optional.pub_date = Some("2026-12-26T00:00:00Z".to_string());
        let opt_json = serde_json::to_value(&with_optional).unwrap();
        assert_eq!(opt_json["notes"], "Release notes");
        assert_eq!(opt_json["pub_date"], "2026-12-26T00:00:00Z");
        assert!(opt_json.get("pubDate").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn sha256_directory_hashes_symlink_targets() {
        let tmp = TempDir::new().expect("temp dir");
        fs::write(tmp.path().join("file.txt"), b"hello").unwrap();
        std::os::unix::fs::symlink("file.txt", tmp.path().join("link.txt")).unwrap();
        let (first, size) = sha256_directory(tmp.path()).unwrap();
        assert!(size >= b"hello".len() as u64 + b"file.txt".len() as u64);
        fs::remove_file(tmp.path().join("link.txt")).unwrap();
        std::os::unix::fs::symlink("other", tmp.path().join("link.txt")).unwrap();
        let (second, _) = sha256_directory(tmp.path()).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn signs_primary_artifact_and_canonical_manifest_payload() {
        use aws_lc_rs::signature::{ED25519, KeyPair, UnparsedPublicKey};

        let tmp = TempDir::new().expect("temp dir");
        let out_dir = tmp.path().join("out");
        let dmg_dir = out_dir.join("dmg");
        fs::create_dir_all(&dmg_dir).unwrap();
        let dmg_path = dmg_dir.join("App_1.0.0_aarch64.dmg");
        let bytes = b"artifact-bytes";
        fs::write(&dmg_path, bytes).unwrap();
        let seed = [9u8; 32];
        let options = BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("app"),
            binary_name: "app".to_string(),
            out_dir,
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::Dmg],
            config: BundleConfig {
                product_name: Some("App".to_string()),
                identifier: Some("dev.draki.app".to_string()),
                version: Some("1.0.0".to_string()),
                updater: UpdaterBundleConfig {
                    enabled: Some(true),
                    endpoints: Vec::new(),
                    channel: None,
                    pubkey: None,
                    pub_date: Some("2026-12-31T00:00:00Z".to_string()),
                    flat_asset_urls: None,
                    signing: UpdaterSigningConfig {
                        private_key: Some(encode_base64(&seed)),
                    },
                },
                ..BundleConfig::default()
            },
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            tool_search_paths: Some(Vec::new()),
        };
        let manifest = generate_update_manifest(
            &options,
            &[BundleArtifact {
                format: BundleFormat::Dmg,
                path: dmg_path,
                notes: Vec::new(),
            }],
        )
        .expect("signed manifest");
        let entry = &manifest.platforms["aarch64-apple-darwin"];
        assert_eq!(manifest.pub_date.as_deref(), Some("2026-12-31T00:00:00Z"));
        let key = Ed25519KeyPair::from_seed_unchecked(&seed).expect("seed");
        let verifier = UnparsedPublicKey::new(&ED25519, key.public_key().as_ref());
        let artifact_sig =
            decode_base64(entry.signature.as_deref().expect("artifact signature")).unwrap();
        verifier
            .verify(bytes, &artifact_sig)
            .expect("artifact signature verifies");
        let payload = canonical_manifest_payload(
            "1.0.0",
            "aarch64-apple-darwin",
            &entry.url,
            &entry.sha256,
            entry.size,
            entry.blockmap_url.as_deref().unwrap_or(""),
            entry.blockmap_sha256.as_deref().unwrap_or(""),
            "2026-12-31T00:00:00Z",
        );
        assert!(payload.starts_with("draki-update-manifest-v1\n"));
        assert!(payload.contains("\npub_date=2026-12-31T00:00:00Z\n"));
        let manifest_sig = decode_base64(
            entry
                .manifest_signature
                .as_deref()
                .expect("manifest signature"),
        )
        .unwrap();
        verifier
            .verify(payload.as_bytes(), &manifest_sig)
            .expect("manifest signature verifies");
    }

    #[test]
    fn flat_asset_urls_signs_flattened_urls_directly() {
        use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

        let tmp = tempfile::tempdir().expect("tempdir");
        let dmg_dir = tmp.path().join("dmg");
        fs::create_dir_all(&dmg_dir).unwrap();
        let dmg_path = dmg_dir.join("Demo-1.0.0.dmg");
        fs::write(&dmg_path, b"flat-url-dmg-payload").unwrap();

        let seed = [0x42u8; 32];
        let config = BundleConfig {
            version: Some("1.0.0".to_string()),
            updater: UpdaterBundleConfig {
                enabled: Some(true),
                flat_asset_urls: Some(true),
                pub_date: Some("2026-12-31T00:00:00Z".to_string()),
                endpoints: vec![
                    "https://github.com/acme/demo/releases/download/v{{version}}/update.json"
                        .into(),
                ],
                signing: UpdaterSigningConfig {
                    private_key: Some(encode_base64(&seed)),
                },
                ..UpdaterBundleConfig::default()
            },
            ..BundleConfig::default()
        };

        let options = BundleOptions {
            config,
            binary_path: tmp.path().join("demo"),
            binary_name: "demo".to_string(),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::Dmg],
            out_dir: tmp.path().to_path_buf(),
            project_dir: tmp.path().to_path_buf(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            tool_search_paths: Some(Vec::new()),
        };

        let manifest = generate_update_manifest(
            &options,
            &[BundleArtifact {
                format: BundleFormat::Dmg,
                path: dmg_path,
                notes: Vec::new(),
            }],
        )
        .expect("flat signed manifest");
        let entry = &manifest.platforms["aarch64-apple-darwin"];
        assert_eq!(
            entry.url,
            "https://github.com/acme/demo/releases/download/v1.0.0/Demo-1.0.0.dmg"
        );
        assert_eq!(
            entry.blockmap_url.as_deref(),
            Some("https://github.com/acme/demo/releases/download/v1.0.0/Demo-1.0.0.dmg.blockmap")
        );
        assert_eq!(manifest.artifacts[0].relative_path, "Demo-1.0.0.dmg");

        let key = Ed25519KeyPair::from_seed_unchecked(&seed).expect("seed");
        let verifier = UnparsedPublicKey::new(&ED25519, key.public_key().as_ref());
        let payload = canonical_manifest_payload(
            "1.0.0",
            "aarch64-apple-darwin",
            &entry.url,
            &entry.sha256,
            entry.size,
            entry.blockmap_url.as_deref().unwrap_or(""),
            entry.blockmap_sha256.as_deref().unwrap_or(""),
            "2026-12-31T00:00:00Z",
        );
        let manifest_sig = decode_base64(
            entry
                .manifest_signature
                .as_deref()
                .expect("manifest signature"),
        )
        .unwrap();
        verifier
            .verify(payload.as_bytes(), &manifest_sig)
            .expect("flat-url manifest signature must verify cleanly");
    }
}
