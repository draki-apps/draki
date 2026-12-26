//! Runtime-agnostic, cryptographically verified application updater plugin for Draki.

mod manifest;

use std::sync::{Arc, Mutex};

use draki_runtime::{
    AppHandle, BootContext, DESKTOP_TARGETS, DrakiPlugin, PluginError, SystemEvent, TargetPlatform,
};
use semver::Version;
use thiserror::Error;
use url::Url;

pub use manifest::{
    AvailableUpdate, PlatformRelease, UpdateCheckResult, UpdateManifest, UpdateProgress,
    compute_sha256_hex, verify_sha256_hex,
};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "updater";

/// Typed errors produced during update discovery, verification, download, and installation.
#[derive(Debug, Error)]
pub enum UpdaterError {
    #[error("invalid semver version `{version}`: {message}")]
    InvalidVersion { version: String, message: String },

    #[error("invalid update manifest: {0}")]
    InvalidManifest(String),

    #[error("invalid update endpoint: {0}")]
    InvalidEndpoint(String),

    #[error("manifest does not contain a release for target platform `{platform}`")]
    PlatformNotFound { platform: String },

    #[error("downloaded artifact size mismatch: expected {expected} bytes, got {actual} bytes")]
    SizeMismatch { expected: u64, actual: u64 },

    #[error("artifact SHA-256 mismatch: expected {expected}, actual {actual}")]
    IntegrityMismatch { expected: String, actual: String },

    #[error("refusing downgrade from {current} to {target}")]
    DowngradeRejected { current: Version, target: Version },

    #[error("update transport error: {0}")]
    Transport(String),

    #[error("update installation failed: {0}")]
    InstallFailed(String),
}

/// Observer notified of every stage in the update lifecycle.
pub trait UpdateListener: Send + Sync {
    fn on_checking(&self, endpoint: &Url);
    fn on_available(&self, update: &AvailableUpdate);
    fn on_progress(&self, progress: UpdateProgress);
    fn on_verified(&self, update: &AvailableUpdate, sha256: &str);
    fn on_installed(&self, update: &AvailableUpdate);
    fn on_error(&self, error: &UpdaterError);
}

/// Null Object implementation of [`UpdateListener`] discarding all notifications.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyUpdateListener;

impl UpdateListener for DummyUpdateListener {
    fn on_checking(&self, _endpoint: &Url) {}
    fn on_available(&self, _update: &AvailableUpdate) {}
    fn on_progress(&self, _progress: UpdateProgress) {}
    fn on_verified(&self, _update: &AvailableUpdate, _sha256: &str) {}
    fn on_installed(&self, _update: &AvailableUpdate) {}
    fn on_error(&self, _error: &UpdaterError) {}
}

/// Pluggable network transport fetching manifests and release artifacts.
pub trait UpdateTransport: Send + Sync {
    fn fetch_manifest(&self, endpoint: &Url) -> Result<String, UpdaterError>;
    fn download_artifact(
        &self,
        url: &Url,
        on_progress: &dyn Fn(UpdateProgress),
    ) -> Result<Vec<u8>, UpdaterError>;
}

/// Pluggable installer invoked only after artifact size and SHA-256 verification succeed.
pub trait UpdateInstaller: Send + Sync {
    fn install_package(
        &self,
        update: &AvailableUpdate,
        artifact_bytes: &[u8],
    ) -> Result<(), UpdaterError>;
}

/// Validated updater configuration.
#[derive(Debug, Clone)]
pub struct UpdaterConfig {
    current_version: Version,
    endpoint: Url,
    platform_key: String,
    allow_downgrade: bool,
}

impl UpdaterConfig {
    /// Parses `current_version` as semver and validates `endpoint` as an HTTP(S) URL.
    pub fn new(current_version: &str, endpoint: &str) -> Result<Self, UpdaterError> {
        let parsed_version =
            Version::parse(current_version).map_err(|err| UpdaterError::InvalidVersion {
                version: current_version.to_string(),
                message: err.to_string(),
            })?;
        let parsed_url = manifest::parse_http_url(endpoint)?;
        Ok(Self {
            current_version: parsed_version,
            endpoint: parsed_url,
            platform_key: TargetPlatform::current().default_triple().to_string(),
            allow_downgrade: false,
        })
    }

