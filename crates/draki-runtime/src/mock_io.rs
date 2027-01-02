//! Unified deterministic Mock IO layer shared across Draki plugins, unit/BDD tests,
//! and compiled Iced/GPUI binaries.
//!
//! When active, plugins route OS/platform side effects (clipboard, dialogs, notifications,
//! opener, secret store, autostart, screenshots, i18n, tray, menu, global hotkeys,
//! single-instance, updater, window persistence/vibrancy, deep links, and accessibility)
//! through [`MockIoHub`] instead of touching host OS services.
//!
//! # Activation Precedence
//! [`global_hub`] resolves in strict order:
//! 1. Thread-local scoped override installed by [`install_scoped`] (for parallel Rust tests).
//! 2. Explicit process-level override installed by [`set_process_hub`].
//! 3. Lazy process environment detection (non-wasm only): active when `DRAKI_MOCK_IO` is
//!    `"1"`, `"true"`, `"yes"`, or `"on"` (case-insensitive), or when `DRAKI_MOCK_IO_SEED`
//!    is set and non-empty.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::marker::PhantomData;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

/// Default deterministic file path returned when `dialog.pick_file` queue is empty.
pub const DEFAULT_MOCK_PICK_FILE: &str = "/mock/file.txt";
/// Default deterministic file path list returned when `dialog.pick_files` queue is empty.
pub const DEFAULT_MOCK_PICK_FILES: &[&str] = &["/mock/a.txt"];
/// Default deterministic folder path returned when `dialog.pick_folder` queue is empty.
pub const DEFAULT_MOCK_PICK_FOLDER: &str = "/mock/folder";
/// Default deterministic save path returned when `dialog.save_file` queue is empty.
pub const DEFAULT_MOCK_SAVE_FILE: &str = "/mock/save.txt";
/// Default deterministic response returned when `dialog.message` queue is empty.
pub const DEFAULT_MOCK_DIALOG_MESSAGE: &str = "ok";

static PROCESS_HUB: Mutex<Option<Arc<MockIoHub>>> = Mutex::new(None);

#[cfg(not(target_arch = "wasm32"))]
static ENV_HUB: OnceLock<Option<Arc<MockIoHub>>> = OnceLock::new();

thread_local! {
    static SCOPED_HUB: RefCell<Option<Arc<MockIoHub>>> = const { RefCell::new(None) };
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    crate::sync::lock_or_recover(mutex)
}

/// Returns any thread-local scoped [`MockIoHub`] installed on the calling thread.
/// Returns the thread-local [`MockIoHub`] installed via [`install_scoped`], if any.
pub fn scoped_hub() -> Option<Arc<MockIoHub>> {
    SCOPED_HUB.with(|slot| slot.borrow().clone())
}

/// Heterogeneous typed extension map allowing third-party or future plugins to attach
/// mock state to [`MockIoHub`] without adding hardcoded fields inside `draki-runtime`.
#[derive(Default)]
pub struct TypeMap {
    entries: HashMap<std::any::TypeId, Box<dyn std::any::Any + Send + Sync>>,
}

impl std::fmt::Debug for TypeMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypeMap")
            .field("len", &self.entries.len())
            .finish()
    }
}

impl TypeMap {
    /// Creates an empty [`TypeMap`].
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Returns the number of distinct extension types currently stored.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no extension values are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes all stored extension values.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns `true` when an extension of type `T` is present.
    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.entries.contains_key(&std::any::TypeId::of::<T>())
    }

    /// Inserts `value` keyed by `T`, returning any previous value of type `T`.
    pub fn insert<T: Send + Sync + 'static>(&mut self, value: T) -> Option<T> {
        self.entries
            .insert(std::any::TypeId::of::<T>(), Box::new(value))
            .and_then(|prev| prev.downcast::<T>().ok().map(|boxed| *boxed))
    }

    /// Returns a shared reference to the stored extension of type `T`, if present.
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.entries
            .get(&std::any::TypeId::of::<T>())
            .and_then(|boxed| boxed.downcast_ref::<T>())
    }

    /// Returns an exclusive reference to the stored extension of type `T`, if present.
    pub fn get_mut<T: Send + Sync + 'static>(&mut self) -> Option<&mut T> {
        self.entries
            .get_mut(&std::any::TypeId::of::<T>())
            .and_then(|boxed| boxed.downcast_mut::<T>())
    }

    /// Returns a mutable reference to `T`, initializing it with `init` if absent.
    pub fn get_or_insert_with<T: Send + Sync + 'static>(
        &mut self,
        init: impl FnOnce() -> T,
    ) -> &mut T {
        self.entries
            .entry(std::any::TypeId::of::<T>())
            .or_insert_with(|| Box::new(init()))
            .downcast_mut::<T>()
            .expect("TypeMap entry type matches TypeId")
    }

    /// Returns a mutable reference to `T`, initializing it with `T::default()` if absent.
    pub fn entry_or_default<T: Default + Send + Sync + 'static>(&mut self) -> &mut T {
        self.get_or_insert_with(T::default)
    }

    /// Removes and returns the stored extension of type `T`, if present.
    pub fn remove<T: Send + Sync + 'static>(&mut self) -> Option<T> {
        self.entries
            .remove(&std::any::TypeId::of::<T>())
            .and_then(|prev| prev.downcast::<T>().ok().map(|boxed| *boxed))
    }
}

/// RAII guard restoring the previous thread-local [`MockIoHub`] on drop.
pub struct MockIoScopeGuard {
    previous: Option<Arc<MockIoHub>>,
    // Prevent sending the guard to another thread where it would restore the wrong TLS slot.
    _not_send: PhantomData<*const ()>,
}

impl std::fmt::Debug for MockIoScopeGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockIoScopeGuard")
            .field("has_previous", &self.previous.is_some())
            .finish()
    }
}

impl Drop for MockIoScopeGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        SCOPED_HUB.with(|slot| {
            *slot.borrow_mut() = previous;
        });
    }
}

/// Installs `hub` as the active [`MockIoHub`] for the current thread until the returned
/// [`MockIoScopeGuard`] is dropped. Supports nesting in LIFO order.
pub fn install_scoped(hub: Arc<MockIoHub>) -> MockIoScopeGuard {
    let previous = SCOPED_HUB.with(|slot| slot.borrow_mut().replace(hub));
    MockIoScopeGuard {
        previous,
        _not_send: PhantomData,
    }
}

/// Sets or clears the explicit process-level [`MockIoHub`] override.
///
/// Thread-local overrides installed via [`install_scoped`] take precedence over this value.
pub fn set_process_hub(hub: Option<Arc<MockIoHub>>) {
    *lock_unpoisoned(&PROCESS_HUB) = hub;
}

/// Returns the active [`MockIoHub`] according to activation precedence, or `None` when
/// Mock IO is inactive.
pub fn global_hub() -> Option<Arc<MockIoHub>> {
    if let Some(scoped) = scoped_hub() {
        return Some(scoped);
    }
    if let Some(process) = lock_unpoisoned(&PROCESS_HUB).clone() {
        return Some(process);
    }
    env_hub()
}

/// Returns `true` when a [`MockIoHub`] is active for the current execution context.
pub fn is_mock_io_enabled() -> bool {
    global_hub().is_some()
}

#[cfg(not(target_arch = "wasm32"))]
fn env_hub() -> Option<Arc<MockIoHub>> {
    ENV_HUB.get_or_init(init_hub_from_env).clone()
}

#[cfg(target_arch = "wasm32")]
fn env_hub() -> Option<Arc<MockIoHub>> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn is_truthy_env_value(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    let val = std::env::var_os(key)?;
    if val.to_string_lossy().trim().is_empty() {
        return None;
    }
    Some(PathBuf::from(val))
}

#[cfg(not(target_arch = "wasm32"))]
fn init_hub_from_env() -> Option<Arc<MockIoHub>> {
    let enabled_flag = std::env::var("DRAKI_MOCK_IO")
        .ok()
        .is_some_and(|v| is_truthy_env_value(&v));
    let seed_path = non_empty_env_path("DRAKI_MOCK_IO_SEED");

    if !enabled_flag && seed_path.is_none() {
        return None;
    }

    let mut hub = match seed_path {
        Some(path) => match MockIoHub::from_seed_file(&path) {
            Ok(hub) => hub,
            Err(err) => {
                eprintln!(
                    "draki_runtime::mock_io: failed to load DRAKI_MOCK_IO_SEED ({}): {err}; using default seed",
                    path.display()
                );
                MockIoHub::new()
            }
        },
        None => MockIoHub::new(),
    };

    if let Some(journal_path) = non_empty_env_path("DRAKI_MOCK_IO_JOURNAL") {
        hub = hub.with_journal_path(journal_path);
    }
    if let Some(output_dir) = non_empty_env_path("DRAKI_MOCK_IO_DIR") {
        hub = hub.with_output_dir(output_dir);
    }
    if let Some(notification_log) = non_empty_env_path("DRAKI_NOTIFICATION_LOG") {
        hub = hub.with_notification_log_path(notification_log);
    }

    Some(Arc::new(hub))
}

/// Normalizes a plugin identifier to canonical kebab-case (e.g. `"secret_store"` -> `"secret-store"`,
/// `"deep_link"` -> `"deep-link"`), borrowing `plugin` without allocating when already canonical.
pub fn canonical_plugin_name(plugin: &str) -> Cow<'_, str> {
    let trimmed = plugin.trim();
    if trimmed.as_bytes().contains(&b'_') {
        Cow::Owned(trimmed.replace('_', "-"))
    } else {
        Cow::Borrowed(trimmed)
    }
}

