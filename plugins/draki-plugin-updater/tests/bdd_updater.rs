#![cfg(not(target_arch = "wasm32"))]
//! Executable BDD runner for `tests/bdd/specs/plugin_updater.feature`.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_updater::{
    AvailableUpdate, BlockMap, ByteRange, ChunkerConfig, DownloadPlan, DummyUpdateListener,
    InstallSummary, PLUGIN_NAME, PlanOperation, PlatformRelease, UpdateCheckResult,
    UpdateInstaller, UpdateListener, UpdateManifest, UpdateProgress, UpdateTransport,
    UpdaterConfig, UpdaterEngine, UpdaterError, UpdaterPlugin, compute_sha256_hex,
    plan_download_ranges, reconstruct_artifact,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, DESKTOP_ENGINES,
    DESKTOP_TARGETS, DrakiPlugin, EngineKind, PluginError, PluginEvent, SystemEvent,
    TargetPlatform,
};
use semver::Version;
use url::Url;

const ARTIFACT_LEN: usize = 512 * 1024;
const PLATFORM: &str = "aarch64-apple-darwin";
const ENDPOINT: &str = "https://releases.draki.dev/latest.json";
const ARTIFACT_URL: &str = "https://releases.draki.dev/app.tar.gz";
const BLOCKMAP_URL: &str = "https://releases.draki.dev/app.blockmap";

fn encode_base64_std(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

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

fn keypair_from_seed(seed_byte: u8) -> (Ed25519KeyPair, [u8; 32]) {
    let kp = Ed25519KeyPair::from_seed_unchecked(&[seed_byte; 32]).expect("ed25519 keypair");
    let pub_key: [u8; 32] = kp.public_key().as_ref().try_into().expect("32-byte pubkey");
    (kp, pub_key)
}

struct MockTransport {
    manifest_json: String,
    full_artifact: Vec<u8>,
    blockmap_bytes: Option<Vec<u8>>,
    range_source: Vec<u8>,
    tamper_ranges: bool,
    blockmap_calls: AtomicUsize,
    range_calls: AtomicUsize,
    full_calls: AtomicUsize,
}

impl MockTransport {
    fn simple(manifest_json: String, artifact: Vec<u8>) -> Self {
        Self {
            manifest_json,
            full_artifact: artifact.clone(),
            blockmap_bytes: None,
            range_source: artifact,
            tamper_ranges: false,
            blockmap_calls: AtomicUsize::new(0),
            range_calls: AtomicUsize::new(0),
            full_calls: AtomicUsize::new(0),
        }
    }

    fn differential(
        manifest_json: String,
        blockmap_bytes: Vec<u8>,
        range_source: Vec<u8>,
        full_artifact: Vec<u8>,
        tamper_ranges: bool,
    ) -> Self {
        Self {
            manifest_json,
            full_artifact,
            blockmap_bytes: Some(blockmap_bytes),
            range_source,
            tamper_ranges,
            blockmap_calls: AtomicUsize::new(0),
            range_calls: AtomicUsize::new(0),
            full_calls: AtomicUsize::new(0),
        }
    }
}

impl UpdateTransport for MockTransport {
    fn fetch_manifest(&self, _endpoint: &Url) -> Result<String, UpdaterError> {
        Ok(self.manifest_json.clone())
    }

    fn download_artifact(
        &self,
        _url: &Url,
        on_progress: &dyn Fn(UpdateProgress),
    ) -> Result<Vec<u8>, UpdaterError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        let len = self.full_artifact.len() as u64;
        on_progress(UpdateProgress {
            downloaded_bytes: len,
            total_bytes: len,
        });
        Ok(self.full_artifact.clone())
    }

    fn download_blockmap(&self, _url: &Url) -> Result<Vec<u8>, UpdaterError> {
        self.blockmap_calls.fetch_add(1, Ordering::SeqCst);
        self.blockmap_bytes.clone().ok_or_else(|| {
            UpdaterError::DifferentialUnavailable("no blockmap configured".to_string())
        })
    }

    fn download_ranges(
        &self,
        _url: &Url,
        ranges: &[ByteRange],
    ) -> Result<Vec<Vec<u8>>, UpdaterError> {
        self.range_calls.fetch_add(1, Ordering::SeqCst);
        let mut chunks = Vec::with_capacity(ranges.len());
        for (idx, range) in ranges.iter().enumerate() {
            let start = usize::try_from(range.start).unwrap();
            let end = usize::try_from(range.end).unwrap();
            let mut slice = self.range_source[start..=end].to_vec();
            if self.tamper_ranges && idx == 0 && !slice.is_empty() {
                slice[0] ^= 0xff;
            }
            chunks.push(slice);
        }
        Ok(chunks)
    }
}