    /// Sets the manifest key under `platforms` used to locate the target release.
    pub fn with_platform_key(mut self, platform_key: impl Into<String>) -> Self {
        self.platform_key = platform_key.into();
        self
    }

    /// Controls whether versions older than `current_version` are permitted (default `false`).
    pub fn with_allow_downgrade(mut self, allow: bool) -> Self {
        self.allow_downgrade = allow;
        self
    }

    pub fn current_version(&self) -> &Version {
        &self.current_version
    }

    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    pub fn platform_key(&self) -> &str {
        &self.platform_key
    }

    pub fn allow_downgrade(&self) -> bool {
        self.allow_downgrade
    }
}

/// Core verified update engine orchestrating version checks, SHA-256 verification, and install.
pub struct UpdaterEngine {
    config: UpdaterConfig,
    transport: Arc<dyn UpdateTransport>,
    installer: Arc<dyn UpdateInstaller>,
    listener: Arc<dyn UpdateListener>,
    app_handle: Mutex<Option<AppHandle>>,
}

impl UpdaterEngine {
    pub fn new(
        config: UpdaterConfig,
        transport: Arc<dyn UpdateTransport>,
        installer: Arc<dyn UpdateInstaller>,
        listener: Arc<dyn UpdateListener>,
    ) -> Self {
        Self {
            config,
            transport,
            installer,
            listener,
            app_handle: Mutex::new(None),
        }
    }

    pub fn config(&self) -> &UpdaterConfig {
        &self.config
    }

    pub(crate) fn attach_handle(&self, handle: AppHandle) {
        let mut guard = self
            .app_handle
            .lock()
            .expect("updater app_handle mutex poisoned");
        *guard = Some(handle);
    }

    pub(crate) fn detach_handle(&self) {
        let mut guard = self
            .app_handle
            .lock()
            .expect("updater app_handle mutex poisoned");
        *guard = None;
    }

    /// Checks the remote manifest against the current semver version and target platform.
    pub fn check_for_update(&self) -> Result<UpdateCheckResult, UpdaterError> {
        self.listener.on_checking(&self.config.endpoint);
        self.emit(
            "checking",
            serde_json::json!({ "endpoint": self.config.endpoint.as_str() }),
        );

        let raw_manifest = match self.transport.fetch_manifest(&self.config.endpoint) {
            Ok(raw) => raw,
            Err(err) => return Err(self.report_error(err)),
        };

        let parsed = match UpdateManifest::from_json(&raw_manifest) {
            Ok(manifest) => manifest,
            Err(err) => return Err(self.report_error(err)),
        };

        if parsed.version == self.config.current_version {
            self.emit(
                "up_to_date",
                serde_json::json!({ "version": self.config.current_version.to_string() }),
            );
            return Ok(UpdateCheckResult::UpToDate {
                current: self.config.current_version.clone(),
            });
        }

        if parsed.version < self.config.current_version && !self.config.allow_downgrade {
            return Err(self.report_error(UpdaterError::DowngradeRejected {
                current: self.config.current_version.clone(),
                target: parsed.version,
            }));
        }

        let Some(release) = parsed.platforms.get(&self.config.platform_key).cloned() else {
            return Err(self.report_error(UpdaterError::PlatformNotFound {
                platform: self.config.platform_key.clone(),
            }));
        };

        if let Err(err) = manifest::parse_http_url(&release.url) {
            return Err(self.report_error(err));
        }

        if let Err(err) = manifest::validate_sha256_hex_format(&release.sha256) {
            return Err(self.report_error(err));
        }

        let available = AvailableUpdate {
            current_version: self.config.current_version.clone(),
            target_version: parsed.version,
            notes: parsed.notes,
            pub_date: parsed.pub_date,
            platform_key: self.config.platform_key.clone(),
            release,
        };
        self.listener.on_available(&available);
        self.emit(
            "available",
            serde_json::json!({
                "current_version": available.current_version.to_string(),
                "target_version": available.target_version.to_string(),
                "platform": available.platform_key,
            }),
        );
        Ok(UpdateCheckResult::Available(Box::new(available)))
    }