/// Canonical monotonic journal record emitted for each mock IO operation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MockIoJournalEntry {
    pub seq: u64,
    pub plugin: String,
    pub op: String,
    pub request: Value,
    pub response: Value,
}

impl MockIoJournalEntry {
    /// Returns [`Self::plugin`] normalized to canonical kebab-case.
    pub fn canonical_plugin(&self) -> Cow<'_, str> {
        canonical_plugin_name(&self.plugin)
    }

    /// Returns `true` when [`Self::plugin`] matches `expected` under canonical kebab-case normalization.
    pub fn matches_plugin(&self, expected: &str) -> bool {
        self.canonical_plugin() == canonical_plugin_name(expected)
    }
}

/// Deterministic clipboard state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardMockState {
    pub text: String,
}

/// Deterministic FIFO dialog response queues.
///
/// Queued `None` (`null` in JSON) explicitly simulates a user cancellation. When a queue
/// is empty, [`MockIoHub`] falls back to deterministic defaults (`DEFAULT_MOCK_*`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DialogMockState {
    pub pick_file: VecDeque<Option<String>>,
    pub pick_files: VecDeque<Option<Vec<String>>>,
    pub pick_folder: VecDeque<Option<String>>,
    pub save_file: VecDeque<Option<String>>,
    pub message: VecDeque<String>,
}

/// Single notification record captured by [`NotificationMockState`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MockNotificationEntry {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urgency: Option<String>,
}

/// Deterministic notification store and optional one-shot failure injector.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationMockState {
    pub sent: Vec<MockNotificationEntry>,
    pub fail_next: Option<String>,
}

/// Deterministic opener state tracking virtual path metadata and opened/revealed targets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenerMockState {
    pub existing_paths: HashSet<String>,
    pub executable_paths: HashSet<String>,
    pub opened_urls: Vec<String>,
    pub opened_paths: Vec<String>,
    pub revealed_paths: Vec<String>,
}

/// Deterministic secret store keyed by `"service::key"` or bare `"key"`.
///
/// Deserializes both `{"entries": {"api_token": "secret"}}` and shorthand flat objects
/// `{"api_token": "secret"}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SecretStoreMockState {
    pub entries: HashMap<String, String>,
}

impl<'de> Deserialize<'de> for SecretStoreMockState {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct SecretStoreVisitor;

        impl<'de> Visitor<'de> for SecretStoreVisitor {
            type Value = SecretStoreMockState;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map of secret entries or an object with an `entries` map")
            }

            fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut entries = HashMap::new();
                while let Some((key, value)) = access.next_entry::<String, Value>()? {
                    if key == "entries"
                        && let Value::Object(nested) = value
                    {
                        for (nested_key, nested_val) in nested {
                            let val_str = nested_val.as_str().ok_or_else(|| {
                                de::Error::custom(format!(
                                    "secret_store.entries.{nested_key} must be a string"
                                ))
                            })?;
                            entries.insert(nested_key, val_str.to_string());
                        }
                        continue;
                    }
                    let val_str = value.as_str().ok_or_else(|| {
                        de::Error::custom(format!("secret_store.{key} must be a string"))
                    })?;
                    entries.insert(key, val_str.to_string());
                }
                Ok(SecretStoreMockState { entries })
            }
        }

        deserializer.deserialize_map(SecretStoreVisitor)
    }
}

/// Deterministic autostart toggle state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutostartMockState {
    pub enabled: bool,
}

/// Deterministic screenshot configuration and capture log.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotMockState {
    pub width: u32,
    pub height: u32,
    pub next_seq: AtomicU64,
    pub captures: Vec<String>,
}

impl Default for ScreenshotMockState {
    fn default() -> Self {
        Self {
            width: 4,
            height: 4,
            next_seq: AtomicU64::new(0),
            captures: Vec::new(),
        }
    }
}

impl Clone for ScreenshotMockState {
    fn clone(&self) -> Self {
        Self {
            width: self.width,
            height: self.height,
            next_seq: AtomicU64::new(self.next_seq.load(Ordering::Relaxed)),
            captures: self.captures.clone(),
        }
    }
}

impl PartialEq for ScreenshotMockState {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.next_seq.load(Ordering::Relaxed) == other.next_seq.load(Ordering::Relaxed)
            && self.captures == other.captures
    }
}

impl Eq for ScreenshotMockState {}

/// Deterministic screenshot image returned by [`MockIoHub::screenshot_capture`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MockScreenshotCapture {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub path: String,
}

/// Deterministic i18n catalog files and system locale state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct I18nMockState {
    pub files: HashMap<String, String>,
    pub system_locale: Option<String>,
}

/// Deterministic system tray tooltip and menu update history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayMockState {
    pub tooltip: Option<String>,
    pub menu_updates: Vec<String>,
}

/// Deterministic native menu registrations and popup invocations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuMockState {
    pub registered_menus: Vec<String>,
    pub popups: Vec<String>,
}

/// Deterministic global hotkey registrations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlobalHotkeyMockState {
    pub registered: Vec<String>,
}

/// Deterministic single-instance lock registry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SingleInstanceMockState {
    pub active_ids: HashSet<String>,
}

/// Deterministic updater manifest, artifact map, and installed version history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdaterMockState {
    pub manifest_json: Option<String>,
    pub artifacts: HashMap<String, String>,
    pub installed_versions: Vec<String>,
}

/// Deterministic window persistence and vibrancy state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowMockState {
    pub initial_state_json: Option<String>,
    pub saved_state_json: Option<String>,
    pub vibrancy_effects: Vec<(String, String)>,
}

/// Deterministic deep-link startup URL queue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeepLinkMockState {
    pub initial_urls: Vec<String>,
}

/// Deterministic accessibility announcements and focus log.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct A11yMockState {
    pub announcements: Vec<(String, String)>,
    pub focused_nodes: Vec<String>,
}

/// Seed configuration deserialized from JSON (e.g. `DRAKI_MOCK_IO_SEED`) to initialize
/// a [`MockIoHub`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MockIoSeed {
    pub clipboard: ClipboardMockState,
    pub dialog: DialogMockState,
    pub notification: NotificationMockState,
    pub opener: OpenerMockState,
    #[serde(alias = "secret-store")]
    pub secret_store: SecretStoreMockState,
    pub autostart: AutostartMockState,
    pub screenshot: ScreenshotMockState,
    pub i18n: I18nMockState,
    pub tray: TrayMockState,
    pub menu: MenuMockState,
    #[serde(alias = "global-hotkey")]
    pub global_hotkey: GlobalHotkeyMockState,
    #[serde(alias = "single-instance")]
    pub single_instance: SingleInstanceMockState,
    pub updater: UpdaterMockState,
    pub window: WindowMockState,
    #[serde(alias = "deep-link")]
    pub deep_link: DeepLinkMockState,
    pub a11y: A11yMockState,
}

/// Thread-safe, zero-OS-side-effect Mock IO hub shared across all Draki plugins.
#[derive(Debug)]
pub struct MockIoHub {
    clipboard: Mutex<Option<String>>,
    dialog: Mutex<DialogMockState>,
    notification: Mutex<NotificationMockState>,
    opener: Mutex<OpenerMockState>,
    secret_store: Mutex<SecretStoreMockState>,
    autostart: Mutex<AutostartMockState>,
    screenshot: Mutex<ScreenshotMockState>,
    i18n: Mutex<I18nMockState>,
    tray: Mutex<TrayMockState>,
    menu: Mutex<MenuMockState>,
    global_hotkey: Mutex<GlobalHotkeyMockState>,
    single_instance: Mutex<SingleInstanceMockState>,
    updater: Mutex<UpdaterMockState>,
    window: Mutex<WindowMockState>,
    deep_link: Mutex<DeepLinkMockState>,
    a11y: Mutex<A11yMockState>,
    extensions: Mutex<TypeMap>,
    journal_seq: AtomicU64,
    journal: Mutex<Vec<MockIoJournalEntry>>,
    #[cfg(not(target_arch = "wasm32"))]
    journal_path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    journal_file_lock: Mutex<()>,
    #[cfg(not(target_arch = "wasm32"))]
    output_dir: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    notification_log_path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    notification_log_lock: Mutex<()>,
}

impl Default for MockIoHub {
    fn default() -> Self {
        Self::new()
    }
}

impl MockIoHub {
    /// Creates an empty [`MockIoHub`] with default deterministic state.
    pub fn new() -> Self {
        Self::from_seed(MockIoSeed::default())
    }

    /// Creates a [`MockIoHub`] initialized from `seed`.
    pub fn from_seed(seed: MockIoSeed) -> Self {
        let initial_clipboard = if seed.clipboard.text.is_empty() {
            None
        } else {
            Some(seed.clipboard.text)
        };
        Self {
            clipboard: Mutex::new(initial_clipboard),
            dialog: Mutex::new(seed.dialog),
            notification: Mutex::new(seed.notification),
            opener: Mutex::new(seed.opener),
            secret_store: Mutex::new(seed.secret_store),
            autostart: Mutex::new(seed.autostart),
            screenshot: Mutex::new(seed.screenshot),
            i18n: Mutex::new(seed.i18n),
            tray: Mutex::new(seed.tray),
            menu: Mutex::new(seed.menu),
            global_hotkey: Mutex::new(seed.global_hotkey),
            single_instance: Mutex::new(seed.single_instance),
            updater: Mutex::new(seed.updater),
            window: Mutex::new(seed.window),
            deep_link: Mutex::new(seed.deep_link),
            a11y: Mutex::new(seed.a11y),
            extensions: Mutex::new(TypeMap::new()),
            journal_seq: AtomicU64::new(0),
            journal: Mutex::new(Vec::new()),
            #[cfg(not(target_arch = "wasm32"))]
            journal_path: None,
            #[cfg(not(target_arch = "wasm32"))]
            journal_file_lock: Mutex::new(()),
            #[cfg(not(target_arch = "wasm32"))]
            output_dir: None,
            #[cfg(not(target_arch = "wasm32"))]
            notification_log_path: None,
            #[cfg(not(target_arch = "wasm32"))]
            notification_log_lock: Mutex::new(()),
        }
    }

