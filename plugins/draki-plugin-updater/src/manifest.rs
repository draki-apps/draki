use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Read;

#[cfg(not(target_arch = "wasm32"))]
use aws_lc_rs::constant_time::verify_slices_are_equal;
#[cfg(not(target_arch = "wasm32"))]
use aws_lc_rs::digest::{Context as DigestContext, SHA256, digest};
#[cfg(not(target_arch = "wasm32"))]
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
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
    /// Ed25519 signature over [`canonical_manifest_signing_payload`] for this platform entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_signature: Option<String>,
}

/// Platform entry in an update manifest. Alias of [`PlatformRelease`].
pub type UpdatePlatformEntry = PlatformRelease;

/// Signed/hashed release manifest published by `draki bundle --updater`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: Version,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pub_date: Option<String>,
    pub platforms: BTreeMap<String, PlatformRelease>,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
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
#[cfg(not(target_arch = "wasm32"))]
pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    let actual = digest(&SHA256, bytes);
    encode_hex_lower(actual.as_ref())
}

/// Verifies `bytes` against an expected 64-character hex SHA-256 digest using constant-time comparison.
#[cfg(not(target_arch = "wasm32"))]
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

/// Streams `reader` in 64 KiB chunks and verifies its SHA-256 digest in constant time.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn verify_sha256_reader(
    reader: &mut impl Read,
    expected_hex: &str,
) -> Result<(String, u64), UpdaterError> {
    let expected_bytes = decode_sha256_hex(expected_hex)?;
    let expected_normalized = encode_hex_lower(&expected_bytes);

    let mut ctx = DigestContext::new(&SHA256);
    let mut buf = vec![0u8; 64 * 1024];
    let mut total_bytes = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed reading artifact stream: {err}"))
        })?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
        total_bytes = total_bytes.saturating_add(n as u64);
    }
    let actual_digest = ctx.finish();
    let actual_hex = encode_hex_lower(actual_digest.as_ref());
    if verify_slices_are_equal(actual_digest.as_ref(), &expected_bytes).is_err() {
        return Err(UpdaterError::IntegrityMismatch {
            expected: expected_normalized,
            actual: actual_hex,
        });
    }
    Ok((actual_hex, total_bytes))
}

/// Domain-separated UTF-8 payload string signed by `draki bundle` for one platform entry.
///
/// `sha256` and `blockmap_sha256` are trimmed and normalized to ASCII lowercase identically to
/// `draki-bundler::updater::canonical_manifest_payload`. Missing blockmap or `pub_date` values
/// are empty strings.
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
    let sha256 = sha256.trim().to_ascii_lowercase();
    let blockmap_sha256 = blockmap_sha256.trim().to_ascii_lowercase();
    format!(
        "draki-update-manifest-v1\nversion={version}\nplatform={platform_key}\nurl={url}\nsha256={sha256}\nsize={size}\nblockmap_url={blockmap_url}\nblockmap_sha256={blockmap_sha256}\npub_date={pub_date}\n"
    )
}

/// Domain-separated UTF-8 payload bytes signed by `draki bundle` for one platform entry.
///
/// Delegates directly to [`canonical_manifest_payload`], mapping `None` optional fields to `""`.
#[allow(clippy::too_many_arguments)]
pub fn canonical_manifest_signing_payload(
    version: &str,
    platform_key: &str,
    url: &str,
    sha256: &str,
    size: u64,
    blockmap_url: Option<&str>,
    blockmap_sha256: Option<&str>,
    pub_date: Option<&str>,
) -> Vec<u8> {
    canonical_manifest_payload(
        version,
        platform_key,
        url,
        sha256,
        size,
        blockmap_url.unwrap_or(""),
        blockmap_sha256.unwrap_or(""),
        pub_date.unwrap_or(""),
    )
    .into_bytes()
}

