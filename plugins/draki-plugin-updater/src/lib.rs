//! Runtime-agnostic, cryptographically verified application updater plugin for Draki.

mod differential;
mod manifest;
mod mock;
#[cfg(all(feature = "native-installer", not(target_arch = "wasm32")))]
mod native_installer;

use std::fs::File;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{
    AppHandle, BootContext, DESKTOP_ENGINES, DESKTOP_TARGETS, DrakiPlugin, EngineKind, PluginError,
    SystemEvent, TargetPlatform,
};
use semver::Version;
use thiserror::Error;
use url::Url;

pub use differential::{InstallSummary, plan_download_ranges};
#[cfg(not(target_arch = "wasm32"))]
pub use differential::{
    load_baseline_package, reconstruct_artifact, reconstruct_artifact_limited,
    store_baseline_package,
};
pub use manifest::{
    AvailableUpdate, PlatformRelease, UpdateCheckResult, UpdateManifest, UpdatePlatformEntry,
    UpdateProgress, canonical_manifest_payload, canonical_manifest_signing_payload,
};
#[cfg(not(target_arch = "wasm32"))]
pub use manifest::{
    compute_sha256_hex, verify_ed25519_signature, verify_manifest_signature, verify_sha256_hex,
};
pub use mock::{
    MockIoUpdateInstaller, MockIoUpdateTransport, MockUpdateTransport, RecordingUpdateInstaller,
};
#[cfg(all(feature = "native-installer", not(target_arch = "wasm32")))]
pub use native_installer::NativeUpdateInstaller;
pub use updater_plus::{
    BlockMap, BlockMapArtifact, BlockMapFile, ByteRange, ChunkerConfig, DownloadPlan, FastCdc,
    PlanOperation, PlanOptions,
};
#[cfg(feature = "engine")]
pub use updater_plus::{ByteRangeParser, ByteRangePart};
#[cfg(all(feature = "native-installer", not(target_arch = "wasm32")))]
pub use updater_plus::{
    DesktopInstaller, InstallContext, MacosCodeSignVerifier, MacosSigningRequirement,
    PlatformInstaller, WindowsConfig, WindowsInstallMode, WindowsInstallerFlavor,
};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "updater";

/// Default maximum byte gap coalesced between adjacent differential download ranges (64 KiB).
pub const DEFAULT_MAX_RANGE_GAP: u64 = 64 * 1024;

/// Default delta-to-total ratio at or above which differential updates fall back to full download.
pub const DEFAULT_FULL_DOWNLOAD_THRESHOLD: f64 = 0.85;

/// Default maximum accepted artifact or blockmap `total_size` (512 MiB).
pub const DEFAULT_MAX_ARTIFACT_BYTES: u64 = 512 * 1024 * 1024;

/// Hard upper bound on `.blockmap` wire payloads (64 MiB, aligned with `updater-plus` 0.8.1's
/// `MAX_BLOCKMAP_JSON_BYTES` streaming decompression guard).
pub const MAX_BLOCKMAP_BYTES: u64 = 64 * 1024 * 1024;

/// Typed errors produced during update discovery, verification, download, and installation.
#[derive(Debug, Error)]
pub enum UpdaterError {
    #[error("invalid semver version `{version}`: {message}")]
    InvalidVersion { version: String, message: String },

    #[error("invalid update manifest: {0}")]
    InvalidManifest(String),

    #[error("invalid update endpoint: {0}")]
    InvalidEndpoint(String),

    #[error("invalid updater configuration: {0}")]
    InvalidConfig(String),

    #[error("manifest does not contain a release for target platform `{platform}`")]
    PlatformNotFound { platform: String },

    #[error("downloaded artifact size mismatch: expected {expected} bytes, got {actual} bytes")]
    SizeMismatch { expected: u64, actual: u64 },

    #[error("artifact SHA-256 mismatch: expected {expected}, actual {actual}")]
    IntegrityMismatch { expected: String, actual: String },

    #[error("artifact signature verification failed: {0}")]
    InvalidSignature(String),

    #[error("refusing downgrade from {current} to {target}")]
    DowngradeRejected { current: Version, target: Version },

    #[error("differential update unavailable: {0}")]
    DifferentialUnavailable(String),

    #[error("differential reconstruction failed: {0}")]
    DifferentialFailed(String),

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

/// Pluggable network transport fetching manifests, blockmaps, byte ranges, and release artifacts.
pub trait UpdateTransport: Send + Sync {
    fn fetch_manifest(&self, endpoint: &Url) -> Result<String, UpdaterError>;
    fn download_artifact(
        &self,
        url: &Url,
        on_progress: &dyn Fn(UpdateProgress),
    ) -> Result<Vec<u8>, UpdaterError>;

    fn download_blockmap(&self, _url: &Url) -> Result<Vec<u8>, UpdaterError> {
        Err(UpdaterError::DifferentialUnavailable(
            "blockmap download not supported by transport".into(),
        ))
    }

    fn download_ranges(
        &self,
        _url: &Url,
        _ranges: &[ByteRange],
    ) -> Result<Vec<Vec<u8>>, UpdaterError> {
        Err(UpdaterError::DifferentialUnavailable(
            "byte-range download not supported by transport".into(),
        ))
    }
}

/// Pluggable installer invoked only after artifact size and SHA-256 verification succeed.
pub trait UpdateInstaller: Send + Sync {
    fn install_package(
        &self,
        update: &AvailableUpdate,
        artifact_bytes: &[u8],
    ) -> Result<(), UpdaterError>;

    /// File-backed install hook invoked with a rewound, verified package [`File`].
    ///
    /// Defaults to reading `artifact_file` and delegating to [`Self::install_package`];
    /// native disk installers can override this to stream extraction without buffering.
    fn install_package_file(
        &self,
        update: &AvailableUpdate,
        artifact_file: &mut File,
    ) -> Result<(), UpdaterError> {
        artifact_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::InstallFailed(format!("failed rewinding verified artifact file: {err}"))
        })?;
        let mut bytes = Vec::new();
        artifact_file.read_to_end(&mut bytes).map_err(|err| {
            UpdaterError::InstallFailed(format!("failed reading verified artifact file: {err}"))
        })?;
        self.install_package(update, &bytes)
    }
}

/// Validated updater configuration.
#[derive(Debug, Clone)]
pub struct UpdaterConfig {
    current_version: Version,
    endpoint: Url,
    platform_key: String,
    allow_downgrade: bool,
    allow_insecure_http: bool,
    verifying_key: Option<[u8; 32]>,
    allow_legacy_unsigned_manifest: bool,
    max_range_gap: u64,
    full_download_threshold: f64,
    max_artifact_bytes: u64,
    baseline_cache_dir: Option<PathBuf>,
}

