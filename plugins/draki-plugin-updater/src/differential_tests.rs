use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use semver::Version;
use url::Url;

use crate::tests::{MockTransport, RecordingInstaller, RecordingUpdateListener, encode_base64_std};
use crate::{
    AvailableUpdate, BlockMap, ByteRange, ChunkerConfig, DummyUpdateListener, PlatformRelease,
    UpdateCheckResult, UpdateInstaller, UpdateListener, UpdateManifest, UpdateProgress,
    UpdateTransport, UpdaterConfig, UpdaterEngine, UpdaterError, compute_sha256_hex,
};

const ARTIFACT_LEN: usize = 512 * 1024;
const PLATFORM: &str = "aarch64-apple-darwin";
const ARTIFACT_URL: &str = "https://releases.draki.dev/app-v2.tar.gz";
const BLOCKMAP_URL: &str = "https://releases.draki.dev/app-v2.blockmap";

/// Deterministic SplitMix64 generator so FastCDC discovers realistic cutpoints without flakiness.
fn deterministic_bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let word = (z ^ (z >> 31)).to_le_bytes();
        let take = (len - out.len()).min(word.len());
        out.extend_from_slice(&word[..take]);
    }
    out
}

fn deterministic_keypair() -> (Ed25519KeyPair, [u8; 32]) {
    let key_pair = Ed25519KeyPair::from_seed_unchecked(&[0x33u8; 32])
        .expect("construct deterministic Ed25519 key pair");
    let pub_key: [u8; 32] = key_pair
        .public_key()
        .as_ref()
        .try_into()
        .expect("Ed25519 public key is 32 bytes");
    (key_pair, pub_key)
}

struct DifferentialMockTransport {
    manifest_json: String,
    blockmap_bytes: Result<Vec<u8>, String>,
    range_error: Option<String>,
    range_source: Vec<u8>,
    full_artifact: Vec<u8>,
    tamper_first_range_byte: bool,
    fetch_calls: AtomicUsize,
    blockmap_calls: AtomicUsize,
    range_calls: AtomicUsize,
    full_download_calls: AtomicUsize,
    requested_blockmap_urls: Mutex<Vec<String>>,
    requested_range_urls: Mutex<Vec<String>>,
    requested_full_urls: Mutex<Vec<String>>,
    requested_ranges: Mutex<Vec<Vec<ByteRange>>>,
}

impl DifferentialMockTransport {
    fn new(blockmap_bytes: Vec<u8>, artifact: Vec<u8>) -> Self {
        Self {
            manifest_json: String::new(),
            blockmap_bytes: Ok(blockmap_bytes),
            range_error: None,
            range_source: artifact.clone(),
            full_artifact: artifact,
            tamper_first_range_byte: false,
            fetch_calls: AtomicUsize::new(0),
            blockmap_calls: AtomicUsize::new(0),
            range_calls: AtomicUsize::new(0),
            full_download_calls: AtomicUsize::new(0),
            requested_blockmap_urls: Mutex::new(Vec::new()),
            requested_range_urls: Mutex::new(Vec::new()),
            requested_full_urls: Mutex::new(Vec::new()),
            requested_ranges: Mutex::new(Vec::new()),
        }
    }

    fn with_manifest(mut self, manifest_json: String) -> Self {
        self.manifest_json = manifest_json;
        self
    }

    fn with_blockmap_error(mut self, message: &str) -> Self {
        self.blockmap_bytes = Err(message.to_string());
        self
    }

    fn with_range_error(mut self, message: &str) -> Self {
        self.range_error = Some(message.to_string());
        self
    }

    fn with_tampered_ranges(mut self) -> Self {
        self.tamper_first_range_byte = true;
        self
    }

    fn with_full_artifact(mut self, full_artifact: Vec<u8>) -> Self {
        self.full_artifact = full_artifact;
        self
    }

    fn fetch_count(&self) -> usize {
        self.fetch_calls.load(Ordering::SeqCst)
    }

    fn blockmap_count(&self) -> usize {
        self.blockmap_calls.load(Ordering::SeqCst)
    }

    fn range_count(&self) -> usize {
        self.range_calls.load(Ordering::SeqCst)
    }

    fn full_download_count(&self) -> usize {
        self.full_download_calls.load(Ordering::SeqCst)
    }

    fn blockmap_urls(&self) -> Vec<String> {
        self.requested_blockmap_urls
            .lock()
            .expect("requested_blockmap_urls mutex poisoned")
            .clone()
    }

    fn range_urls(&self) -> Vec<String> {
        self.requested_range_urls
            .lock()
            .expect("requested_range_urls mutex poisoned")
            .clone()
    }

    fn full_urls(&self) -> Vec<String> {
        self.requested_full_urls
            .lock()
            .expect("requested_full_urls mutex poisoned")
            .clone()
    }

    fn recorded_ranges(&self) -> Vec<Vec<ByteRange>> {
        self.requested_ranges
            .lock()
            .expect("requested_ranges mutex poisoned")
            .clone()
    }
}

impl UpdateTransport for DifferentialMockTransport {
    fn fetch_manifest(&self, _endpoint: &Url) -> Result<String, UpdaterError> {
        self.fetch_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.manifest_json.clone())
    }

    fn download_artifact(
        &self,
        url: &Url,
        on_progress: &dyn Fn(UpdateProgress),
    ) -> Result<Vec<u8>, UpdaterError> {
        self.full_download_calls.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = self
                .requested_full_urls
                .lock()
                .expect("requested_full_urls mutex poisoned");
            guard.push(url.as_str().to_string());
        }
        let len = self.full_artifact.len() as u64;
        on_progress(UpdateProgress {
            downloaded_bytes: len,
            total_bytes: len,
        });
        Ok(self.full_artifact.clone())
    }

    fn download_blockmap(&self, url: &Url) -> Result<Vec<u8>, UpdaterError> {
        self.blockmap_calls.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = self
                .requested_blockmap_urls
                .lock()
                .expect("requested_blockmap_urls mutex poisoned");
            guard.push(url.as_str().to_string());
        }
        self.blockmap_bytes.clone().map_err(UpdaterError::Transport)
    }

    fn download_ranges(
        &self,
        url: &Url,
        ranges: &[ByteRange],
    ) -> Result<Vec<Vec<u8>>, UpdaterError> {
        self.range_calls.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = self
                .requested_range_urls
                .lock()
                .expect("requested_range_urls mutex poisoned");
            guard.push(url.as_str().to_string());
        }
        {
            let mut guard = self
                .requested_ranges
                .lock()
                .expect("requested_ranges mutex poisoned");
            guard.push(ranges.to_vec());
        }
        if let Some(msg) = &self.range_error {
            return Err(UpdaterError::Transport(msg.clone()));
        }

        let mut chunks = Vec::with_capacity(ranges.len());
        for (idx, range) in ranges.iter().enumerate() {
            let start = usize::try_from(range.start)
                .map_err(|_| UpdaterError::Transport("range start overflow".into()))?;
            let end_inclusive = usize::try_from(range.end)
                .map_err(|_| UpdaterError::Transport("range end overflow".into()))?;
            let slice = self
                .range_source
                .get(start..=end_inclusive)
                .ok_or_else(|| UpdaterError::Transport("range out of bounds".into()))?;
            let mut owned = slice.to_vec();
            if self.tamper_first_range_byte && idx == 0 && !owned.is_empty() {
                owned[0] ^= 0xff;
            }
            chunks.push(owned);
        }
        Ok(chunks)
    }
}

