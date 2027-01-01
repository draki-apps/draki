#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::fs::{self, OpenOptions};
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{
    ALL_TARGETS, DESKTOP_TARGETS, EngineKind, GUI_ENGINES, NATIVE_GUI_ENGINES, TargetPlatform,
    validate_app_id,
};
use serde::{Deserialize, Serialize};

use crate::WindowError;

#[cfg(not(target_arch = "wasm32"))]
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Key prefix used by [`WebWindowStateStore`] inside browser `localStorage`.
pub const WEB_STORAGE_KEY_PREFIX: &str = "draki:window:";

/// Platform-native window backdrop vibrancy/blur material.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VibrancyEffect {
    #[default]
    None,
    HudWindow,
    Sidebar,
    Mica,
    Acrylic,
    Blur,
}

/// Serializable window geometry, chrome flags, and vibrancy settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub x: Option<f32>,
    #[serde(default)]
    pub y: Option<f32>,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default = "default_decorations")]
    pub decorations: bool,
    #[serde(default)]
    pub vibrancy: VibrancyEffect,
}

fn default_decorations() -> bool {
    true
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 820.0,
            x: None,
            y: None,
            maximized: false,
            always_on_top: false,
            decorations: true,
            vibrancy: VibrancyEffect::None,
        }
    }
}

impl WindowState {
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    pub fn with_position(mut self, x: f32, y: f32) -> Self {
        self.x = Some(x);
        self.y = Some(y);
        self
    }

    pub fn with_maximized(mut self, maximized: bool) -> Self {
        self.maximized = maximized;
        self
    }

    pub fn with_always_on_top(mut self, always_on_top: bool) -> Self {
        self.always_on_top = always_on_top;
        self
    }

    pub fn with_decorations(mut self, decorations: bool) -> Self {
        self.decorations = decorations;
        self
    }

    pub fn with_vibrancy(mut self, vibrancy: VibrancyEffect) -> Self {
        self.vibrancy = vibrancy;
        self
    }

    /// Validates that dimensions are finite and strictly positive, and coordinates are complete and finite.
    pub fn validate(&self) -> Result<(), WindowError> {
        validate_dimensions(self.width, self.height)?;
        match (self.x, self.y) {
            (Some(x), Some(y)) => validate_position(x, y),
            (None, None) => Ok(()),
            (Some(_), None) | (None, Some(_)) => Err(WindowError::IncompletePosition),
        }
    }
}

pub(crate) fn validate_dimensions(width: f32, height: f32) -> Result<(), WindowError> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(WindowError::InvalidDimensions { width, height });
    }
    Ok(())
}

pub(crate) fn validate_position(x: f32, y: f32) -> Result<(), WindowError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(WindowError::InvalidPosition { x, y });
    }
    Ok(())
}

/// Persistence backend for storing and restoring [`WindowState`].
pub trait WindowStateStore: Send + Sync {
    fn load(&self) -> Result<Option<WindowState>, WindowError>;
    fn save(&self, state: &WindowState) -> Result<(), WindowError>;

    /// Declares the target platforms supported by this state store.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this state store.
    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }
}

impl<S: WindowStateStore + ?Sized> WindowStateStore for Arc<S> {
    fn load(&self) -> Result<Option<WindowState>, WindowError> {
        (**self).load()
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        (**self).save(state)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        (**self).supported_engines()
    }
}

/// JSON file-backed [`WindowStateStore`] using atomic temp-file write + rename.
#[derive(Debug, Clone)]
pub struct FileWindowStateStore {
    path: PathBuf,
}

impl FileWindowStateStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Resolves a per-application window state file under the OS user state/data directory.
    pub fn for_app(app_id: &str) -> Result<Self, WindowError> {
        let trimmed = app_id.trim();
        if !is_valid_app_id(app_id, trimmed) {
            return Err(WindowError::InvalidAppId {
                app_id: app_id.to_string(),
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            Err(WindowError::FileStoreUnsupportedOnWasm)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let base_dir = resolve_user_state_dir()?;
            Ok(Self::new(base_dir.join(trimmed).join("window-state.json")))
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn is_valid_app_id(raw: &str, trimmed: &str) -> bool {
    validate_app_id(raw).is_ok() && raw == trimmed
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_user_state_dir() -> Result<PathBuf, WindowError> {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|home| {
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
            })
            .ok_or(WindowError::StateDirUnavailable)
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .ok_or(WindowError::StateDirUnavailable)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(xdg));
        }
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".local").join("state"))
            .ok_or(WindowError::StateDirUnavailable)
    }
}