struct RecordingInstaller {
    calls: AtomicUsize,
    installed: Mutex<Vec<(Version, Vec<u8>)>>,
}

impl RecordingInstaller {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            installed: Mutex::new(Vec::new()),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn payloads(&self) -> Vec<(Version, Vec<u8>)> {
        self.installed
            .lock()
            .expect("installed mutex poisoned")
            .clone()
    }
}

impl UpdateInstaller for RecordingInstaller {
    fn install_package(
        &self,
        update: &AvailableUpdate,
        artifact_bytes: &[u8],
    ) -> Result<(), UpdaterError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.installed
            .lock()
            .expect("installed mutex poisoned")
            .push((update.target_version.clone(), artifact_bytes.to_vec()));
        Ok(())
    }
}

struct RecordingListener {
    stages: Mutex<Vec<String>>,
}

impl RecordingListener {
    fn new() -> Self {
        Self {
            stages: Mutex::new(Vec::new()),
        }
    }

    fn stages(&self) -> Vec<String> {
        self.stages.lock().expect("stages mutex poisoned").clone()
    }
}

impl UpdateListener for RecordingListener {
    fn on_checking(&self, _endpoint: &Url) {
        self.stages.lock().unwrap().push("checking".to_string());
    }

    fn on_available(&self, update: &AvailableUpdate) {
        self.stages
            .lock()
            .unwrap()
            .push(format!("available:{}", update.target_version));
    }

    fn on_progress(&self, progress: UpdateProgress) {
        self.stages.lock().unwrap().push(format!(
            "progress:{}/{}",
            progress.downloaded_bytes, progress.total_bytes
        ));
    }

    fn on_verified(&self, _update: &AvailableUpdate, sha256: &str) {
        self.stages
            .lock()
            .unwrap()
            .push(format!("verified:{sha256}"));
    }

    fn on_installed(&self, update: &AvailableUpdate) {
        self.stages
            .lock()
            .unwrap()
            .push(format!("installed:{}", update.target_version));
    }

    fn on_error(&self, error: &UpdaterError) {
        self.stages.lock().unwrap().push(format!("error:{error}"));
    }
}

fn manifest_json(version: &str, platform: &str, release: PlatformRelease) -> String {
    let mut platforms = BTreeMap::new();
    platforms.insert(platform.to_string(), release);
    serde_json::to_string(&UpdateManifest {
        version: Version::parse(version).unwrap(),
        notes: "Release notes".to_string(),
        pub_date: Some("2026-12-26T00:00:00Z".to_string()),
        platforms,
    })
    .unwrap()
}

fn parse_engine(raw: &str) -> EngineKind {
    match raw {
        "Iced" => EngineKind::Iced,
        "Gpui" => EngineKind::Gpui,
        other => panic!("unknown engine `{other}`"),
    }
}

fn parse_target(raw: &str) -> TargetPlatform {
    match raw {
        "Macos" => TargetPlatform::Macos,
        "Linux" => TargetPlatform::Linux,
        "Windows" => TargetPlatform::Windows,
        "Wasm" => TargetPlatform::Wasm,
        other => panic!("unknown target `{other}`"),
    }
}