fn sign_release_manifest(
    target_version: &Version,
    pub_date: Option<&str>,
    platform_key: &str,
    release: &mut PlatformRelease,
    key_pair: &Ed25519KeyPair,
) {
    let payload = crate::canonical_manifest_signing_payload(
        &target_version.to_string(),
        platform_key,
        &release.url,
        &release.sha256,
        release.size,
        release.blockmap_url.as_deref(),
        release.blockmap_sha256.as_deref(),
        pub_date,
    );
    release.manifest_signature = Some(encode_base64_std(key_pair.sign(&payload).as_ref()));
}

fn build_signed_update(
    target_bytes: &[u8],
    blockmap_url: Option<&str>,
    blockmap_sha256: Option<String>,
    key_pair: &Ed25519KeyPair,
) -> AvailableUpdate {
    let sha256 = compute_sha256_hex(target_bytes);
    let signature = encode_base64_std(key_pair.sign(target_bytes).as_ref());
    let target_version = Version::new(2, 0, 0);
    let pub_date = Some("2026-12-26T00:00:00Z".to_string());
    let mut release = PlatformRelease {
        url: ARTIFACT_URL.to_string(),
        sha256,
        size: target_bytes.len() as u64,
        blockmap_url: blockmap_url.map(str::to_string),
        blockmap_sha256,
        signature: Some(signature),
        manifest_signature: None,
    };
    sign_release_manifest(
        &target_version,
        pub_date.as_deref(),
        PLATFORM,
        &mut release,
        key_pair,
    );
    AvailableUpdate {
        current_version: Version::new(1, 0, 0),
        target_version,
        notes: "Differential release".to_string(),
        pub_date,
        platform_key: PLATFORM.to_string(),
        release,
    }
}

fn manifest_json_for_release(version: Version, release: PlatformRelease) -> String {
    let mut platforms = BTreeMap::new();
    platforms.insert(PLATFORM.to_string(), release);
    serde_json::to_string(&UpdateManifest {
        version,
        notes: "Differential release".to_string(),
        pub_date: Some("2026-12-26T00:00:00Z".to_string()),
        platforms,
    })
    .unwrap()
}

#[test]
fn end_to_end_differential_update_on_512kib_artifact_reuses_blocks_and_verifies_ed25519() {
    let v1 = deterministic_bytes(ARTIFACT_LEN, 0xD4A1_5EED_0000_0001);
    let mut v2 = v1.clone();
    // Mutate a localized 2 KiB region in the middle of the 512 KiB artifact.
    for byte in &mut v2[256 * 1024..258 * 1024] {
        *byte ^= 0x5a;
    }

    let v2_map = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default())
        .expect("generate v2 blockmap");
    let bm_gzip = v2_map.blockmap.to_gzip_bytes().expect("gzip v2 blockmap");
    let bm_sha256 = compute_sha256_hex(&bm_gzip);

    let (key_pair, pub_key) = deterministic_keypair();
    let expected_update = build_signed_update(&v2, Some(BLOCKMAP_URL), Some(bm_sha256), &key_pair);
    let manifest_json =
        manifest_json_for_release(Version::new(2, 0, 0), expected_update.release.clone());

    let transport =
        Arc::new(DifferentialMockTransport::new(bm_gzip, v2.clone()).with_manifest(manifest_json));
    let installer = Arc::new(RecordingInstaller::new());
    let listener = Arc::new(RecordingUpdateListener::new());

    let config = UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
        .unwrap()
        .with_platform_key(PLATFORM)
        .with_verifying_key(pub_key);
    let engine = UpdaterEngine::new(
        config,
        Arc::clone(&transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
        Arc::clone(&listener) as Arc<dyn UpdateListener>,
    );

    // Discover update through manifest JSON deserialization to verify blockmap fields round-trip.
    let UpdateCheckResult::Available(discovered) = engine
        .check_for_update()
        .expect("valid manifest with blockmap_url and blockmap_sha256 must check cleanly")
    else {
        panic!("expected Available update");
    };
    assert_eq!(discovered.release, expected_update.release);

    let summary = engine
        .download_and_install_differential(&discovered, Some(&v1))
        .expect("localized 512 KiB differential update must succeed");

    let recorded = transport.recorded_ranges();
    assert_eq!(recorded.len(), 1);
    let actual_range_bytes: u64 = recorded[0].iter().map(|r| r.end - r.start + 1).sum();
    let mutated_start = (256 * 1024) as u64;
    let mutated_end_inclusive = (258 * 1024 - 1) as u64;
    assert!(
        recorded[0]
            .iter()
            .any(|r| r.start <= mutated_start && r.end >= mutated_end_inclusive),
        "downloaded ranges {:?} must cover mutated span [{mutated_start}..={mutated_end_inclusive}]",
        recorded[0]
    );
    assert!(
        (2048..ARTIFACT_LEN as u64 / 2).contains(&actual_range_bytes),
        "expected requested range bytes ({actual_range_bytes}) in [2048, {})",
        ARTIFACT_LEN / 2
    );

    assert!(summary.used_differential);
    assert_eq!(summary.total_bytes, ARTIFACT_LEN as u64);
    assert_eq!(summary.downloaded_bytes, actual_range_bytes);
    assert_eq!(
        summary.reused_bytes,
        ARTIFACT_LEN as u64 - actual_range_bytes
    );

    assert_eq!(transport.blockmap_count(), 1);
    assert_eq!(transport.range_count(), 1);
    assert_eq!(transport.full_download_count(), 0);
    assert_eq!(transport.blockmap_urls(), vec![BLOCKMAP_URL]);
    assert_eq!(transport.range_urls(), vec![ARTIFACT_URL]);
    assert_eq!(installer.call_count(), 1);
    assert_eq!(installer.payloads(), vec![(Version::new(2, 0, 0), v2)]);

    assert_eq!(
        listener.stages(),
        vec![
            "checking".to_string(),
            "available:2.0.0".to_string(),
            format!("progress:{actual_range_bytes}/{actual_range_bytes}"),
            format!("verified:{}", discovered.release.sha256),
            "installed:2.0.0".to_string(),
        ]
    );

    // Shifted-offset middle insertion exercises FastCDC resynchronization with old_offset != new_offset.
    let inserted = deterministic_bytes(3 * 1024, 0xABCD_EF01_0203_0405);
    let mut v2_shifted = Vec::with_capacity(v1.len() + inserted.len());
    v2_shifted.extend_from_slice(&v1[..256 * 1024]);
    v2_shifted.extend_from_slice(&inserted);
    v2_shifted.extend_from_slice(&v1[256 * 1024..]);
    let shifted_bm = BlockMap::generate(Cursor::new(&v2_shifted), "file", ChunkerConfig::default())
        .unwrap()
        .blockmap
        .to_gzip_bytes()
        .unwrap();
    let shifted_update = build_signed_update(&v2_shifted, Some(BLOCKMAP_URL), None, &key_pair);
    let shifted_transport = Arc::new(DifferentialMockTransport::new(
        shifted_bm,
        v2_shifted.clone(),
    ));
    let shifted_installer = Arc::new(RecordingInstaller::new());
    let shifted_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&shifted_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&shifted_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    let shifted_summary = shifted_engine
        .download_and_install_differential(&shifted_update, Some(&v1))
        .expect("shifted-offset differential update must resync and verify");
    assert!(shifted_summary.used_differential);
    assert_eq!(shifted_summary.total_bytes, v2_shifted.len() as u64);
    assert!(shifted_summary.downloaded_bytes < shifted_summary.total_bytes / 2);
    assert_eq!(shifted_transport.full_download_count(), 0);
    assert_eq!(
        shifted_installer.payloads(),
        vec![(Version::new(2, 0, 0), v2_shifted)]
    );

    // Zero-delta (v1 == v2) reuses 100% of local baseline without issuing any byte-range request.
    let identical_bm = BlockMap::generate(Cursor::new(&v1), "file", ChunkerConfig::default())
        .unwrap()
        .blockmap
        .to_gzip_bytes()
        .unwrap();
    let identical_update = build_signed_update(
        &v1,
        Some(BLOCKMAP_URL),
        Some(compute_sha256_hex(&identical_bm)),
        &key_pair,
    );
    let zero_delta_transport = Arc::new(DifferentialMockTransport::new(identical_bm, v1.clone()));
    let zero_delta_installer = Arc::new(RecordingInstaller::new());
    let zero_delta_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&zero_delta_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&zero_delta_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    let zero_summary = zero_delta_engine
        .download_and_install_differential(&identical_update, Some(&v1))
        .expect("identical baseline must reconstruct with zero range downloads");
    assert!(zero_summary.used_differential);
    assert_eq!(zero_summary.total_bytes, v1.len() as u64);
    assert_eq!(zero_summary.downloaded_bytes, 0);
    assert_eq!(zero_summary.reused_bytes, v1.len() as u64);
    assert_eq!(zero_delta_transport.blockmap_count(), 1);
    assert_eq!(zero_delta_transport.range_count(), 0);
    assert_eq!(zero_delta_transport.full_download_count(), 0);
    assert_eq!(
        zero_delta_installer.payloads(),
        vec![(Version::new(2, 0, 0), v1)]
    );
}

