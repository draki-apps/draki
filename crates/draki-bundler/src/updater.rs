//! Updater manifest generator powered by `aws-lc-rs::digest::SHA256`.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use aws_lc_rs::digest;
use draki_runtime::{BundleFormat, TargetPlatform};
use serde::{Deserialize, Serialize};

use crate::error::{BundlerError, Result};
use crate::{BundleArtifact, BundleOptions};

const HASH_BUF_SIZE: usize = 64 * 1024;

/// Single artifact checksum entry inside `update-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateArtifactEntry {
    pub format: BundleFormat,
    pub file_name: String,
    pub relative_path: String,
    pub kind: String,
    pub size: u64,
    pub sha256: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pubkey: Option<String>,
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
pub fn sha256_directory(root: &Path) -> Result<(String, u64)> {
    let mut files = Vec::new();
    collect_files_sorted(root, root, &mut files)?;

    let mut ctx = digest::Context::new(&digest::SHA256);
    let mut buf = [0u8; HASH_BUF_SIZE];
    let mut total_size = 0u64;

    for (rel_posix, abs_path) in files {
        let meta = fs::metadata(&abs_path).map_err(|err| BundlerError::io(&abs_path, err))?;
        ctx.update(rel_posix.as_bytes());
        ctx.update(&[0u8]);
        ctx.update(&meta.len().to_le_bytes());

        let mut file = File::open(&abs_path).map_err(|err| BundlerError::io(&abs_path, err))?;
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

    Ok((encode_hex(ctx.finish().as_ref()), total_size))
}

/// Writes `<out_dir>/update-manifest.json` describing every produced artifact and its SHA-256 hash.
pub fn write_update_manifest(
    options: &BundleOptions,
    artifacts: &[BundleArtifact],
) -> Result<PathBuf> {
    let mut entries = Vec::with_capacity(artifacts.len());

    for artifact in artifacts {
        let (kind, (sha256, size)) = if artifact.path.is_dir() {
            ("directory".to_string(), sha256_directory(&artifact.path)?)
        } else {
            ("file".to_string(), sha256_file(&artifact.path)?)
        };

        let file_name = artifact
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        let relative_path = artifact
            .path
            .strip_prefix(&options.out_dir)
            .unwrap_or(&artifact.path)
            .to_string_lossy()
            .replace('\\', "/");

        entries.push(UpdateArtifactEntry {
            format: artifact.format,
            file_name,
            relative_path,
            kind,
            size,
            sha256,
        });
    }

    let manifest = UpdateManifest {
        version: options.config.resolved_version(),
        product_name: options.config.resolved_product_name(&options.binary_name),
        identifier: options.config.resolved_identifier(&options.binary_name),
        target: options.target_triple.clone(),
        platform: options.target_platform,
        channel: options.config.updater.channel.clone(),
        endpoints: options.config.updater.endpoints.clone(),
        pubkey: options.config.updater.pubkey.clone(),
        artifacts: entries,
    };

    fs::create_dir_all(&options.out_dir).map_err(|err| BundlerError::io(&options.out_dir, err))?;
    let manifest_path = options.out_dir.join("update-manifest.json");
    let json = format!("{}\n", serde_json::to_string_pretty(&manifest)?);
    fs::write(&manifest_path, json).map_err(|err| BundlerError::io(&manifest_path, err))?;

    Ok(manifest_path)
}

fn collect_files_sorted(
    root: &Path,
    current: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(current)
        .map_err(|err| BundlerError::io(current, err))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|err| BundlerError::io(current, err))?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|err| BundlerError::io(&path, err))?;
        if meta.is_dir() {
            collect_files_sorted(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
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