/// Verifies `manifest_signature` over [`canonical_manifest_signing_payload`].
#[allow(clippy::too_many_arguments)]
#[cfg(not(target_arch = "wasm32"))]
pub fn verify_manifest_signature(
    version: &str,
    platform_key: &str,
    url: &str,
    sha256: &str,
    size: u64,
    blockmap_url: Option<&str>,
    blockmap_sha256: Option<&str>,
    pub_date: Option<&str>,
    manifest_signature: &str,
    verifying_key: &[u8; 32],
) -> Result<(), UpdaterError> {
    let payload = canonical_manifest_signing_payload(
        version,
        platform_key,
        url,
        sha256,
        size,
        blockmap_url,
        blockmap_sha256,
        pub_date,
    );
    verify_ed25519_signature(&payload, manifest_signature, verifying_key)
}

/// Verifies an Ed25519 signature (64 bytes encoded as standard/URL-safe base64 or hex) over
/// `bytes` using `aws-lc-rs`.
#[cfg(not(target_arch = "wasm32"))]
pub fn verify_ed25519_signature(
    bytes: &[u8],
    signature_encoded: &str,
    verifying_key: &[u8; 32],
) -> Result<(), UpdaterError> {
    let sig_bytes = decode_ed25519_signature(signature_encoded)?;
    verify_ed25519_signature_bytes(bytes, &sig_bytes, verifying_key)
}

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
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

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn resolve_url(
    base: &Url,
    raw: &str,
    allow_insecure_http: bool,
) -> Result<Url, UpdaterError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UpdaterError::InvalidEndpoint(
            "release URL must not be empty".to_string(),
        ));
    }
    let parsed = base
        .join(trimmed)
        .map_err(|err| UpdaterError::InvalidEndpoint(err.to_string()))?;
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

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn validate_sha256_hex_format(raw: &str) -> Result<(), UpdaterError> {
    decode_sha256_hex(raw).map(|_| ())
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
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

    if pad_count > 0 && (!bytes.len().is_multiple_of(4) || stripped.is_empty()) {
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

    let engine = match (uses_url_safe, pad_count > 0) {
        (true, true) => &URL_SAFE,
        (true, false) => &URL_SAFE_NO_PAD,
        (false, true) => &STANDARD,
        (false, false) => &STANDARD_NO_PAD,
    };
    engine.decode(bytes).map_err(|err| match err {
        base64::DecodeError::InvalidLastSymbol(_, _) => UpdaterError::InvalidSignature(
            "non-canonical trailing bits in base64 Ed25519 signature".to_string(),
        ),
        base64::DecodeError::InvalidPadding => {
            UpdaterError::InvalidSignature("invalid base64 padding length".to_string())
        }
        base64::DecodeError::InvalidByte(_, _) => UpdaterError::InvalidSignature(
            "invalid character in base64 Ed25519 signature".to_string(),
        ),
        _ => UpdaterError::InvalidSignature("invalid base64 length".to_string()),
    })
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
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

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn decode_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn canonical_manifest_signing_payload_matches_exact_bundler_bytes() {
        let sha = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        let blockmap_sha = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        let bytes = canonical_manifest_signing_payload(
            "1.4.2",
            "aarch64-apple-darwin",
            "https://updates.draki.dev/app.dmg",
            sha,
            4096,
            Some("https://updates.draki.dev/app.dmg.blockmap"),
            Some(blockmap_sha),
            Some("2026-12-31T00:00:00Z"),
        );
        let expected = concat!(
            "draki-update-manifest-v1\n",
            "version=1.4.2\n",
            "platform=aarch64-apple-darwin\n",
            "url=https://updates.draki.dev/app.dmg\n",
            "sha256=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n",
            "size=4096\n",
            "blockmap_url=https://updates.draki.dev/app.dmg.blockmap\n",
            "blockmap_sha256=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n",
            "pub_date=2026-12-31T00:00:00Z\n",
        );
        assert_eq!(std::str::from_utf8(&bytes).unwrap(), expected);
        assert!(!bytes.contains(&b' '));

        let empty = canonical_manifest_signing_payload(
            "0.1.0",
            "x86_64-pc-windows-msvc",
            "https://example.test/a.zip",
            sha,
            1,
            None,
            None,
            None,
        );
        let expected_empty = concat!(
            "draki-update-manifest-v1\n",
            "version=0.1.0\n",
            "platform=x86_64-pc-windows-msvc\n",
            "url=https://example.test/a.zip\n",
            "sha256=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n",
            "size=1\n",
            "blockmap_url=\n",
            "blockmap_sha256=\n",
            "pub_date=\n",
        );
        assert_eq!(std::str::from_utf8(&empty).unwrap(), expected_empty);

        let padded_sha = format!("  {sha}\n");
        let padded_bm_sha = format!("\t{blockmap_sha}  ");
        let updater_payload = canonical_manifest_payload(
            "1.4.2",
            "aarch64-apple-darwin",
            "https://updates.draki.dev/app.dmg",
            &padded_sha,
            4096,
            "https://updates.draki.dev/app.dmg.blockmap",
            &padded_bm_sha,
            "2026-12-31T00:00:00Z",
        );
        let bundler_payload = draki_bundler::updater::canonical_manifest_payload(
            "1.4.2",
            "aarch64-apple-darwin",
            "https://updates.draki.dev/app.dmg",
            &padded_sha,
            4096,
            "https://updates.draki.dev/app.dmg.blockmap",
            &padded_bm_sha,
            "2026-12-31T00:00:00Z",
        );
        assert_eq!(updater_payload, expected);
        assert_eq!(updater_payload, bundler_payload);
    }

    #[test]
    fn parses_exact_draki_bundler_update_manifest_json_and_ignores_extra_bundler_metadata() {
        let payload_sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let blockmap_sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

        let bundler_json = format!(
            r#"{{
  "version": "1.4.2",
  "productName": "Draki Sample",
  "identifier": "dev.draki.sample",
  "target": "aarch64-apple-darwin",
  "platform": "macos",
  "channel": "stable",
  "endpoints": [
    "https://updates.draki.dev/{{{{target}}}}/latest.json"
  ],
  "pubkey": "ed25519:sample-key",
  "platforms": {{
    "aarch64-apple-darwin": {{
      "url": "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_1.4.2_aarch64.dmg",
      "sha256": "{payload_sha}",
      "size": 4096,
      "blockmap_url": "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_1.4.2_aarch64.dmg.blockmap",
      "blockmap_sha256": "{blockmap_sha}"
    }}
  }},
  "artifacts": [
    {{
      "format": "app",
      "fileName": "Draki Sample.app",
      "relativePath": "macos/Draki Sample.app",
      "kind": "directory",
      "size": 2048,
      "sha256": "{blockmap_sha}"
    }},
    {{
      "format": "dmg",
      "fileName": "Draki Sample_1.4.2_aarch64.dmg",
      "relativePath": "dmg/Draki Sample_1.4.2_aarch64.dmg",
      "kind": "file",
      "size": 4096,
      "sha256": "{payload_sha}",
      "blockmapFile": "dmg/Draki Sample_1.4.2_aarch64.dmg.blockmap",
      "blockmapSha256": "{blockmap_sha}"
    }}
  ]
}}"#
        );

        let parsed = UpdateManifest::from_json(&bundler_json)
            .expect("draki-bundler update-manifest.json must deserialize cleanly");
        assert_eq!(parsed.version, Version::new(1, 4, 2));
        assert_eq!(parsed.notes, "");
        assert_eq!(parsed.pub_date, None);
        assert_eq!(parsed.platforms.len(), 1);

        let release = parsed
            .platforms
            .get("aarch64-apple-darwin")
            .expect("target platform entry must exist");
        assert_eq!(
            release.url,
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_1.4.2_aarch64.dmg"
        );
        assert_eq!(release.sha256, payload_sha);
        assert_eq!(release.size, 4096);
        assert_eq!(
            release.blockmap_url.as_deref(),
            Some(
                "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_1.4.2_aarch64.dmg.blockmap"
            )
        );
        assert_eq!(release.blockmap_sha256.as_deref(), Some(blockmap_sha));
        assert_eq!(release.signature, None);
    }

    #[test]
    fn parses_optional_notes_null_and_pub_date_and_rejects_malformed_types() {
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let raw_null_notes = format!(
            r#"{{
  "version": "2.0.0",
  "notes": null,
  "pub_date": null,
  "platforms": {{
    "x86_64-unknown-linux-gnu": {{
      "url": "https://releases.draki.dev/app.deb",
      "sha256": "{sha}",
      "size": 512,
      "signature": "YWJj"
    }}
  }}
}}"#
        );

        let parsed =
            UpdateManifest::from_json(&raw_null_notes).expect("null notes and pub_date must parse");
        assert_eq!(parsed.version, Version::new(2, 0, 0));
        assert_eq!(parsed.notes, "");
        assert_eq!(parsed.pub_date, None);
        let release = &parsed.platforms["x86_64-unknown-linux-gnu"];
        assert_eq!(release.signature.as_deref(), Some("YWJj"));
        assert_eq!(release.blockmap_url, None);
        assert_eq!(release.blockmap_sha256, None);

        let with_notes = format!(
            r#"{{
  "version": "2.1.0",
  "notes": "Bug fixes and faster startup",
  "pub_date": "2026-12-26T00:00:00Z",
  "platforms": {{
    "x86_64-unknown-linux-gnu": {{
      "url": "deb/app.deb",
      "sha256": "{sha}",
      "size": 512
    }}
  }}
}}"#
        );
        let parsed_notes = UpdateManifest::from_json(&with_notes).expect("string notes must parse");
        assert_eq!(parsed_notes.notes, "Bug fixes and faster startup");
        assert_eq!(
            parsed_notes.pub_date.as_deref(),
            Some("2026-12-26T00:00:00Z")
        );

        let wrong_notes_type = format!(
            r#"{{
  "version": "2.0.0",
  "notes": 123,
  "platforms": {{
    "x86_64-unknown-linux-gnu": {{
      "url": "https://releases.draki.dev/app.deb",
      "sha256": "{sha}",
      "size": 512
    }}
  }}
}}"#
        );
        assert!(matches!(
            UpdateManifest::from_json(&wrong_notes_type),
            Err(UpdaterError::InvalidManifest(_))
        ));

        let invalid_semver = format!(
            r#"{{
  "version": "not-semver",
  "platforms": {{
    "x86_64-unknown-linux-gnu": {{
      "url": "https://releases.draki.dev/app.deb",
      "sha256": "{sha}",
      "size": 512
    }}
  }}
}}"#
        );
        assert!(matches!(
            UpdateManifest::from_json(&invalid_semver),
            Err(UpdaterError::InvalidManifest(_))
        ));
    }

    #[test]
    fn resolve_url_handles_relative_absolute_and_scheme_policy() {
        let base =
            Url::parse("https://updates.draki.dev/aarch64-apple-darwin/latest.json").unwrap();

        assert_eq!(
            resolve_url(&base, "dmg/Draki%20Sample.dmg", false)
                .unwrap()
                .as_str(),
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample.dmg"
        );
        assert_eq!(
            resolve_url(&base, "../shared/app.dmg", false)
                .unwrap()
                .as_str(),
            "https://updates.draki.dev/shared/app.dmg"
        );
        assert_eq!(
            resolve_url(&base, "https://cdn.draki.dev/app.dmg", false)
                .unwrap()
                .as_str(),
            "https://cdn.draki.dev/app.dmg"
        );
        assert!(matches!(
            resolve_url(&base, "http://cdn.draki.dev/app.dmg", false),
            Err(UpdaterError::InvalidEndpoint(ref msg)) if msg.contains("plaintext http://")
        ));
        assert_eq!(
            resolve_url(&base, "http://cdn.draki.dev/app.dmg", true)
                .unwrap()
                .as_str(),
            "http://cdn.draki.dev/app.dmg"
        );
        assert!(matches!(
            resolve_url(&base, "ftp://cdn.draki.dev/app.dmg", true),
            Err(UpdaterError::InvalidEndpoint(_))
        ));
        assert!(matches!(
            resolve_url(&base, "   ", false),
            Err(UpdaterError::InvalidEndpoint(ref msg)) if msg.contains("must not be empty")
        ));
    }
}
