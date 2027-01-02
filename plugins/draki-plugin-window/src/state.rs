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
use draki_runtime::sync::lock_or_recover;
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

/// Minimum clamped window dimension in logical pixels (prevents sub-pixel 0x0 rounding).
pub const MIN_WINDOW_DIMENSION: f32 = 1.0;

/// Maximum clamped window dimension in logical pixels (prevents swapchain/integer overflow).
pub const MAX_WINDOW_DIMENSION: f32 = 32_768.0;

/// Maximum absolute window coordinate in logical pixels (prevents integer overflow).
pub const MAX_WINDOW_POSITION: f32 = 65_536.0;

/// Maximum sanitized window title length in Unicode scalar values.
pub const MAX_WINDOW_TITLE_CHARS: usize = 512;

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

    /// Validates and returns a copy with dimensions and coordinates clamped to safe OS bounds.
    pub fn normalized(&self) -> Result<Self, WindowError> {
        let (width, height) = clamp_dimensions(self.width, self.height)?;
        let (x, y) = match (self.x, self.y) {
            (Some(px), Some(py)) => {
                let (cx, cy) = clamp_position(px, py)?;
                (Some(cx), Some(cy))
            }
            (None, None) => (None, None),
            (Some(_), None) | (None, Some(_)) => return Err(WindowError::IncompletePosition),
        };
        Ok(Self {
            width,
            height,
            x,
            y,
            ..self.clone()
        })
    }
}

pub(crate) fn validate_dimensions(width: f32, height: f32) -> Result<(), WindowError> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(WindowError::InvalidDimensions { width, height });
    }
    Ok(())
}

pub(crate) fn clamp_dimensions(width: f32, height: f32) -> Result<(f32, f32), WindowError> {
    validate_dimensions(width, height)?;
    Ok((
        width.clamp(MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION),
        height.clamp(MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION),
    ))
}

pub(crate) fn validate_position(x: f32, y: f32) -> Result<(), WindowError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(WindowError::InvalidPosition { x, y });
    }
    Ok(())
}

pub(crate) fn clamp_position(x: f32, y: f32) -> Result<(f32, f32), WindowError> {
    validate_position(x, y)?;
    Ok((
        x.clamp(-MAX_WINDOW_POSITION, MAX_WINDOW_POSITION),
        y.clamp(-MAX_WINDOW_POSITION, MAX_WINDOW_POSITION),
    ))
}

/// Sanitizes a window title by replacing control whitespace (`\r`, `\n`, `\t`) with ASCII spaces,
/// stripping NUL/control characters and BiDi directional overrides, and capping length.
pub fn sanitize_window_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_WINDOW_TITLE_CHARS));
    let mut count = 0usize;
    for ch in raw.chars() {
        if count >= MAX_WINDOW_TITLE_CHARS {
            break;
        }
        match ch {
            '\r' | '\n' | '\t' => {
                out.push(' ');
                count += 1;
            }
            c if c.is_control() || is_bidi_control(c) => {}
            c => {
                out.push(c);
                count += 1;
            }
        }
    }
    out
}

fn is_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}')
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
            Ok(Some(state.normalized()?))
        }
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        let normalized = state.normalized()?;
        #[cfg(target_arch = "wasm32")]
        {
            let _ = normalized;
            Err(WindowError::FileStoreUnsupportedOnWasm)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let payload = serde_json::to_vec_pretty(&normalized)?;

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
            let guard = lock_or_recover(&self.entries);
            guard.get(&self.storage_key).cloned()
        };

        let Some(json) = raw else {
            return Ok(None);
        };
        let state: WindowState = serde_json::from_str(&json)?;
        Ok(Some(state.normalized()?))
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        let normalized = state.normalized()?;
        let payload = serde_json::to_string(&normalized)?;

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
            let mut guard = lock_or_recover(&self.entries);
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
        let normalized = match initial {
            Some(state) => Some(state.normalized()?),
            None => None,
        };
        Ok(Self {
            state: Mutex::new(normalized),
        })
    }
}

impl WindowStateStore for InMemoryWindowStateStore {
    fn load(&self) -> Result<Option<WindowState>, WindowError> {
        let snapshot = {
            let guard = lock_or_recover(&self.state);
            guard.clone()
        };
        match snapshot {
            Some(state) => Ok(Some(state.normalized()?)),
            None => Ok(None),
        }
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        let normalized = state.normalized()?;
        let mut guard = lock_or_recover(&self.state);
        *guard = Some(normalized);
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
        Ok(Some(state.normalized()?))
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        let normalized = state.normalized()?;
        let payload = serde_json::to_string(&normalized)?;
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
        lock_or_recover(&self.state).clone()
    }

    pub fn replace(&self, next: WindowState) -> Result<(), WindowError> {
        let normalized = next.normalized()?;
        let mut guard = lock_or_recover(&self.state);
        *guard = normalized;
        Ok(())
    }

    pub fn update<F>(&self, mutate: F) -> Result<(), WindowError>
    where
        F: FnOnce(&mut WindowState),
    {
        let mut candidate = self.snapshot();
        mutate(&mut candidate);
        let normalized = candidate.normalized()?;
        let mut guard = lock_or_recover(&self.state);
        *guard = normalized;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_mutexes_recover_cleanly_in_stores_and_tracker() {
        let mem_store =
            Arc::new(InMemoryWindowStateStore::new(Some(WindowState::default())).unwrap());
        {
            let poisoned_ref = Arc::clone(&mem_store);
            let _ = std::thread::spawn(move || {
                let _g = poisoned_ref.state.lock().unwrap();
                panic!("poison in-memory store");
            })
            .join();
        }
        assert!(mem_store.state.lock().is_err());
        assert_eq!(mem_store.load().unwrap(), Some(WindowState::default()));
        mem_store
            .save(&WindowState::default().with_size(800.0, 600.0))
            .unwrap();
        assert_eq!(mem_store.load().unwrap().unwrap().width, 800.0);

        let web_store = WebWindowStateStore::new("dev.draki.poison-web").unwrap();
        {
            let entries = Arc::clone(&web_store.entries);
            let _ = std::thread::spawn(move || {
                let _g = entries.lock().unwrap();
                panic!("poison web store");
            })
            .join();
        }
        assert!(web_store.entries.lock().is_err());
        web_store
            .save(&WindowState::default().with_size(960.0, 540.0))
            .unwrap();
        assert_eq!(web_store.load().unwrap().unwrap().width, 960.0);

        let tracker = WindowStateTracker::new(WindowState::default());
        {
            let state_arc = Arc::clone(&tracker.state);
            let _ = std::thread::spawn(move || {
                let _g = state_arc.lock().unwrap();
                panic!("poison tracker");
            })
            .join();
        }
        assert!(tracker.state.lock().is_err());
        assert_eq!(tracker.snapshot().width, 1280.0);
        tracker.update(|s| s.width = 1024.0).unwrap();
        assert_eq!(tracker.snapshot().width, 1024.0);
    }
}