#[test]
fn differential_update_rejects_missing_and_forged_ed25519_signatures_fail_closed() {
    let v1 = deterministic_bytes(ARTIFACT_LEN, 0xA1B2_C3D4_0000_0001);
    let mut v2 = v1.clone();
    for byte in &mut v2[200 * 1024..202 * 1024] {
        *byte ^= 0x77;
    }

    let v2_map = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default()).unwrap();
    let bm_gzip = v2_map.blockmap.to_gzip_bytes().unwrap();
    let bm_sha = compute_sha256_hex(&bm_gzip);

    let (expected_kp, expected_pub_key) = deterministic_keypair();
    let wrong_kp = Ed25519KeyPair::from_seed_unchecked(&[0x44u8; 32]).unwrap();

    // 1. Valid manifest signature & valid differential reconstruction, but forged ARTIFACT Ed25519 signature.
    let mut forged_update =
        build_signed_update(&v2, Some(BLOCKMAP_URL), Some(bm_sha.clone()), &wrong_kp);
    sign_release_manifest(
        &forged_update.target_version,
        forged_update.pub_date.as_deref(),
        &forged_update.platform_key,
        &mut forged_update.release,
        &expected_kp,
    );
    let transport = Arc::new(DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()));
    let installer = Arc::new(RecordingInstaller::new());
    let listener = Arc::new(RecordingUpdateListener::new());
    let engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .allow_legacy_unsigned_manifest(true)
            .with_verifying_key(expected_pub_key),
        Arc::clone(&transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
        Arc::clone(&listener) as Arc<dyn UpdateListener>,
    );

    let err = engine
        .download_and_install_differential(&forged_update, Some(&v1))
        .expect_err("forged Ed25519 signature must fail closed on differential path");
    assert!(matches!(
        err,
        UpdaterError::InvalidSignature(ref msg)
            if msg.contains("Ed25519 signature verification failed")
    ));
    assert_eq!(transport.blockmap_count(), 1);
    assert_eq!(transport.range_count(), 1);
    assert_eq!(transport.full_download_count(), 1);
    assert_eq!(installer.call_count(), 0);
    let stages = listener.stages();
    assert!(
        !stages
            .iter()
            .any(|s| s.starts_with("verified:") || s.starts_with("installed:")),
        "forged signature must never emit verified or installed stages"
    );
    assert!(
        stages
            .last()
            .is_some_and(|s| s.contains("Ed25519 signature verification failed")),
        "terminal signature failure must notify listener.on_error, got {stages:?}"
    );

    // 2. Missing signature when verifying_key is set must fail upfront before any network call.
    let mut missing_sig_update = forged_update.clone();
    missing_sig_update.release.signature = None;
    let upfront_transport = Arc::new(DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()));
    let upfront_installer = Arc::new(RecordingInstaller::new());
    let upfront_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(expected_pub_key),
        Arc::clone(&upfront_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&upfront_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    assert!(matches!(
        upfront_engine.download_and_install_differential(&missing_sig_update, Some(&v1)),
        Err(UpdaterError::InvalidSignature(ref msg)) if msg.contains("missing")
    ));
    assert_eq!(upfront_transport.blockmap_count(), 0);
    assert_eq!(upfront_transport.range_count(), 0);
    assert_eq!(upfront_transport.full_download_count(), 0);
    assert_eq!(upfront_installer.call_count(), 0);

    // 3. Tampering with `blockmap_url` or stripping `blockmap_sha256` on a signed manifest fails
    //    closed under default `allow_legacy_unsigned_manifest == false` with zero network fetches.
    let genuine = build_signed_update(&v2, Some(BLOCKMAP_URL), Some(bm_sha), &expected_kp);
    let mut tampered_bm_url = genuine.clone();
    tampered_bm_url.release.blockmap_url =
        Some("https://releases.draki.dev/evil.blockmap".to_string());
    let mut stripped_bm_sha = genuine;
    stripped_bm_sha.release.blockmap_sha256 = None;

    for bad_manifest_update in [tampered_bm_url, stripped_bm_sha] {
        let t = Arc::new(DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()));
        let inst = Arc::new(RecordingInstaller::new());
        let eng = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key(PLATFORM)
                .with_verifying_key(expected_pub_key),
            Arc::clone(&t) as Arc<dyn UpdateTransport>,
            Arc::clone(&inst) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            eng.download_and_install_differential(&bad_manifest_update, Some(&v1)),
            Err(UpdaterError::InvalidSignature(_))
        ));
        assert_eq!(t.blockmap_count(), 0);
        assert_eq!(t.range_count(), 0);
        assert_eq!(t.full_download_count(), 0);
        assert_eq!(inst.call_count(), 0);
    }
}