impl UpdaterConfig {
    /// Parses `current_version` as semver and validates `endpoint` URL syntax.
    ///
    /// Plaintext `http://` endpoints and release URLs are rejected by default during update
    /// operations unless [`Self::allow_insecure_http`] is explicitly set to `true`.
    pub fn new(current_version: &str, endpoint: &str) -> Result<Self, UpdaterError> {
        let parsed_version =
            Version::parse(current_version).map_err(|err| UpdaterError::InvalidVersion {
                version: current_version.to_string(),
                message: err.to_string(),
            })?;
        // Permit `http://` syntactically here so callers can chain `.allow_insecure_http(true)`;
        // scheme enforcement runs in `validate()`, `check_for_update()`, and download methods.
        let parsed_url = manifest::parse_url(endpoint, true)?;
        Ok(Self {
            current_version: parsed_version,
            endpoint: parsed_url,
            platform_key: TargetPlatform::current().default_triple().to_string(),
            allow_downgrade: false,
            allow_insecure_http: false,
            verifying_key: None,
            allow_legacy_unsigned_manifest: false,
            max_range_gap: DEFAULT_MAX_RANGE_GAP,
            full_download_threshold: DEFAULT_FULL_DOWNLOAD_THRESHOLD,
            max_artifact_bytes: DEFAULT_MAX_ARTIFACT_BYTES,
            baseline_cache_dir: None,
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

    /// Explicitly opts into permitting plaintext `http://` manifest endpoints and release URLs
    /// (default `false`, requiring `https://`).
    pub fn allow_insecure_http(mut self, allow: bool) -> Self {
        self.allow_insecure_http = allow;
        self
    }

    /// Configures a 32-byte Ed25519 verifying key used to verify downloaded artifacts before install.
    pub fn with_verifying_key(mut self, verifying_key: [u8; 32]) -> Self {
        self.verifying_key = Some(verifying_key);
        self
    }

    /// Opts into accepting manifests that omit `manifest_signature` (default `false`).
    ///
    /// When a signature is present it is still verified. Artifact signatures stay required
    /// whenever a verifying key is configured.
    pub fn allow_legacy_unsigned_manifest(mut self, allow: bool) -> Self {
        self.allow_legacy_unsigned_manifest = allow;
        self
    }

    /// Caps declared artifact and blockmap sizes. Values above this are rejected before allocation.
    pub fn with_max_artifact_bytes(mut self, max_artifact_bytes: u64) -> Self {
        self.max_artifact_bytes = max_artifact_bytes;
        self
    }

    /// Sets the maximum byte gap between adjacent differential download ranges to coalesce into a
    /// single range request (default `64 * 1024`).
    pub fn with_max_range_gap(mut self, max_range_gap: u64) -> Self {
        self.max_range_gap = max_range_gap;
        self
    }

    /// Sets the delta-to-total ratio at or above which differential updates fall back to a full
    /// artifact download (default `0.85`, validated in `(0.0, 1.0]`).
    pub fn with_full_download_threshold(mut self, threshold: f64) -> Self {
        self.full_download_threshold = threshold;
        self
    }

    /// Configures an on-disk directory where verified packages are cached via
    /// [`store_baseline_package`] and automatically loaded via [`load_baseline_package`]
    /// for subsequent FastCDC differential updates.
    pub fn with_baseline_cache_dir(mut self, cache_dir: impl Into<PathBuf>) -> Self {
        self.baseline_cache_dir = Some(cache_dir.into());
        self
    }

    /// Validates that the manifest endpoint satisfies HTTPS policy and differential settings are
    /// within allowed bounds.
    pub fn validate(&self) -> Result<(), UpdaterError> {
        manifest::validate_url(&self.endpoint, self.allow_insecure_http)?;
        self.validate_differential_threshold()
    }

    fn validate_differential_threshold(&self) -> Result<(), UpdaterError> {
        if !self.full_download_threshold.is_finite()
            || self.full_download_threshold <= 0.0
            || self.full_download_threshold > 1.0
        {
            return Err(UpdaterError::InvalidConfig(format!(
                "full_download_threshold must be finite and in (0.0, 1.0], got {}",
                self.full_download_threshold
            )));
        }
        Ok(())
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

    pub fn is_insecure_http_allowed(&self) -> bool {
        self.allow_insecure_http
    }

    pub fn verifying_key(&self) -> Option<&[u8; 32]> {
        self.verifying_key.as_ref()
    }

    pub fn max_range_gap(&self) -> u64 {
        self.max_range_gap
    }

    pub fn full_download_threshold(&self) -> f64 {
        self.full_download_threshold
    }

    pub fn baseline_cache_dir(&self) -> Option<&Path> {
        self.baseline_cache_dir.as_deref()
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PreparedInstall {
    download_url: Url,
    blockmap_url: Option<Url>,
    expected_sig: Option<[u8; 64]>,
}

#[cfg(not(target_arch = "wasm32"))]
struct VerifiedArtifact {
    file: File,
    verified_sha: String,
    summary: InstallSummary,
}

/// Core verified update engine orchestrating version checks, SHA-256 verification, and install.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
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
}

#[cfg(target_arch = "wasm32")]
impl UpdaterEngine {
    fn unsupported_wasm(&self) -> UpdaterError {
        self.report_error(UpdaterError::InvalidConfig(
            "draki-plugin-updater is only supported on desktop targets".to_string(),
        ))
    }

    pub fn check_for_update(&self) -> Result<UpdateCheckResult, UpdaterError> {
        self.config
            .validate()
            .map_err(|err| self.report_error(err))?;
        Err(self.unsupported_wasm())
    }

    pub fn download_and_install(&self, _update: &AvailableUpdate) -> Result<(), UpdaterError> {
        Err(self.unsupported_wasm())
    }

    pub fn download_and_install_differential(
        &self,
        _update: &AvailableUpdate,
        _local_baseline: Option<&[u8]>,
    ) -> Result<InstallSummary, UpdaterError> {
        Err(self.unsupported_wasm())
    }

    pub fn download_and_install_differential_file(
        &self,
        _update: &AvailableUpdate,
        _local_baseline: Option<&mut File>,
    ) -> Result<InstallSummary, UpdaterError> {
        Err(self.unsupported_wasm())
    }

    pub fn check_and_install(&self) -> Result<UpdateCheckResult, UpdaterError> {
        self.check_for_update()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl UpdaterEngine {
    /// Checks the remote manifest against the current semver version and target platform.
    pub fn check_for_update(&self) -> Result<UpdateCheckResult, UpdaterError> {
        if let Err(err) = self.config.validate() {
            return Err(self.report_error(err));
        }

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

        if let Err(err) = manifest::resolve_url(
            &self.config.endpoint,
            &release.url,
            self.config.allow_insecure_http,
        ) {
            return Err(self.report_error(err));
        }

        if let Some(bm_url) = release.blockmap_url.as_deref()
            && let Err(err) = manifest::resolve_url(
                &self.config.endpoint,
                bm_url,
                self.config.allow_insecure_http,
            )
        {
            return Err(self.report_error(err));
        }

        if let Err(err) = manifest::validate_sha256_hex_format(&release.sha256) {
            return Err(self.report_error(err));
        }

        if let Some(bm_sha) = release.blockmap_sha256.as_deref()
            && let Err(err) = manifest::validate_sha256_hex_format(bm_sha)
        {
            return Err(self.report_error(err));
        }

        if release.size > self.config.max_artifact_bytes {
            return Err(self.report_error(UpdaterError::InvalidManifest(format!(
                "release size {} exceeds max artifact bytes {}",
                release.size, self.config.max_artifact_bytes
            ))));
        }

        if let Err(err) = self.verify_manifest_binding(
            &parsed.version.to_string(),
            parsed.pub_date.as_deref(),
            &self.config.platform_key,
            &release,
        ) {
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

    /// Downloads, verifies byte size, `aws-lc-rs` SHA-256 digest, and optional Ed25519 signature,
    /// then installs `update` (using any cached baseline in [`UpdaterConfig::baseline_cache_dir`]).
    pub fn download_and_install(&self, update: &AvailableUpdate) -> Result<(), UpdaterError> {
        self.download_and_install_differential_file(update, None)?;
        Ok(())
    }

    /// Downloads, verifies byte size, `aws-lc-rs` SHA-256 digest, and optional Ed25519 signature,
    /// then installs `update`, using FastCDC blockmap differential patching when `local_baseline`
    /// (or a cached baseline in [`UpdaterConfig::baseline_cache_dir`]) and
    /// `update.release.blockmap_url` are both present.
    ///
    /// Any failure on the differential path (unsupported transport, bad or mismatched blockmap,
    /// delta exceeding `full_download_threshold`, range mismatch, or reconstructed artifact
    /// verification failure) transparently falls back to a verified full artifact download.
    pub fn download_and_install_differential(
        &self,
        update: &AvailableUpdate,
        local_baseline: Option<&[u8]>,
    ) -> Result<InstallSummary, UpdaterError> {
        let mut staged_baseline = match local_baseline {
            Some(bytes) => match tempfile::tempfile() {
                Ok(mut f) => {
                    if f.write_all(bytes).is_ok() && f.seek(SeekFrom::Start(0)).is_ok() {
                        Some(f)
                    } else {
                        None
                    }
                }
                Err(_) => None,
            },
            None => None,
        };
        self.download_and_install_differential_file(update, staged_baseline.as_mut())
    }

    /// Streaming file-backed counterpart to [`Self::download_and_install_differential`] that
    /// reconstructs directly from `local_baseline` (or [`UpdaterConfig::baseline_cache_dir`])
    /// into an unlinked temporary [`File`] without `2×` artifact RAM spikes.
    pub fn download_and_install_differential_file(
        &self,
        update: &AvailableUpdate,
        local_baseline: Option<&mut File>,
    ) -> Result<InstallSummary, UpdaterError> {
        let prepared = match self.prepare_install(update) {
            Ok(prepared) => prepared,
            Err(err) => return Err(self.report_error(err)),
        };

        let diff_artifact = {
            let mut cached_baseline = if local_baseline.is_none() {
                self.config.baseline_cache_dir.as_deref().and_then(|dir| {
                    differential::load_baseline_package_limited(
                        dir,
                        &self.config.current_version,
                        &update.platform_key,
                        Some(self.config.max_artifact_bytes),
                    )
                    .ok()
                    .flatten()
                })
            } else {
                None
            };
            let effective_baseline = match local_baseline {
                Some(file) => Some(file),
                None => cached_baseline.as_mut(),
            };

            effective_baseline.and_then(|baseline_file| {
                let blockmap_url = prepared.blockmap_url.as_ref()?;
                self.try_differential_download_file(update, &prepared, blockmap_url, baseline_file)
                    .ok()
            })
            // `cached_baseline` drops here before installation and `store_baseline_package` so
            // Windows never holds an open file handle onto a baseline entry being replaced/pruned.
        };

        let mut artifact = match diff_artifact {
            Some(diff) => {
                self.emit_progress(UpdateProgress {
                    downloaded_bytes: diff.summary.downloaded_bytes,
                    total_bytes: diff.summary.downloaded_bytes,
                });
                diff
            }
            None => match self.download_full_artifact(update, &prepared) {
                Ok(full) => full,
                Err(err) => return Err(self.report_error(err)),
            },
        };

        self.listener.on_verified(update, &artifact.verified_sha);
        self.emit(
            "verified",
            serde_json::json!({
                "version": update.target_version.to_string(),
                "sha256": artifact.verified_sha,
            }),
        );

        if let Err(err) = self
            .installer
            .install_package_file(update, &mut artifact.file)
        {
            return Err(self.report_error(err));
        }

        if let Some(cache_dir) = self.config.baseline_cache_dir.as_deref() {
            let _ = store_baseline_package(
                cache_dir,
                &update.target_version,
                &update.platform_key,
                &mut artifact.file,
            );
        }

        self.listener.on_installed(update);
        self.emit(
            "installed",
            serde_json::json!({ "version": update.target_version.to_string() }),
        );
        Ok(artifact.summary)
    }

    fn verify_manifest_binding(
        &self,
        version: &str,
        pub_date: Option<&str>,
        platform_key: &str,
        release: &PlatformRelease,
    ) -> Result<(), UpdaterError> {
        let Some(key) = self.config.verifying_key else {
            return Ok(());
        };
        match release.manifest_signature.as_deref() {
            Some(signature) => manifest::verify_manifest_signature(
                version,
                platform_key,
                &release.url,
                &release.sha256,
                release.size,
                release.blockmap_url.as_deref(),
                release.blockmap_sha256.as_deref(),
                pub_date,
                signature,
                &key,
            ),
            None if self.config.allow_legacy_unsigned_manifest => Ok(()),
            None => Err(UpdaterError::InvalidSignature(
                "release is missing required manifest signature".to_string(),
            )),
        }
    }

    fn prepare_install(&self, update: &AvailableUpdate) -> Result<PreparedInstall, UpdaterError> {
        self.config.validate_differential_threshold()?;

        if !self.config.allow_downgrade && update.target_version < self.config.current_version {
            return Err(UpdaterError::DowngradeRejected {
                current: self.config.current_version.clone(),
                target: update.target_version.clone(),
            });
        }

        let download_url = manifest::resolve_url(
            &self.config.endpoint,
            &update.release.url,
            self.config.allow_insecure_http,
        )?;

        let blockmap_url = match update.release.blockmap_url.as_deref() {
            Some(raw) => Some(manifest::resolve_url(
                &self.config.endpoint,
                raw,
                self.config.allow_insecure_http,
            )?),
            None => None,
        };

        manifest::validate_sha256_hex_format(&update.release.sha256)?;

        if let Some(bm_sha) = update.release.blockmap_sha256.as_deref() {
            manifest::validate_sha256_hex_format(bm_sha)?;
        }

        if update.release.size > self.config.max_artifact_bytes {
            return Err(UpdaterError::InvalidManifest(format!(
                "release size {} exceeds max artifact bytes {}",
                update.release.size, self.config.max_artifact_bytes
            )));
        }

        self.verify_manifest_binding(
            &update.target_version.to_string(),
            update.pub_date.as_deref(),
            &update.platform_key,
            &update.release,
        )?;

        let expected_sig = if self.config.verifying_key.is_some() {
            let sig_raw = update.release.signature.as_deref().ok_or_else(|| {
                UpdaterError::InvalidSignature(
                    "release is missing required Ed25519 signature".to_string(),
                )
            })?;
            Some(manifest::decode_ed25519_signature(sig_raw)?)
        } else {
            None
        };

        Ok(PreparedInstall {
            download_url,
            blockmap_url,
            expected_sig,
        })
    }

    fn try_differential_download_file(
        &self,
        update: &AvailableUpdate,
        prepared: &PreparedInstall,
        blockmap_url: &Url,
        baseline_file: &mut File,
    ) -> Result<VerifiedArtifact, UpdaterError> {
        let blockmap_bytes = self.transport.download_blockmap(blockmap_url)?;
        let max_blockmap_bytes = self.config.max_artifact_bytes.min(MAX_BLOCKMAP_BYTES);
        if blockmap_bytes.len() as u64 > max_blockmap_bytes {
            return Err(UpdaterError::InvalidManifest(format!(
                "blockmap size {} exceeds max blockmap bytes {}",
                blockmap_bytes.len(),
                max_blockmap_bytes
            )));
        }
        if let Some(expected_bm_sha) = update.release.blockmap_sha256.as_deref() {
            verify_sha256_hex(&blockmap_bytes, expected_bm_sha)?;
        }

        let remote_map = BlockMap::from_bytes(&blockmap_bytes)
            .map_err(|err| UpdaterError::DifferentialFailed(err.to_string()))?;
        if remote_map.total_size() != update.release.size {
            return Err(UpdaterError::SizeMismatch {
                expected: update.release.size,
                actual: remote_map.total_size(),
            });
        }

        baseline_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed rewinding baseline file: {err}"))
        })?;
        let chunker = remote_map.chunker_config();
        let local_artifact = BlockMap::generate(&mut *baseline_file, "file", chunker)
            .map_err(|err| UpdaterError::DifferentialFailed(err.to_string()))?;

        let plan = DownloadPlan::build(
            &local_artifact.blockmap,
            &remote_map,
            PlanOptions {
                max_range_gap: self.config.max_range_gap,
            },
        )
        .map_err(|err| UpdaterError::DifferentialFailed(err.to_string()))?;

        if plan.should_fallback_to_full(self.config.full_download_threshold) {
            return Err(UpdaterError::DifferentialUnavailable(
                "delta exceeds full_download_threshold".to_string(),
            ));
        }

        let ranges = plan_download_ranges(&plan)?;
        let downloaded_ranges = if ranges.is_empty() {
            Vec::new()
        } else {
            self.transport
                .download_ranges(&prepared.download_url, &ranges)?
        };

        let mut out_file = tempfile::tempfile().map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed creating temporary reconstructed artifact file: {err}"
            ))
        })?;
        differential::reconstruct_artifact_limited(
            baseline_file,
            &plan,
            &downloaded_ranges,
            &mut out_file,
            self.config.max_artifact_bytes,
        )?;
        let verified_sha =
            self.verify_artifact_file(update, &mut out_file, prepared.expected_sig.as_ref())?;

        Ok(VerifiedArtifact {
            file: out_file,
            verified_sha,
            summary: InstallSummary {
                used_differential: true,
                total_bytes: update.release.size,
                downloaded_bytes: plan.download_bytes,
                reused_bytes: plan.reused_bytes,
            },
        })
    }

    fn download_full_artifact(
        &self,
        update: &AvailableUpdate,
        prepared: &PreparedInstall,
    ) -> Result<VerifiedArtifact, UpdaterError> {
        let bytes = self
            .transport
            .download_artifact(&prepared.download_url, &|progress| {
                self.emit_progress(progress)
            })?;
        let actual_len = bytes.len() as u64;
        if actual_len > self.config.max_artifact_bytes {
            return Err(UpdaterError::SizeMismatch {
                expected: update.release.size,
                actual: actual_len,
            });
        }
        if actual_len != update.release.size {
            return Err(UpdaterError::SizeMismatch {
                expected: update.release.size,
                actual: actual_len,
            });
        }
        let mut out_file = tempfile::tempfile().map_err(|err| {
            UpdaterError::Transport(format!(
                "failed creating temporary file for downloaded artifact: {err}"
            ))
        })?;
        out_file.write_all(&bytes).map_err(|err| {
            UpdaterError::Transport(format!("failed staging downloaded artifact to disk: {err}"))
        })?;
        drop(bytes);
        let verified_sha =
            self.verify_artifact_file(update, &mut out_file, prepared.expected_sig.as_ref())?;
        Ok(VerifiedArtifact {
            file: out_file,
            verified_sha,
            summary: InstallSummary {
                used_differential: false,
                total_bytes: update.release.size,
                downloaded_bytes: update.release.size,
                reused_bytes: 0,
            },
        })
    }

    fn verify_artifact_file(
        &self,
        update: &AvailableUpdate,
        artifact_file: &mut File,
        expected_sig: Option<&[u8; 64]>,
    ) -> Result<String, UpdaterError> {
        let actual_size = artifact_file
            .metadata()
            .map_err(|err| {
                UpdaterError::DifferentialFailed(format!(
                    "failed querying artifact file metadata: {err}"
                ))
            })?
            .len();
        if actual_size != update.release.size {
            return Err(UpdaterError::SizeMismatch {
                expected: update.release.size,
                actual: actual_size,
            });
        }

        artifact_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed rewinding artifact file: {err}"))
        })?;
        let (verified_sha, _) =
            manifest::verify_sha256_reader(artifact_file, &update.release.sha256)?;

        if let (Some(verifying_key), Some(sig_bytes)) =
            (self.config.verifying_key.as_ref(), expected_sig)
        {
            if actual_size == 0 {
                manifest::verify_ed25519_signature_bytes(&[], sig_bytes, verifying_key)?;
            } else {
                // SAFETY: `artifact_file` is an exclusively owned temporary file not mutated
                // while mapped read-only for Ed25519 signature verification.
                let mapped =
                    unsafe { memmap2::MmapOptions::new().map(&*artifact_file) }.map_err(|err| {
                        UpdaterError::DifferentialFailed(format!(
                            "failed memory-mapping artifact file for signature check: {err}"
                        ))
                    })?;
                manifest::verify_ed25519_signature_bytes(&mapped, sig_bytes, verifying_key)?;
            }
        }

        artifact_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed rewinding verified artifact: {err}"))
        })?;
        Ok(verified_sha)
    }

    fn emit_progress(&self, progress: UpdateProgress) {
        self.listener.on_progress(progress);
        self.emit(
            "progress",
            serde_json::json!({
                "downloaded_bytes": progress.downloaded_bytes,
                "total_bytes": progress.total_bytes,
            }),
        );
    }

    /// Checks for an update and immediately downloads, verifies, and installs it if available.
    pub fn check_and_install(&self) -> Result<UpdateCheckResult, UpdaterError> {
        let result = self.check_for_update()?;
        if let UpdateCheckResult::Available(ref update) = result {
            self.download_and_install(update)?;
        }
        Ok(result)
    }
}