    /// Downloads, verifies byte size and `aws-lc-rs` SHA-256 digest, and installs `update`.
    pub fn download_and_install(&self, update: &AvailableUpdate) -> Result<(), UpdaterError> {
        let download_url = match manifest::parse_http_url(&update.release.url) {
            Ok(url) => url,
            Err(err) => return Err(self.report_error(err)),
        };

        let bytes = match self.transport.download_artifact(&download_url, &|progress| {
            self.listener.on_progress(progress);
            self.emit(
                "progress",
                serde_json::json!({
                    "downloaded_bytes": progress.downloaded_bytes,
                    "total_bytes": progress.total_bytes,
                }),
            );
        }) {
            Ok(bytes) => bytes,
            Err(err) => return Err(self.report_error(err)),
        };

        let actual_size = bytes.len() as u64;
        if actual_size != update.release.size {
            return Err(self.report_error(UpdaterError::SizeMismatch {
                expected: update.release.size,
                actual: actual_size,
            }));
        }

        let verified_sha = match verify_sha256_hex(&bytes, &update.release.sha256) {
            Ok(hex) => hex,
            Err(err) => return Err(self.report_error(err)),
        };
        self.listener.on_verified(update, &verified_sha);
        self.emit(
            "verified",
            serde_json::json!({
                "version": update.target_version.to_string(),
                "sha256": verified_sha,
            }),
        );

        if let Err(err) = self.installer.install_package(update, &bytes) {
            return Err(self.report_error(err));
        }

        self.listener.on_installed(update);
        self.emit(
            "installed",
            serde_json::json!({ "version": update.target_version.to_string() }),
        );
        Ok(())
    }

    /// Checks for an update and immediately downloads, verifies, and installs it if available.
    pub fn check_and_install(&self) -> Result<UpdateCheckResult, UpdaterError> {
        let result = self.check_for_update()?;
        if let UpdateCheckResult::Available(ref update) = result {
            self.download_and_install(update)?;
        }
        Ok(result)
    }

    fn report_error(&self, err: UpdaterError) -> UpdaterError {
        self.listener.on_error(&err);
        self.emit("error", serde_json::json!({ "error": err.to_string() }));
        err
    }

    fn emit(&self, kind: &str, payload: serde_json::Value) {
        let handle = {
            let guard = self
                .app_handle
                .lock()
                .expect("updater app_handle mutex poisoned");
            guard.clone()
        };
        if let Some(handle) = handle {
            let _ = handle.emit_plugin_event(PLUGIN_NAME, kind, payload.to_string());
        }
    }
}

/// Draki plugin integrating [`UpdaterEngine`] with [`draki_runtime::AppLifecycle`].
pub struct UpdaterPlugin {
    engine: Arc<UpdaterEngine>,
}

impl UpdaterPlugin {
    pub fn new(engine: Arc<UpdaterEngine>) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> Arc<UpdaterEngine> {
        Arc::clone(&self.engine)
    }
}