#[test]
fn high_delta_artifact_triggers_automatic_fallback_and_max_range_gap_coalesces_ranges() {
    let v1 = deterministic_bytes(ARTIFACT_LEN, 0x1111_2222_3333_4444);
    let v2_high_delta = deterministic_bytes(ARTIFACT_LEN, 0x9999_AAAA_BBBB_CCCC);

    let v2_map = BlockMap::generate(
        Cursor::new(&v2_high_delta),
        "file",
        ChunkerConfig::default(),
    )
    .expect("generate high-delta blockmap");
    let bm_gzip = v2_map.blockmap.to_gzip_bytes().unwrap();

    let (key_pair, pub_key) = deterministic_keypair();
    let update = build_signed_update(
        &v2_high_delta,
        Some(BLOCKMAP_URL),
        Some(compute_sha256_hex(&bm_gzip)),
        &key_pair,
    );

    let transport = Arc::new(DifferentialMockTransport::new(
        bm_gzip,
        v2_high_delta.clone(),
    ));
    let installer = Arc::new(RecordingInstaller::new());
    let engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );

    let summary = engine
        .download_and_install_differential(&update, Some(&v1))
        .expect("high-delta artifact must fall back cleanly to full download");

    assert!(!summary.used_differential);
    assert_eq!(summary.total_bytes, ARTIFACT_LEN as u64);
    assert_eq!(summary.downloaded_bytes, ARTIFACT_LEN as u64);
    assert_eq!(summary.reused_bytes, 0);
    assert_eq!(transport.blockmap_count(), 1);
    assert_eq!(transport.range_count(), 0);
    assert_eq!(transport.full_download_count(), 1);
    assert_eq!(transport.full_urls(), vec![ARTIFACT_URL]);
    assert_eq!(installer.call_count(), 1);
    assert_eq!(
        installer.payloads(),
        vec![(Version::new(2, 0, 0), v2_high_delta)]
    );

    // Exact max_range_gap boundary: `gap_len - 1` keeps 2 ranges, `gap_len` coalesces into 1 span.
    let small_chunker = ChunkerConfig {
        min_size: 4 * 1024,
        avg_size: 8 * 1024,
        max_size: 16 * 1024,
    };
    let base = deterministic_bytes(256 * 1024, 0xFACE_B00C_0000_0001);
    let base_map = BlockMap::generate(Cursor::new(&base), "file", small_chunker).unwrap();
    let sizes = &base_map.blockmap.files[0].sizes;
    assert!(
        sizes.len() >= 6,
        "expected >= 6 chunks to place two mutations separated by one unchanged chunk"
    );
    let mut mutated = base.clone();
    let off1 = sizes[0] as usize;
    let gap_len = sizes[2] as u64;
    let off3 = (sizes[0] + sizes[1] + sizes[2]) as usize;
    mutated[off1] ^= 0xff;
    mutated[off3] ^= 0xff;

    let mutated_map = BlockMap::generate(Cursor::new(&mutated), "file", small_chunker).unwrap();
    let mutated_bm = mutated_map.blockmap.to_gzip_bytes().unwrap();
    let gap_update = build_signed_update(
        &mutated,
        Some("https://releases.draki.dev/app-gap.blockmap"),
        Some(compute_sha256_hex(&mutated_bm)),
        &key_pair,
    );

    let run_with_gap = |max_gap: u64| {
        let transport = Arc::new(DifferentialMockTransport::new(
            mutated_bm.clone(),
            mutated.clone(),
        ));
        let installer = Arc::new(RecordingInstaller::new());
        let engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key(PLATFORM)
                .with_verifying_key(pub_key)
                .with_max_range_gap(max_gap),
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        let summary = engine
            .download_and_install_differential(&gap_update, Some(&base))
            .unwrap();
        assert!(summary.used_differential);
        assert_eq!(transport.full_download_count(), 0);
        assert_eq!(installer.call_count(), 1);
        assert_eq!(
            installer.payloads(),
            vec![(Version::new(2, 0, 0), mutated.clone())]
        );
        let ranges = transport.recorded_ranges();
        assert_eq!(ranges.len(), 1);
        (summary, ranges[0].clone())
    };

    let (uncoalesced_summary, uncoalesced_ranges) = run_with_gap(gap_len - 1);
    assert_eq!(uncoalesced_ranges.len(), 2);
    let actual_gap = uncoalesced_ranges[1].start - (uncoalesced_ranges[0].end + 1);
    assert_eq!(actual_gap, gap_len);

    let (coalesced_summary, coalesced_ranges) = run_with_gap(gap_len);
    assert_eq!(
        coalesced_ranges,
        vec![ByteRange {
            start: uncoalesced_ranges[0].start,
            end: uncoalesced_ranges[1].end,
        }]
    );
    assert_eq!(
        coalesced_summary.downloaded_bytes,
        uncoalesced_summary.downloaded_bytes + gap_len
    );
    assert_eq!(
        coalesced_summary.reused_bytes,
        uncoalesced_summary.reused_bytes - gap_len
    );
}

