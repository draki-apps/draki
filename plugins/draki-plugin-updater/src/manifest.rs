use std::collections::BTreeMap;

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use semver::Version;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::UpdaterError;

/// Per-platform downloadable release metadata compatible with `draki bundle --updater`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformRelease {
    pub url: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockmap_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

/// Signed/hashed release manifest published by `draki bundle --updater`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: Version,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pub_date: Option<String>,
    pub platforms: BTreeMap<String, PlatformRelease>,
}

impl UpdateManifest {
    /// Parses and validates a JSON update manifest.
    pub fn from_json(raw: &str) -> Result<Self, UpdaterError> {
        let manifest: Self = serde_json::from_str(raw)
            .map_err(|err| UpdaterError::InvalidManifest(err.to_string()))?;
        if manifest.platforms.is_empty() {
            return Err(UpdaterError::InvalidManifest(
                "manifest contains no platform releases".to_string(),
            ));
        }
        Ok(manifest)
    }
}

/// Validated metadata for an update ready to download and verify.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableUpdate {
    pub current_version: Version,
    pub target_version: Version,
    pub notes: String,
    pub pub_date: Option<String>,
    pub platform_key: String,
    pub release: PlatformRelease,
}

/// Result of checking a remote manifest against the running application version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate { current: Version },
    Available(Box<AvailableUpdate>),
}

/// Streaming byte progress reported while downloading an update artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

/// Computes the lowercase hex SHA-256 digest of `bytes` using `aws-lc-rs`.
pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    let actual = digest(&SHA256, bytes);
    encode_hex_lower(actual.as_ref())
}

/// Verifies `bytes` against an expected 64-character hex SHA-256 digest using constant-time comparison.
pub fn verify_sha256_hex(bytes: &[u8], expected_hex: &str) -> Result<String, UpdaterError> {
    let expected_bytes = decode_sha256_hex(expected_hex)?;
    let expected_normalized = encode_hex_lower(&expected_bytes);

    let actual_digest = digest(&SHA256, bytes);
    let actual_hex = encode_hex_lower(actual_digest.as_ref());

    if verify_slices_are_equal(actual_digest.as_ref(), &expected_bytes).is_err() {
        return Err(UpdaterError::IntegrityMismatch {
            expected: expected_normalized,
            actual: actual_hex,
        });
    }
    Ok(actual_hex)
}

pub(crate) fn parse_http_url(raw: &str) -> Result<Url, UpdaterError> {
    let parsed = Url::parse(raw).map_err(|err| UpdaterError::InvalidEndpoint(err.to_string()))?;
    if !matches!(parsed.scheme(), "https" | "http") || parsed.host_str().is_none() {
        return Err(UpdaterError::InvalidEndpoint(format!(
            "endpoint `{raw}` must be an http or https URL with a host"
        )));
    }
    Ok(parsed)
}

pub(crate) fn validate_sha256_hex_format(raw: &str) -> Result<(), UpdaterError> {
    decode_sha256_hex(raw).map(|_| ())
}

fn decode_sha256_hex(raw: &str) -> Result<[u8; 32], UpdaterError> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 {
        return Err(UpdaterError::InvalidManifest(format!(
            "expected 64-character hex SHA-256 digest, got length {}",
            trimmed.len()
        )));
    }
    let mut out = [0u8; 32];
    let (chunks, _) = trimmed.as_bytes().as_chunks::<2>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let hi = decode_nibble(chunk[0]).ok_or_else(|| {
            UpdaterError::InvalidManifest(format!("invalid hex character in SHA-256 `{trimmed}`"))
        })?;
        let lo = decode_nibble(chunk[1]).ok_or_else(|| {
            UpdaterError::InvalidManifest(format!("invalid hex character in SHA-256 `{trimmed}`"))
        })?;
        out[idx] = (hi << 4) | lo;
    }
    Ok(out)
}

fn decode_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