impl UpdaterEngine {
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

#[cfg(not(target_arch = "wasm32"))]
const UPDATER_WORKER_QUEUE_CAPACITY: usize = 32;

#[cfg(not(target_arch = "wasm32"))]
enum UpdaterWorkerJob {
    Check,
    CheckAndInstall,
    DownloadAndInstall(String),
}

#[cfg(not(target_arch = "wasm32"))]
fn run_updater_worker(engine: Arc<UpdaterEngine>, rx: std::sync::mpsc::Receiver<UpdaterWorkerJob>) {
    while let Ok(job) = rx.recv() {
        match job {
            UpdaterWorkerJob::Check => {
                let _ = engine.check_for_update();
            }
            UpdaterWorkerJob::CheckAndInstall => {
                let _ = engine.check_and_install();
            }
            UpdaterWorkerJob::DownloadAndInstall(payload) => {
                if payload.trim().is_empty() {
                    let _ = engine.check_and_install();
                } else {
                    match serde_json::from_str::<AvailableUpdate>(&payload) {
                        Ok(update) => {
                            let _ = engine.download_and_install(&update);
                        }
                        Err(err) => {
                            let _ = engine.report_error(UpdaterError::InvalidManifest(format!(
                                "invalid download_and_install payload: {err}"
                            )));
                        }
                    }
                }
            }
        }
    }
}

/// Draki plugin integrating [`UpdaterEngine`] with [`draki_runtime::AppLifecycle`].
pub struct UpdaterPlugin {
    engine: Arc<UpdaterEngine>,
    booted: bool,
    #[cfg(not(target_arch = "wasm32"))]
    worker_tx: Option<std::sync::mpsc::SyncSender<UpdaterWorkerJob>>,
    #[cfg(not(target_arch = "wasm32"))]
    worker_handle: Option<std::thread::JoinHandle<()>>,
}

impl UpdaterPlugin {
    pub fn new(engine: Arc<UpdaterEngine>) -> Self {
        Self {
            engine,
            booted: false,
            #[cfg(not(target_arch = "wasm32"))]
            worker_tx: None,
            #[cfg(not(target_arch = "wasm32"))]
            worker_handle: None,
        }
    }

    /// Creates an [`UpdaterPlugin`] wired to [`MockIoUpdateTransport`] and [`MockIoUpdateInstaller`]
    /// backed by `hub`.
    pub fn mock_from_hub(config: UpdaterConfig, hub: Arc<MockIoHub>) -> Self {
        let transport = Arc::new(MockIoUpdateTransport::new(Arc::clone(&hub)));
        let installer = Arc::new(MockIoUpdateInstaller::new(hub));
        let engine = Arc::new(UpdaterEngine::new(
            config,
            transport,
            installer,
            Arc::new(DummyUpdateListener),
        ));
        Self::new(engine)
    }