#[test]
fn tampered_range_and_transport_failures_fall_back_and_double_tamper_fails_closed() {
    let v1 = deterministic_bytes(ARTIFACT_LEN, 0xDEAD_BEEF_0000_0001);
    let mut v2 = v1.clone();
    for byte in &mut v2[128 * 1024..130 * 1024] {
        *byte ^= 0x3c;
    }

    let v2_map = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default()).unwrap();
    let bm_gzip = v2_map.blockmap.to_gzip_bytes().unwrap();

    let (key_pair, pub_key) = deterministic_keypair();
    let update = build_signed_update(
        &v2,
        Some(BLOCKMAP_URL),
        Some(compute_sha256_hex(&bm_gzip)),
        &key_pair,
    );

    // 1. Tampered range response fails reconstructed SHA-256 and falls back to genuine full download.
    let fallback_transport = Arc::new(
        DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()).with_tampered_ranges(),
    );
    let fallback_installer = Arc::new(RecordingInstaller::new());
    let fallback_listener = Arc::new(RecordingUpdateListener::new());
    let fallback_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&fallback_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&fallback_installer) as Arc<dyn UpdateInstaller>,
        Arc::clone(&fallback_listener) as Arc<dyn UpdateListener>,
    );

    let fallback_summary = fallback_engine
        .download_and_install_differential(&update, Some(&v1))
        .expect("tampered range must fall back cleanly to verified full download");
    assert!(!fallback_summary.used_differential);
    assert_eq!(fallback_summary.total_bytes, ARTIFACT_LEN as u64);
    assert_eq!(fallback_summary.downloaded_bytes, ARTIFACT_LEN as u64);
    assert_eq!(fallback_summary.reused_bytes, 0);
    assert_eq!(fallback_transport.blockmap_count(), 1);
    assert_eq!(fallback_transport.range_count(), 1);
    assert_eq!(fallback_transport.full_download_count(), 1);
    assert_eq!(fallback_transport.full_urls(), vec![ARTIFACT_URL]);
    assert_eq!(fallback_installer.call_count(), 1);
    assert_eq!(
        fallback_installer.payloads(),
        vec![(Version::new(2, 0, 0), v2.clone())]
    );
    assert_eq!(
        fallback_listener.stages(),
        vec![
            format!("progress:{ARTIFACT_LEN}/{ARTIFACT_LEN}"),
            format!("verified:{}", update.release.sha256),
            "installed:2.0.0".to_string(),
        ]
    );

    // 2. When full download is ALSO tampered, fail closed with IntegrityMismatch and zero installs.
    let mut tampered_full = v2.clone();
    tampered_full[0] ^= 0xff;
    let tampered_full_sha = compute_sha256_hex(&tampered_full);

    let double_tampered_transport = Arc::new(
        DifferentialMockTransport::new(bm_gzip.clone(), v2.clone())
            .with_tampered_ranges()
            .with_full_artifact(tampered_full),
    );
    let double_tampered_installer = Arc::new(RecordingInstaller::new());
    let double_tampered_listener = Arc::new(RecordingUpdateListener::new());
    let double_tampered_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&double_tampered_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&double_tampered_installer) as Arc<dyn UpdateInstaller>,
        Arc::clone(&double_tampered_listener) as Arc<dyn UpdateListener>,
    );

    let err = double_tampered_engine
        .download_and_install_differential(&update, Some(&v1))
        .expect_err("tampered range + tampered full download must fail closed");
    assert!(matches!(
        err,
        UpdaterError::IntegrityMismatch { ref expected, ref actual }
            if expected == &update.release.sha256 && actual == &tampered_full_sha
    ));
    assert_eq!(double_tampered_transport.range_count(), 1);
    assert_eq!(double_tampered_transport.full_download_count(), 1);
    assert_eq!(double_tampered_installer.call_count(), 0);
    let dt_stages = double_tampered_listener.stages();
    assert_eq!(dt_stages.len(), 2);
    assert_eq!(
        dt_stages[0],
        format!("progress:{ARTIFACT_LEN}/{ARTIFACT_LEN}")
    );
    assert!(
        dt_stages[1].starts_with("error:artifact SHA-256 mismatch:"),
        "expected terminal integrity error stage, got {:?}",
        dt_stages[1]
    );

    // 3. Default UpdateTransport (no differential overrides) falls back transparently to full.
    let legacy_transport = Arc::new(MockTransport::ok(String::new(), v2.clone(), Vec::new()));
    let legacy_installer = Arc::new(RecordingInstaller::new());
    let legacy_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&legacy_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&legacy_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    let legacy_summary = legacy_engine
        .download_and_install_differential(&update, Some(&v1))
        .expect("transport without differential methods must fall back cleanly");
    assert!(!legacy_summary.used_differential);
    assert_eq!(legacy_summary.total_bytes, ARTIFACT_LEN as u64);
    assert_eq!(legacy_summary.downloaded_bytes, ARTIFACT_LEN as u64);
    assert_eq!(legacy_summary.reused_bytes, 0);
    assert_eq!(legacy_transport.download_count(), 1);
    assert_eq!(legacy_installer.call_count(), 1);
    assert_eq!(
        legacy_installer.payloads(),
        vec![(Version::new(2, 0, 0), v2.clone())]
    );

    // 4. Transport errors on blockmap or range fetch and corrupt blockmap bytes fall back cleanly.
    let bm_err_transport = Arc::new(
        DifferentialMockTransport::new(bm_gzip.clone(), v2.clone())
            .with_blockmap_error("blockmap 503"),
    );
    let range_err_transport = Arc::new(
        DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()).with_range_error("range 416"),
    );
    let corrupt_bm = b"not-a-valid-gzip-or-json-blockmap".to_vec();
    let corrupt_bm_update = build_signed_update(
        &v2,
        Some(BLOCKMAP_URL),
        Some(compute_sha256_hex(&corrupt_bm)),
        &key_pair,
    );
    let corrupt_bm_transport = Arc::new(DifferentialMockTransport::new(corrupt_bm, v2.clone()));

    for (case_name, case_transport, case_update, expected_range_calls) in [
        (
            "blockmap transport error",
            bm_err_transport,
            &update,
            0usize,
        ),
        (
            "range transport error",
            range_err_transport,
            &update,
            1usize,
        ),
        (
            "corrupt blockmap decode",
            corrupt_bm_transport,
            &corrupt_bm_update,
            0usize,
        ),
    ] {
        let case_installer = Arc::new(RecordingInstaller::new());
        let case_engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key(PLATFORM)
                .allow_legacy_unsigned_manifest(true)
                .with_verifying_key(pub_key),
            Arc::clone(&case_transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&case_installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        let summary = case_engine
            .download_and_install_differential(case_update, Some(&v1))
            .unwrap_or_else(|err| panic!("{case_name} must fall back cleanly, got {err}"));
        assert!(!summary.used_differential, "{case_name}");
        assert_eq!(case_transport.blockmap_count(), 1, "{case_name}");
        assert_eq!(
            case_transport.range_count(),
            expected_range_calls,
            "{case_name}"
        );
        assert_eq!(case_transport.full_download_count(), 1, "{case_name}");
        assert_eq!(
            case_installer.payloads(),
            vec![(Version::new(2, 0, 0), v2.clone())],
            "{case_name}"
        );
    }

    // 5. Installer failure after differential verification emits verified + error, never installed.
    let fail_install_listener = Arc::new(RecordingUpdateListener::new());
    let fail_install_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::new(DifferentialMockTransport::new(bm_gzip, v2)),
        Arc::new(RecordingInstaller::failing("disk full")),
        Arc::clone(&fail_install_listener) as Arc<dyn UpdateListener>,
    );
    assert!(matches!(
        fail_install_engine.download_and_install_differential(&update, Some(&v1)),
        Err(UpdaterError::InstallFailed(ref msg)) if msg == "disk full"
    ));
    let fail_stages = fail_install_listener.stages();
    assert!(
        fail_stages
            .iter()
            .any(|s| s == &format!("verified:{}", update.release.sha256))
    );
    assert!(!fail_stages.iter().any(|s| s.starts_with("installed:")));
    assert!(fail_stages.last().is_some_and(|s| s.contains("disk full")));
}