    /// Deserializes a [`MockIoSeed`] from JSON and builds a [`MockIoHub`].
    pub fn from_seed_json(json: &str) -> Result<Self, serde_json::Error> {
        let raw: Value = serde_json::from_str(json)?;
        let explicit_clipboard_text = raw
            .get("clipboard")
            .and_then(Value::as_object)
            .and_then(|clip| clip.get("text"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let seed: MockIoSeed = serde_json::from_value(raw)?;
        let hub = Self::from_seed(seed);
        if let Some(explicit) = explicit_clipboard_text {
            *lock_unpoisoned(&hub.clipboard) = Some(explicit);
        }
        Ok(hub)
    }

    /// Reads and deserializes a [`MockIoSeed`] from `path` and builds a [`MockIoHub`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_seed_file(path: impl AsRef<Path>) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path.as_ref())
            .map_err(|err| format!("failed to read seed file: {err}"))?;
        Self::from_seed_json(&raw).map_err(|err| format!("failed to parse seed JSON: {err}"))
    }

    /// Configures a JSONL file path where every [`Self::record_journal`] entry is appended
    /// and flushed immediately.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_journal_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.journal_path = Some(path.into());
        self
    }

    /// Configures a deterministic output directory for file-producing mock operations
    /// (such as screenshots).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_output_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.output_dir = Some(dir.into());
        self
    }

    /// Configures a TSV notification log path (matching `DRAKI_NOTIFICATION_LOG`) to tee
    /// mock notifications alongside the in-memory store and JSONL journal.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_notification_log_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.notification_log_path = Some(path.into());
        self
    }

    /// Returns the configured JSONL journal path, if any.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn journal_path(&self) -> Option<&Path> {
        self.journal_path.as_deref()
    }

    /// Returns the configured deterministic output directory, if any.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn output_dir(&self) -> Option<&Path> {
        self.output_dir.as_deref()
    }

    /// Returns the configured notification log path, if any.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn notification_log_path(&self) -> Option<&Path> {
        self.notification_log_path.as_deref()
    }

    // -------------------------------------------------------------------------
    // Canonical Monotonic Journal
    // -------------------------------------------------------------------------

    /// Appends a monotonic journal entry, optionally writing one flushed JSONL line to
    /// `DRAKI_MOCK_IO_JOURNAL`, and returns its 1-based sequence number.
    pub fn record_journal(&self, plugin: &str, op: &str, request: Value, response: Value) -> u64 {
        let entry = {
            let mut journal = lock_unpoisoned(&self.journal);
            let seq = self.journal_seq.fetch_add(1, Ordering::Relaxed) + 1;
            let entry = MockIoJournalEntry {
                seq,
                plugin: plugin.to_string(),
                op: op.to_string(),
                request,
                response,
            };
            journal.push(entry.clone());
            entry
        };

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = self.journal_path.as_deref()
            && let Ok(line) = serde_json::to_string(&entry)
        {
            let _guard = lock_unpoisoned(&self.journal_file_lock);
            append_line_flushed(path, &line);
        }

        entry.seq
    }

    /// Returns a snapshot of all recorded journal entries in monotonic sequence order.
    pub fn journal(&self) -> Vec<MockIoJournalEntry> {
        lock_unpoisoned(&self.journal).clone()
    }

    /// Returns all journal entries matching `plugin` under canonical kebab-case normalization
    /// (matching e.g. both `"secret-store"` and `"secret_store"`, `"deep-link"` and `"deep_link"`).
    pub fn journal_for_plugin(&self, plugin: &str) -> Vec<MockIoJournalEntry> {
        let expected = canonical_plugin_name(plugin);
        lock_unpoisoned(&self.journal)
            .iter()
            .filter(|entry| entry.canonical_plugin() == expected)
            .cloned()
            .collect()
    }

    /// Clears the in-memory journal buffer. Sequence numbers remain strictly monotonic.
    pub fn clear_journal(&self) {
        lock_unpoisoned(&self.journal).clear();
    }

    // -------------------------------------------------------------------------
    // Clipboard
    // -------------------------------------------------------------------------

    /// Reads the mock clipboard text as `Option<String>` (`None` when unset/cleared,
    /// `Some("")` when an empty string was explicitly written) and journals the operation.
    pub fn clipboard_read_text(&self) -> Option<String> {
        let text = lock_unpoisoned(&self.clipboard).clone();
        self.record_journal("clipboard", "read", json!({}), json!({ "text": text }));
        text
    }

    /// Reads the mock clipboard text (returning `""` when unset) and journals the operation.
    pub fn clipboard_read(&self) -> String {
        self.clipboard_read_text().unwrap_or_default()
    }

    /// Returns a non-journaling `Option<String>` view of the mock clipboard (`None` when
    /// unset/cleared, `Some("")` when an empty string was explicitly written).
    pub fn clipboard_peek_text(&self) -> Option<String> {
        lock_unpoisoned(&self.clipboard).clone()
    }

    /// Returns `true` when text (including an explicit empty string `""`) is currently stored
    /// in the mock clipboard.
    pub fn clipboard_has_text(&self) -> bool {
        lock_unpoisoned(&self.clipboard).is_some()
    }

    /// Writes `text` to the mock clipboard (preserving `Some("")` for empty strings)
    /// and journals the operation.
    pub fn clipboard_write(&self, text: &str) {
        *lock_unpoisoned(&self.clipboard) = Some(text.to_string());
        self.record_journal(
            "clipboard",
            "write",
            json!({ "text": text }),
            json!({ "ok": true }),
        );
    }

    /// Clears the mock clipboard back to `None` and journals the operation.
    pub fn clipboard_clear(&self) {
        *lock_unpoisoned(&self.clipboard) = None;
        self.record_journal("clipboard", "clear", json!({}), json!({ "ok": true }));
    }

    /// Returns a non-journaling snapshot of clipboard state.
    pub fn clipboard_snapshot(&self) -> ClipboardMockState {
        ClipboardMockState {
            text: lock_unpoisoned(&self.clipboard).clone().unwrap_or_default(),
        }
    }

    // -------------------------------------------------------------------------
    // Dialog
    // -------------------------------------------------------------------------

    /// Pops the next `pick_file` response or returns `Some(DEFAULT_MOCK_PICK_FILE)` when empty.
    pub fn dialog_pick_file(&self) -> Option<String> {
        let result = match lock_unpoisoned(&self.dialog).pick_file.pop_front() {
            Some(seeded) => seeded,
            None => Some(DEFAULT_MOCK_PICK_FILE.to_string()),
        };
        self.record_journal("dialog", "pick_file", json!({}), json!({ "path": result }));
        result
    }

    /// Pops the next `pick_files` response or returns `Some(vec![DEFAULT_MOCK_PICK_FILES...])`
    /// when empty.
    pub fn dialog_pick_files(&self) -> Option<Vec<String>> {
        let result = match lock_unpoisoned(&self.dialog).pick_files.pop_front() {
            Some(seeded) => seeded,
            None => Some(
                DEFAULT_MOCK_PICK_FILES
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            ),
        };
        self.record_journal(
            "dialog",
            "pick_files",
            json!({}),
            json!({ "paths": result }),
        );
        result
    }

    /// Pops the next `pick_folder` response or returns `Some(DEFAULT_MOCK_PICK_FOLDER)` when empty.
    pub fn dialog_pick_folder(&self) -> Option<String> {
        let result = match lock_unpoisoned(&self.dialog).pick_folder.pop_front() {
            Some(seeded) => seeded,
            None => Some(DEFAULT_MOCK_PICK_FOLDER.to_string()),
        };
        self.record_journal(
            "dialog",
            "pick_folder",
            json!({}),
            json!({ "path": result }),
        );
        result
    }

    /// Pops the next `save_file` response or returns `Some(DEFAULT_MOCK_SAVE_FILE)` when empty.
    pub fn dialog_save_file(&self) -> Option<String> {
        let result = match lock_unpoisoned(&self.dialog).save_file.pop_front() {
            Some(seeded) => seeded,
            None => Some(DEFAULT_MOCK_SAVE_FILE.to_string()),
        };
        self.record_journal("dialog", "save_file", json!({}), json!({ "path": result }));
        result
    }

    /// Pops the next `message` response or returns `DEFAULT_MOCK_DIALOG_MESSAGE` when empty.
    pub fn dialog_message(&self, title: &str, body: &str) -> String {
        let result = lock_unpoisoned(&self.dialog)
            .message
            .pop_front()
            .unwrap_or_else(|| DEFAULT_MOCK_DIALOG_MESSAGE.to_string());
        self.record_journal(
            "dialog",
            "message",
            json!({ "title": title, "body": body }),
            json!({ "choice": result }),
        );
        result
    }

    /// Enqueues a `pick_file` response (`None` simulates user cancel).
    pub fn dialog_push_pick_file(&self, response: Option<String>) {
        lock_unpoisoned(&self.dialog).pick_file.push_back(response);
    }

    /// Enqueues a `pick_files` response (`None` simulates user cancel).
    pub fn dialog_push_pick_files(&self, response: Option<Vec<String>>) {
        lock_unpoisoned(&self.dialog).pick_files.push_back(response);
    }

    /// Enqueues a `pick_folder` response (`None` simulates user cancel).
    pub fn dialog_push_pick_folder(&self, response: Option<String>) {
        lock_unpoisoned(&self.dialog)
            .pick_folder
            .push_back(response);
    }

    /// Enqueues a `save_file` response (`None` simulates user cancel).
    pub fn dialog_push_save_file(&self, response: Option<String>) {
        lock_unpoisoned(&self.dialog).save_file.push_back(response);
    }

    /// Enqueues a `message` dialog choice response.
    pub fn dialog_push_message(&self, response: impl Into<String>) {
        lock_unpoisoned(&self.dialog)
            .message
            .push_back(response.into());
    }

    /// Returns a non-journaling snapshot of dialog queues.
    pub fn dialog_snapshot(&self) -> DialogMockState {
        lock_unpoisoned(&self.dialog).clone()
    }

    // -------------------------------------------------------------------------
    // Notification
    // -------------------------------------------------------------------------

    /// Records a mock notification, optionally failing once if `fail_next` is armed,
    /// tees to `DRAKI_NOTIFICATION_LOG` when configured, and journals the operation.
    pub fn notification_send(&self, entry: MockNotificationEntry) -> Result<(), String> {
        let injected_error = {
            let mut state = lock_unpoisoned(&self.notification);
            if let Some(err) = state.fail_next.take() {
                Some(err)
            } else {
                state.sent.push(entry.clone());
                None
            }
        };

        if let Some(err) = injected_error {
            self.record_journal(
                "notification",
                "send",
                serde_json::to_value(&entry).unwrap_or_else(|_| json!({})),
                json!({ "ok": false, "error": err }),
            );
            return Err(err);
        }

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = self.notification_log_path.as_deref() {
            let line = format!(
                "{}\t{}",
                sanitize_tsv_field(&entry.title),
                sanitize_tsv_field(entry.body.as_deref().unwrap_or("")),
            );
            let _guard = lock_unpoisoned(&self.notification_log_lock);
            append_line_flushed(path, &line);
        }

        self.record_journal(
            "notification",
            "send",
            serde_json::to_value(&entry).unwrap_or_else(|_| json!({})),
            json!({ "ok": true }),
        );
        Ok(())
    }

    /// Arms or clears a one-shot error for the next [`Self::notification_send`] call.
    pub fn notification_set_fail_next(&self, error: Option<String>) {
        lock_unpoisoned(&self.notification).fail_next = error;
    }

    /// Returns a non-journaling snapshot of notification state.
    pub fn notification_snapshot(&self) -> NotificationMockState {
        lock_unpoisoned(&self.notification).clone()
    }

    // -------------------------------------------------------------------------
    // Opener
    // -------------------------------------------------------------------------

    /// Records opening `url` and journals the operation.
    pub fn opener_open_url(&self, url: &str) {
        lock_unpoisoned(&self.opener)
            .opened_urls
            .push(url.to_string());
        self.record_journal(
            "opener",
            "open_url",
            json!({ "url": url }),
            json!({ "ok": true }),
        );
    }

    /// Records opening `path` and journals the operation.
    pub fn opener_open_path(&self, path: &str) {
        lock_unpoisoned(&self.opener)
            .opened_paths
            .push(path.to_string());
        self.record_journal(
            "opener",
            "open_path",
            json!({ "path": path }),
            json!({ "ok": true }),
        );
    }

    /// Records revealing `path` and journals the operation.
    pub fn opener_reveal_path(&self, path: &str) {
        lock_unpoisoned(&self.opener)
            .revealed_paths
            .push(path.to_string());
        self.record_journal(
            "opener",
            "reveal_path",
            json!({ "path": path }),
            json!({ "ok": true }),
        );
    }

    /// Returns whether `path` is marked as existing in the mock opener filesystem table.
    pub fn opener_path_exists(&self, path: &str) -> bool {
        lock_unpoisoned(&self.opener).existing_paths.contains(path)
    }

    /// Returns whether `path` is marked as executable in the mock opener filesystem table.
    pub fn opener_is_executable(&self, path: &str) -> bool {
        lock_unpoisoned(&self.opener)
            .executable_paths
            .contains(path)
    }

    /// Registers `path` as an existing path in mock opener state.
    pub fn opener_add_existing_path(&self, path: impl Into<String>) {
        lock_unpoisoned(&self.opener)
            .existing_paths
            .insert(path.into());
    }

    /// Registers `path` as an executable path in mock opener state.
    pub fn opener_add_executable_path(&self, path: impl Into<String>) {
        lock_unpoisoned(&self.opener)
            .executable_paths
            .insert(path.into());
    }

    /// Returns a non-journaling snapshot of opener state.
    pub fn opener_snapshot(&self) -> OpenerMockState {
        lock_unpoisoned(&self.opener).clone()
    }

    // -------------------------------------------------------------------------
    // Secret Store
    // -------------------------------------------------------------------------

    /// Reads a secret by `"service::key"` with fallback to bare `"key"`, and journals
    /// the lookup without exposing the secret value.
    pub fn secret_get(&self, service: &str, key: &str) -> Option<String> {
        let composite = secret_composite_key(service, key);
        let value = {
            let state = lock_unpoisoned(&self.secret_store);
            state
                .entries
                .get(&composite)
                .or_else(|| state.entries.get(key))
                .cloned()
        };
        self.record_journal(
            "secret_store",
            "get",
            json!({ "service": service, "key": key }),
            json!({ "found": value.is_some() }),
        );
        value
    }

    /// Stores a secret under `"service::key"` and journals the write without exposing
    /// the secret value.
    pub fn secret_set(&self, service: &str, key: &str, value: &str) {
        let composite = secret_composite_key(service, key);
        lock_unpoisoned(&self.secret_store)
            .entries
            .insert(composite, value.to_string());
        self.record_journal(
            "secret_store",
            "set",
            json!({ "service": service, "key": key }),
            json!({ "ok": true }),
        );
    }

    /// Deletes a secret under `"service::key"` (and any matching bare `"key"` fallback)
    /// and returns `true` when an entry was removed.
    pub fn secret_delete(&self, service: &str, key: &str) -> bool {
        let composite = secret_composite_key(service, key);
        let deleted = {
            let mut state = lock_unpoisoned(&self.secret_store);
            let removed_composite = state.entries.remove(&composite).is_some();
            let removed_bare = state.entries.remove(key).is_some();
            removed_composite || removed_bare
        };
        self.record_journal(
            "secret_store",
            "delete",
            json!({ "service": service, "key": key }),
            json!({ "deleted": deleted }),
        );
        deleted
    }

    /// Returns whether `"service::key"` or bare `"key"` exists in the mock secret store.
    pub fn secret_has(&self, service: &str, key: &str) -> bool {
        let composite = secret_composite_key(service, key);
        let exists = {
            let state = lock_unpoisoned(&self.secret_store);
            state.entries.contains_key(&composite) || state.entries.contains_key(key)
        };
        self.record_journal(
            "secret_store",
            "has",
            json!({ "service": service, "key": key }),
            json!({ "exists": exists }),
        );
        exists
    }

    /// Returns a non-journaling snapshot of secret store state.
    pub fn secret_snapshot(&self) -> SecretStoreMockState {
        lock_unpoisoned(&self.secret_store).clone()
    }

    // -------------------------------------------------------------------------
    // Autostart
    // -------------------------------------------------------------------------

    /// Returns whether mock autostart is enabled and journals the query.
    pub fn autostart_is_enabled(&self) -> bool {
        let enabled = lock_unpoisoned(&self.autostart).enabled;
        self.record_journal(
            "autostart",
            "is_enabled",
            json!({}),
            json!({ "enabled": enabled }),
        );
        enabled
    }

    /// Enables mock autostart and journals the mutation.
    pub fn autostart_enable(&self) {
        lock_unpoisoned(&self.autostart).enabled = true;
        self.record_journal("autostart", "enable", json!({}), json!({ "enabled": true }));
    }

    /// Disables mock autostart and journals the mutation.
    pub fn autostart_disable(&self) {
        lock_unpoisoned(&self.autostart).enabled = false;
        self.record_journal(
            "autostart",
            "disable",
            json!({}),
            json!({ "enabled": false }),
        );
    }

    /// Returns a non-journaling snapshot of autostart state.
    pub fn autostart_snapshot(&self) -> AutostartMockState {
        lock_unpoisoned(&self.autostart).clone()
    }

    // -------------------------------------------------------------------------
    // Screenshot
    // -------------------------------------------------------------------------

    /// Produces a deterministic synthetic RGBA screenshot, records its capture path,
    /// and journals the operation.
    pub fn screenshot_capture(&self, label: &str) -> MockScreenshotCapture {
        let (seq, width, height, path) = {
            let mut state = lock_unpoisoned(&self.screenshot);
            let width = state.width.max(1);
            let height = state.height.max(1);
            let seq = state.next_seq.fetch_add(1, Ordering::Relaxed) + 1;
            let path = self.format_screenshot_path(seq);
            state.captures.push(path.clone());
            (seq, width, height, path)
        };

        let rgba = synthesize_deterministic_rgba(width, height, seq);
        self.record_journal(
            "screenshot",
            "capture",
            json!({ "label": label }),
            json!({ "seq": seq, "width": width, "height": height, "path": path }),
        );

        MockScreenshotCapture {
            seq,
            width,
            height,
            rgba,
            path,
        }
    }

    /// Records an externally produced capture path, advances `next_seq`, and journals it.
    pub fn screenshot_record_capture(&self, path: impl Into<String>) -> u64 {
        let path = path.into();
        let seq = {
            let mut state = lock_unpoisoned(&self.screenshot);
            let seq = state.next_seq.fetch_add(1, Ordering::Relaxed) + 1;
            state.captures.push(path.clone());
            seq
        };
        self.record_journal(
            "screenshot",
            "record_capture",
            json!({ "path": path }),
            json!({ "seq": seq }),
        );
        seq
    }

    /// Returns a non-journaling snapshot of screenshot state.
    pub fn screenshot_snapshot(&self) -> ScreenshotMockState {
        lock_unpoisoned(&self.screenshot).clone()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn format_screenshot_path(&self, seq: u64) -> String {
        if let Some(dir) = self.output_dir.as_deref() {
            dir.join(format!("screenshot-{seq:04}.png"))
                .to_string_lossy()
                .into_owned()
        } else {
            format!("/mock/screenshot-{seq:04}.png")
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn format_screenshot_path(&self, seq: u64) -> String {
        format!("/mock/screenshot-{seq:04}.png")
    }

    // -------------------------------------------------------------------------
    // I18n
    // -------------------------------------------------------------------------

    /// Returns the mock system locale and journals the query.
    pub fn i18n_system_locale(&self) -> Option<String> {
        let locale = lock_unpoisoned(&self.i18n).system_locale.clone();
        self.record_journal(
            "i18n",
            "system_locale",
            json!({}),
            json!({ "locale": locale }),
        );
        locale
    }

    /// Reads a mock i18n catalog file by virtual path and journals the lookup.
    pub fn i18n_read_file(&self, path: &str) -> Option<String> {
        let content = lock_unpoisoned(&self.i18n).files.get(path).cloned();
        self.record_journal(
            "i18n",
            "read_file",
            json!({ "path": path }),
            json!({ "found": content.is_some() }),
        );
        content
    }

    /// Inserts or replaces a virtual i18n catalog file.
    pub fn i18n_set_file(&self, path: impl Into<String>, contents: impl Into<String>) {
        lock_unpoisoned(&self.i18n)
            .files
            .insert(path.into(), contents.into());
    }

    /// Sets or clears the mock system locale.
    pub fn i18n_set_system_locale(&self, locale: Option<String>) {
        lock_unpoisoned(&self.i18n).system_locale = locale;
    }

    /// Returns a non-journaling snapshot of i18n state.
    pub fn i18n_snapshot(&self) -> I18nMockState {
        lock_unpoisoned(&self.i18n).clone()
    }

    // -------------------------------------------------------------------------
    // Tray
    // -------------------------------------------------------------------------

    /// Updates the mock tray tooltip and journals the operation.
    pub fn tray_set_tooltip(&self, tooltip: Option<&str>) {
        lock_unpoisoned(&self.tray).tooltip = tooltip.map(str::to_string);
        self.record_journal(
            "tray",
            "set_tooltip",
            json!({ "tooltip": tooltip }),
            json!({ "ok": true }),
        );
    }

    /// Records a mock tray menu update and journals the operation.
    pub fn tray_update_menu(&self, spec: &str) {
        lock_unpoisoned(&self.tray)
            .menu_updates
            .push(spec.to_string());
        self.record_journal(
            "tray",
            "update_menu",
            json!({ "spec": spec }),
            json!({ "ok": true }),
        );
    }

    /// Returns a non-journaling snapshot of tray state.
    pub fn tray_snapshot(&self) -> TrayMockState {
        lock_unpoisoned(&self.tray).clone()
    }

    // -------------------------------------------------------------------------
    // Menu
    // -------------------------------------------------------------------------

    /// Records a registered menu specification and journals the operation.
    pub fn menu_register(&self, spec: &str) {
        lock_unpoisoned(&self.menu)
            .registered_menus
            .push(spec.to_string());
        self.record_journal(
            "menu",
            "register",
            json!({ "spec": spec }),
            json!({ "ok": true }),
        );
    }

    /// Records a popup menu invocation and journals the operation.
    pub fn menu_popup(&self, spec: &str) {
        lock_unpoisoned(&self.menu).popups.push(spec.to_string());
        self.record_journal(
            "menu",
            "popup",
            json!({ "spec": spec }),
            json!({ "ok": true }),
        );
    }

    /// Returns a non-journaling snapshot of menu state.
    pub fn menu_snapshot(&self) -> MenuMockState {
        lock_unpoisoned(&self.menu).clone()
    }

    // -------------------------------------------------------------------------
    // Global Hotkey
    // -------------------------------------------------------------------------

    /// Registers `shortcut` if not already registered, returning `true` on insertion.
    pub fn global_hotkey_register(&self, shortcut: &str) -> bool {
        let inserted = {
            let mut state = lock_unpoisoned(&self.global_hotkey);
            if state.registered.iter().any(|s| s == shortcut) {
                false
            } else {
                state.registered.push(shortcut.to_string());
                true
            }
        };
        self.record_journal(
            "global_hotkey",
            "register",
            json!({ "shortcut": shortcut }),
            json!({ "registered": inserted }),
        );
        inserted
    }

    /// Unregisters `shortcut`, returning `true` if it was present.
    pub fn global_hotkey_unregister(&self, shortcut: &str) -> bool {
        let removed = {
            let mut state = lock_unpoisoned(&self.global_hotkey);
            let before = state.registered.len();
            state.registered.retain(|s| s != shortcut);
            state.registered.len() != before
        };
        self.record_journal(
            "global_hotkey",
            "unregister",
            json!({ "shortcut": shortcut }),
            json!({ "unregistered": removed }),
        );
        removed
    }

    /// Returns a non-journaling snapshot of global hotkey state.
    pub fn global_hotkey_snapshot(&self) -> GlobalHotkeyMockState {
        lock_unpoisoned(&self.global_hotkey).clone()
    }

    // -------------------------------------------------------------------------
    // Single Instance
    // -------------------------------------------------------------------------

    /// Attempts to acquire the mock single-instance lock for `app_id`.
    /// Returns `true` if this caller became the primary instance, `false` if already active.
    pub fn single_instance_acquire(&self, app_id: &str) -> bool {
        let acquired = lock_unpoisoned(&self.single_instance)
            .active_ids
            .insert(app_id.to_string());
        self.record_journal(
            "single_instance",
            "acquire",
            json!({ "app_id": app_id }),
            json!({ "acquired": acquired }),
        );
        acquired
    }

    /// Releases the mock single-instance lock for `app_id`.
    pub fn single_instance_release(&self, app_id: &str) -> bool {
        let released = lock_unpoisoned(&self.single_instance)
            .active_ids
            .remove(app_id);
        self.record_journal(
            "single_instance",
            "release",
            json!({ "app_id": app_id }),
            json!({ "released": released }),
        );
        released
    }

    /// Returns a non-journaling snapshot of single-instance state.
    pub fn single_instance_snapshot(&self) -> SingleInstanceMockState {
        lock_unpoisoned(&self.single_instance).clone()
    }

    // -------------------------------------------------------------------------
    // Updater
    // -------------------------------------------------------------------------

    /// Returns the seeded updater manifest JSON and journals the fetch.
    pub fn updater_fetch_manifest(&self, url: &str) -> Option<String> {
        let manifest = lock_unpoisoned(&self.updater).manifest_json.clone();
        self.record_journal(
            "updater",
            "fetch_manifest",
            json!({ "url": url }),
            json!({ "found": manifest.is_some() }),
        );
        manifest
    }

    /// Returns a seeded updater artifact payload for `url` and journals the fetch.
    pub fn updater_fetch_artifact(&self, url: &str) -> Option<String> {
        let artifact = lock_unpoisoned(&self.updater).artifacts.get(url).cloned();
        self.record_journal(
            "updater",
            "fetch_artifact",
            json!({ "url": url }),
            json!({ "found": artifact.is_some() }),
        );
        artifact
    }

    /// Records installation of `version` and journals the operation.
    pub fn updater_install(&self, version: &str) {
        lock_unpoisoned(&self.updater)
            .installed_versions
            .push(version.to_string());
        self.record_journal(
            "updater",
            "install",
            json!({ "version": version }),
            json!({ "ok": true }),
        );
    }

    /// Returns a non-journaling snapshot of updater state.
    pub fn updater_snapshot(&self) -> UpdaterMockState {
        lock_unpoisoned(&self.updater).clone()
    }

    // -------------------------------------------------------------------------
    // Window
    // -------------------------------------------------------------------------

    /// Loads saved window state JSON (falling back to `initial_state_json`) and journals it.
    pub fn window_load_state(&self) -> Option<String> {
        let loaded = {
            let state = lock_unpoisoned(&self.window);
            state
                .saved_state_json
                .clone()
                .or_else(|| state.initial_state_json.clone())
        };
        self.record_journal(
            "window",
            "load_state",
            json!({}),
            json!({ "found": loaded.is_some() }),
        );
        loaded
    }

    /// Saves `state_json` into mock window state and journals the operation.
    pub fn window_save_state(&self, state_json: &str) {
        lock_unpoisoned(&self.window).saved_state_json = Some(state_json.to_string());
        self.record_journal(
            "window",
            "save_state",
            json!({ "state_json": state_json }),
            json!({ "ok": true }),
        );
    }

    /// Records a vibrancy effect application for `label` and journals the operation.
    pub fn window_set_vibrancy(&self, label: &str, effect: &str) {
        lock_unpoisoned(&self.window)
            .vibrancy_effects
            .push((label.to_string(), effect.to_string()));
        self.record_journal(
            "window",
            "set_vibrancy",
            json!({ "label": label, "effect": effect }),
            json!({ "ok": true }),
        );
    }

    /// Returns a non-journaling snapshot of window state.
    pub fn window_snapshot(&self) -> WindowMockState {
        lock_unpoisoned(&self.window).clone()
    }

    // -------------------------------------------------------------------------
    // Deep Link
    // -------------------------------------------------------------------------

    /// Takes and drains the queued initial deep-link URLs and journals the operation.
    pub fn deep_link_take_initial_urls(&self) -> Vec<String> {
        let urls = std::mem::take(&mut lock_unpoisoned(&self.deep_link).initial_urls);
        self.record_journal(
            "deep-link",
            "take_initial_urls",
            json!({}),
            json!({ "urls": urls }),
        );
        urls
    }

    /// Appends a URL to the deep-link queue.
    pub fn deep_link_push_url(&self, url: impl Into<String>) {
        lock_unpoisoned(&self.deep_link)
            .initial_urls
            .push(url.into());
    }

    /// Returns a non-journaling snapshot of deep-link state.
    pub fn deep_link_snapshot(&self) -> DeepLinkMockState {
        lock_unpoisoned(&self.deep_link).clone()
    }

    // -------------------------------------------------------------------------
    // Accessibility (A11y)
    // -------------------------------------------------------------------------

    /// Records an accessibility announcement and journals the operation.
    pub fn a11y_announce(&self, message: &str, politeness: &str) {
        lock_unpoisoned(&self.a11y)
            .announcements
            .push((message.to_string(), politeness.to_string()));
        self.record_journal(
            "a11y",
            "announce",
            json!({ "message": message, "politeness": politeness }),
            json!({ "ok": true }),
        );
    }

    /// Records focusing an accessibility node and journals the operation.
    pub fn a11y_focus(&self, node_id: &str) {
        lock_unpoisoned(&self.a11y)
            .focused_nodes
            .push(node_id.to_string());
        self.record_journal(
            "a11y",
            "focus",
            json!({ "node_id": node_id }),
            json!({ "ok": true }),
        );
    }

    /// Returns a non-journaling snapshot of accessibility state.
    pub fn a11y_snapshot(&self) -> A11yMockState {
        lock_unpoisoned(&self.a11y).clone()
    }

    // -------------------------------------------------------------------------
    // Typed Plugin Extensions (TypeMap)
    // -------------------------------------------------------------------------

    /// Inserts a typed mock extension value `T`, returning any previous value of type `T`.
    pub fn insert_extension<T: Send + Sync + 'static>(&self, value: T) -> Option<T> {
        lock_unpoisoned(&self.extensions).insert(value)
    }

    /// Removes and returns the typed mock extension value `T`, if present.
    pub fn remove_extension<T: Send + Sync + 'static>(&self) -> Option<T> {
        lock_unpoisoned(&self.extensions).remove::<T>()
    }

    /// Returns `true` when an extension value of type `T` is currently stored.
    pub fn has_extension<T: Send + Sync + 'static>(&self) -> bool {
        lock_unpoisoned(&self.extensions).contains::<T>()
    }

    /// Clones and returns the stored extension value of type `T`, if present.
    pub fn extension_cloned<T: Clone + Send + Sync + 'static>(&self) -> Option<T> {
        lock_unpoisoned(&self.extensions).get::<T>().cloned()
    }

    /// Runs `f` with a shared reference to extension `T`, returning `None` if absent.
    pub fn with_extension<T: Send + Sync + 'static, R>(
        &self,
        f: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        lock_unpoisoned(&self.extensions).get::<T>().map(f)
    }

    /// Runs `f` with a mutable reference to extension `T`, returning `None` if absent.
    pub fn with_extension_mut<T: Send + Sync + 'static, R>(
        &self,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        lock_unpoisoned(&self.extensions).get_mut::<T>().map(f)
    }

    /// Runs `f` with a mutable reference to extension `T`, inserting `T::default()` if absent.
    pub fn with_extension_or_default<T: Default + Send + Sync + 'static, R>(
        &self,
        f: impl FnOnce(&mut T) -> R,
    ) -> R {
        let mut guard = lock_unpoisoned(&self.extensions);
        f(guard.entry_or_default::<T>())
    }

    /// Runs `f` against the shared [`TypeMap`] extension container.
    pub fn with_extensions<R>(&self, f: impl FnOnce(&TypeMap) -> R) -> R {
        let guard = lock_unpoisoned(&self.extensions);
        f(&guard)
    }

    /// Runs `f` against the mutable [`TypeMap`] extension container.
    pub fn with_extensions_mut<R>(&self, f: impl FnOnce(&mut TypeMap) -> R) -> R {
        let mut guard = lock_unpoisoned(&self.extensions);
        f(&mut guard)
    }
}