impl WindowStateStore for FileWindowStateStore {
    fn load(&self) -> Result<Option<WindowState>, WindowError> {
        #[cfg(target_arch = "wasm32")]
        {
            Err(WindowError::FileStoreUnsupportedOnWasm)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let raw = match fs::read_to_string(&self.path) {
                Ok(content) => content,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(source) => {
                    return Err(WindowError::Io {
                        path: self.path.clone(),
                        source,
                    });
                }
            };
            let state: WindowState = serde_json::from_str(&raw)?;
            state.validate()?;
            Ok(Some(state))
        }
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        state.validate()?;
        #[cfg(target_arch = "wasm32")]
        {
            Err(WindowError::FileStoreUnsupportedOnWasm)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let payload = serde_json::to_vec_pretty(state)?;

            let parent = match self.path.parent() {
                Some(dir) if !dir.as_os_str().is_empty() => dir,
                _ => Path::new("."),
            };
            fs::create_dir_all(parent).map_err(|source| WindowError::Io {
                path: parent.to_path_buf(),
                source,
            })?;

            let file_name = self
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("window-state.json");
            let nonce = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp_path = parent.join(format!(".{file_name}.{}.{nonce}.tmp", std::process::id()));

            let cleanup = scopeguard::guard(tmp_path.clone(), |orphan| {
                let _ = fs::remove_file(orphan);
            });

            {
                let mut tmp_file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp_path)
                    .map_err(|source| WindowError::Io {
                        path: tmp_path.clone(),
                        source,
                    })?;
                tmp_file
                    .write_all(&payload)
                    .and_then(|()| tmp_file.sync_all())
                    .map_err(|source| WindowError::Io {
                        path: tmp_path.clone(),
                        source,
                    })?;
            }

            // Same-directory rename replaces the target atomically on POSIX and Windows.
            fs::rename(&tmp_path, &self.path).map_err(|source| WindowError::Io {
                path: self.path.clone(),
                source,
            })?;

            // Rename succeeded; defuse orphan cleanup so we do not attempt to unlink tmp_path.
            let _ = scopeguard::ScopeGuard::into_inner(cleanup);
            Ok(())
        }
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

/// Browser `localStorage`-backed [`WindowStateStore`] on `wasm32`, keyed by
/// `"draki:window:<app_id>"`.
///
/// On non-`wasm32` targets, stores serialized JSON payloads in a thread-safe in-memory map so
/// web persistence flows can be exercised deterministically in native unit tests.
#[derive(Debug, Clone)]
pub struct WebWindowStateStore {
    storage_key: String,
    #[cfg(not(target_arch = "wasm32"))]
    entries: Arc<Mutex<BTreeMap<String, String>>>,
}

impl WebWindowStateStore {
    /// Creates a web window state store for `app_id`, validating identifier safety.
    pub fn new(app_id: &str) -> Result<Self, WindowError> {
        let trimmed = app_id.trim();
        if !is_valid_app_id(app_id, trimmed) {
            return Err(WindowError::InvalidAppId {
                app_id: app_id.to_string(),
            });
        }
        Ok(Self {
            storage_key: format!("{WEB_STORAGE_KEY_PREFIX}{trimmed}"),
            #[cfg(not(target_arch = "wasm32"))]
            entries: Arc::new(Mutex::new(BTreeMap::new())),
        })
    }