#[test]
fn plaintext_http_blockmap_url_rejected_upfront_and_bad_blockmap_sha256_falls_back() {
    let v1 = deterministic_bytes(ARTIFACT_LEN, 0xCAFE_BABE_0000_0001);
    let mut v2 = v1.clone();
    for byte in &mut v2[64 * 1024..66 * 1024] {
        *byte ^= 0xaa;
    }

    let v2_map = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default()).unwrap();
    let bm_gzip = v2_map.blockmap.to_gzip_bytes().unwrap();

    let (key_pair, pub_key) = deterministic_keypair();

    // 1. Plaintext http:// blockmap_url is rejected upfront by both check_for_update and install.
    let http_bm_url = "http://releases.draki.dev/app-v2.blockmap";
    let http_bm_update = build_signed_update(
        &v2,
        Some(http_bm_url),
        Some(compute_sha256_hex(&bm_gzip)),
        &key_pair,
    );
    let http_bm_manifest =
        manifest_json_for_release(Version::new(2, 0, 0), http_bm_update.release.clone());

    let blocked_transport = Arc::new(
        DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()).with_manifest(http_bm_manifest),
    );
    let blocked_installer = Arc::new(RecordingInstaller::new());
    let blocked_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&blocked_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&blocked_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );

    assert!(matches!(
        blocked_engine.check_for_update(),
        Err(UpdaterError::InvalidEndpoint(ref msg)) if msg.contains("plaintext http://")
    ));
    assert!(matches!(
        blocked_engine.download_and_install_differential(&http_bm_update, Some(&v1)),
        Err(UpdaterError::InvalidEndpoint(ref msg)) if msg.contains("plaintext http://")
    ));
    assert_eq!(blocked_transport.blockmap_count(), 0);
    assert_eq!(blocked_transport.range_count(), 0);
    assert_eq!(blocked_transport.full_download_count(), 0);
    assert_eq!(blocked_installer.call_count(), 0);

    // Opting in via allow_insecure_http(true) permits http:// blockmap_url on differential path.
    let insecure_ok_transport =
        Arc::new(DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()));
    let insecure_ok_installer = Arc::new(RecordingInstaller::new());
    let insecure_ok_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key)
            .allow_insecure_http(true),
        Arc::clone(&insecure_ok_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&insecure_ok_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    let insecure_summary = insecure_ok_engine
        .download_and_install_differential(&http_bm_update, Some(&v1))
        .expect("allow_insecure_http(true) must allow http:// blockmap_url");
    assert!(insecure_summary.used_differential);
    assert_eq!(insecure_ok_transport.blockmap_urls(), vec![http_bm_url]);
    assert_eq!(
        insecure_ok_installer.payloads(),
        vec![(Version::new(2, 0, 0), v2.clone())]
    );

    // 2. Malformed (non-64-hex) blockmap_sha256 rejected upfront by both check and install.
    let malformed_bm_sha_update = build_signed_update(
        &v2,
        Some(BLOCKMAP_URL),
        Some("not-a-valid-sha256".to_string()),
        &key_pair,
    );
    let malformed_manifest = manifest_json_for_release(
        Version::new(2, 0, 0),
        malformed_bm_sha_update.release.clone(),
    );
    let malformed_transport = Arc::new(
        DifferentialMockTransport::new(bm_gzip.clone(), v2.clone())
            .with_manifest(malformed_manifest),
    );
    let malformed_installer = Arc::new(RecordingInstaller::new());
    let malformed_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&malformed_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&malformed_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    assert!(matches!(
        malformed_engine.check_for_update(),
        Err(UpdaterError::InvalidManifest(ref msg))
            if msg.contains("expected 64-character hex SHA-256 digest")
    ));
    assert!(matches!(
        malformed_engine.download_and_install_differential(&malformed_bm_sha_update, Some(&v1)),
        Err(UpdaterError::InvalidManifest(ref msg))
            if msg.contains("expected 64-character hex SHA-256 digest")
    ));
    assert_eq!(malformed_transport.blockmap_count(), 0);
    assert_eq!(malformed_transport.range_count(), 0);
    assert_eq!(malformed_transport.full_download_count(), 0);
    assert_eq!(malformed_installer.call_count(), 0);

    // 3. Valid 64-hex blockmap_sha256 that mismatches fetched .blockmap bytes safely falls back
    //    to verified full download without issuing any byte-range requests.
    let wrong_bm_sha = compute_sha256_hex(b"different blockmap payload");
    let mismatched_bm_update =
        build_signed_update(&v2, Some(BLOCKMAP_URL), Some(wrong_bm_sha), &key_pair);
    let fallback_transport = Arc::new(DifferentialMockTransport::new(bm_gzip, v2.clone()));
    let fallback_installer = Arc::new(RecordingInstaller::new());
    let fallback_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&fallback_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&fallback_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );

    let summary = fallback_engine
        .download_and_install_differential(&mismatched_bm_update, Some(&v1))
        .expect("mismatched blockmap_sha256 must safely fall back to full download");
    assert!(!summary.used_differential);
    assert_eq!(summary.total_bytes, ARTIFACT_LEN as u64);
    assert_eq!(summary.downloaded_bytes, ARTIFACT_LEN as u64);
    assert_eq!(summary.reused_bytes, 0);
    assert_eq!(fallback_transport.blockmap_count(), 1);
    assert_eq!(fallback_transport.range_count(), 0);
    assert_eq!(fallback_transport.full_download_count(), 1);
    assert_eq!(fallback_installer.call_count(), 1);
    assert_eq!(
        fallback_installer.payloads(),
        vec![(Version::new(2, 0, 0), v2)]
    );
}

#[test]
fn full_download_threshold_validation_and_runtime_enforcement() {
    let v1 = deterministic_bytes(256 * 1024, 0x5555_6666_7777_8888);
    // Mutate half of v1 so custom thresholds (0.30 vs 0.80) toggle fallback vs differential.
    let mut v2 = v1.clone();
    for byte in &mut v2[..128 * 1024] {
        *byte ^= 0x55;
    }

    let v2_map = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default()).unwrap();
    let bm_gzip = v2_map.blockmap.to_gzip_bytes().unwrap();

    let (key_pair, pub_key) = deterministic_keypair();
    let update = build_signed_update(
        &v2,
        Some(BLOCKMAP_URL),
        Some(compute_sha256_hex(&bm_gzip)),
        &key_pair,
    );

    // 1. Out-of-range and non-finite thresholds fail validate(), check_for_update(), and install upfront.
    for bad_threshold in [0.0, -0.1, 1.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let cfg = UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key)
            .with_full_download_threshold(bad_threshold);
        assert!(
            matches!(
                cfg.validate(),
                Err(UpdaterError::InvalidConfig(ref msg))
                    if msg.contains("full_download_threshold")
            ),
            "threshold {bad_threshold} must fail config.validate()"
        );

        let transport = Arc::new(DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()));
        let installer = Arc::new(RecordingInstaller::new());
        let engine = UpdaterEngine::new(
            cfg,
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );

        assert!(matches!(
            engine.check_for_update(),
            Err(UpdaterError::InvalidConfig(ref msg)) if msg.contains("full_download_threshold")
        ));
        assert!(
            matches!(
                engine.download_and_install_differential(&update, Some(&v1)),
                Err(UpdaterError::InvalidConfig(ref msg))
                    if msg.contains("full_download_threshold")
            ),
            "threshold {bad_threshold} must be rejected upfront"
        );
        assert_eq!(transport.fetch_count(), 0);
        assert_eq!(transport.blockmap_count(), 0);
        assert_eq!(transport.range_count(), 0);
        assert_eq!(transport.full_download_count(), 0);
        assert_eq!(installer.call_count(), 0);
    }

    // 2. Custom threshold 0.30 forces full-download fallback on ~50% delta; 0.80 & 1.0 use differential.
    let strict_transport = Arc::new(DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()));
    let strict_installer = Arc::new(RecordingInstaller::new());
    let strict_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key)
            .with_full_download_threshold(0.30),
        Arc::clone(&strict_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&strict_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    let strict_summary = strict_engine
        .download_and_install_differential(&update, Some(&v1))
        .expect("strict threshold must fall back cleanly");
    assert!(!strict_summary.used_differential);
    assert_eq!(strict_transport.range_count(), 0);
    assert_eq!(strict_transport.full_download_count(), 1);
    assert_eq!(
        strict_installer.payloads(),
        vec![(Version::new(2, 0, 0), v2.clone())]
    );

    for permissive_threshold in [0.80, 1.0] {
        let transport = Arc::new(DifferentialMockTransport::new(bm_gzip.clone(), v2.clone()));
        let installer = Arc::new(RecordingInstaller::new());
        let engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key(PLATFORM)
                .with_verifying_key(pub_key)
                .with_full_download_threshold(permissive_threshold),
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        let summary = engine
            .download_and_install_differential(&update, Some(&v1))
            .expect("permissive threshold must allow differential update");
        assert!(
            summary.used_differential,
            "threshold {permissive_threshold}"
        );
        assert_eq!(
            transport.range_count(),
            1,
            "threshold {permissive_threshold}"
        );
        assert_eq!(
            transport.full_download_count(),
            0,
            "threshold {permissive_threshold}"
        );
        assert_eq!(
            installer.payloads(),
            vec![(Version::new(2, 0, 0), v2.clone())],
            "threshold {permissive_threshold}"
        );
    }
}

