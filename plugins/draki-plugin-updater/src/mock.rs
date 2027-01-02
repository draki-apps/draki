//! Reusable mock and Mock IO-backed updater transports and installers.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::MockIoHub;
use semver::Version;
use url::Url;

use crate::{AvailableUpdate, UpdateInstaller, UpdateProgress, UpdateTransport, UpdaterError};

/// Deterministic in-memory [`UpdateTransport`] for tests and offline verification.
pub struct MockUpdateTransport {
    manifest_result: Result<String, String>,
    artifact_result: Result<Vec<u8>, String>,
    blockmap_result: Option<Result<Vec<u8>, String>>,
    progress_chunks: Vec<UpdateProgress>,
    fetch_calls: AtomicUsize,
    download_calls: AtomicUsize,
}

impl MockUpdateTransport {
    /// Creates a transport returning `manifest_json` and `artifact_bytes`, emitting `progress_chunks`.
    pub fn ok(
        manifest_json: impl Into<String>,
        artifact_bytes: Vec<u8>,
        progress_chunks: Vec<UpdateProgress>,
    ) -> Self {
        Self {
            manifest_result: Ok(manifest_json.into()),
            artifact_result: Ok(artifact_bytes),
            blockmap_result: None,
            progress_chunks,
            fetch_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
        }
    }

    /// Configures a failing manifest response.
    pub fn with_manifest_error(mut self, message: impl Into<String>) -> Self {
        self.manifest_result = Err(message.into());
        self
    }

    /// Configures a failing artifact download response.
    pub fn with_download_error(mut self, message: impl Into<String>) -> Self {
        self.artifact_result = Err(message.into());
        self
    }

    /// Configures an optional blockmap payload returned from `download_blockmap`.
    pub fn with_blockmap(mut self, bytes: Vec<u8>) -> Self {
        self.blockmap_result = Some(Ok(bytes));
        self
    }

    /// Returns how many times [`UpdateTransport::fetch_manifest`] was invoked.
    pub fn fetch_count(&self) -> usize {
        self.fetch_calls.load(Ordering::SeqCst)
    }

    /// Returns how many times [`UpdateTransport::download_artifact`] was invoked.
    pub fn download_count(&self) -> usize {
        self.download_calls.load(Ordering::SeqCst)
    }
}

impl UpdateTransport for MockUpdateTransport {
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

    fn download_blockmap(&self, _url: &Url) -> Result<Vec<u8>, UpdaterError> {
        match &self.blockmap_result {
            Some(result) => result.clone().map_err(UpdaterError::Transport),
            None => Err(UpdaterError::DifferentialUnavailable(
                "blockmap download not configured on MockUpdateTransport".into(),
            )),
        }
    }
}

/// Recording [`UpdateInstaller`] capturing every verified artifact passed to `install_package`.
pub struct RecordingUpdateInstaller {
    calls: AtomicUsize,
    fail_message: Option<String>,
    installed_payloads: Mutex<Vec<(Version, Vec<u8>)>>,
}

impl Default for RecordingUpdateInstaller {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordingUpdateInstaller {
    pub fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            fail_message: None,
            installed_payloads: Mutex::new(Vec::new()),
        }
    }

    pub fn failing(message: impl Into<String>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            fail_message: Some(message.into()),
            installed_payloads: Mutex::new(Vec::new()),
        }
    }

    pub fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn payloads(&self) -> Vec<(Version, Vec<u8>)> {
        self.installed_payloads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl UpdateInstaller for RecordingUpdateInstaller {
    fn install_package(
        &self,
        update: &AvailableUpdate,
        artifact_bytes: &[u8],
    ) -> Result<(), UpdaterError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(msg) = &self.fail_message {
            return Err(UpdaterError::InstallFailed(msg.clone()));
        }
        self.installed_payloads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((update.target_version.clone(), artifact_bytes.to_vec()));
        Ok(())
    }
}

/// [`UpdateTransport`] backed by [`MockIoHub`] (`updater_fetch_manifest` / `updater_fetch_artifact`).
#[derive(Debug, Clone)]
pub struct MockIoUpdateTransport {
    hub: Arc<MockIoHub>,
}

impl MockIoUpdateTransport {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl UpdateTransport for MockIoUpdateTransport {
    fn fetch_manifest(&self, endpoint: &Url) -> Result<String, UpdaterError> {
        self.hub
            .updater_fetch_manifest(endpoint.as_str())
            .ok_or_else(|| {
                UpdaterError::Transport(format!("no mock updater manifest for `{endpoint}`"))
            })
    }

    fn download_artifact(
        &self,
        url: &Url,
        on_progress: &dyn Fn(UpdateProgress),
    ) -> Result<Vec<u8>, UpdaterError> {
        let raw = self
            .hub
            .updater_fetch_artifact(url.as_str())
            .ok_or_else(|| {
                UpdaterError::Transport(format!("no mock updater artifact for `{url}`"))
            })?;
        let bytes = raw.into_bytes();
        let total = bytes.len() as u64;
        on_progress(UpdateProgress {
            downloaded_bytes: total,
            total_bytes: total,
        });
        Ok(bytes)
    }
}

/// [`UpdateInstaller`] backed by [`MockIoHub`] (`updater_install`).
#[derive(Debug, Clone)]
pub struct MockIoUpdateInstaller {
    hub: Arc<MockIoHub>,
}

impl MockIoUpdateInstaller {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl UpdateInstaller for MockIoUpdateInstaller {
    fn install_package(
        &self,
        update: &AvailableUpdate,
        _artifact_bytes: &[u8],
    ) -> Result<(), UpdaterError> {
        self.hub.updater_install(&update.target_version.to_string());
        Ok(())
    }
}