    /// Returns the full `localStorage` key (`"draki:window:<app_id>"`).
    pub fn storage_key(&self) -> &str {
        &self.storage_key
    }
}

#[cfg(target_arch = "wasm32")]
fn browser_local_storage(operation: &'static str) -> Result<web_sys::Storage, WindowError> {
    let window = web_sys::window().ok_or_else(|| WindowError::WebStorage {
        operation,
        reason: "browser window is unavailable".to_string(),
    })?;
    window
        .local_storage()
        .map_err(|err| WindowError::WebStorage {
            operation,
            reason: format!("{err:?}"),
        })?
        .ok_or_else(|| WindowError::WebStorage {
            operation,
            reason: "window.localStorage is unavailable".to_string(),
        })
}

impl WindowStateStore for WebWindowStateStore {
    fn load(&self) -> Result<Option<WindowState>, WindowError> {
        #[cfg(target_arch = "wasm32")]
        let raw = {
            let storage = browser_local_storage("load")?;
            storage
                .get_item(&self.storage_key)
                .map_err(|err| WindowError::WebStorage {
                    operation: "load",
                    reason: format!("{err:?}"),
                })?
        };

        #[cfg(not(target_arch = "wasm32"))]
        let raw = {
            let guard = self
                .entries
                .lock()
                .expect("web window state store mutex poisoned");
            guard.get(&self.storage_key).cloned()
        };

        let Some(json) = raw else {
            return Ok(None);
        };
        let state: WindowState = serde_json::from_str(&json)?;
        state.validate()?;
        Ok(Some(state))
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        state.validate()?;
        let payload = serde_json::to_string(state)?;

        #[cfg(target_arch = "wasm32")]
        {
            let storage = browser_local_storage("save")?;
            storage
                .set_item(&self.storage_key, &payload)
                .map_err(|err| WindowError::WebStorage {
                    operation: "save",
                    reason: format!("{err:?}"),
                })?;
            Ok(())
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut guard = self
                .entries
                .lock()
                .expect("web window state store mutex poisoned");
            guard.insert(self.storage_key.clone(), payload);
            Ok(())
        }
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }
}

/// Thread-safe in-memory [`WindowStateStore`] suitable for tests and ephemeral hosts.
#[derive(Debug, Default)]
pub struct InMemoryWindowStateStore {
    state: Mutex<Option<WindowState>>,
}

impl InMemoryWindowStateStore {
    pub fn new(initial: Option<WindowState>) -> Result<Self, WindowError> {
        if let Some(ref state) = initial {
            state.validate()?;
        }
        Ok(Self {
            state: Mutex::new(initial),
        })
    }
}

impl WindowStateStore for InMemoryWindowStateStore {
    fn load(&self) -> Result<Option<WindowState>, WindowError> {
        let snapshot = {
            let guard = self
                .state
                .lock()
                .expect("in-memory window state store mutex poisoned");
            guard.clone()
        };
        if let Some(ref state) = snapshot {
            state.validate()?;
        }
        Ok(snapshot)
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        state.validate()?;
        let mut guard = self
            .state
            .lock()
            .expect("in-memory window state store mutex poisoned");
        *guard = Some(state.clone());
        Ok(())
    }
}

/// [`WindowStateStore`] backed by [`MockIoHub`] (`window_load_state` / `window_save_state`).
#[derive(Debug, Clone)]
pub struct MockIoWindowStateStore {
    hub: Arc<MockIoHub>,
}

impl MockIoWindowStateStore {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl WindowStateStore for MockIoWindowStateStore {
    fn load(&self) -> Result<Option<WindowState>, WindowError> {
        let Some(raw) = self.hub.window_load_state() else {
            return Ok(None);
        };
        let state: WindowState = serde_json::from_str(&raw)?;
        state.validate()?;
        Ok(Some(state))
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        state.validate()?;
        let payload = serde_json::to_string(state)?;
        self.hub.window_save_state(&payload);
        Ok(())
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }
}

/// Shared handle allowing the host loop to update the live [`WindowState`] persisted on shutdown.
#[derive(Debug, Clone)]
pub struct WindowStateTracker {
    state: Arc<Mutex<WindowState>>,
}

impl WindowStateTracker {
    pub(crate) fn new(initial: WindowState) -> Self {
        Self {
            state: Arc::new(Mutex::new(initial)),
        }
    }

    pub fn snapshot(&self) -> WindowState {
        let guard = self
            .state
            .lock()
            .expect("window state tracker mutex poisoned");
        guard.clone()
    }

    pub fn replace(&self, next: WindowState) -> Result<(), WindowError> {
        next.validate()?;
        let mut guard = self
            .state
            .lock()
            .expect("window state tracker mutex poisoned");
        *guard = next;
        Ok(())
    }

    pub fn update<F>(&self, mutate: F) -> Result<(), WindowError>
    where
        F: FnOnce(&mut WindowState),
    {
        let mut guard = self
            .state
            .lock()
            .expect("window state tracker mutex poisoned");
        let mut candidate = guard.clone();
        mutate(&mut candidate);
        candidate.validate()?;
        *guard = candidate;
        Ok(())
    }
}