#[test]
fn chained_differential_updates_via_baseline_package_cache_and_streaming_file_reconstruction() {
    use tempfile::TempDir;

    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path().join("baseline-cache");
    let chained_len = 2 * 1024 * 1024;

    let v1 = deterministic_bytes(chained_len, 0xD4A1_CA5E_0000_0001);
    let mut v2 = v1.clone();
    for byte in &mut v2[128 * 1024..130 * 1024] {
        *byte ^= 0x3c;
    }
    let mut v3 = v2.clone();
    for byte in &mut v3[384 * 1024..386 * 1024] {
        *byte ^= 0xa5;
    }

    // Cold-start Step 0: Upgrade 0.9.0 -> 1.0.0 with an empty `baseline_cache_dir` —
    // falls back to verified full download and automatically seeds `1.0.0` into `baseline_cache_dir`!
    let (key_pair, pub_key) = deterministic_keypair();
    let v1_map = BlockMap::generate(Cursor::new(&v1), "file", ChunkerConfig::default()).unwrap();
    let v1_bm_gz = v1_map.blockmap.to_gzip_bytes().unwrap();
    let v1_bm_sha = compute_sha256_hex(&v1_bm_gz);
    let mut update_v1 = build_signed_update(&v1, Some(BLOCKMAP_URL), Some(v1_bm_sha), &key_pair);
    update_v1.current_version = Version::new(0, 9, 0);
    update_v1.target_version = Version::new(1, 0, 0);
    sign_release_manifest(
        &update_v1.target_version,
        update_v1.pub_date.as_deref(),
        &update_v1.platform_key,
        &mut update_v1.release,
        &key_pair,
    );

    let transport_v1 = Arc::new(DifferentialMockTransport::new(v1_bm_gz, v1.clone()));
    let installer_v1 = Arc::new(RecordingInstaller::new());
    let engine_v1 = UpdaterEngine::new(
        UpdaterConfig::new("0.9.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key)
            .with_baseline_cache_dir(&cache_dir),
        Arc::clone(&transport_v1) as Arc<dyn UpdateTransport>,
        Arc::clone(&installer_v1) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    let summary_v1 = engine_v1
        .download_and_install_differential(&update_v1, None)
        .expect("0.9.0 -> 1.0.0 cold-start full download should seed baseline cache");
    assert!(!summary_v1.used_differential);
    assert_eq!(transport_v1.full_download_count(), 1);
    let v1_cached = cache_dir.join(format!("baseline-{PLATFORM}-1.0.0.pkg"));
    assert!(v1_cached.is_file());

    // Step 1: Upgrade 1.0.0 -> 2.0.0 via `download_and_install_differential(..., None)` —
    // automatically loads cached 1.0.0 baseline, applies streaming differential patch, and promotes 2.0.0!
    let v2_map = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default()).unwrap();
    let v2_bm_gz = v2_map.blockmap.to_gzip_bytes().unwrap();
    let v2_bm_sha = compute_sha256_hex(&v2_bm_gz);
    let update_v2 = build_signed_update(&v2, Some(BLOCKMAP_URL), Some(v2_bm_sha), &key_pair);

    let transport_v2 = Arc::new(DifferentialMockTransport::new(v2_bm_gz, v2.clone()));
    let installer_v2 = Arc::new(RecordingInstaller::new());
    let engine_v2 = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key)
            .with_baseline_cache_dir(&cache_dir),
        Arc::clone(&transport_v2) as Arc<dyn UpdateTransport>,
        Arc::clone(&installer_v2) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );

    let summary_v2 = engine_v2
        .download_and_install_differential(&update_v2, None)
        .expect("1.0.0 -> 2.0.0 should automatically use cached v1 baseline");
    assert!(summary_v2.used_differential);
    assert!(summary_v2.reused_bytes > (chained_len as u64 * 85) / 100);
    assert_eq!(transport_v2.full_download_count(), 0);
    assert_eq!(
        installer_v2.payloads(),
        vec![(Version::new(2, 0, 0), v2.clone())]
    );
    assert!(
        !v1_cached.exists(),
        "stale 1.0.0 baseline should be pruned after 2.0.0 promotion"
    );
    assert!(
        crate::load_baseline_package(&cache_dir, &Version::new(2, 0, 0), PLATFORM)
            .unwrap()
            .is_some(),
        "2.0.0 baseline must now be cached"
    );

    // Step 2: Upgrade 2.0.0 -> 3.0.0 using the promoted 2.0.0 baseline automatically!
    let v3_map = BlockMap::generate(Cursor::new(&v3), "file", ChunkerConfig::default()).unwrap();
    let v3_bm_gz = v3_map.blockmap.to_gzip_bytes().unwrap();
    let v3_bm_sha = compute_sha256_hex(&v3_bm_gz);
    let mut update_v3 = build_signed_update(&v3, Some(BLOCKMAP_URL), Some(v3_bm_sha), &key_pair);
    update_v3.current_version = Version::new(2, 0, 0);
    update_v3.target_version = Version::new(3, 0, 0);
    sign_release_manifest(
        &update_v3.target_version,
        update_v3.pub_date.as_deref(),
        &update_v3.platform_key,
        &mut update_v3.release,
        &key_pair,
    );

    let transport_v3 = Arc::new(DifferentialMockTransport::new(v3_bm_gz, v3.clone()));
    let installer_v3 = Arc::new(RecordingInstaller::new());
    let engine_v3 = UpdaterEngine::new(
        UpdaterConfig::new("2.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key)
            .with_baseline_cache_dir(&cache_dir),
        Arc::clone(&transport_v3) as Arc<dyn UpdateTransport>,
        Arc::clone(&installer_v3) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );

    let summary_v3 = engine_v3
        .download_and_install_differential(&update_v3, None)
        .expect("2.0.0 -> 3.0.0 should automatically use promoted v2 baseline");
    assert!(summary_v3.used_differential);
    assert!(summary_v3.reused_bytes > (chained_len as u64 * 85) / 100);
    assert_eq!(transport_v3.full_download_count(), 0);
    assert_eq!(installer_v3.payloads(), vec![(Version::new(3, 0, 0), v3)]);
}