fn secret_composite_key(service: &str, key: &str) -> String {
    format!("{service}::{key}")
}

fn synthesize_deterministic_rgba(width: u32, height: u32, seq: u64) -> Vec<u8> {
    let pixel_count = (width as usize).saturating_mul(height as usize);
    let mut buf = Vec::with_capacity(pixel_count.saturating_mul(4));
    let seq_byte = (seq as u8).wrapping_mul(29);
    for y in 0..height {
        for x in 0..width {
            buf.push((x as u8).wrapping_mul(37).wrapping_add(seq_byte));
            buf.push((y as u8).wrapping_mul(53).wrapping_add(seq_byte));
            buf.push((x.wrapping_add(y) as u8).wrapping_mul(17));
            buf.push(255);
        }
    }
    buf
}

#[cfg(not(target_arch = "wasm32"))]
fn sanitize_tsv_field(raw: &str) -> String {
    raw.chars()
        .map(|ch| match ch {
            '\t' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn append_line_flushed(path: &Path, line: &str) {
    use std::io::Write as _;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static PROCESS_HUB_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct ProcessHubReset {
        _lock: MutexGuard<'static, ()>,
    }

    impl ProcessHubReset {
        fn lock() -> Self {
            let lock = lock_unpoisoned(&PROCESS_HUB_TEST_LOCK);
            set_process_hub(None);
            Self { _lock: lock }
        }
    }

    impl Drop for ProcessHubReset {
        fn drop(&mut self) {
            set_process_hub(None);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    struct TempDirGuard(PathBuf);

    #[cfg(not(target_arch = "wasm32"))]
    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn scoped_override_is_thread_local_and_supports_nesting() {
        let _process_lock = ProcessHubReset::lock();

        let outer = Arc::new(MockIoHub::from_seed(MockIoSeed {
            clipboard: ClipboardMockState {
                text: "outer".to_string(),
            },
            ..Default::default()
        }));
        let inner = Arc::new(MockIoHub::from_seed(MockIoSeed {
            clipboard: ClipboardMockState {
                text: "inner".to_string(),
            },
            ..Default::default()
        }));

        {
            let _outer_guard = install_scoped(Arc::clone(&outer));
            assert!(is_mock_io_enabled());
            assert_eq!(global_hub().unwrap().clipboard_read(), "outer");

            // A fresh worker thread does not inherit the thread-local override.
            let other_thread_text =
                std::thread::spawn(|| global_hub().map(|h| h.clipboard_snapshot().text))
                    .join()
                    .expect("join thread");
            assert_ne!(other_thread_text.as_deref(), Some("outer"));

            {
                let _inner_guard = install_scoped(Arc::clone(&inner));
                assert_eq!(global_hub().unwrap().clipboard_read(), "inner");
            }

            assert_eq!(global_hub().unwrap().clipboard_read(), "outer");
        }

        assert_ne!(
            global_hub().map(|h| h.clipboard_snapshot().text).as_deref(),
            Some("outer")
        );
    }

    #[test]
    fn seed_json_parses_all_sections_including_flat_secret_store() {
        let seed_json = r#"{
            "clipboard": { "text": "seeded-clip" },
            "dialog": {
                "pick_file": [null, "/seeded/open.md"],
                "pick_files": [null, ["/seeded/a.txt", "/seeded/b.txt"]],
                "pick_folder": ["/seeded/dir"],
                "save_file": [null],
                "message": ["cancel", "yes"]
            },
            "notification": {
                "fail_next": "simulated notification outage"
            },
            "opener": {
                "existing_paths": ["/seeded/open.md"],
                "executable_paths": ["/seeded/bin/tool"]
            },
            "secret_store": {
                "api_token": "bare-secret",
                "dev.draki.app::db_pass": "scoped-secret"
            },
            "autostart": { "enabled": true },
            "screenshot": { "width": 8, "height": 6 },
            "i18n": {
                "files": { "/locales/fr.json": "{\"hello\":\"bonjour\"}" },
                "system_locale": "fr-FR"
            },
            "tray": { "tooltip": "Initial Tooltip" },
            "menu": { "registered_menus": ["main-menu"] },
            "global_hotkey": { "registered": ["CmdOrCtrl+K"] },
            "single_instance": { "active_ids": ["dev.draki.existing"] },
            "updater": {
                "manifest_json": "{\"version\":\"2.0.0\"}",
                "artifacts": { "https://example.test/app.tar.gz": "ARCHIVE" }
            },
            "window": {
                "initial_state_json": "{\"width\":1200}"
            },
            "deep_link": {
                "initial_urls": ["draki://open/note-1"]
            },
            "a11y": {
                "announcements": [["booted", "polite"]]
            }
        }"#;

        let hub = MockIoHub::from_seed_json(seed_json).expect("valid seed json");

        // Clipboard
        assert_eq!(hub.clipboard_read(), "seeded-clip");
        hub.clipboard_write("updated");
        assert_eq!(hub.clipboard_read(), "updated");
        hub.clipboard_clear();
        assert_eq!(hub.clipboard_read(), "");

        // Dialog FIFO + explicit null cancel + fallback default on empty queue
        assert_eq!(hub.dialog_pick_file(), None);
        assert_eq!(hub.dialog_pick_file().as_deref(), Some("/seeded/open.md"));
        assert_eq!(
            hub.dialog_pick_file().as_deref(),
            Some(DEFAULT_MOCK_PICK_FILE)
        );

        assert_eq!(hub.dialog_pick_files(), None);
        assert_eq!(
            hub.dialog_pick_files(),
            Some(vec![
                "/seeded/a.txt".to_string(),
                "/seeded/b.txt".to_string()
            ])
        );
        assert_eq!(
            hub.dialog_pick_files(),
            Some(vec!["/mock/a.txt".to_string()])
        );

        assert_eq!(hub.dialog_pick_folder().as_deref(), Some("/seeded/dir"));
        assert_eq!(
            hub.dialog_pick_folder().as_deref(),
            Some(DEFAULT_MOCK_PICK_FOLDER)
        );

        assert_eq!(hub.dialog_save_file(), None);
        assert_eq!(
            hub.dialog_save_file().as_deref(),
            Some(DEFAULT_MOCK_SAVE_FILE)
        );

        assert_eq!(hub.dialog_message("Confirm", "Proceed?"), "cancel");
        assert_eq!(hub.dialog_message("Confirm", "Proceed?"), "yes");
        assert_eq!(
            hub.dialog_message("Confirm", "Proceed?"),
            DEFAULT_MOCK_DIALOG_MESSAGE
        );

        // Notification fail_next is one-shot
        let notif = MockNotificationEntry {
            title: "Build".to_string(),
            body: Some("Done".to_string()),
            ..Default::default()
        };
        assert_eq!(
            hub.notification_send(notif.clone()).unwrap_err(),
            "simulated notification outage"
        );
        assert!(hub.notification_snapshot().sent.is_empty());
        hub.notification_send(notif.clone())
            .expect("second succeeds");
        assert_eq!(hub.notification_snapshot().sent, vec![notif]);

        // Opener
        assert!(hub.opener_path_exists("/seeded/open.md"));
        assert!(!hub.opener_path_exists("/missing"));
        assert!(hub.opener_is_executable("/seeded/bin/tool"));
        hub.opener_open_url("https://draki.dev");
        hub.opener_open_path("/seeded/open.md");
        hub.opener_reveal_path("/seeded/open.md");
        let opener = hub.opener_snapshot();
        assert_eq!(opener.opened_urls, vec!["https://draki.dev"]);
        assert_eq!(opener.opened_paths, vec!["/seeded/open.md"]);
        assert_eq!(opener.revealed_paths, vec!["/seeded/open.md"]);

        // Secret store: bare key fallback + composite key + overwrite + delete
        assert!(hub.secret_has("any.service", "api_token"));
        assert_eq!(
            hub.secret_get("any.service", "api_token").as_deref(),
            Some("bare-secret")
        );
        assert_eq!(
            hub.secret_get("dev.draki.app", "db_pass").as_deref(),
            Some("scoped-secret")
        );
        hub.secret_set("any.service", "api_token", "overridden");
        assert_eq!(
            hub.secret_get("any.service", "api_token").as_deref(),
            Some("overridden")
        );
        assert!(hub.secret_delete("any.service", "api_token"));
        assert!(!hub.secret_delete("any.service", "api_token"));
        assert!(!hub.secret_has("any.service", "api_token"));
        assert_eq!(hub.secret_get("any.service", "api_token"), None);

        // Autostart
        assert!(hub.autostart_is_enabled());
        hub.autostart_disable();
        assert!(!hub.autostart_is_enabled());
        hub.autostart_enable();
        assert!(hub.autostart_is_enabled());

        // Screenshot
        let cap1 = hub.screenshot_capture("main");
        let cap2 = hub.screenshot_capture("main");
        assert_eq!(cap1.seq, 1);
        assert_eq!(cap2.seq, 2);
        assert_eq!((cap1.width, cap1.height), (8, 6));
        assert_eq!(cap1.rgba.len(), 8 * 6 * 4);
        assert_ne!(cap1.rgba, cap2.rgba);
        assert_eq!(
            hub.screenshot_snapshot().captures,
            vec!["/mock/screenshot-0001.png", "/mock/screenshot-0002.png"]
        );

        // I18n
        assert_eq!(hub.i18n_system_locale().as_deref(), Some("fr-FR"));
        assert_eq!(
            hub.i18n_read_file("/locales/fr.json").as_deref(),
            Some("{\"hello\":\"bonjour\"}")
        );
        assert_eq!(hub.i18n_read_file("/locales/missing.json"), None);

        // Tray & Menu
        hub.tray_set_tooltip(Some("Running"));
        hub.tray_update_menu("quit");
        assert_eq!(hub.tray_snapshot().tooltip.as_deref(), Some("Running"));
        assert_eq!(hub.tray_snapshot().menu_updates, vec!["quit"]);

        hub.menu_register("context");
        hub.menu_popup("context");
        assert_eq!(
            hub.menu_snapshot().registered_menus,
            vec!["main-menu", "context"]
        );
        assert_eq!(hub.menu_snapshot().popups, vec!["context"]);

        // Global hotkey
        assert!(!hub.global_hotkey_register("CmdOrCtrl+K"));
        assert!(hub.global_hotkey_register("CmdOrCtrl+Shift+P"));
        assert!(hub.global_hotkey_unregister("CmdOrCtrl+K"));
        assert!(!hub.global_hotkey_unregister("CmdOrCtrl+K"));

        // Single instance
        assert!(!hub.single_instance_acquire("dev.draki.existing"));
        assert!(hub.single_instance_acquire("dev.draki.new"));
        assert!(hub.single_instance_release("dev.draki.new"));
        assert!(!hub.single_instance_release("dev.draki.unknown"));

        // Updater
        assert_eq!(
            hub.updater_fetch_manifest("https://example.test/latest.json")
                .as_deref(),
            Some("{\"version\":\"2.0.0\"}")
        );
        assert_eq!(
            hub.updater_fetch_artifact("https://example.test/app.tar.gz")
                .as_deref(),
            Some("ARCHIVE")
        );
        hub.updater_install("2.0.0");
        assert_eq!(hub.updater_snapshot().installed_versions, vec!["2.0.0"]);

        // Window
        assert_eq!(hub.window_load_state().as_deref(), Some("{\"width\":1200}"));
        hub.window_save_state("{\"width\":1440}");
        assert_eq!(hub.window_load_state().as_deref(), Some("{\"width\":1440}"));
        hub.window_set_vibrancy("main", "mica");
        assert_eq!(
            hub.window_snapshot().vibrancy_effects,
            vec![("main".to_string(), "mica".to_string())]
        );

        // Deep link
        assert_eq!(
            hub.deep_link_take_initial_urls(),
            vec!["draki://open/note-1"]
        );
        assert!(hub.deep_link_take_initial_urls().is_empty());

        // A11y
        hub.a11y_announce("Saved", "assertive");
        hub.a11y_focus("btn-save");
        let a11y = hub.a11y_snapshot();
        assert_eq!(
            a11y.announcements,
            vec![
                ("booted".to_string(), "polite".to_string()),
                ("Saved".to_string(), "assertive".to_string()),
            ]
        );
        assert_eq!(a11y.focused_nodes, vec!["btn-save"]);

        // Journal monotonicity & secret redaction
        let journal = hub.journal();
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "secret_store" && e.op == "set")
        );
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "secret_store" && e.op == "get")
        );
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "secret_store" && e.op == "delete")
        );
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "secret_store" && e.op == "has")
        );
        for (idx, entry) in journal.iter().enumerate() {
            assert_eq!(entry.seq, (idx as u64) + 1);
            let serialized = serde_json::to_string(entry).unwrap();
            assert!(!serialized.contains("bare-secret"));
            assert!(!serialized.contains("scoped-secret"));
            assert!(!serialized.contains("overridden"));
        }
        let last_seq = journal.last().unwrap().seq;
        hub.clear_journal();
        assert!(hub.journal().is_empty());
        let next_seq = hub.record_journal("test", "ping", json!({}), json!({ "pong": true }));
        assert_eq!(next_seq, last_seq + 1);
    }

    #[test]
    fn secret_store_deserializes_nested_entries_object_too() {
        let seed_json = r#"{
            "secret_store": {
                "entries": {
                    "token": "abc",
                    "svc::key": "xyz"
                }
            }
        }"#;
        let hub = MockIoHub::from_seed_json(seed_json).expect("valid nested entries");
        assert_eq!(hub.secret_get("svc", "token").as_deref(), Some("abc"));
        assert_eq!(hub.secret_get("svc", "key").as_deref(), Some("xyz"));
    }

    #[test]
    fn screenshot_clamps_zero_dimensions_to_one_by_one() {
        let hub = MockIoHub::from_seed_json(r#"{"screenshot":{"width":0,"height":0}}"#)
            .expect("valid screenshot seed");
        let cap = hub.screenshot_capture("tiny");
        assert_eq!((cap.width, cap.height), (1, 1));
        assert_eq!(cap.rgba.len(), 4);
    }

    #[test]
    fn secret_store_rejects_non_string_values_in_flat_and_nested_seeds() {
        let flat_err = MockIoHub::from_seed_json(r#"{"secret_store":{"api_token":123}}"#)
            .expect_err("flat non-string secret must error");
        assert!(
            flat_err.to_string().contains("must be a string"),
            "{flat_err}"
        );

        let nested_err =
            MockIoHub::from_seed_json(r#"{"secret_store":{"entries":{"api_token":true}}}"#)
                .expect_err("nested non-string secret must error");
        assert!(
            nested_err.to_string().contains("must be a string"),
            "{nested_err}"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn journal_jsonl_and_notification_log_and_output_dir_write_deterministically() {
        let temp = TempDirGuard::new("draki-mock-io-test");
        let journal_path = temp.path().join("logs/journal.jsonl");
        let notif_log_path = temp.path().join("logs/notifications.log");
        let output_dir = temp.path().join("captures");

        let hub = MockIoHub::new()
            .with_journal_path(&journal_path)
            .with_notification_log_path(&notif_log_path)
            .with_output_dir(&output_dir);

        hub.clipboard_write("hello");
        let cap = hub.screenshot_capture("main");
        assert_eq!(
            PathBuf::from(&cap.path),
            output_dir.join("screenshot-0001.png")
        );

        // A failed notification must NOT be written to the TSV notification log.
        hub.notification_set_fail_next(Some("transient failure".to_string()));
        assert_eq!(
            hub.notification_send(MockNotificationEntry {
                title: "Dropped".to_string(),
                body: Some("Must not appear".to_string()),
                ..Default::default()
            })
            .unwrap_err(),
            "transient failure"
        );
        assert!(!notif_log_path.exists());

        hub.notification_send(MockNotificationEntry {
            title: "Build\tReady".to_string(),
            body: Some("Line1\nLine2".to_string()),
            ..Default::default()
        })
        .expect("notification send");

        let journal_text = std::fs::read_to_string(&journal_path).expect("read journal");
        let lines: Vec<&str> = journal_text.lines().collect();
        assert_eq!(lines.len(), 4);
        let entries: Vec<MockIoJournalEntry> = lines
            .iter()
            .map(|line| serde_json::from_str(line).expect("valid jsonl line"))
            .collect();
        assert_eq!(
            entries
                .iter()
                .map(|e| (e.seq, e.plugin.as_str(), e.op.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (1, "clipboard", "write"),
                (2, "screenshot", "capture"),
                (3, "notification", "send"),
                (4, "notification", "send"),
            ]
        );
        assert_eq!(entries[2].response["ok"], json!(false));
        assert_eq!(entries[3].response["ok"], json!(true));

        let notif_text = std::fs::read_to_string(&notif_log_path).expect("read notification log");
        assert_eq!(notif_text, "Build Ready\tLine1 Line2\n");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn from_seed_file_reads_and_validates_seed_json() {
        let temp = TempDirGuard::new("draki-mock-io-seed");
        std::fs::create_dir_all(temp.path()).unwrap();
        let seed_file = temp.path().join("seed.json");
        std::fs::write(&seed_file, r#"{"clipboard":{"text":"from-file"}}"#).unwrap();

        let hub = MockIoHub::from_seed_file(&seed_file).expect("load seed file");
        assert_eq!(hub.clipboard_read(), "from-file");

        let missing_err = MockIoHub::from_seed_file(temp.path().join("missing.json"))
            .expect_err("missing file must error");
        assert!(
            missing_err.contains("failed to read seed file"),
            "{missing_err}"
        );

        let bad_json = temp.path().join("bad.json");
        std::fs::write(&bad_json, r#"{"clipboard": "not-an-object"}"#).unwrap();
        let parse_err =
            MockIoHub::from_seed_file(&bad_json).expect_err("malformed seed json must error");
        assert!(
            parse_err.contains("failed to parse seed JSON"),
            "{parse_err}"
        );
    }

    #[test]
    fn scoped_override_takes_precedence_over_process_hub() {
        let _reset = ProcessHubReset::lock();
        let process_hub = Arc::new(MockIoHub::from_seed(MockIoSeed {
            clipboard: ClipboardMockState {
                text: "from-process".to_string(),
            },
            ..Default::default()
        }));
        let scoped_hub = Arc::new(MockIoHub::from_seed(MockIoSeed {
            clipboard: ClipboardMockState {
                text: "from-scoped".to_string(),
            },
            ..Default::default()
        }));

        set_process_hub(Some(process_hub));
        assert!(is_mock_io_enabled());
        assert_eq!(global_hub().unwrap().clipboard_read(), "from-process");

        {
            let _guard = install_scoped(scoped_hub);
            assert_eq!(global_hub().unwrap().clipboard_read(), "from-scoped");
        }

        assert_eq!(global_hub().unwrap().clipboard_read(), "from-process");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn truthy_env_values_match_spec_case_insensitively() {
        for truthy in [
            "1", "true", "TRUE", "True", "yes", "YES", "on", "On", "  true ",
        ] {
            assert!(is_truthy_env_value(truthy), "expected truthy: {truthy:?}");
        }
        for falsy in ["", "0", "false", "no", "off", "maybe", "2"] {
            assert!(!is_truthy_env_value(falsy), "expected falsy: {falsy:?}");
        }
    }

    #[test]
    fn mock_io_hub_typemap_extensions_isolate_multiple_plugin_states() {
        #[derive(Debug, Clone, Default, PartialEq, Eq)]
        struct CustomCameraMock {
            frames_captured: usize,
        }

        #[derive(Debug, Clone, PartialEq, Eq)]
        struct CustomBiometricMock {
            granted: bool,
        }

        let hub = MockIoHub::new();
        assert!(!hub.has_extension::<CustomCameraMock>());
        assert_eq!(hub.extension_cloned::<CustomCameraMock>(), None);

        let count = hub.with_extension_or_default::<CustomCameraMock, _>(|cam| {
            cam.frames_captured += 2;
            cam.frames_captured
        });
        assert_eq!(count, 2);
        assert!(hub.has_extension::<CustomCameraMock>());

        assert_eq!(
            hub.insert_extension(CustomBiometricMock { granted: true }),
            None
        );
        assert_eq!(
            hub.with_extension::<CustomBiometricMock, _>(|bio| bio.granted),
            Some(true)
        );
        hub.with_extension_mut::<CustomBiometricMock, _>(|bio| bio.granted = false);
        assert_eq!(
            hub.extension_cloned::<CustomBiometricMock>(),
            Some(CustomBiometricMock { granted: false })
        );
        assert_eq!(hub.with_extensions(|map| map.len()), 2);

        assert_eq!(
            hub.remove_extension::<CustomCameraMock>(),
            Some(CustomCameraMock { frames_captured: 2 })
        );
        assert!(!hub.has_extension::<CustomCameraMock>());
        assert_eq!(hub.with_extensions(|map| map.len()), 1);
        hub.with_extensions_mut(|map| map.clear());
        assert!(hub.with_extensions(|map| map.is_empty()));
    }

    #[test]
    fn clipboard_distinguishes_unset_none_from_explicit_empty_string() {
        let hub = MockIoHub::new();
        assert!(!hub.clipboard_has_text());
        assert_eq!(hub.clipboard_peek_text(), None);
        assert_eq!(hub.clipboard_read_text(), None);
        assert_eq!(hub.clipboard_read(), "");

        // Writing "" sets `Some("")`, distinct from unset `None`.
        hub.clipboard_write("");
        assert!(hub.clipboard_has_text());
        assert_eq!(hub.clipboard_peek_text(), Some(String::new()));
        assert_eq!(hub.clipboard_read_text(), Some(String::new()));
        assert_eq!(hub.clipboard_read(), "");

        // Clearing resets back to `None`.
        hub.clipboard_clear();
        assert!(!hub.clipboard_has_text());
        assert_eq!(hub.clipboard_peek_text(), None);
        assert_eq!(hub.clipboard_read_text(), None);

        // Explicit JSON seed `{"clipboard":{"text":""}}` preserves `Some("")`,
        // whereas omitted clipboard section starts as `None`.
        let seeded_empty =
            MockIoHub::from_seed_json(r#"{"clipboard":{"text":""}}"#).expect("valid seed");
        assert!(seeded_empty.clipboard_has_text());
        assert_eq!(seeded_empty.clipboard_read_text(), Some(String::new()));

        let seeded_unset = MockIoHub::from_seed_json(r#"{}"#).expect("valid empty seed");
        assert!(!seeded_unset.clipboard_has_text());
        assert_eq!(seeded_unset.clipboard_read_text(), None);
    }

    #[test]
    fn plugin_journal_names_and_kebab_case_seed_aliases_normalize_consistently() {
        let hub = MockIoHub::from_seed_json(
            r#"{
                "secret-store": { "api_token": "kebab-secret" },
                "deep-link": { "initial_urls": ["draki://open/1"] },
                "global-hotkey": { "registered": ["CmdOrCtrl+J"] },
                "single-instance": { "active_ids": ["dev.draki.kebab"] }
            }"#,
        )
        .expect("kebab-case seed aliases must parse");

        assert_eq!(
            hub.secret_get("svc", "api_token").as_deref(),
            Some("kebab-secret")
        );
        assert_eq!(hub.deep_link_take_initial_urls(), vec!["draki://open/1"]);
        assert!(!hub.global_hotkey_register("CmdOrCtrl+J"));
        assert!(!hub.single_instance_acquire("dev.draki.kebab"));

        let journal = hub.journal();
        let deep_link_entry = journal
            .iter()
            .find(|e| e.op == "take_initial_urls")
            .expect("deep-link journal entry");
        assert_eq!(deep_link_entry.plugin, "deep-link");
        assert!(deep_link_entry.matches_plugin("deep-link"));
        assert!(deep_link_entry.matches_plugin("deep_link"));

        assert_eq!(hub.journal_for_plugin("secret-store").len(), 1);
        assert_eq!(hub.journal_for_plugin("secret_store").len(), 1);
        assert_eq!(hub.journal_for_plugin("deep-link").len(), 1);
        assert_eq!(hub.journal_for_plugin("deep_link").len(), 1);
        assert_eq!(hub.journal_for_plugin("global-hotkey").len(), 1);
        assert_eq!(hub.journal_for_plugin("single-instance").len(), 1);
        assert_eq!(canonical_plugin_name("secret_store"), "secret-store");
        assert_eq!(canonical_plugin_name("deep-link"), "deep-link");
    }
}
