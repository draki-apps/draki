use std::collections::BTreeMap;

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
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
    pub blockmap_sha256: Option<String>,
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

/// Verifies an Ed25519 signature (64 bytes encoded as standard/URL-safe base64 or hex) over
/// `bytes` using `aws-lc-rs`.
pub fn verify_ed25519_signature(
    bytes: &[u8],
    signature_encoded: &str,
    verifying_key: &[u8; 32],
) -> Result<(), UpdaterError> {
    let sig_bytes = decode_ed25519_signature(signature_encoded)?;
    verify_ed25519_signature_bytes(bytes, &sig_bytes, verifying_key)
}

pub(crate) fn verify_ed25519_signature_bytes(
    bytes: &[u8],
    sig_bytes: &[u8; 64],
    verifying_key: &[u8; 32],
) -> Result<(), UpdaterError> {
    let public_key = UnparsedPublicKey::new(&ED25519, verifying_key);
    public_key.verify(bytes, sig_bytes).map_err(|_| {
        UpdaterError::InvalidSignature("Ed25519 signature verification failed".to_string())
    })
}

pub(crate) fn decode_ed25519_signature(raw: &str) -> Result<[u8; 64], UpdaterError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UpdaterError::InvalidSignature(
            "Ed25519 signature must not be empty".to_string(),
        ));
    }

    if trimmed.len() == 128 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut out = [0u8; 64];
        let (chunks, _) = trimmed.as_bytes().as_chunks::<2>();
        for (idx, chunk) in chunks.iter().enumerate() {
            let hi = decode_nibble(chunk[0]).ok_or_else(|| {
                UpdaterError::InvalidSignature(
                    "invalid hex character in Ed25519 signature".to_string(),
                )
            })?;
            let lo = decode_nibble(chunk[1]).ok_or_else(|| {
                UpdaterError::InvalidSignature(
                    "invalid hex character in Ed25519 signature".to_string(),
                )
            })?;
            out[idx] = (hi << 4) | lo;
        }
        return Ok(out);
    }

    let decoded = decode_base64(trimmed)?;
    decoded.try_into().map_err(|bytes: Vec<u8>| {
        UpdaterError::InvalidSignature(format!(
            "expected 64-byte Ed25519 signature, got {} bytes",
            bytes.len()
        ))
    })
}

pub(crate) fn parse_url(raw: &str, allow_insecure_http: bool) -> Result<Url, UpdaterError> {
    let parsed = Url::parse(raw).map_err(|err| UpdaterError::InvalidEndpoint(err.to_string()))?;
    validate_url(&parsed, allow_insecure_http)?;
    Ok(parsed)
}

pub(crate) fn validate_url(url: &Url, allow_insecure_http: bool) -> Result<(), UpdaterError> {
    if url.host_str().is_none() {
        return Err(UpdaterError::InvalidEndpoint(format!(
            "endpoint `{url}` must include a host"
        )));
    }
    match url.scheme() {
        "https" => Ok(()),
        "http" if allow_insecure_http => Ok(()),
        "http" => Err(UpdaterError::InvalidEndpoint(format!(
            "endpoint `{url}` uses plaintext http://; enable `allow_insecure_http(true)` to permit insecure HTTP"
        ))),
        _ => Err(UpdaterError::InvalidEndpoint(format!(
            "endpoint `{url}` must be an https URL with a host"
        ))),
    }
}

pub(crate) fn validate_sha256_hex_format(raw: &str) -> Result<(), UpdaterError> {
    decode_sha256_hex(raw).map(|_| ())
}

pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, UpdaterError> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Err(UpdaterError::InvalidSignature(
            "base64 signature must not be empty".to_string(),
        ));
    }

    let (stripped, pad_count) = if let Some(rest) = bytes.strip_suffix(b"==") {
        (rest, 2usize)
    } else if let Some(rest) = bytes.strip_suffix(b"=") {
        (rest, 1usize)
    } else {
        (bytes, 0usize)
    };

    if pad_count > 0 && !bytes.len().is_multiple_of(4) {
        return Err(UpdaterError::InvalidSignature(
            "invalid base64 padding length".to_string(),
        ));
    }
    if stripped.len() % 4 == 1 {
        return Err(UpdaterError::InvalidSignature(
            "invalid base64 length".to_string(),
        ));
    }
    let uses_standard = stripped.iter().any(|&b| b == b'+' || b == b'/');
    let uses_url_safe = stripped.iter().any(|&b| b == b'-' || b == b'_');
    if uses_standard && uses_url_safe {
        return Err(UpdaterError::InvalidSignature(
            "mixed standard and URL-safe base64 alphabets".to_string(),
        ));
    }

    let mut values = Vec::with_capacity(stripped.len());
    for &b in stripped {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => {
                return Err(UpdaterError::InvalidSignature(
                    "invalid character in base64 Ed25519 signature".to_string(),
                ));
            }
        };
        values.push(val);
    }

    let mut out = Vec::with_capacity((values.len() * 3) / 4);
    let (chunks, rem) = values.as_chunks::<4>();
    for chunk in chunks {
        out.push((chunk[0] << 2) | (chunk[1] >> 4));
        out.push((chunk[1] << 4) | (chunk[2] >> 2));
        out.push((chunk[2] << 6) | chunk[3]);
    }

    match rem {
        [] => {}
        [a, b] => {
            if (b & 0x0f) != 0 {
                return Err(UpdaterError::InvalidSignature(
                    "non-canonical trailing bits in base64 Ed25519 signature".to_string(),
                ));
            }
            out.push((a << 2) | (b >> 4));
        }
        [a, b, c] => {
            if (c & 0x03) != 0 {
                return Err(UpdaterError::InvalidSignature(
                    "non-canonical trailing bits in base64 Ed25519 signature".to_string(),
                ));
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => unreachable!("remainder length 1 rejected above"),
    }

    Ok(out)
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

pub(crate) fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