#[derive(Default)]
struct UpdaterWorld {
    current_version: String,
    platform_key: String,
    verifying_key: Option<[u8; 32]>,
    manifest_json: String,
    expected_artifact: Vec<u8>,
    delivered_artifact: Vec<u8>,
    baseline_v1: Vec<u8>,
    target_v2: Vec<u8>,
    blockmap_gzip: Vec<u8>,
    diff_update: Option<AvailableUpdate>,
    tamper_ranges: bool,
    tamper_full: bool,
    last_transport: Option<Arc<MockTransport>>,
    last_installer: Option<Arc<RecordingInstaller>>,
    last_listener: Option<Arc<RecordingListener>>,
    last_check: Option<Result<UpdateCheckResult, UpdaterError>>,
    last_install_err: Option<UpdaterError>,
    last_summary: Option<InstallSummary>,
    engine: Option<Arc<UpdaterEngine>>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    bus_expected_version: Option<String>,
    check_events: Vec<(String, serde_json::Value)>,
}

fn verify_updater_event_payload(
    kind: &str,
    body: &serde_json::Value,
    expected_current: &str,
    expected_target: Option<&str>,
    expected_platform: &str,
) {
    match kind {
        "checking" => {
            assert_eq!(body, &serde_json::json!({ "endpoint": ENDPOINT }));
        }
        "available" => {
            let target = expected_target.expect("expected target version for available event");
            assert_eq!(
                body,
                &serde_json::json!({
                    "current_version": expected_current,
                    "target_version": target,
                    "platform": expected_platform,
                })
            );
        }
        "up_to_date" => {
            assert_eq!(body, &serde_json::json!({ "version": expected_current }));
        }
        "error" => {
            let obj = body
                .as_object()
                .expect("updater error payload must be a JSON object");
            assert_eq!(obj.len(), 1, "unexpected fields in error payload: {body}");
            assert!(
                obj.get("error")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|msg| !msg.is_empty()),
                "updater error payload must contain non-empty string `error`: {body}"
            );
        }
        other => panic!("unexpected updater lifecycle event kind `{other}`"),
    }
}

fn recv_updater_json_events_count(
    rx: &CommandReceiver,
    expected_count: usize,
) -> Vec<(String, serde_json::Value)> {
    let mut out = Vec::with_capacity(expected_count);
    let timeout = std::time::Duration::from_secs(5);
    for _ in 0..expected_count {
        let cmd = rx
            .recv_timeout(timeout)
            .expect("timed out waiting for async updater lifecycle event");
        match cmd {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                let body: serde_json::Value = serde_json::from_str(&pe.payload)
                    .expect("updater plugin event payload must be valid JSON");
                out.push((pe.kind, body));
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
    }
    out
}

fn drain_updater_json_events(rx: &CommandReceiver) -> Vec<(String, serde_json::Value)> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                let body: serde_json::Value = serde_json::from_str(&pe.payload)
                    .expect("updater plugin event payload must be valid JSON");
                out.push((pe.kind, body));
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
    }
    out
}