    pub fn engine(&self) -> Arc<UpdaterEngine> {
        Arc::clone(&self.engine)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn spawn_worker_if_needed(&mut self) {
        if self.worker_tx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(UPDATER_WORKER_QUEUE_CAPACITY);
        let engine = Arc::clone(&self.engine);
        match std::thread::Builder::new()
            .name("draki-updater-worker".to_string())
            .spawn(move || run_updater_worker(engine, rx))
        {
            Ok(handle) => {
                self.worker_tx = Some(tx);
                self.worker_handle = Some(handle);
            }
            Err(err) => {
                let _ = self.engine.report_error(UpdaterError::Transport(format!(
                    "failed spawning updater background worker: {err}"
                )));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn stop_worker(&mut self) {
        drop(self.worker_tx.take());
        if let Some(handle) = self.worker_handle.take() {
            let _ = handle.join();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn enqueue_job(&mut self, job: UpdaterWorkerJob) {
        use std::sync::mpsc::TrySendError;

        self.spawn_worker_if_needed();
        let Some(tx) = self.worker_tx.as_ref() else {
            return;
        };
        match tx.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                let _ = self.engine.report_error(UpdaterError::Transport(
                    "updater background worker queue is full".to_string(),
                ));
            }
            Err(TrySendError::Disconnected(job)) => {
                self.stop_worker();
                self.spawn_worker_if_needed();
                if let Some(retry_tx) = self.worker_tx.as_ref() {
                    let _ = retry_tx.try_send(job);
                }
            }
        }
    }
}

impl Drop for UpdaterPlugin {
    fn drop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.stop_worker();
    }
}

impl DrakiPlugin for UpdaterPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.engine.attach_handle(ctx.handle().clone());
        self.booted = true;
        Ok(())
    }

    fn on_event(&mut self, _ctx: &BootContext, event: &SystemEvent) {
        if !self.booted {
            return;
        }
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        let _ = plugin_event;
        #[cfg(not(target_arch = "wasm32"))]
        {
            if plugin_event.plugin != PLUGIN_NAME {
                return;
            }
            let job = match plugin_event.kind.as_str() {
                "check" => UpdaterWorkerJob::Check,
                "check_and_install" => UpdaterWorkerJob::CheckAndInstall,
                "download_and_install" => {
                    UpdaterWorkerJob::DownloadAndInstall(plugin_event.payload.clone())
                }
                _ => return,
            };
            self.enqueue_job(job);
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.booted = false;
        #[cfg(not(target_arch = "wasm32"))]
        self.stop_worker();
        self.engine.detach_handle();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod differential_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use draki_runtime::{AppCommand, AppLifecycle, EngineKind, PluginEvent};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(super) struct MockTransport {
        manifest_result: Result<String, String>,
        artifact_result: Result<Vec<u8>, String>,
        progress_chunks: Vec<UpdateProgress>,
        fetch_calls: AtomicUsize,
        download_calls: AtomicUsize,
    }

    impl MockTransport {
        pub(super) fn ok(
            manifest_json: String,
            artifact_bytes: Vec<u8>,
            progress_chunks: Vec<UpdateProgress>,
        ) -> Self {
            Self {
                manifest_result: Ok(manifest_json),
                artifact_result: Ok(artifact_bytes),
                progress_chunks,
                fetch_calls: AtomicUsize::new(0),
                download_calls: AtomicUsize::new(0),
            }
        }

        fn fetch_count(&self) -> usize {
            self.fetch_calls.load(Ordering::SeqCst)
        }

        pub(super) fn download_count(&self) -> usize {
            self.download_calls.load(Ordering::SeqCst)
        }
    }

    impl UpdateTransport for MockTransport {
        fn fetch_manifest(&self, _endpoint: &Url) -> Result<String, UpdaterError> {
            self.fetch_calls.fetch_add(1, Ordering::SeqCst);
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

    pub(super) struct RecordingInstaller {
        calls: AtomicUsize,
        fail_message: Option<String>,
        installed_payloads: Mutex<Vec<(Version, Vec<u8>)>>,
    }

    impl RecordingInstaller {
        pub(super) fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                fail_message: None,
                installed_payloads: Mutex::new(Vec::new()),
            }
        }

        pub(super) fn failing(message: &str) -> Self {
            Self {
                calls: AtomicUsize::new(0),
                fail_message: Some(message.to_string()),
                installed_payloads: Mutex::new(Vec::new()),
            }
        }

        pub(super) fn call_count(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        pub(super) fn payloads(&self) -> Vec<(Version, Vec<u8>)> {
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

    pub(super) struct RecordingUpdateListener {
        stages: Mutex<Vec<String>>,
    }

    impl RecordingUpdateListener {
        pub(super) fn new() -> Self {
            Self {
                stages: Mutex::new(Vec::new()),
            }
        }

        pub(super) fn stages(&self) -> Vec<String> {
            self.stages.lock().expect("stages mutex poisoned").clone()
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
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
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

    fn recv_plugin_events_until(
        rx: &draki_runtime::CommandReceiver,
        terminal_kind: &str,
    ) -> Vec<(String, serde_json::Value)> {
        let mut out = Vec::new();
        let timeout = std::time::Duration::from_secs(5);
        loop {
            let cmd = rx
                .recv_timeout(timeout)
                .unwrap_or_else(|err| panic!("timed out waiting for `{terminal_kind}`: {err:?}"));
            match cmd {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    let parsed: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                    let done = pe.kind == terminal_kind;
                    out.push((pe.kind, parsed));
                    if done {
                        break;
                    }
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }
        out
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
            verify_sha256_hex(
                b"abc",
                &format!("  {}  ", NIST_SHA256_ABC.to_ascii_uppercase())
            )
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
            Arc::new(MockTransport::ok(
                manifest_json.clone(),
                tampered,
                Vec::new(),
            )),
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
                fetch_calls: AtomicUsize::new(0),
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
                fetch_calls: AtomicUsize::new(0),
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
    fn plugin_lifecycle_handles_check_events_ignores_others_detaches_on_shutdown_and_rejects_wasm()
    {
        let transport = Arc::new(MockTransport::ok(
            build_manifest_json_with_sha(
                "1.1.0",
                "aarch64-apple-darwin",
                "https://releases.draki.dev/app.tar.gz",
                NIST_SHA256_ABC,
                3,
            ),
            b"abc".to_vec(),
            Vec::new(),
        ));
        let engine = Arc::new(UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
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

        // Pre-boot events must be ignored without spawning the worker.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "check",
            "{}",
        )));

        host.boot().unwrap();

        // Unrelated plugin, non-Plugin system events, and unknown updater kinds must not enqueue jobs.
        host.dispatch_event(&SystemEvent::RouteChanged {
            pathname: "/updates".to_string(),
        });
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other", "check", "{}",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "available",
            "{}",
        )));

        // Dispatch a real `check` behind the ignored events on the single FIFO worker, then shut down
        // (joining the worker thread) to prove deterministically that only 1 fetch ran in total.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "check",
            "{}",
        )));
        let events = recv_plugin_events_until(&cmd_rx, "available");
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

        host.shutdown();
        assert_eq!(transport.fetch_count(), 1);
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // After shutdown, engine detaches AppHandle so direct checks emit nothing to cmd_rx.
        engine.check_for_update().unwrap();
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );
    }

    pub(super) fn encode_base64_std(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        let (chunks, rem) = bytes.as_chunks::<3>();
        for chunk in chunks {
            let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }
        match rem {
            [] => {}
            [a] => {
                let n = (*a as u32) << 16;
                out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
                out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
                out.push_str("==");
            }
            [a, b] => {
                let n = ((*a as u32) << 16) | ((*b as u32) << 8);
                out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
                out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
                out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
                out.push('=');
            }
            _ => unreachable!(),
        }
        out
    }

    #[test]
    fn plaintext_http_is_rejected_by_default_and_accepted_with_explicit_opt_in() {
        let manifest_with_http_release = build_manifest_json_with_sha(
            "2.0.0",
            "aarch64-apple-darwin",
            "http://releases.draki.dev/app-v2.tar.gz",
            NIST_SHA256_ABC,
            3,
        );

        // 1. Plaintext http:// manifest endpoint is rejected by default without network fetch.
        let endpoint_transport = Arc::new(MockTransport::ok(
            manifest_with_http_release.clone(),
            b"abc".to_vec(),
            Vec::new(),
        ));
        let default_http_endpoint_cfg =
            UpdaterConfig::new("1.0.0", "http://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin");
        assert!(!default_http_endpoint_cfg.is_insecure_http_allowed());
        assert!(matches!(
            default_http_endpoint_cfg.validate(),
            Err(UpdaterError::InvalidEndpoint(_))
        ));

        let blocked_endpoint_engine = UpdaterEngine::new(
            default_http_endpoint_cfg,
            Arc::clone(&endpoint_transport) as Arc<dyn UpdateTransport>,
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            blocked_endpoint_engine.check_for_update(),
            Err(UpdaterError::InvalidEndpoint(ref msg)) if msg.contains("plaintext http://")
        ));
        assert_eq!(endpoint_transport.fetch_count(), 0);

        // 2. HTTPS manifest returning a plaintext http:// release URL is also rejected by default.
        let release_transport = Arc::new(MockTransport::ok(
            manifest_with_http_release.clone(),
            b"abc".to_vec(),
            Vec::new(),
        ));
        let blocked_release_engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::clone(&release_transport) as Arc<dyn UpdateTransport>,
            Arc::new(RecordingInstaller::new()),
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            blocked_release_engine.check_for_update(),
            Err(UpdaterError::InvalidEndpoint(ref msg)) if msg.contains("plaintext http://")
        ));

        // 3. Opting in via allow_insecure_http(true) permits both http:// manifest and release URL.
        let allowed_installer = Arc::new(RecordingInstaller::new());
        let allowed_transport = Arc::new(MockTransport::ok(
            manifest_with_http_release,
            b"abc".to_vec(),
            Vec::new(),
        ));
        let allowed_cfg = UpdaterConfig::new("1.0.0", "http://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key("aarch64-apple-darwin")
            .allow_insecure_http(true);
        assert!(allowed_cfg.is_insecure_http_allowed());
        let allowed_engine = UpdaterEngine::new(
            allowed_cfg,
            Arc::clone(&allowed_transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&allowed_installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            allowed_engine.check_and_install(),
            Ok(UpdateCheckResult::Available(_))
        ));
        assert_eq!(allowed_transport.fetch_count(), 1);
        assert_eq!(allowed_transport.download_count(), 1);
        assert_eq!(allowed_installer.call_count(), 1);
    }