#[test]
fn malformed_and_oversized_0_8_1_blockmaps_are_rejected_without_range_requests() {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    let gzip_encode = |raw: &[u8]| -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(raw).expect("gzip write");
        enc.finish().expect("gzip finish")
    };

    assert_eq!(crate::MAX_BLOCKMAP_BYTES, 64 * 1024 * 1024);

    let v1 = deterministic_bytes(ARTIFACT_LEN, 0x0801_BA5E_0000_0001);
    let mut v2 = v1.clone();
    for byte in &mut v2[64 * 1024..66 * 1024] {
        *byte ^= 0x5c;
    }

    let valid_bm = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default())
        .unwrap()
        .blockmap;
    let valid_bm_gz = valid_bm.to_gzip_bytes().unwrap();

    // 1. 65 MiB gzip decompression bomb (~65 KiB on the wire, > 64 MiB MAX_BLOCKMAP_JSON_BYTES uncompressed).
    let mut bomb_enc = GzEncoder::new(Vec::new(), Compression::fast());
    bomb_enc.write_all(b"{\"version\":2,\"files\":[]").unwrap();
    let spaces = vec![b' '; 1024 * 1024];
    for _ in 0..65 {
        bomb_enc.write_all(&spaces).unwrap();
    }
    bomb_enc.write_all(b"}").unwrap();
    let gzip_bomb = bomb_enc.finish().unwrap();
    assert!(
        (gzip_bomb.len() as u64) < crate::MAX_BLOCKMAP_BYTES,
        "bomb wire size ({}) must be well under 64 MiB to exercise streaming gzip cap",
        gzip_bomb.len()
    );

    // 2. Oversized ChunkerConfig.max_size (32 MiB > updater-plus 0.8.1's 16 MiB MAX_CHUNKER_BLOCK_SIZE).
    let oversized_chunker_gz = gzip_encode(
        format!(
            r#"{{"version":2,"files":[{{"name":"file","offset":0,"checksums":["aaaaaaaa"],"sizes":[{}]}}],"chunker":{{"minSize":16384,"avgSize":65536,"maxSize":{}}}}}"#,
            ARTIFACT_LEN,
            32 * 1024 * 1024
        )
        .as_bytes(),
    );

    // 3. Oversized individual block size (16 MiB + 1 > MAX_CHUNKER_BLOCK_SIZE).
    let oversized_block_gz = gzip_encode(
        format!(
            r#"{{"version":2,"files":[{{"name":"file","offset":0,"checksums":["aaaaaaaa"],"sizes":[{}]}}]}}"#,
            16 * 1024 * 1024 + 1
        )
        .as_bytes(),
    );

    // 4. Zero-sized block and blank/whitespace checksum.
    let zero_block_gz = gzip_encode(
        br#"{"version":2,"files":[{"name":"file","offset":0,"checksums":["aaaaaaaa"],"sizes":[0]}]}"#,
    );
    let blank_checksum_gz = gzip_encode(
        format!(
            r#"{{"version":2,"files":[{{"name":"file","offset":0,"checksums":["   "],"sizes":[{}]}}]}}"#,
            ARTIFACT_LEN
        )
        .as_bytes(),
    );

    // 5. Sparse/exabyte offset exceeding updater-plus 0.8.1's 64 GiB MAX_BLOCKMAP_ARTIFACT_BYTES cap.
    let sparse_offset_gz = gzip_encode(
        format!(
            r#"{{"version":2,"files":[{{"name":"file","offset":{},"checksums":["aaaaaaaa"],"sizes":[1024]}}]}}"#,
            128_u64 * 1024 * 1024 * 1024
        )
        .as_bytes(),
    );

    // 6. Corrupted gzip CRC-32 trailer and trailing garbage bytes after valid gzip stream.
    let mut bad_crc_gz = valid_bm_gz.clone();
    let crc_idx = bad_crc_gz.len() - 8;
    bad_crc_gz[crc_idx] ^= 0xff;

    let mut trailing_garbage_gz = valid_bm_gz;
    trailing_garbage_gz.extend_from_slice(b"trailing-non-gzip-bytes");

    // 7. Wire-oversized blockmap payload exceeding `max_artifact_bytes.min(MAX_BLOCKMAP_BYTES)`.
    let wire_oversized_bm = vec![0x1f_u8; ARTIFACT_LEN + 1024];

    let (key_pair, pub_key) = deterministic_keypair();

    for (label, bad_bm) in [
        ("65 MiB gzip decompression bomb", gzip_bomb.clone()),
        ("oversized ChunkerConfig.max_size", oversized_chunker_gz),
        ("oversized single block > 16 MiB", oversized_block_gz),
        ("zero-sized block", zero_block_gz),
        ("blank whitespace checksum", blank_checksum_gz),
        ("128 GiB sparse file offset", sparse_offset_gz),
        ("corrupted gzip CRC-32 trailer", bad_crc_gz),
        ("trailing bytes after gzip stream", trailing_garbage_gz),
        ("wire-oversized blockmap payload", wire_oversized_bm),
    ] {
        // Also assert direct `BlockMap::from_bytes` rejection for all structural/gzip cases.
        if label != "wire-oversized blockmap payload" {
            assert!(
                BlockMap::from_bytes(&bad_bm).is_err(),
                "updater-plus 0.8.1 BlockMap::from_bytes must reject {label}"
            );
        }

        let bm_sha = compute_sha256_hex(&bad_bm);
        let update = build_signed_update(&v2, Some(BLOCKMAP_URL), Some(bm_sha), &key_pair);
        let transport = Arc::new(DifferentialMockTransport::new(bad_bm, v2.clone()));
        let installer = Arc::new(RecordingInstaller::new());
        let engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key(PLATFORM)
                .with_verifying_key(pub_key)
                .with_max_artifact_bytes(ARTIFACT_LEN as u64),
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );

        let summary = engine
            .download_and_install_differential(&update, Some(&v1))
            .unwrap_or_else(|err| {
                panic!("{label} must reject differential path and fall back cleanly, got {err}")
            });
        assert!(
            !summary.used_differential,
            "{label} must not succeed on differential path"
        );
        assert_eq!(
            transport.blockmap_count(),
            1,
            "{label} should fetch blockmap once"
        );
        assert_eq!(
            transport.range_count(),
            0,
            "{label} must be rejected before issuing any byte-range request"
        );
        assert_eq!(
            transport.full_download_count(),
            1,
            "{label} must fall back to verified full download"
        );
        assert_eq!(
            installer.payloads(),
            vec![(Version::new(2, 0, 0), v2.clone())],
            "{label}"
        );
    }

    // Fail-closed check: 65 MiB gzip bomb blockmap + tampered full fallback artifact -> zero installs.
    let mut tampered_v2 = v2.clone();
    tampered_v2[0] ^= 0xff;
    let bomb_sha = compute_sha256_hex(&gzip_bomb);
    let bomb_update = build_signed_update(&v2, Some(BLOCKMAP_URL), Some(bomb_sha), &key_pair);
    let double_bad_transport =
        Arc::new(DifferentialMockTransport::new(gzip_bomb, v2).with_full_artifact(tampered_v2));
    let double_bad_installer = Arc::new(RecordingInstaller::new());
    let double_bad_engine = UpdaterEngine::new(
        UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key(PLATFORM)
            .with_verifying_key(pub_key),
        Arc::clone(&double_bad_transport) as Arc<dyn UpdateTransport>,
        Arc::clone(&double_bad_installer) as Arc<dyn UpdateInstaller>,
        Arc::new(DummyUpdateListener),
    );
    assert!(matches!(
        double_bad_engine.download_and_install_differential(&bomb_update, Some(&v1)),
        Err(UpdaterError::IntegrityMismatch { .. })
    ));
    assert_eq!(double_bad_transport.range_count(), 0);
    assert_eq!(double_bad_installer.call_count(), 0);
}