impl UpdaterWorld {
    fn build_engine(
        &mut self,
        transport: Arc<MockTransport>,
    ) -> (
        UpdaterEngine,
        Arc<RecordingInstaller>,
        Arc<RecordingListener>,
    ) {
        let mut cfg = UpdaterConfig::new(&self.current_version, ENDPOINT)
            .expect("valid updater config")
            .with_platform_key(&self.platform_key);
        if let Some(vk) = self.verifying_key {
            cfg = cfg
                .allow_legacy_unsigned_manifest(true)
                .with_verifying_key(vk);
        }
        let installer = Arc::new(RecordingInstaller::new());
        let listener = Arc::new(RecordingListener::new());
        let engine = UpdaterEngine::new(
            cfg,
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::clone(&listener) as Arc<dyn UpdateListener>,
        );
        self.last_transport = Some(transport);
        self.last_installer = Some(Arc::clone(&installer));
        self.last_listener = Some(Arc::clone(&listener));
        (engine, installer, listener)
    }

    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "I check and install the update" => {
                let transport = Arc::new(MockTransport::simple(
                    self.manifest_json.clone(),
                    self.delivered_artifact.clone(),
                ));
                let (engine, _, _) = self.build_engine(transport);
                let res = engine
                    .check_and_install()
                    .expect("check_and_install must succeed");
                self.last_check = Some(Ok(res));
                return;
            }
            "I attempt to check and install the update" => {
                let transport = Arc::new(MockTransport::simple(
                    self.manifest_json.clone(),
                    self.delivered_artifact.clone(),
                ));
                let (engine, _, _) = self.build_engine(transport);
                self.last_install_err = engine.check_and_install().err();
                return;
            }
            "the installer runs once with the verified artifact and listener records full lifecycle" =>
            {
                let installer = self.last_installer.as_ref().expect("installer");
                let listener = self.last_listener.as_ref().expect("listener");
                assert_eq!(installer.call_count(), 1);
                assert_eq!(installer.payloads()[0].1, self.expected_artifact);
                let stages = listener.stages();
                assert!(stages.iter().any(|s| s == "checking"));
                assert!(stages.iter().any(|s| s.starts_with("available:")));
                assert!(stages.iter().any(|s| s.starts_with("verified:")));
                assert!(stages.iter().any(|s| s.starts_with("installed:")));
                return;
            }
            "installation fails with IntegrityMismatch and installer call count remains 0" => {
                let err = self.last_install_err.as_ref().expect("install error");
                assert!(
                    matches!(err, UpdaterError::IntegrityMismatch { .. }),
                    "expected IntegrityMismatch, got {err:?}"
                );
                assert_eq!(self.last_installer.as_ref().unwrap().call_count(), 0);
                let stages = self.last_listener.as_ref().unwrap().stages();
                assert!(!stages.iter().any(|s| s.starts_with("verified:")));
                assert!(!stages.iter().any(|s| s.starts_with("installed:")));
                return;
            }
            "installation fails with InvalidSignature and installer call count remains 0" => {
                let err = self.last_install_err.as_ref().expect("install error");
                assert!(
                    matches!(err, UpdaterError::InvalidSignature(_)),
                    "expected InvalidSignature, got {err:?}"
                );
                assert_eq!(self.last_installer.as_ref().unwrap().call_count(), 0);
                return;
            }
            "plan_download_ranges and reconstruct_artifact reassemble patched spans accurately" => {
                let old_bytes = b"HEADER--UNCHANGED--TAIL".to_vec();
                let plan = DownloadPlan {
                    operations: vec![
                        PlanOperation::Copy {
                            old_offset: 0,
                            new_offset: 0,
                            length: 8,
                        },
                        PlanOperation::Download {
                            offset: 8,
                            length: 5,
                        },
                        PlanOperation::Copy {
                            old_offset: 19,
                            new_offset: 13,
                            length: 4,
                        },
                    ],
                    total_size: 17,
                    reused_bytes: 12,
                    download_bytes: 5,
                };
                let ranges = plan_download_ranges(&plan).expect("plan_download_ranges");
                assert_eq!(ranges, vec![ByteRange { start: 8, end: 12 }]);
                let rebuilt = reconstruct_artifact(&old_bytes, &plan, &[b"PATCH".to_vec()])
                    .expect("reconstruct_artifact");
                assert_eq!(rebuilt, b"HEADER--PATCHTAIL");
                return;
            }
            "a 512 KiB baseline artifact and a localized 2 KiB mutated target with valid blockmap and Ed25519 signature" =>
            {
                let v1 = deterministic_bytes(ARTIFACT_LEN, 0xD4A1_5EED_0000_0001);
                let mut v2 = v1.clone();
                for b in &mut v2[256 * 1024..258 * 1024] {
                    *b ^= 0x5a;
                }
                let v2_map = BlockMap::generate(Cursor::new(&v2), "file", ChunkerConfig::default())
                    .expect("generate v2 blockmap");
                let bm_gzip = v2_map.blockmap.to_gzip_bytes().expect("gzip blockmap");
                let (kp, pub_key) = keypair_from_seed(0x33);
                let release = PlatformRelease {
                    url: ARTIFACT_URL.to_string(),
                    sha256: compute_sha256_hex(&v2),
                    size: v2.len() as u64,
                    blockmap_url: Some(BLOCKMAP_URL.to_string()),
                    blockmap_sha256: Some(compute_sha256_hex(&bm_gzip)),
                    signature: Some(encode_base64_std(kp.sign(&v2).as_ref())),
                    manifest_signature: None,
                };
                self.current_version = "1.0.0".to_string();
                self.platform_key = PLATFORM.to_string();
                self.verifying_key = Some(pub_key);
                self.baseline_v1 = v1;
                self.target_v2 = v2;
                self.blockmap_gzip = bm_gzip;
                self.tamper_ranges = false;
                self.tamper_full = false;
                self.diff_update = Some(AvailableUpdate {
                    current_version: Version::new(1, 0, 0),
                    target_version: Version::new(2, 0, 0),
                    notes: "Differential".to_string(),
                    pub_date: None,
                    platform_key: PLATFORM.to_string(),
                    release,
                });
                return;
            }
            "differential range bytes are tampered while the full download is genuine" => {
                self.tamper_ranges = true;
                self.tamper_full = false;
                return;
            }
            "both differential range bytes and the full download are tampered" => {
                self.tamper_ranges = true;
                self.tamper_full = true;
                return;
            }
            "I execute download_and_install_differential with the local baseline" => {
                let mut full_bytes = self.target_v2.clone();
                if self.tamper_full {
                    full_bytes[0] ^= 0xff;
                }
                let transport = Arc::new(MockTransport::differential(
                    String::new(),
                    self.blockmap_gzip.clone(),
                    self.target_v2.clone(),
                    full_bytes,
                    self.tamper_ranges,
                ));
                let (engine, _, _) = self.build_engine(transport);
                let update = self.diff_update.as_ref().expect("diff update");
                let summary = engine
                    .download_and_install_differential(update, Some(&self.baseline_v1))
                    .expect("differential or fallback install must succeed");
                self.last_summary = Some(summary);
                return;
            }
            "I attempt download_and_install_differential with the local baseline" => {
                let mut full_bytes = self.target_v2.clone();
                if self.tamper_full {
                    full_bytes[0] ^= 0xff;
                }
                let transport = Arc::new(MockTransport::differential(
                    String::new(),
                    self.blockmap_gzip.clone(),
                    self.target_v2.clone(),
                    full_bytes,
                    self.tamper_ranges,
                ));
                let (engine, _, _) = self.build_engine(transport);
                let update = self.diff_update.as_ref().expect("diff update");
                self.last_install_err = engine
                    .download_and_install_differential(update, Some(&self.baseline_v1))
                    .err();
                return;
            }
            "differential update succeeds reusing blocks with zero full downloads and installs exact target bytes" =>
            {
                let summary = self.last_summary.expect("install summary");
                let transport = self.last_transport.as_ref().expect("transport");
                let installer = self.last_installer.as_ref().expect("installer");
                assert!(summary.used_differential);
                assert_eq!(summary.total_bytes, ARTIFACT_LEN as u64);
                assert!(summary.reused_bytes > ARTIFACT_LEN as u64 / 2);
                assert_eq!(transport.blockmap_calls.load(Ordering::SeqCst), 1);
                assert_eq!(transport.range_calls.load(Ordering::SeqCst), 1);
                assert_eq!(transport.full_calls.load(Ordering::SeqCst), 0);
                assert_eq!(installer.call_count(), 1);
                assert_eq!(installer.payloads()[0].1, self.target_v2);
                return;
            }
            "updater falls back to full download, verifies Ed25519, and installs exact target bytes" =>
            {
                let summary = self.last_summary.expect("install summary");
                let transport = self.last_transport.as_ref().expect("transport");
                let installer = self.last_installer.as_ref().expect("installer");
                assert!(!summary.used_differential);
                assert_eq!(summary.downloaded_bytes, ARTIFACT_LEN as u64);
                assert_eq!(summary.reused_bytes, 0);
                assert_eq!(transport.range_calls.load(Ordering::SeqCst), 1);
                assert_eq!(transport.full_calls.load(Ordering::SeqCst), 1);
                assert_eq!(installer.call_count(), 1);
                assert_eq!(installer.payloads()[0].1, self.target_v2);
                return;
            }
            "I dispatch updater plugin event \"check\"" => {
                self.host
                    .as_mut()
                    .expect("host")
                    .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                        PLUGIN_NAME,
                        "check",
                        "",
                    )));
                return;
            }
            "the updater lifecycle shuts down" => {
                // `on_shutdown` joins the background worker thread before detaching `AppHandle`,
                // so checking `Empty` here deterministically proves no trailing worker events fired.
                self.host.as_mut().expect("host").shutdown();
                if let Some(rx) = self.cmd_rx.as_ref() {
                    assert_eq!(
                        rx.try_recv(),
                        Err(CommandTryRecvError::Empty),
                        "background updater worker emitted unexpected trailing events before shutdown"
                    );
                }
                return;
            }
            "I invoke check_for_update directly on the engine after shutdown" => {
                let engine = self.engine.as_ref().expect("engine");
                let _ = engine
                    .check_for_update()
                    .expect("direct check after shutdown");
                return;
            }
            "AppHandle receives no further updater events" => {
                let rx = self.cmd_rx.as_ref().expect("cmd_rx");
                assert_eq!(
                    rx.try_recv(),
                    Err(CommandTryRecvError::Empty),
                    "detached updater engine must not emit events after shutdown"
                );
                return;
            }
            "UpdaterPlugin enforces DESKTOP_ENGINES and DESKTOP_TARGETS rejecting Wasm" => {
                let make_plugin = || {
                    let cfg = UpdaterConfig::new("1.0.0", ENDPOINT).unwrap();
                    let engine = Arc::new(UpdaterEngine::new(
                        cfg,
                        Arc::new(MockTransport::simple(String::new(), Vec::new())),
                        Arc::new(RecordingInstaller::new()),
                        Arc::new(DummyUpdateListener),
                    ));
                    UpdaterPlugin::new(engine)
                };
                let probe = make_plugin();
                assert_eq!(probe.supported_targets(), DESKTOP_TARGETS);
                assert_eq!(probe.supported_engines(), DESKTOP_ENGINES);

                for engine in [EngineKind::Iced, EngineKind::Gpui] {
                    let mut host = AppLifecycle::with_target_and_capacity(
                        "DesktopUpdater",
                        "dev.draki.updater.desk",
                        engine,
                        TargetPlatform::Linux,
                        8,
                    );
                    host.register_plugin(make_plugin())
                        .expect("desktop engine must accept UpdaterPlugin");
                }

                let mut wasm_host = AppLifecycle::with_target_and_capacity(
                    "WasmUpdater",
                    "dev.draki.updater.wasm",
                    EngineKind::Gpui,
                    TargetPlatform::Wasm,
                    8,
                );
                assert!(matches!(
                    wasm_host.register_plugin(make_plugin()),
                    Err(PluginError::UnsupportedPlatform {
                        plugin: PLUGIN_NAME,
                        target: TargetPlatform::Wasm,
                    })
                ));

                return;
            }
            _ => {}
        }

        if let Some(rest) = text.strip_prefix("UpdaterConfig rejects plaintext endpoint \"")
            && let Some(url) = rest.strip_suffix("\" by default")
        {
            let cfg = UpdaterConfig::new("1.0.0", url).expect("syntactic parse");
            assert!(matches!(
                cfg.validate(),
                Err(UpdaterError::InvalidEndpoint(_))
            ));
            return;
        }

        if let Some(rest) = text.strip_prefix("UpdaterConfig accepts plaintext endpoint \"")
            && let Some(url) = rest.strip_suffix("\" when allow_insecure_http is enabled")
        {
            let cfg = UpdaterConfig::new("1.0.0", url)
                .unwrap()
                .allow_insecure_http(true);
            cfg.validate()
                .expect("allow_insecure_http(true) must allow http://");
            assert!(cfg.is_insecure_http_allowed());
            return;
        }

        if let Some(rest) = text.strip_prefix("UpdaterConfig rejects non-HTTP scheme \"")
            && let Some(url) = rest.strip_suffix("\" even with allow_insecure_http")
        {
            assert!(matches!(
                UpdaterConfig::new("1.0.0", url),
                Err(UpdaterError::InvalidEndpoint(_))
            ));
            return;
        }

        if let Some(rest) = text
            .strip_prefix("UpdaterConfig rejects out-of-range full_download_threshold values \"")
            && let Some(vals) = rest.strip_suffix('"')
        {
            for raw in vals.split(',') {
                let threshold: f64 = raw.parse().unwrap();
                let cfg = UpdaterConfig::new("1.0.0", ENDPOINT)
                    .unwrap()
                    .with_full_download_threshold(threshold);
                assert!(matches!(
                    cfg.validate(),
                    Err(UpdaterError::InvalidConfig(_))
                ));
            }
            return;
        }

        if text.starts_with("a mock updater configured at current version \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            self.current_version = quoted[1].to_string();
            self.platform_key = quoted[3].to_string();
            self.verifying_key = None;
            return;
        }

        if let Some(rest) =
            text.strip_prefix("a mock updater with an Ed25519 verifying key at current version \"")
            && let Some(ver) = rest.strip_suffix('"')
        {
            let (_, pub_key) = keypair_from_seed(0x55);
            self.current_version = ver.to_string();
            self.platform_key = PLATFORM.to_string();
            self.verifying_key = Some(pub_key);
            return;
        }

        if let Some(rest) = text.strip_prefix("the remote manifest advertises version \"")
            && let Some(ver) = rest.strip_suffix('"')
        {
            let artifact = b"draki-release-binary".to_vec();
            let release = PlatformRelease {
                url: ARTIFACT_URL.to_string(),
                sha256: compute_sha256_hex(&artifact),
                size: artifact.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            };
            let manifest = manifest_json(ver, &self.platform_key, release);
            let transport = Arc::new(MockTransport::simple(manifest, artifact));
            let (engine, _, _) = self.build_engine(transport);
            let engine = Arc::new(engine);
            let mut host = AppLifecycle::with_target_and_capacity(
                "UpdaterCheck",
                "dev.draki.updater.check",
                EngineKind::Iced,
                TargetPlatform::Macos,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(UpdaterPlugin::new(Arc::clone(&engine)))
                .expect("register UpdaterPlugin");
            host.boot().expect("boot UpdaterPlugin");
            self.last_check = Some(engine.check_for_update());
            self.check_events = drain_updater_json_events(&rx);
            host.shutdown();
            return;
        }

        if let Some(rest) = text.strip_prefix("checking for updates returns UpToDate \"")
            && let Some(ver) = rest.strip_suffix('"')
        {
            let expected = Version::parse(ver).unwrap();
            assert!(matches!(
                self.last_check.as_ref().expect("check result"),
                Ok(UpdateCheckResult::UpToDate { current }) if current == &expected
            ));
            let kinds: Vec<&str> = self.check_events.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(kinds, vec!["checking", "up_to_date"]);
            for (kind, body) in &self.check_events {
                verify_updater_event_payload(
                    kind,
                    body,
                    &self.current_version,
                    None,
                    &self.platform_key,
                );
            }
            return;
        }

        if let Some(rest) = text.strip_prefix("checking for updates returns Available \"")
            && let Some(ver) = rest.strip_suffix('"')
        {
            let expected = Version::parse(ver).unwrap();
            assert!(matches!(
                self.last_check.as_ref().expect("check result"),
                Ok(UpdateCheckResult::Available(u)) if u.target_version == expected
            ));
            let kinds: Vec<&str> = self.check_events.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(kinds, vec!["checking", "available"]);
            for (kind, body) in &self.check_events {
                verify_updater_event_payload(
                    kind,
                    body,
                    &self.current_version,
                    Some(ver),
                    &self.platform_key,
                );
            }
            return;
        }

        if text.starts_with("checking for updates fails with DowngradeRejected from \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let cur = Version::parse(quoted[1]).unwrap();
            let tgt = Version::parse(quoted[3]).unwrap();
            assert!(matches!(
                self.last_check.as_ref().expect("check result"),
                Err(UpdaterError::DowngradeRejected { current, target })
                    if current == &cur && target == &tgt
            ));
            let kinds: Vec<&str> = self.check_events.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(kinds, vec!["checking", "error"]);
            verify_updater_event_payload(
                "checking",
                &self.check_events[0].1,
                &self.current_version,
                None,
                &self.platform_key,
            );
            verify_updater_event_payload(
                "error",
                &self.check_events[1].1,
                &self.current_version,
                None,
                &self.platform_key,
            );
            assert_eq!(
                self.check_events[1].1,
                serde_json::json!({
                    "error": format!("refusing downgrade from {cur} to {tgt}")
                })
            );
            return;
        }

        if let Some(rest) =
            text.strip_prefix("the remote manifest advertises a valid artifact for version \"")
            && let Some(ver) = rest.strip_suffix('"')
        {
            let artifact = b"verified-draki-package-payload".to_vec();
            let release = PlatformRelease {
                url: ARTIFACT_URL.to_string(),
                sha256: compute_sha256_hex(&artifact),
                size: artifact.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            };
            self.expected_artifact = artifact.clone();
            self.delivered_artifact = artifact;
            self.manifest_json = manifest_json(ver, &self.platform_key, release);
            return;
        }

        if let Some(rest) =
            text.strip_prefix("the transport returns a tampered artifact for version \"")
            && let Some(ver) = rest.strip_suffix('"')
        {
            let genuine = b"verified-draki-package-payload".to_vec();
            let mut tampered = genuine.clone();
            tampered[0] ^= 0xff;
            let release = PlatformRelease {
                url: ARTIFACT_URL.to_string(),
                sha256: compute_sha256_hex(&genuine),
                size: genuine.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            };
            self.expected_artifact = genuine;
            self.delivered_artifact = tampered;
            self.manifest_json = manifest_json(ver, &self.platform_key, release);
            return;
        }

        if text.starts_with("the release for version \"") && text.contains("Ed25519 key") {
            let quoted: Vec<&str> = text.split('"').collect();
            let ver = quoted[1];
            let genuine = text.contains("genuine");
            let seed = if genuine { 0x55 } else { 0x99 };
            let (kp, _) = keypair_from_seed(seed);
            let artifact = b"signed-draki-release-binary".to_vec();
            let release = PlatformRelease {
                url: ARTIFACT_URL.to_string(),
                sha256: compute_sha256_hex(&artifact),
                size: artifact.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: Some(encode_base64_std(kp.sign(&artifact).as_ref())),
                manifest_signature: None,
            };
            self.expected_artifact = artifact.clone();
            self.delivered_artifact = artifact;
            self.manifest_json = manifest_json(ver, &self.platform_key, release);
            return;
        }

        if text.starts_with("a booted desktop UpdaterPlugin lifecycle on engine \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let engine_kind = parse_engine(quoted[1]);
            let target = parse_target(quoted[3]);
            let avail_ver = quoted[5];
            let artifact = b"bus-check-artifact".to_vec();
            let release = PlatformRelease {
                url: ARTIFACT_URL.to_string(),
                sha256: compute_sha256_hex(&artifact),
                size: artifact.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            };
            let manifest = manifest_json(avail_ver, PLATFORM, release);
            let cfg = UpdaterConfig::new("1.0.0", ENDPOINT)
                .unwrap()
                .with_platform_key(PLATFORM);
            let engine = Arc::new(UpdaterEngine::new(
                cfg,
                Arc::new(MockTransport::simple(manifest, artifact)),
                Arc::new(RecordingInstaller::new()),
                Arc::new(DummyUpdateListener),
            ));
            let mut host = AppLifecycle::with_target_and_capacity(
                "UpdaterBus",
                "dev.draki.updater.bus",
                engine_kind,
                target,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(UpdaterPlugin::new(Arc::clone(&engine)))
                .expect("register UpdaterPlugin");
            host.boot().expect("boot UpdaterPlugin");
            self.engine = Some(engine);
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            self.bus_expected_version = Some(avail_ver.to_string());
            return;
        }

        if let Some(rest) = text.strip_prefix("AppHandle receives updater lifecycle events \"")
            && let Some(expected_raw) = rest.strip_suffix('"')
        {
            let rx = self.cmd_rx.as_ref().expect("cmd_rx");
            let expected: Vec<&str> = expected_raw.split(',').collect();
            let events = recv_updater_json_events_count(rx, expected.len());
            let actual: Vec<&str> = events.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(actual, expected);
            for (kind, body) in &events {
                verify_updater_event_payload(
                    kind,
                    body,
                    "1.0.0",
                    self.bus_expected_version.as_deref(),
                    PLATFORM,
                );
            }
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_updater_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_updater.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<UpdaterWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(
        executed, 7,
        "expected all 7 updater BDD scenarios to execute"
    );
}