    #[test]
    fn ed25519_signature_verification_accepts_valid_and_fails_closed_on_missing_or_forged() {
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

        let key_pair = Ed25519KeyPair::generate().expect("generate Ed25519 key pair");
        let pub_key: [u8; 32] = key_pair
            .public_key()
            .as_ref()
            .try_into()
            .expect("Ed25519 public key is 32 bytes");

        let payload = b"signed draki release binary payload".to_vec();
        let sha256 = compute_sha256_hex(&payload);
        let signature = key_pair.sign(&payload);
        let sig_b64 = encode_base64_std(signature.as_ref());
        let sig_hex = manifest::encode_hex_lower(signature.as_ref());

        let manifest_bytes = canonical_manifest_signing_payload(
            "2.0.0",
            "aarch64-apple-darwin",
            "https://releases.draki.dev/app-v2.tar.gz",
            &sha256,
            payload.len() as u64,
            None,
            None,
            None,
        );
        let manifest_sig = encode_base64_std(key_pair.sign(&manifest_bytes).as_ref());
        let make_update = |sig: Option<String>| AvailableUpdate {
            current_version: Version::new(1, 0, 0),
            target_version: Version::new(2, 0, 0),
            notes: "Signed release".to_string(),
            pub_date: None,
            platform_key: "aarch64-apple-darwin".to_string(),
            release: PlatformRelease {
                url: "https://releases.draki.dev/app-v2.tar.gz".to_string(),
                sha256: sha256.clone(),
                size: payload.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: sig,
                manifest_signature: Some(manifest_sig.clone()),
            },
        };

        // 1. Valid base64 (padded & unpadded) and hex signatures verify and invoke installer.
        for encoded_sig in [
            sig_b64.clone(),
            sig_b64.trim_end_matches('=').to_string(),
            sig_hex,
        ] {
            let installer = Arc::new(RecordingInstaller::new());
            let engine = UpdaterEngine::new(
                UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                    .unwrap()
                    .with_platform_key("aarch64-apple-darwin")
                    .with_verifying_key(pub_key),
                Arc::new(MockTransport::ok(
                    String::new(),
                    payload.clone(),
                    Vec::new(),
                )),
                Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
                Arc::new(DummyUpdateListener),
            );
            engine
                .download_and_install(&make_update(Some(encoded_sig)))
                .expect("valid Ed25519 signature must succeed");
            assert_eq!(installer.call_count(), 1);
            assert_eq!(
                installer.payloads(),
                vec![(Version::new(2, 0, 0), payload.clone())]
            );
        }

        // 2. Missing signature fails closed with InvalidSignature without invoking installer.
        let missing_installer = Arc::new(RecordingInstaller::new());
        let missing_transport = Arc::new(MockTransport::ok(
            String::new(),
            payload.clone(),
            Vec::new(),
        ));
        let engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin")
                .with_verifying_key(pub_key),
            Arc::clone(&missing_transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&missing_installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            engine.download_and_install(&make_update(None)),
            Err(UpdaterError::InvalidSignature(ref msg)) if msg.contains("missing")
        ));
        assert_eq!(missing_transport.download_count(), 0);
        assert_eq!(missing_installer.call_count(), 0);

        // 3. Forged signature (signed with a different keypair or tampered bytes) fails before install.
        let other_key_pair = Ed25519KeyPair::generate().expect("generate second key pair");
        let forged_other_key = encode_base64_std(other_key_pair.sign(&payload).as_ref());

        let mut flipped_sig = signature.as_ref().to_vec();
        flipped_sig[0] ^= 0x01;
        let forged_flipped = manifest::encode_hex_lower(&flipped_sig);

        for forged in [
            forged_other_key,
            forged_flipped,
            "not-valid-sig".to_string(),
        ] {
            let forged_installer = Arc::new(RecordingInstaller::new());
            let forged_listener = Arc::new(RecordingUpdateListener::new());
            let forged_engine = UpdaterEngine::new(
                UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                    .unwrap()
                    .with_platform_key("aarch64-apple-darwin")
                    .with_verifying_key(pub_key),
                Arc::new(MockTransport::ok(
                    String::new(),
                    payload.clone(),
                    Vec::new(),
                )),
                Arc::clone(&forged_installer) as Arc<dyn UpdateInstaller>,
                Arc::clone(&forged_listener) as Arc<dyn UpdateListener>,
            );
            assert!(
                matches!(
                    forged_engine.download_and_install(&make_update(Some(forged))),
                    Err(UpdaterError::InvalidSignature(_))
                ),
                "forged or malformed signature must fail with InvalidSignature"
            );
            assert_eq!(forged_installer.call_count(), 0);
            assert!(
                !forged_listener
                    .stages()
                    .iter()
                    .any(|stage| stage.starts_with("verified:")),
                "failed signature must never emit verified stage"
            );
        }