impl DrakiPlugin for UpdaterPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.engine.attach_handle(ctx.handle().clone());
        Ok(())
    }

    fn on_event(&mut self, _ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin == PLUGIN_NAME && plugin_event.kind == "check" {
            let _ = self.engine.check_for_update();
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.engine.detach_handle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::{AppCommand, AppLifecycle, EngineKind, PluginEvent};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockTransport {
        manifest_result: Result<String, String>,
        artifact_result: Result<Vec<u8>, String>,
        progress_chunks: Vec<UpdateProgress>,
        download_calls: AtomicUsize,
    }

    impl MockTransport {
        fn ok(
            manifest_json: String,
            artifact_bytes: Vec<u8>,
            progress_chunks: Vec<UpdateProgress>,
        ) -> Self {
            Self {
                manifest_result: Ok(manifest_json),
                artifact_result: Ok(artifact_bytes),
                progress_chunks,
                download_calls: AtomicUsize::new(0),
            }
        }

        fn download_count(&self) -> usize {
            self.download_calls.load(Ordering::SeqCst)
        }
    }

    impl UpdateTransport for MockTransport {
        fn fetch_manifest(&self, _endpoint: &Url) -> Result<String, UpdaterError> {
            self.manifest_result
                .clone()
                .map_err(UpdaterError::Transport)
        }

        fn download_artifact(
            &self,
            _url: &Url,
            on_progress: &dyn Fn(UpdateProgress),
        ) -> Result<Vec<u8>, UpdaterError> {
            self.download_calls.fetch_add(1, Ordering::SeqCst);
            for chunk in &self.progress_chunks {
                on_progress(*chunk);
            }
            self.artifact_result
                .clone()
                .map_err(UpdaterError::Transport)
        }
    }

    struct RecordingInstaller {
        calls: AtomicUsize,
        fail_message: Option<String>,
        installed_payloads: Mutex<Vec<(Version, Vec<u8>)>>,
    }

    impl RecordingInstaller {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                fail_message: None,
                installed_payloads: Mutex::new(Vec::new()),
            }
        }

        fn failing(message: &str) -> Self {
            Self {
                calls: AtomicUsize::new(0),
                fail_message: Some(message.to_string()),
                installed_payloads: Mutex::new(Vec::new()),
            }
        }

        fn call_count(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn payloads(&self) -> Vec<(Version, Vec<u8>)> {
            self.installed_payloads
                .lock()
                .expect("installed payloads mutex poisoned")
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
            if let Some(msg) = &self.fail_message {
                return Err(UpdaterError::InstallFailed(msg.clone()));
            }
            {
                let mut guard = self
                    .installed_payloads
                    .lock()
                    .expect("installed payloads mutex poisoned");
                guard.push((update.target_version.clone(), artifact_bytes.to_vec()));
            }
            Ok(())
        }
    }

    struct RecordingUpdateListener {
        stages: Mutex<Vec<String>>,
    }

    impl RecordingUpdateListener {
        fn new() -> Self {
            Self {
                stages: Mutex::new(Vec::new()),
            }
        }

        fn stages(&self) -> Vec<String> {
            self.stages
                .lock()
                .expect("stages mutex poisoned")
                .clone()
        }
    }

    impl UpdateListener for RecordingUpdateListener {
        fn on_checking(&self, _endpoint: &Url) {
            self.stages
                .lock()
                .expect("stages mutex poisoned")
                .push("checking".to_string());
        }

        fn on_available(&self, update: &AvailableUpdate) {
            self.stages
                .lock()
                .expect("stages mutex poisoned")
                .push(format!("available:{}", update.target_version));
        }

        fn on_progress(&self, progress: UpdateProgress) {
            self.stages
                .lock()
                .expect("stages mutex poisoned")
                .push(format!(
                    "progress:{}/{}",
                    progress.downloaded_bytes, progress.total_bytes
                ));
        }

        fn on_verified(&self, _update: &AvailableUpdate, sha256: &str) {
            self.stages
                .lock()
                .expect("stages mutex poisoned")
                .push(format!("verified:{sha256}"));
        }

        fn on_installed(&self, update: &AvailableUpdate) {
            self.stages
                .lock()
                .expect("stages mutex poisoned")
                .push(format!("installed:{}", update.target_version));
        }

        fn on_error(&self, error: &UpdaterError) {
            self.stages
                .lock()
                .expect("stages mutex poisoned")
                .push(format!("error:{error}"));
        }
    }

    // Independent NIST FIPS 180-4 SHA-256 Known-Answer Test vectors.
    const NIST_SHA256_EMPTY: &str =
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const NIST_SHA256_ABC: &str =
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn build_manifest_json_with_sha(
        version: &str,
        platform_key: &str,
        url: &str,
        sha256: &str,
        size: u64,
    ) -> String {
        let mut platforms = BTreeMap::new();
        platforms.insert(
            platform_key.to_string(),
            PlatformRelease {
                url: url.to_string(),
                sha256: sha256.to_string(),
                size,
                blockmap_url: Some("https://releases.draki.dev/app-v2.blockmap".to_string()),
                signature: None,
            },
        );
        let manifest = UpdateManifest {
            version: Version::parse(version).unwrap(),
            notes: "Performance improvements".to_string(),
            pub_date: Some("2026-12-26T00:00:00Z".to_string()),
            platforms,
        };
        serde_json::to_string(&manifest).unwrap()
    }

    fn drain_plugin_events(
        cmds: impl Iterator<Item = AppCommand>,
    ) -> Vec<(String, serde_json::Value)> {
        let mut out = Vec::new();
        for cmd in cmds {
            match cmd {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    let parsed: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                    out.push((pe.kind, parsed));
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }
        out
    }

    #[test]
    fn sha256_matches_nist_known_answer_vectors_and_rejects_invalid_hex() {
        assert_eq!(compute_sha256_hex(b""), NIST_SHA256_EMPTY);
        assert_eq!(compute_sha256_hex(b"abc"), NIST_SHA256_ABC);

        assert_eq!(
            verify_sha256_hex(b"abc", &format!("  {}  ", NIST_SHA256_ABC.to_ascii_uppercase()))
                .expect("uppercase padded valid SHA-256 must verify and normalize"),
            NIST_SHA256_ABC
        );

        assert!(matches!(
            verify_sha256_hex(b"abd", NIST_SHA256_ABC),
            Err(UpdaterError::IntegrityMismatch { ref expected, ref actual })
                if expected == NIST_SHA256_ABC && actual != NIST_SHA256_ABC
        ));

        for bad_hex in [
            "",
            &NIST_SHA256_ABC[..63],
            &format!("{NIST_SHA256_ABC}0"),
            &format!("{}zz", &NIST_SHA256_ABC[..62]),
        ] {
            assert!(
                matches!(
                    verify_sha256_hex(b"abc", bad_hex),
                    Err(UpdaterError::InvalidManifest(_))
                ),
                "expected InvalidManifest for `{bad_hex}`"
            );
        }
    }

    #[test]
    fn verifies_sha256_installs_upgrade_and_emits_ordered_listener_and_bus_events() {
        let payload = b"abc".to_vec();
        let manifest_json = build_manifest_json_with_sha(
            "2.0.0",
            "aarch64-apple-darwin",
            "https://releases.draki.dev/app-v2.tar.gz",
            NIST_SHA256_ABC,
            payload.len() as u64,
        );

        let transport = Arc::new(MockTransport::ok(
            manifest_json,
            payload.clone(),
            vec![
                UpdateProgress {
                    downloaded_bytes: 1,
                    total_bytes: 3,
                },
                UpdateProgress {
                    downloaded_bytes: 3,
                    total_bytes: 3,
                },
            ],
        ));
        let installer = Arc::new(RecordingInstaller::new());
        let listener = Arc::new(RecordingUpdateListener::new());

        let config = UpdaterConfig::new("1.5.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key("aarch64-apple-darwin");
        let engine = Arc::new(UpdaterEngine::new(
            config,
            transport,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::clone(&listener) as Arc<dyn UpdateListener>,
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "DrakiApp",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            32,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(UpdaterPlugin::new(Arc::clone(&engine)))
            .unwrap();
        host.boot().unwrap();

        let result = engine
            .check_and_install()
            .expect("valid verified upgrade must succeed");
        assert!(matches!(
            result,
            UpdateCheckResult::Available(ref u) if u.target_version == Version::new(2, 0, 0)
        ));
        assert_eq!(installer.call_count(), 1);
        assert_eq!(installer.payloads(), vec![(Version::new(2, 0, 0), payload)]);
        assert_eq!(
            listener.stages(),
            vec![
                "checking".to_string(),
                "available:2.0.0".to_string(),
                "progress:1/3".to_string(),
                "progress:3/3".to_string(),
                format!("verified:{NIST_SHA256_ABC}"),
                "installed:2.0.0".to_string(),
            ]
        );

        let emitted = drain_plugin_events(cmd_rx.try_iter());
        assert_eq!(
            emitted,
            vec![
                (
                    "checking".to_string(),
                    serde_json::json!({ "endpoint": "https://releases.draki.dev/latest.json" })
                ),
                (
                    "available".to_string(),
                    serde_json::json!({
                        "current_version": "1.5.0",
                        "target_version": "2.0.0",
                        "platform": "aarch64-apple-darwin",
                    })
                ),
                (
                    "progress".to_string(),
                    serde_json::json!({ "downloaded_bytes": 1, "total_bytes": 3 })
                ),
                (
                    "progress".to_string(),
                    serde_json::json!({ "downloaded_bytes": 3, "total_bytes": 3 })
                ),
                (
                    "verified".to_string(),
                    serde_json::json!({
                        "version": "2.0.0",
                        "sha256": NIST_SHA256_ABC,
                    })
                ),
                (
                    "installed".to_string(),
                    serde_json::json!({ "version": "2.0.0" })
                ),
            ]
        );
    }

    #[test]
    fn tampered_artifact_and_size_mismatch_never_invoke_installer() {
        let tampered = b"xbc".to_vec();
        let actual_tampered_sha = compute_sha256_hex(&tampered);
        let manifest_json = build_manifest_json_with_sha(
            "2.1.0",
            "x86_64-unknown-linux-gnu",
            "https://releases.draki.dev/app-v2.tar.gz",
            NIST_SHA256_ABC,
            3,
        );

        let installer = Arc::new(RecordingInstaller::new());
        let listener = Arc::new(RecordingUpdateListener::new());
        let config = UpdaterConfig::new("2.0.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key("x86_64-unknown-linux-gnu");
        let engine = UpdaterEngine::new(
            config,
            Arc::new(MockTransport::ok(manifest_json.clone(), tampered, Vec::new())),
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::clone(&listener) as Arc<dyn UpdateListener>,
        );

        let err = engine
            .check_and_install()
            .expect_err("tampered payload must fail integrity check");
        assert!(matches!(
            err,
            UpdaterError::IntegrityMismatch { ref expected, ref actual }
                if expected == NIST_SHA256_ABC && actual == &actual_tampered_sha
        ));
        assert_eq!(installer.call_count(), 0);
        let stages = listener.stages();
        assert_eq!(stages.len(), 3);
        assert_eq!(stages[0], "checking");
        assert_eq!(stages[1], "available:2.1.0");
        assert!(stages[2].contains("SHA-256 mismatch"));

        // Size mismatch (both shorter and longer) fails before SHA-256 and never invokes installer.
        for wrong_bytes in [b"ab".to_vec(), b"abcd".to_vec()] {
            let expected_len = wrong_bytes.len() as u64;
            let size_installer = Arc::new(RecordingInstaller::new());
            let size_engine = UpdaterEngine::new(
                UpdaterConfig::new("2.0.0", "https://releases.draki.dev/latest.json")
                    .unwrap()
                    .with_platform_key("x86_64-unknown-linux-gnu"),
                Arc::new(MockTransport::ok(
                    manifest_json.clone(),
                    wrong_bytes,
                    Vec::new(),
                )),
                Arc::clone(&size_installer) as Arc<dyn UpdateInstaller>,
                Arc::new(DummyUpdateListener),
            );
            let size_err = size_engine
                .check_and_install()
                .expect_err("wrong payload size must fail");
            assert!(matches!(
                size_err,
                UpdaterError::SizeMismatch {
                    expected: 3,
                    actual,
                } if actual == expected_len
            ));
            assert_eq!(size_installer.call_count(), 0);
        }
    }

    #[test]
    fn handles_semver_policy_transport_install_manifest_and_config_errors() {
        let valid_manifest_1_2_3 = build_manifest_json_with_sha(
            "1.2.3",
            "aarch64-apple-darwin",
            "https://releases.draki.dev/app.tar.gz",
            NIST_SHA256_ABC,
            3,
        );

        // 1. Up-to-date via check_and_install must neither download nor install.
        let up_to_date_transport = Arc::new(MockTransport::ok(
            valid_manifest_1_2_3,
            b"abc".to_vec(),
            Vec::new(),
        ));
        let up_to_date_installer = Arc::new(RecordingInstaller::new());
        let same_engine = UpdaterEngine::new(
            UpdaterConfig::new("1.2.3", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::clone(&up_to_date_transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&up_to_date_installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert_eq!(
            same_engine.check_and_install().unwrap(),
            UpdateCheckResult::UpToDate {
                current: Version::new(1, 2, 3)
            }
        );
        assert_eq!(up_to_date_transport.download_count(), 0);
        assert_eq!(up_to_date_installer.call_count(), 0);

        // 2. Downgrade rejected by default (including prerelease < release), allowed when opted in.
        let prerelease_manifest = build_manifest_json_with_sha(
            "2.0.0-rc.1",
            "aarch64-apple-darwin",
            "https://releases.draki.dev/app.tar.gz",
            NIST_SHA256_ABC,
            3,
        );
        let downgrade_engine = UpdaterEngine::new(
            UpdaterConfig::new("2.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::new(MockTransport::ok(
                prerelease_manifest.clone(),
                b"abc".to_vec(),
                Vec::new(),
            )),
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            downgrade_engine.check_for_update(),
            Err(UpdaterError::DowngradeRejected { current, target })
                if current == Version::new(2, 0, 0)
                    && target == Version::parse("2.0.0-rc.1").unwrap()
        ));

        let allowed_downgrade = UpdaterEngine::new(
            UpdaterConfig::new("2.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin")
                .with_allow_downgrade(true),
            Arc::new(MockTransport::ok(
                prerelease_manifest,
                b"abc".to_vec(),
                Vec::new(),
            )),
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            allowed_downgrade.check_for_update(),
            Ok(UpdateCheckResult::Available(u))
                if u.target_version == Version::parse("2.0.0-rc.1").unwrap()
        ));

        // 3. Missing platform in manifest.
        let missing_platform_engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("x86_64-pc-windows-msvc"),
            Arc::new(MockTransport::ok(
                build_manifest_json_with_sha(
                    "2.0.0",
                    "aarch64-apple-darwin",
                    "https://releases.draki.dev/app.tar.gz",
                    NIST_SHA256_ABC,
                    3,
                ),
                b"abc".to_vec(),
                Vec::new(),
            )),
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            missing_platform_engine.check_for_update(),
            Err(UpdaterError::PlatformNotFound { ref platform })
                if platform == "x86_64-pc-windows-msvc"
        ));

        // 4. Malformed JSON, empty platforms, invalid release URL, and malformed SHA-256 fail before download.
        let bad_sha_transport = Arc::new(MockTransport::ok(
            build_manifest_json_with_sha(
                "2.0.0",
                "aarch64-apple-darwin",
                "https://releases.draki.dev/app.tar.gz",
                "not-a-valid-sha",
                3,
            ),
            b"abc".to_vec(),
            Vec::new(),
        ));
        let bad_sha_engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::clone(&bad_sha_transport) as Arc<dyn UpdateTransport>,
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            bad_sha_engine.check_and_install(),
            Err(UpdaterError::InvalidManifest(_))
        ));
        assert_eq!(
            bad_sha_transport.download_count(),
            0,
            "malformed manifest SHA-256 must fail before downloading artifact"
        );

        assert!(matches!(
            UpdateManifest::from_json("{not json"),
            Err(UpdaterError::InvalidManifest(_))
        ));
        assert!(matches!(
            UpdateManifest::from_json(r#"{"version":"2.0.0","platforms":{}}"#),
            Err(UpdaterError::InvalidManifest(ref msg)) if msg.contains("no platform releases")
        ));

        let bad_url_engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::new(MockTransport::ok(
                build_manifest_json_with_sha(
                    "2.0.0",
                    "aarch64-apple-darwin",
                    "ftp://releases.draki.dev/app.tar.gz",
                    NIST_SHA256_ABC,
                    3,
                ),
                b"abc".to_vec(),
                Vec::new(),
            )),
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            bad_url_engine.check_for_update(),
            Err(UpdaterError::InvalidEndpoint(_))
        ));

        // 5. Transport failure on manifest fetch & artifact download, and installer failure.
        let fetch_fail = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json").unwrap(),
            Arc::new(MockTransport {
                manifest_result: Err("dns timeout".to_string()),
                artifact_result: Ok(Vec::new()),
                progress_chunks: Vec::new(),
                download_calls: AtomicUsize::new(0),
            }),
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            fetch_fail.check_for_update(),
            Err(UpdaterError::Transport(ref msg)) if msg == "dns timeout"
        ));

        let download_fail_installer = Arc::new(RecordingInstaller::new());
        let download_fail = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::new(MockTransport {
                manifest_result: Ok(build_manifest_json_with_sha(
                    "2.0.0",
                    "aarch64-apple-darwin",
                    "https://releases.draki.dev/app.tar.gz",
                    NIST_SHA256_ABC,
                    3,
                )),
                artifact_result: Err("connection reset".to_string()),
                progress_chunks: Vec::new(),
                download_calls: AtomicUsize::new(0),
            }),
            Arc::clone(&download_fail_installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            download_fail.check_and_install(),
            Err(UpdaterError::Transport(ref msg)) if msg == "connection reset"
        ));
        assert_eq!(download_fail_installer.call_count(), 0);

        let install_fail_listener = Arc::new(RecordingUpdateListener::new());
        let install_fail = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::new(MockTransport::ok(
                build_manifest_json_with_sha(
                    "2.0.0",
                    "aarch64-apple-darwin",
                    "https://releases.draki.dev/app.tar.gz",
                    NIST_SHA256_ABC,
                    3,
                ),
                b"abc".to_vec(),
                Vec::new(),
            )),
            Arc::new(RecordingInstaller::failing("permission denied")),
            Arc::clone(&install_fail_listener) as Arc<dyn UpdateListener>,
        );
        assert!(matches!(
            install_fail.check_and_install(),
            Err(UpdaterError::InstallFailed(ref msg)) if msg == "permission denied"
        ));
        let fail_stages = install_fail_listener.stages();
        assert!(fail_stages.iter().any(|s| s.starts_with("verified:")));
        assert!(!fail_stages.iter().any(|s| s.starts_with("installed:")));
        assert!(fail_stages.last().unwrap().contains("permission denied"));

        // 6. Invalid config inputs.
        assert!(matches!(
            UpdaterConfig::new("not-semver", "https://releases.draki.dev/latest.json"),
            Err(UpdaterError::InvalidVersion { .. })
        ));
        assert!(matches!(
            UpdaterConfig::new("1.0.0", "ftp://releases.draki.dev/latest.json"),
            Err(UpdaterError::InvalidEndpoint(_))
        ));
        assert!(matches!(
            UpdaterConfig::new("1.0.0", "https://"),
            Err(UpdaterError::InvalidEndpoint(_))
        ));
        assert!(matches!(
            UpdaterConfig::new("1.0.0", "relative/latest.json"),
            Err(UpdaterError::InvalidEndpoint(_))
        ));
    }

    #[test]
    fn plugin_lifecycle_handles_check_events_ignores_others_detaches_on_shutdown_and_rejects_wasm() {
        let engine = Arc::new(UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::new(MockTransport::ok(
                build_manifest_json_with_sha(
                    "1.1.0",
                    "aarch64-apple-darwin",
                    "https://releases.draki.dev/app.tar.gz",
                    NIST_SHA256_ABC,
                    3,
                ),
                b"abc".to_vec(),
                Vec::new(),
            )),
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        ));

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebUpdater",
            "dev.draki.webupdater",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        assert!(matches!(
            wasm_host.register_plugin(UpdaterPlugin::new(Arc::clone(&engine))),
            Err(PluginError::UnsupportedPlatform {
                plugin: PLUGIN_NAME,
                target: TargetPlatform::Wasm,
            })
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "UpdaterBus",
            "dev.draki.updater",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(UpdaterPlugin::new(Arc::clone(&engine)))
            .unwrap();
        host.boot().unwrap();

        // Unrelated plugin and non-"check" updater events must be ignored.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other",
            "check",
            "{}",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "available",
            "{}",
        )));
        assert!(cmd_rx.try_recv().is_err());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "check",
            "{}",
        )));
        let events = drain_plugin_events(cmd_rx.try_iter());
        assert_eq!(
            events,
            vec![
                (
                    "checking".to_string(),
                    serde_json::json!({ "endpoint": "https://releases.draki.dev/latest.json" })
                ),
                (
                    "available".to_string(),
                    serde_json::json!({
                        "current_version": "1.0.0",
                        "target_version": "1.1.0",
                        "platform": "aarch64-apple-darwin",
                    })
                ),
            ]
        );

        // After shutdown, engine detaches AppHandle so subsequent checks emit nothing to cmd_rx.
        host.shutdown();
        engine.check_for_update().unwrap();
        assert!(cmd_rx.try_recv().is_err());
    }
}