        let mut tampered = make_update(Some(sig_b64.clone()));
        tampered.release.size += 1;
        let tamper_engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin")
                .with_verifying_key(pub_key),
            Arc::new(MockTransport::ok(
                String::new(),
                payload.clone(),
                Vec::new(),
            )),
            Arc::new(RecordingInstaller::new()) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            tamper_engine.download_and_install(&tampered),
            Err(UpdaterError::InvalidSignature(_))
        ));
    }

    #[test]
    fn direct_download_and_install_rejects_downgrade_and_bad_sha256_before_downloading() {
        let transport = Arc::new(MockTransport::ok(
            String::new(),
            b"abc".to_vec(),
            Vec::new(),
        ));
        let installer = Arc::new(RecordingInstaller::new());
        let engine = UpdaterEngine::new(
            UpdaterConfig::new("2.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin"),
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );

        let downgrade_update = AvailableUpdate {
            current_version: Version::new(2, 0, 0),
            target_version: Version::new(1, 9, 9),
            notes: "Old release".to_string(),
            pub_date: None,
            platform_key: "aarch64-apple-darwin".to_string(),
            release: PlatformRelease {
                url: "https://releases.draki.dev/app-v1.tar.gz".to_string(),
                sha256: NIST_SHA256_ABC.to_string(),
                size: 3,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            },
        };
        assert!(matches!(
            engine.download_and_install(&downgrade_update),
            Err(UpdaterError::DowngradeRejected { current, target })
                if current == Version::new(2, 0, 0) && target == Version::new(1, 9, 9)
        ));
        assert_eq!(
            transport.download_count(),
            0,
            "direct download_and_install must reject downgrades before downloading"
        );
        assert_eq!(installer.call_count(), 0);

        let bad_sha_update = AvailableUpdate {
            current_version: Version::new(2, 0, 0),
            target_version: Version::new(2, 1, 0),
            notes: "Bad hash".to_string(),
            pub_date: None,
            platform_key: "aarch64-apple-darwin".to_string(),
            release: PlatformRelease {
                url: "https://releases.draki.dev/app-v2.1.tar.gz".to_string(),
                sha256: "not-a-sha256".to_string(),
                size: 3,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            },
        };
        assert!(matches!(
            engine.download_and_install(&bad_sha_update),
            Err(UpdaterError::InvalidManifest(_))
        ));
        assert_eq!(
            transport.download_count(),
            0,
            "direct download_and_install must validate SHA-256 format before downloading"
        );
        assert_eq!(installer.call_count(), 0);
    }

    fn encode_base64_url(bytes: &[u8]) -> String {
        encode_base64_std(bytes).replace('+', "-").replace('/', "_")
    }

    #[test]
    fn decode_base64_handles_url_safe_alphabet_and_rejects_malformed_edge_cases() {
        // Standard and URL-safe alphabets decode identically (padded and unpadded).
        let sample = [0xfb_u8, 0xff, 0xfe, 0x00, 0x10, 0x83, 0x3e, 0x7f];
        let std_padded = encode_base64_std(&sample);
        let url_padded = encode_base64_url(&sample);
        assert!(std_padded.contains('+') && std_padded.contains('/'));
        assert!(url_padded.contains('-') && url_padded.contains('_'));

        assert_eq!(manifest::decode_base64(&std_padded).unwrap(), sample);
        assert_eq!(
            manifest::decode_base64(std_padded.trim_end_matches('=')).unwrap(),
            sample
        );
        assert_eq!(manifest::decode_base64(&url_padded).unwrap(), sample);
        assert_eq!(
            manifest::decode_base64(url_padded.trim_end_matches('=')).unwrap(),
            sample
        );

        // RFC 4648 remainder lengths: 0, 2 (==), and 3 (=), padded and unpadded.
        assert_eq!(manifest::decode_base64("Zg==").unwrap(), b"f");
        assert_eq!(manifest::decode_base64("Zg").unwrap(), b"f");
        assert_eq!(manifest::decode_base64("Zm8=").unwrap(), b"fo");
        assert_eq!(manifest::decode_base64("Zm8").unwrap(), b"fo");
        assert_eq!(manifest::decode_base64("Zm9v").unwrap(), b"foo");

        // Mixed standard (+, /) and URL-safe (-, _) alphabets must be rejected.
        for mixed in ["+-_/", "+___", "-+++", "/---", "_///"] {
            assert!(
                matches!(
                    manifest::decode_base64(mixed),
                    Err(UpdaterError::InvalidSignature(ref msg))
                        if msg.contains("mixed standard and URL-safe")
                ),
                "expected mixed-alphabet rejection for `{mixed}`"
            );
        }

        // Invalid padding lengths and misplaced padding must be rejected.
        for bad_pad in [
            "", "=", "==", "Zg=", "Zm8==", "AAAA==", "AAA==", "A===", "A=AA", "====",
        ] {
            assert!(
                matches!(
                    manifest::decode_base64(bad_pad),
                    Err(UpdaterError::InvalidSignature(_))
                ),
                "expected InvalidSignature for invalid padding `{bad_pad}`"
            );
        }

        // Invalid length mod 4 == 1 must be rejected.
        for bad_len in ["A", "AAAAA"] {
            assert!(
                matches!(
                    manifest::decode_base64(bad_len),
                    Err(UpdaterError::InvalidSignature(ref msg))
                        if msg.contains("invalid base64 length")
                ),
                "expected invalid length rejection for `{bad_len}`"
            );
        }

        // Non-canonical trailing bits in 2-char and 3-char remainders must be rejected.
        for non_canonical in ["Zh==", "Zh", "Zm9=", "Zm9"] {
            assert!(
                matches!(
                    manifest::decode_base64(non_canonical),
                    Err(UpdaterError::InvalidSignature(ref msg))
                        if msg.contains("non-canonical trailing bits")
                ),
                "expected non-canonical trailing bits rejection for `{non_canonical}`"
            );
        }
    }

    #[test]
    fn verify_ed25519_signature_directly_validates_url_safe_b64_hex_and_rejects_edge_cases() {
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

        let key_pair = Ed25519KeyPair::from_seed_unchecked(&[0x42u8; 32])
            .expect("construct deterministic Ed25519 key pair");
        let pub_key: [u8; 32] = key_pair
            .public_key()
            .as_ref()
            .try_into()
            .expect("Ed25519 public key is 32 bytes");

        // Find a message whose Ed25519 signature exercises both `-` and `_` in URL-safe base64.
        let (payload, sig_bytes, sig_url_b64) = (0u32..1024)
            .find_map(|i| {
                let msg = format!("draki-ed25519-direct-payload-{i}").into_bytes();
                let sig = key_pair.sign(&msg);
                let url_b64 = encode_base64_url(sig.as_ref());
                (url_b64.contains('-') && url_b64.contains('_'))
                    .then(|| (msg, sig.as_ref().to_vec(), url_b64))
            })
            .expect("must find signature containing both `-` and `_` in URL-safe base64");

        let sig_std_b64 = encode_base64_std(&sig_bytes);
        let sig_hex_lower = manifest::encode_hex_lower(&sig_bytes);
        let sig_hex_upper = sig_hex_lower.to_ascii_uppercase();

        // Direct verification succeeds across URL-safe (padded & unpadded), standard, and hex.
        for valid in [
            sig_url_b64.clone(),
            sig_url_b64.trim_end_matches('=').to_string(),
            format!("  {sig_std_b64}\n"),
            sig_std_b64.trim_end_matches('=').to_string(),
            sig_hex_lower,
            sig_hex_upper,
        ] {
            verify_ed25519_signature(&payload, &valid, &pub_key)
                .expect("valid Ed25519 signature encoding must verify");
        }

        // Mixed alphabet in a real 64-byte signature must fail before verification.
        let mixed_sig = sig_url_b64.replacen('-', "+", 1);
        assert!(mixed_sig.contains('+') && mixed_sig.contains('_'));
        assert!(matches!(
            verify_ed25519_signature(&payload, &mixed_sig, &pub_key),
            Err(UpdaterError::InvalidSignature(ref msg))
                if msg.contains("mixed standard and URL-safe")
        ));

        // Non-canonical trailing bits on the 86th base64 char of a 64-byte signature must fail.
        let mut non_canonical_sig: Vec<u8> = sig_std_b64.as_bytes().to_vec();
        assert_eq!(non_canonical_sig.len(), 88);
        assert_eq!(&non_canonical_sig[86..], b"==");
        // Any valid 86th char has low 4 bits == 0 (`A`, `Q`, `g`, `w`); shifting +1 sets bit 0.
        non_canonical_sig[85] = match non_canonical_sig[85] {
            b'A' => b'B',
            b'Q' => b'R',
            b'g' => b'h',
            b'w' => b'x',
            other => panic!("unexpected canonical 86th base64 byte: {other}"),
        };
        let non_canonical_str = String::from_utf8(non_canonical_sig).unwrap();
        assert!(matches!(
            verify_ed25519_signature(&payload, &non_canonical_str, &pub_key),
            Err(UpdaterError::InvalidSignature(ref msg))
                if msg.contains("non-canonical trailing bits")
        ));

        // Invalid padding on an otherwise 64-byte signature (single `=` instead of `==`).
        let truncated_pad = format!("{}=", sig_std_b64.trim_end_matches('='));
        assert!(matches!(
            verify_ed25519_signature(&payload, &truncated_pad, &pub_key),
            Err(UpdaterError::InvalidSignature(ref msg))
                if msg.contains("invalid base64 padding length")
        ));

        // Wrong decoded lengths (32, 63, and 65 bytes) must be rejected with exact byte count.
        for wrong_len in [32usize, 63, 65] {
            let encoded = encode_base64_std(&vec![0xab; wrong_len]);
            let expected_msg = format!("expected 64-byte Ed25519 signature, got {wrong_len} bytes");
            assert!(
                matches!(
                    verify_ed25519_signature(&payload, &encoded, &pub_key),
                    Err(UpdaterError::InvalidSignature(ref msg)) if msg == &expected_msg
                ),
                "expected wrong-length error `{expected_msg}`"
            );
        }

        // Empty / whitespace-only signature and wrong message / wrong verifying key fail cleanly.
        assert!(matches!(
            verify_ed25519_signature(&payload, "   ", &pub_key),
            Err(UpdaterError::InvalidSignature(ref msg)) if msg.contains("must not be empty")
        ));
        assert!(matches!(
            verify_ed25519_signature(b"wrong message", &sig_url_b64, &pub_key),
            Err(UpdaterError::InvalidSignature(ref msg))
                if msg.contains("Ed25519 signature verification failed")
        ));
        let wrong_key = [0x99u8; 32];
        assert!(matches!(
            verify_ed25519_signature(&payload, &sig_url_b64, &wrong_key),
            Err(UpdaterError::InvalidSignature(ref msg))
                if msg.contains("Ed25519 signature verification failed")
        ));
    }

    #[test]
    fn declares_desktop_only_engines_and_rejects_web_engine() {
        let cfg = UpdaterConfig::new("1.0.0", "https://updates.example.com/latest.json").unwrap();
        let transport = Arc::new(MockTransport::ok("{}".to_string(), Vec::new(), Vec::new()));
        let installer = Arc::new(RecordingInstaller::new());
        let engine = Arc::new(UpdaterEngine::new(
            cfg,
            transport,
            installer,
            Arc::new(DummyUpdateListener),
        ));
        let plugin = UpdaterPlugin::new(engine);

        assert_eq!(plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(plugin.supported_engines(), DESKTOP_ENGINES);
        let meta = plugin.metadata();
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));
        assert!(!meta.supports_target(TargetPlatform::Wasm));
    }

    #[test]
    fn updater_engine_roundtrips_real_draki_bundler_manifests_with_and_without_endpoints() {
        use draki_bundler::{
            BundleArtifact, BundleConfig, BundleOptions, UpdaterBundleConfig,
            updater::write_update_manifest,
        };
        use draki_runtime::{BundleFormat, PluginBundleMetadata};
        use std::fs;
        use tempfile::TempDir;

        struct UrlCapturingTransport {
            manifest_json: String,
            artifact_bytes: Vec<u8>,
            downloaded_urls: Mutex<Vec<String>>,
        }

        impl UpdateTransport for UrlCapturingTransport {
            fn fetch_manifest(&self, _endpoint: &Url) -> Result<String, UpdaterError> {
                Ok(self.manifest_json.clone())
            }

            fn download_artifact(
                &self,
                url: &Url,
                on_progress: &dyn Fn(UpdateProgress),
            ) -> Result<Vec<u8>, UpdaterError> {
                self.downloaded_urls
                    .lock()
                    .expect("downloaded_urls mutex poisoned")
                    .push(url.as_str().to_string());
                let len = self.artifact_bytes.len() as u64;
                on_progress(UpdateProgress {
                    downloaded_bytes: len,
                    total_bytes: len,
                });
                Ok(self.artifact_bytes.clone())
            }
        }

        let tmp = TempDir::new().expect("temp dir");
        let payload = b"real draki-bundler dmg payload for cross-crate updater round-trip".to_vec();
        let expected_sha = compute_sha256_hex(&payload);

        // 1. Configured `endpoints` template -> absolute HTTPS URLs in `platforms[target]`.
        let out_abs = tmp.path().join("out-abs");
        let dmg_abs = out_abs.join("dmg/Draki Sample_2.0.0_aarch64.dmg");
        fs::create_dir_all(dmg_abs.parent().unwrap()).unwrap();
        fs::write(&dmg_abs, &payload).unwrap();

        let make_opts = |out_dir: std::path::PathBuf, endpoints: Vec<String>| BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("draki-sample"),
            binary_name: "draki-sample".to_string(),
            out_dir,
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::Dmg],
            config: BundleConfig {
                product_name: Some("Draki Sample".to_string()),
                identifier: Some("dev.draki.sample".to_string()),
                version: Some("2.0.0".to_string()),
                updater: UpdaterBundleConfig {
                    enabled: Some(true),
                    endpoints,
                    channel: Some("stable".to_string()),
                    pubkey: None,
                    ..UpdaterBundleConfig::default()
                },
                ..BundleConfig::default()
            },
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        };

        let abs_manifest_path = write_update_manifest(
            &make_opts(
                out_abs,
                vec!["https://updates.draki.dev/{{target}}/latest.json".to_string()],
            ),
            &[BundleArtifact {
                format: BundleFormat::Dmg,
                path: dmg_abs.clone(),
                notes: Vec::new(),
            }],
        )
        .expect("draki-bundler write_update_manifest (absolute endpoint) must succeed");

        let abs_bm_sha = compute_sha256_hex(
            &fs::read(format!("{}.blockmap", dmg_abs.display())).expect("read generated blockmap"),
        );
        let abs_manifest_raw = fs::read_to_string(&abs_manifest_path).unwrap();
        let parsed_abs = UpdateManifest::from_json(&abs_manifest_raw)
            .expect("real draki-bundler manifest must deserialize in draki-plugin-updater");
        assert_eq!(parsed_abs.version, Version::new(2, 0, 0));
        let abs_release = &parsed_abs.platforms["aarch64-apple-darwin"];
        assert_eq!(
            abs_release.url,
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_2.0.0_aarch64.dmg"
        );
        assert_eq!(abs_release.sha256, expected_sha);
        assert_eq!(abs_release.size, payload.len() as u64);
        assert_eq!(
            abs_release.blockmap_url.as_deref(),
            Some(
                "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_2.0.0_aarch64.dmg.blockmap"
            )
        );
        assert_eq!(
            abs_release.blockmap_sha256.as_deref(),
            Some(abs_bm_sha.as_str())
        );

        let abs_transport = Arc::new(UrlCapturingTransport {
            manifest_json: abs_manifest_raw,
            artifact_bytes: payload.clone(),
            downloaded_urls: Mutex::new(Vec::new()),
        });
        let abs_installer = Arc::new(RecordingInstaller::new());
        let abs_engine = UpdaterEngine::new(
            UpdaterConfig::new(
                "1.4.2",
                "https://updates.draki.dev/aarch64-apple-darwin/latest.json",
            )
            .unwrap()
            .with_platform_key("aarch64-apple-darwin"),
            Arc::clone(&abs_transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&abs_installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            abs_engine.check_and_install(),
            Ok(UpdateCheckResult::Available(u)) if u.target_version == Version::new(2, 0, 0)
        ));
        assert_eq!(
            *abs_transport.downloaded_urls.lock().unwrap(),
            vec![
                "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_2.0.0_aarch64.dmg"
            ]
        );
        assert_eq!(
            abs_installer.payloads(),
            vec![(Version::new(2, 0, 0), payload.clone())]
        );

        // 2. Empty `endpoints` -> relative percent-encoded URLs resolved against `UpdaterConfig::endpoint`.
        let out_rel = tmp.path().join("out-rel");
        let dmg_rel = out_rel.join("dmg/Draki Sample_2.0.0_aarch64.dmg");
        fs::create_dir_all(dmg_rel.parent().unwrap()).unwrap();
        fs::write(&dmg_rel, &payload).unwrap();

        let rel_manifest_path = write_update_manifest(
            &make_opts(out_rel, Vec::new()),
            &[BundleArtifact {
                format: BundleFormat::Dmg,
                path: dmg_rel.clone(),
                notes: Vec::new(),
            }],
        )
        .expect("draki-bundler write_update_manifest (empty endpoints) must succeed");

        let rel_bm_sha = compute_sha256_hex(
            &fs::read(format!("{}.blockmap", dmg_rel.display())).expect("read relative blockmap"),
        );
        let rel_manifest_raw = fs::read_to_string(&rel_manifest_path).unwrap();
        let parsed_rel = UpdateManifest::from_json(&rel_manifest_raw)
            .expect("relative draki-bundler manifest must deserialize cleanly");
        let rel_release = &parsed_rel.platforms["aarch64-apple-darwin"];
        assert_eq!(rel_release.url, "dmg/Draki%20Sample_2.0.0_aarch64.dmg");
        assert_eq!(
            rel_release.blockmap_url.as_deref(),
            Some("dmg/Draki%20Sample_2.0.0_aarch64.dmg.blockmap")
        );
        assert_eq!(
            rel_release.blockmap_sha256.as_deref(),
            Some(rel_bm_sha.as_str())
        );

        let rel_transport = Arc::new(UrlCapturingTransport {
            manifest_json: rel_manifest_raw,
            artifact_bytes: payload.clone(),
            downloaded_urls: Mutex::new(Vec::new()),
        });
        let rel_installer = Arc::new(RecordingInstaller::new());
        let rel_engine = UpdaterEngine::new(
            UpdaterConfig::new(
                "1.4.2",
                "https://releases.draki.dev/stable/aarch64-apple-darwin/update-manifest.json",
            )
            .unwrap()
            .with_platform_key("aarch64-apple-darwin"),
            Arc::clone(&rel_transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&rel_installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(matches!(
            rel_engine.check_and_install(),
            Ok(UpdateCheckResult::Available(u)) if u.target_version == Version::new(2, 0, 0)
        ));
        assert_eq!(
            *rel_transport.downloaded_urls.lock().unwrap(),
            vec![
                "https://releases.draki.dev/stable/aarch64-apple-darwin/dmg/Draki%20Sample_2.0.0_aarch64.dmg"
            ]
        );
        assert_eq!(
            rel_installer.payloads(),
            vec![(Version::new(2, 0, 0), payload)]
        );
    }

    #[test]
    fn signed_bundler_manifest_verifies_and_rejects_field_tampering() {
        use aws_lc_rs::rand::SystemRandom;
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use draki_bundler::{
            BundleArtifact, BundleConfig, BundleOptions, UpdaterBundleConfig, UpdaterSigningConfig,
            updater::write_update_manifest,
        };
        use draki_runtime::BundleFormat;
        use std::fs;

        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("generate Ed25519 keypair");
        let signing_key =
            Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("parse generated PKCS#8");
        let verifying_key: [u8; 32] = signing_key
            .public_key()
            .as_ref()
            .try_into()
            .expect("Ed25519 public key is 32 bytes");
        let private_key = encode_base64_std(pkcs8.as_ref());

        let tmp = tempfile::TempDir::new().expect("temp dir");
        let artifact = b"signed draki-bundler artifact for updater verification".to_vec();
        let out_dir = tmp.path().join("out");
        let dmg_path = out_dir.join("dmg/Draki_2.0.0_aarch64.dmg");
        fs::create_dir_all(dmg_path.parent().unwrap()).unwrap();
        fs::write(&dmg_path, &artifact).unwrap();

        const PLATFORM: &str = "aarch64-apple-darwin";
        const PUB_DATE: &str = "2026-12-31T00:00:00Z";
        let options = BundleOptions {
            project_dir: tmp.path().to_path_buf(),
            binary_path: tmp.path().join("draki"),
            binary_name: "draki".to_string(),
            out_dir,
            target_triple: PLATFORM.to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::Dmg],
            config: BundleConfig {
                product_name: Some("Draki".to_string()),
                identifier: Some("dev.draki.sample".to_string()),
                version: Some("2.0.0".to_string()),
                updater: UpdaterBundleConfig {
                    enabled: Some(true),
                    endpoints: vec!["https://updates.draki.dev/{{target}}/latest.json".to_string()],
                    channel: Some("stable".to_string()),
                    pubkey: None,
                    pub_date: Some(PUB_DATE.to_string()),
                    flat_asset_urls: None,
                    signing: UpdaterSigningConfig {
                        private_key: Some(private_key),
                    },
                },
                ..BundleConfig::default()
            },
            plugin_metadata: draki_runtime::PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        };
        let manifest_path = write_update_manifest(
            &options,
            &[BundleArtifact {
                format: BundleFormat::Dmg,
                path: dmg_path,
                notes: Vec::new(),
            }],
        )
        .expect("draki-bundler must write a signed update manifest");
        let manifest_raw = fs::read_to_string(&manifest_path).expect("read update-manifest.json");
        let parsed =
            UpdateManifest::from_json(&manifest_raw).expect("updater parses bundler manifest");
        let release = parsed
            .platforms
            .get(PLATFORM)
            .expect("signed platform entry");
        assert!(
            release.manifest_signature.is_some(),
            "bundler must sign the manifest"
        );
        assert!(
            release.signature.is_some(),
            "bundler must sign the artifact"
        );
        assert!(
            release.blockmap_sha256.is_some(),
            "bundler must hash the blockmap"
        );

        let endpoint = "https://updates.draki.dev/aarch64-apple-darwin/latest.json";
        let run_check = |manifest: &str, platform: &str, allow_downgrade: bool| {
            let transport = Arc::new(MockTransport::ok(
                manifest.to_string(),
                artifact.clone(),
                Vec::new(),
            ));
            let mut config = UpdaterConfig::new("1.0.0", endpoint)
                .unwrap()
                .with_platform_key(platform)
                .with_verifying_key(verifying_key);
            if allow_downgrade {
                config = config.with_allow_downgrade(true);
            }
            UpdaterEngine::new(
                config,
                transport,
                Arc::new(RecordingInstaller::new()),
                Arc::new(DummyUpdateListener),
            )
            .check_for_update()
        };

        let installer = Arc::new(RecordingInstaller::new());
        let transport = Arc::new(MockTransport::ok(
            manifest_raw.clone(),
            artifact.clone(),
            Vec::new(),
        ));
        let engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", endpoint)
                .unwrap()
                .with_platform_key(PLATFORM)
                .with_verifying_key(verifying_key),
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        let available = match engine.check_for_update() {
            Ok(UpdateCheckResult::Available(update)) => update,
            other => panic!("signed manifest must offer an update, got {other:?}"),
        };
        engine
            .download_and_install(&available)
            .expect("signed download and install must succeed");
        assert_eq!(
            installer.payloads(),
            vec![(Version::new(2, 0, 0), artifact.clone())]
        );

        let value: serde_json::Value = serde_json::from_str(&manifest_raw).unwrap();
        let mut downgrade = value.clone();
        downgrade["version"] = serde_json::json!("0.9.0");
        assert!(
            matches!(
                run_check(&downgrade.to_string(), PLATFORM, false),
                Err(UpdaterError::DowngradeRejected {
                    ref current,
                    ref target
                }) if current == &Version::new(1, 0, 0) && target == &Version::new(0, 9, 0)
            ),
            "downgraded version must be rejected with DowngradeRejected"
        );
        assert!(
            matches!(
                run_check(&downgrade.to_string(), PLATFORM, true),
                Err(UpdaterError::InvalidSignature(_))
            ),
            "downgrade must fail signature verification even when downgrades are allowed"
        );

        let mut upgraded = value.clone();
        upgraded["version"] = serde_json::json!("3.0.0");
        assert!(matches!(
            run_check(&upgraded.to_string(), PLATFORM, false),
            Err(UpdaterError::InvalidSignature(_))
        ));

        let mut renamed = value.clone();
        let entry = renamed["platforms"]
            .as_object_mut()
            .unwrap()
            .remove(PLATFORM)
            .unwrap();
        renamed["platforms"]
            .as_object_mut()
            .unwrap()
            .insert("x86_64-apple-darwin".to_string(), entry);
        assert!(matches!(
            run_check(&renamed.to_string(), "x86_64-apple-darwin", false),
            Err(UpdaterError::InvalidSignature(_))
        ));

        let mut url_tamper = value.clone();
        url_tamper["platforms"][PLATFORM]["url"] =
            serde_json::json!("https://updates.draki.dev/aarch64-apple-darwin/dmg/tampered.dmg");
        let mut size_tamper = value.clone();
        let size = size_tamper["platforms"][PLATFORM]["size"].as_u64().unwrap();
        size_tamper["platforms"][PLATFORM]["size"] = serde_json::json!(size + 1);
        let mut sha_tamper = value.clone();
        let mut sha = sha_tamper["platforms"][PLATFORM]["sha256"]
            .as_str()
            .unwrap()
            .to_string();
        let flipped = if sha.ends_with('a') { 'b' } else { 'a' };
        sha.pop();
        sha.push(flipped);
        sha_tamper["platforms"][PLATFORM]["sha256"] = serde_json::json!(sha);
        let mut blockmap_tamper = value.clone();
        let mut blockmap_sha = blockmap_tamper["platforms"][PLATFORM]["blockmap_sha256"]
            .as_str()
            .unwrap()
            .to_string();
        let flipped_block = if blockmap_sha.ends_with('0') {
            '1'
        } else {
            '0'
        };
        blockmap_sha.pop();
        blockmap_sha.push(flipped_block);
        blockmap_tamper["platforms"][PLATFORM]["blockmap_sha256"] = serde_json::json!(blockmap_sha);
        let mut date_tamper = value.clone();
        date_tamper["pub_date"] = serde_json::json!("1999-01-01T00:00:00Z");

        let mut blockmap_url_tamper = value.clone();
        blockmap_url_tamper["platforms"][PLATFORM]["blockmap_url"] = serde_json::json!(
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/tampered.dmg.blockmap"
        );
        let mut stripped_manifest_sig = value.clone();
        stripped_manifest_sig["platforms"][PLATFORM]
            .as_object_mut()
            .unwrap()
            .remove("manifest_signature");

        for (label, tampered) in [
            ("url", url_tamper),
            ("size", size_tamper),
            ("sha256", sha_tamper),
            ("blockmap_url", blockmap_url_tamper),
            ("blockmap_sha256", blockmap_tamper),
            ("pub_date", date_tamper),
            ("stripped manifest_signature", stripped_manifest_sig),
        ] {
            assert!(
                matches!(
                    run_check(&tampered.to_string(), PLATFORM, false),
                    Err(UpdaterError::InvalidSignature(_))
                ),
                "tampered {label} must be rejected by manifest signature verification"
            );
        }
    }

    #[test]
    fn mock_from_hub_and_public_mocks_handle_check_and_install_events() {
        use draki_runtime::mock_io::{MockIoSeed, UpdaterMockState, install_scoped};
        use std::collections::HashMap;

        let artifact = b"abc".to_vec();
        let artifact_url = "https://releases.draki.dev/app-v2.tar.gz";
        let manifest_json = build_manifest_json_with_sha(
            "2.0.0",
            "aarch64-apple-darwin",
            artifact_url,
            NIST_SHA256_ABC,
            artifact.len() as u64,
        );

        let mut artifacts = HashMap::new();
        artifacts.insert(artifact_url.to_string(), "abc".to_string());
        let hub = Arc::new(MockIoHub::from_seed(MockIoSeed {
            updater: UpdaterMockState {
                manifest_json: Some(manifest_json.clone()),
                artifacts,
                installed_versions: Vec::new(),
            },
            ..Default::default()
        }));
        let _guard = install_scoped(Arc::clone(&hub));

        let config = UpdaterConfig::new("1.5.0", "https://releases.draki.dev/latest.json")
            .unwrap()
            .with_platform_key("aarch64-apple-darwin");
        let plugin = UpdaterPlugin::mock_from_hub(config.clone(), Arc::clone(&hub));

        let mut host = AppLifecycle::with_target_and_capacity(
            "MockUpdater",
            "dev.draki.mockupdater",
            EngineKind::Iced,
            TargetPlatform::Macos,
            32,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "check_and_install",
            "",
        )));
        let events = recv_plugin_events_until(&cmd_rx, "installed");
        let expected_full_sequence = vec![
            (
                "checking".to_string(),
                serde_json::json!({ "endpoint": "https://releases.draki.dev/latest.json" }),
            ),
            (
                "available".to_string(),
                serde_json::json!({
                    "current_version": "1.5.0",
                    "target_version": "2.0.0",
                    "platform": "aarch64-apple-darwin",
                }),
            ),
            (
                "progress".to_string(),
                serde_json::json!({ "downloaded_bytes": 3, "total_bytes": 3 }),
            ),
            (
                "verified".to_string(),
                serde_json::json!({ "version": "2.0.0", "sha256": NIST_SHA256_ABC }),
            ),
            (
                "installed".to_string(),
                serde_json::json!({ "version": "2.0.0" }),
            ),
        ];
        assert_eq!(events, expected_full_sequence);

        let update = AvailableUpdate {
            current_version: Version::new(1, 5, 0),
            target_version: Version::new(2, 0, 0),
            notes: "Performance improvements".to_string(),
            pub_date: Some("2026-12-26T00:00:00Z".to_string()),
            platform_key: "aarch64-apple-darwin".to_string(),
            release: PlatformRelease {
                url: artifact_url.to_string(),
                sha256: NIST_SHA256_ABC.to_string(),
                size: artifact.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            },
        };
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "download_and_install",
            serde_json::to_string(&update).unwrap(),
        )));
        let dl_events = recv_plugin_events_until(&cmd_rx, "installed");
        assert_eq!(
            dl_events,
            vec![
                (
                    "progress".to_string(),
                    serde_json::json!({ "downloaded_bytes": 3, "total_bytes": 3 }),
                ),
                (
                    "verified".to_string(),
                    serde_json::json!({ "version": "2.0.0", "sha256": NIST_SHA256_ABC }),
                ),
                (
                    "installed".to_string(),
                    serde_json::json!({ "version": "2.0.0" }),
                ),
            ],
            "explicit AvailableUpdate payload must skip manifest fetch (`checking`/`available`)"
        );

        // Whitespace-only download_and_install payload falls back to full check_and_install.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "download_and_install",
            "   ",
        )));
        let empty_payload_events = recv_plugin_events_until(&cmd_rx, "installed");
        assert_eq!(empty_payload_events, expected_full_sequence);

        // Invalid download_and_install payload emits a specific error event instead of panicking.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "download_and_install",
            "{not-valid-json",
        )));
        let err_events = recv_plugin_events_until(&cmd_rx, "error");
        assert_eq!(err_events.len(), 1);
        let err_msg = err_events[0].1["error"]
            .as_str()
            .expect("error payload must carry string `error` field");
        assert!(
            err_msg.contains("invalid download_and_install payload"),
            "expected malformed payload error, got: {err_msg}"
        );

        host.shutdown();
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );
        assert_eq!(
            hub.updater_snapshot().installed_versions,
            vec!["2.0.0", "2.0.0", "2.0.0"]
        );
        let journal = hub.journal();
        assert_eq!(
            journal
                .iter()
                .filter(|e| e.plugin == "updater" && e.op == "fetch_manifest")
                .count(),
            2,
            "only check_and_install and empty-payload download_and_install should fetch manifest"
        );
        assert_eq!(
            journal
                .iter()
                .filter(|e| e.plugin == "updater" && e.op == "fetch_artifact")
                .count(),
            3
        );
        assert_eq!(
            journal
                .iter()
                .filter(|e| e.plugin == "updater" && e.op == "install")
                .count(),
            3
        );
        for pair in journal.windows(2) {
            assert!(pair[0].seq < pair[1].seq);
        }

        // Verify promoted public MockUpdateTransport and RecordingUpdateInstaller types.
        let transport = Arc::new(MockUpdateTransport::ok(
            manifest_json,
            artifact.clone(),
            vec![],
        ));
        let installer = Arc::new(RecordingUpdateInstaller::new());
        let engine = UpdaterEngine::new(
            config,
            Arc::clone(&transport) as Arc<dyn UpdateTransport>,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );
        assert!(engine.check_and_install().is_ok());
        assert_eq!(transport.fetch_count(), 1);
        assert_eq!(transport.download_count(), 1);
        assert_eq!(installer.call_count(), 1);
        assert_eq!(
            installer.payloads(),
            vec![(Version::new(2, 0, 0), artifact)]
        );
    }
    #[test]
    fn on_event_offloads_blocking_download_to_background_worker_without_freezing_caller() {
        struct LatchTransport {
            manifest_json: String,
            artifact_bytes: Vec<u8>,
            entered_tx: Mutex<Option<std::sync::mpsc::SyncSender<()>>>,
            release_rx: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
        }

        impl UpdateTransport for LatchTransport {
            fn fetch_manifest(&self, _endpoint: &Url) -> Result<String, UpdaterError> {
                Ok(self.manifest_json.clone())
            }

            fn download_artifact(
                &self,
                _url: &Url,
                on_progress: &dyn Fn(UpdateProgress),
            ) -> Result<Vec<u8>, UpdaterError> {
                let entered = {
                    self.entered_tx
                        .lock()
                        .expect("entered_tx mutex poisoned")
                        .take()
                };
                if let Some(tx) = entered {
                    let _ = tx.send(());
                }
                let release = {
                    self.release_rx
                        .lock()
                        .expect("release_rx mutex poisoned")
                        .take()
                };
                if let Some(rx) = release {
                    rx.recv_timeout(std::time::Duration::from_secs(5))
                        .expect("caller thread must not be blocked while download_artifact waits");
                }
                let total = self.artifact_bytes.len() as u64;
                on_progress(UpdateProgress {
                    downloaded_bytes: total,
                    total_bytes: total,
                });
                Ok(self.artifact_bytes.clone())
            }
        }

        let payload = b"abc".to_vec();
        let endpoint = UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
            .expect("valid https config")
            .with_platform_key("aarch64-apple-darwin");
        let manifest_json = build_manifest_json_with_sha(
            "2.0.0",
            "aarch64-apple-darwin",
            "app-v2.tar.gz",
            NIST_SHA256_ABC,
            payload.len() as u64,
        );
        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);

        let transport = Arc::new(LatchTransport {
            manifest_json,
            artifact_bytes: payload.clone(),
            entered_tx: Mutex::new(Some(entered_tx)),
            release_rx: Mutex::new(Some(release_rx)),
        });
        let installer = Arc::new(RecordingInstaller::new());
        let engine = Arc::new(UpdaterEngine::new(
            endpoint,
            transport,
            Arc::clone(&installer) as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "AsyncUpdater",
            "dev.draki.asyncupdater",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            128,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(UpdaterPlugin::new(engine)).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "check_and_install",
            "",
        )));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("background worker must enter download_artifact");

        // Saturate the bounded worker queue while the worker is parked on the latch; the
        // (UPDATER_WORKER_QUEUE_CAPACITY + 1)-th job must fail fast with a queue-full error event.
        for _ in 0..UPDATER_WORKER_QUEUE_CAPACITY {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "download_and_install",
                "{bad",
            )));
        }
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "check",
            "",
        )));
        let pre_release_err = recv_plugin_events_until(&cmd_rx, "error");
        let pre_kinds: Vec<&str> = pre_release_err.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(pre_kinds, vec!["checking", "available", "error"]);
        assert!(
            pre_release_err[2].1["error"]
                .as_str()
                .is_some_and(|m| m.contains("updater background worker queue is full")),
            "expected queue-full transport error, got: {}",
            pre_release_err[2].1
        );

        release_tx.send(()).unwrap();

        let post_release = recv_plugin_events_until(&cmd_rx, "installed");
        let post_kinds: Vec<&str> = post_release.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(post_kinds, vec!["progress", "verified", "installed"]);
        for _ in 0..UPDATER_WORKER_QUEUE_CAPACITY {
            let queued_err = recv_plugin_events_until(&cmd_rx, "error");
            assert_eq!(queued_err.len(), 1);
        }
        assert_eq!(installer.call_count(), 1);

        // Drop `host` after post-shutdown dispatch so `UpdaterPlugin::drop` joins any erroneously
        // spawned worker thread before `installer.call_count()` is asserted.
        host.shutdown();
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "check_and_install",
            "",
        )));
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );
        drop(host);
        assert_eq!(installer.call_count(), 1);
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Disconnected),
            "dropping host must drop the last AppHandle with zero leaked background senders"
        );
    }
}
