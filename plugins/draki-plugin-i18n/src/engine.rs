use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::sync::{lock_or_recover, read_or_recover, write_or_recover};
use draki_runtime::{AppHandle, PluginEvent};
use serde::{Deserialize, Serialize};

use crate::catalog_format::{
    CatalogFormat, ParsedCatalog, check_flat_key_collision, parse_catalog_document,
};
use crate::error::I18nError;
use crate::format::{
    FormatValue, extract_placeholders, format_template, format_template_owned, has_icu_braces,
};
use crate::locale::{
    Locale, TextDirection, negotiate_locale, negotiate_locales, normalize_posix_locale_tag,
};

/// Canonical plugin name used for [`PluginEvent`] broadcasts and lifecycle registration.
pub const PLUGIN_NAME: &str = "i18n";

/// Strategy used when a translation key cannot be found along the active fallback chain.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissingKeyPolicy {
    #[default]
    ReturnKey,
    ReturnEmpty,
    CustomPlaceholder(String),
}

impl MissingKeyPolicy {
    fn resolve(&self, key: &str) -> String {
        match self {
            Self::ReturnKey => key.to_string(),
            Self::ReturnEmpty => String::new(),
            Self::CustomPlaceholder(placeholder) => placeholder.replace("{key}", key),
        }
    }
}

/// Cross-locale ICU placeholder mismatch detected by [`I18nEngine::diagnose_catalogs`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceholderMismatch {
    pub key: String,
    pub expected_locale: Locale,
    pub expected: Vec<String>,
    pub actual_locale: Locale,
    pub actual: Vec<String>,
}

impl PlaceholderMismatch {
    /// Returns the `<actual_locale>:<key>` diagnostic identifier (e.g. `"zh-CN:items.count"`).
    pub fn diagnostic_id(&self) -> String {
        format!("{}:{}", self.actual_locale, self.key)
    }
}

/// Structured cross-locale validation report produced by [`I18nEngine::diagnose_catalogs`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogDiagnostics {
    pub locales: Vec<Locale>,
    pub default_locale: Locale,
    pub keys: Vec<String>,
    pub missing_keys: BTreeMap<Locale, Vec<String>>,
    pub extra_keys: BTreeMap<Locale, Vec<String>>,
    pub placeholder_mismatches: Vec<PlaceholderMismatch>,
}

impl CatalogDiagnostics {
    /// Returns `true` when there are no placeholder mismatches and (unless `allow_partial_locales`
    /// is `true`) no missing keys in any loaded locale.
    pub fn is_clean(&self, allow_partial_locales: bool) -> bool {
        self.placeholder_mismatches.is_empty()
            && (allow_partial_locales || self.missing_keys.is_empty())
    }
}

/// Metadata for a discovered standalone locale catalog file inside a `locales/` directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredLocaleFile {
    pub path: PathBuf,
    pub relative_path: PathBuf,
    pub format: CatalogFormat,
}

/// Structured lifecycle events emitted by [`I18nEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum I18nEvent {
    LocaleChanged {
        from: Locale,
        to: Locale,
        direction: TextDirection,
    },
    CatalogLoaded {
        locale: Locale,
        key_count: usize,
    },
    OverrideUpdated {
        locale: Locale,
        key: String,
    },
    OverrideRemoved {
        locale: Locale,
        key: String,
    },
    OverridesCleared {
        locale: Option<Locale>,
        cleared: usize,
    },
    MissingKey {
        locale: Locale,
        key: String,
    },
}

impl I18nEvent {
    /// Converts this event into a host [`PluginEvent`] for [`AppHandle`] broadcast.
    pub fn to_plugin_event(&self) -> PluginEvent {
        match self {
            Self::LocaleChanged {
                from,
                to,
                direction,
            } => PluginEvent::new(
                PLUGIN_NAME,
                "locale_changed",
                serde_json::json!({
                    "from": from.as_str(),
                    "to": to.as_str(),
                    "direction": direction.as_str(),
                })
                .to_string(),
            ),
            Self::CatalogLoaded { locale, key_count } => PluginEvent::new(
                PLUGIN_NAME,
                "catalog_loaded",
                serde_json::json!({
                    "locale": locale.as_str(),
                    "key_count": key_count,
                })
                .to_string(),
            ),
            Self::OverrideUpdated { locale, key } => PluginEvent::new(
                PLUGIN_NAME,
                "override_updated",
                serde_json::json!({
                    "locale": locale.as_str(),
                    "key": key,
                })
                .to_string(),
            ),
            Self::OverrideRemoved { locale, key } => PluginEvent::new(
                PLUGIN_NAME,
                "override_removed",
                serde_json::json!({
                    "locale": locale.as_str(),
                    "key": key,
                })
                .to_string(),
            ),
            Self::OverridesCleared { locale, cleared } => PluginEvent::new(
                PLUGIN_NAME,
                "overrides_cleared",
                serde_json::json!({
                    "locale": locale.as_ref().map(Locale::as_str),
                    "cleared": cleared,
                })
                .to_string(),
            ),
            Self::MissingKey { locale, key } => PluginEvent::new(
                PLUGIN_NAME,
                "missing_key",
                serde_json::json!({
                    "locale": locale.as_str(),
                    "key": key,
                })
                .to_string(),
            ),
        }
    }
}

/// Observer interface for reacting to dynamic locale, catalog, override, and missing-key events.
pub trait I18nEventListener: Send + Sync {
    fn on_i18n_event(&self, event: &I18nEvent);
}

/// Null Object implementation of [`I18nEventListener`] that discards all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyI18nEventListener;

impl I18nEventListener for DummyI18nEventListener {
    fn on_i18n_event(&self, _event: &I18nEvent) {}
}

struct EngineState {
    default_locale: Locale,
    current_locale: Locale,
    /// Precomputed extended BCP-47 lookup chain for `current_locale` + `default_locale`,
    /// avoiding per-call `Locale` parsing and allocation on `t()` / `t_with_args()` / `format()`.
    active_chain: Vec<Locale>,
    catalogs: BTreeMap<Locale, BTreeMap<String, String>>,
    overrides: BTreeMap<Locale, BTreeMap<String, String>>,
    direction_overrides: BTreeMap<Locale, TextDirection>,
    missing_key_policy: MissingKeyPolicy,
}

impl EngineState {
    fn new(default_locale: Locale, current_locale: Locale) -> Self {
        let active_chain = current_locale.extended_lookup_chain(Some(&default_locale));
        Self {
            default_locale,
            current_locale,
            active_chain,
            catalogs: BTreeMap::new(),
            overrides: BTreeMap::new(),
            direction_overrides: BTreeMap::new(),
            missing_key_policy: MissingKeyPolicy::default(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
const MAX_CATALOG_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Pluggable loader for reading i18n catalog files, discovering `locales/` directories,
/// and querying the system locale.
pub trait CatalogFileLoader: Send + Sync {
    fn read_catalog_file(
        &self,
        path: &Path,
        allowed_roots: &[PathBuf],
    ) -> Result<String, I18nError>;

    fn list_locale_files(
        &self,
        dir: &Path,
        allowed_roots: &[PathBuf],
    ) -> Result<Vec<DiscoveredLocaleFile>, I18nError> {
        let _ = allowed_roots;
        Err(I18nError::Io {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "directory catalog discovery is not supported by this CatalogFileLoader",
            ),
        })
    }

    fn system_locale(&self) -> Option<String>;

    /// Returns the ordered list of preferred system/browser locale tags.
    fn system_locales(&self) -> Vec<String> {
        self.system_locale().into_iter().collect()
    }
}

/// Default OS-backed [`CatalogFileLoader`] enforcing allowed-root containment on native targets.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsCatalogLoader;

impl CatalogFileLoader for FsCatalogLoader {
    fn read_catalog_file(
        &self,
        path: &Path,
        allowed_roots: &[PathBuf],
    ) -> Result<String, I18nError> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = allowed_roots;
            Err(I18nError::Io {
                path: path.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "loading i18n catalog files from disk is not supported on wasm32; use load_catalog_str or include_locales! instead",
                ),
            })
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let safe_path = validate_catalog_file(path, allowed_roots)?;
            std::fs::read_to_string(&safe_path).map_err(|source| I18nError::Io {
                path: safe_path,
                source,
            })
        }
    }

    fn list_locale_files(
        &self,
        dir: &Path,
        allowed_roots: &[PathBuf],
    ) -> Result<Vec<DiscoveredLocaleFile>, I18nError> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = allowed_roots;
            Err(I18nError::Io {
                path: dir.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "discovering i18n locale directories on disk is not supported on wasm32; use include_locales! instead",
                ),
            })
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let canon_dir = validate_catalog_dir(dir, allowed_roots)?;
            let mut discovered = Vec::new();
            collect_fs_locale_files(&canon_dir, &canon_dir, &mut discovered)?;
            discovered.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
            Ok(discovered)
        }
    }

    fn system_locale(&self) -> Option<String> {
        self.system_locales().into_iter().next()
    }

    fn system_locales(&self) -> Vec<String> {
        #[cfg(target_arch = "wasm32")]
        {
            detect_web_locales()
                .into_iter()
                .filter_map(|raw| normalize_posix_locale_tag(&raw))
                .collect()
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut out = Vec::new();
            for key in ["LC_ALL", "LC_MESSAGES"] {
                if let Ok(raw) = std::env::var(key)
                    && let Some(tag) = normalize_posix_locale_tag(&raw)
                {
                    out.push(tag);
                    return out;
                }
            }
            if let Ok(raw_list) = std::env::var("LANGUAGE") {
                for item in raw_list.split(':') {
                    if let Some(tag) = normalize_posix_locale_tag(item)
                        && !out.contains(&tag)
                    {
                        out.push(tag);
                    }
                }
            }
            if let Ok(raw) = std::env::var("LANG")
                && let Some(tag) = normalize_posix_locale_tag(&raw)
                && !out.contains(&tag)
            {
                out.push(tag);
            }
            out
        }
    }
}

/// Deterministic [`CatalogFileLoader`] backed by [`MockIoHub`] with zero host OS/filesystem I/O.
#[derive(Debug, Clone)]
pub struct MockIoCatalogLoader {
    hub: Arc<MockIoHub>,
}

impl MockIoCatalogLoader {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

fn reject_parent_dir_traversal(path: &Path) -> Result<(), I18nError> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "catalog path must not contain parent-directory traversal (`..`)",
            ),
        });
    }
    Ok(())
}

impl CatalogFileLoader for MockIoCatalogLoader {
    fn read_catalog_file(
        &self,
        path: &Path,
        _allowed_roots: &[PathBuf],
    ) -> Result<String, I18nError> {
        reject_parent_dir_traversal(path)?;
        let key = path.to_string_lossy();
        self.hub.i18n_read_file(&key).ok_or_else(|| I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "mock i18n catalog file not found",
            ),
        })
    }

    fn list_locale_files(
        &self,
        dir: &Path,
        _allowed_roots: &[PathBuf],
    ) -> Result<Vec<DiscoveredLocaleFile>, I18nError> {
        reject_parent_dir_traversal(dir)?;
        let snapshot = self.hub.i18n_snapshot();
        let dir_norm = dir.to_string_lossy().replace('\\', "/");
        let dir_trimmed = dir_norm.trim_end_matches('/');
        let prefix = format!("{dir_trimmed}/");

        let mut saw_under_dir = false;
        let mut discovered = Vec::new();

        for orig_key in snapshot.files.keys() {
            let key_norm = orig_key.replace('\\', "/");
            let Some(rel_str) = key_norm.strip_prefix(&prefix) else {
                continue;
            };
            if rel_str.is_empty() {
                continue;
            }
            saw_under_dir = true;
            if rel_str
                .split('/')
                .any(|seg| seg.is_empty() || seg.starts_with('.'))
            {
                continue;
            }
            let rel_path = PathBuf::from(rel_str);
            let Some(format) = CatalogFormat::from_path(&rel_path) else {
                continue;
            };
            discovered.push(DiscoveredLocaleFile {
                path: PathBuf::from(orig_key),
                relative_path: rel_path,
                format,
            });
        }

        if !saw_under_dir {
            return Err(I18nError::Io {
                path: dir.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "mock i18n locales directory not found",
                ),
            });
        }

        discovered.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
        Ok(discovered)
    }

    fn system_locale(&self) -> Option<String> {
        self.hub.i18n_system_locale()
    }
}

fn active_catalog_loader(
    explicit: &Option<Arc<dyn CatalogFileLoader>>,
) -> Arc<dyn CatalogFileLoader> {
    if let Some(loader) = explicit {
        return Arc::clone(loader);
    }
    if let Some(hub) = draki_runtime::mock_io::global_hub() {
        return Arc::new(MockIoCatalogLoader::new(hub));
    }
    Arc::new(FsCatalogLoader)
}

struct EngineInner {
    state: RwLock<EngineState>,
    listeners: Mutex<Vec<Arc<dyn I18nEventListener>>>,
    app_handle: Mutex<Option<AppHandle>>,
    allowed_roots: Mutex<Vec<PathBuf>>,
    loader: Mutex<Option<Arc<dyn CatalogFileLoader>>>,
}

/// Thread-safe, cloneable, poison-tolerant dynamic internationalization engine supporting
/// standalone external `.json`/`.yml`/`.toml` locale catalogs, compile-time embedded catalogs,
/// OTA overrides, BCP-47 fallback chains, cross-locale diagnostics, and ICU formatting.
#[derive(Clone)]
pub struct I18nEngine {
    inner: Arc<EngineInner>,
}

impl std::fmt::Debug for I18nEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (default_locale, current_locale, catalog_count) = {
            let guard = read_or_recover(&self.inner.state);
            (
                guard.default_locale.clone(),
                guard.current_locale.clone(),
                guard.catalogs.len(),
            )
        };
        f.debug_struct("I18nEngine")
            .field("default_locale", &default_locale)
            .field("current_locale", &current_locale)
            .field("catalog_count", &catalog_count)
            .finish()
    }
}

/// Reads preferred browser locales from `window.navigator.languages` / `navigator.language`
/// on `wasm32`, returning an empty list on non-WASM targets.
pub fn detect_web_locales() -> Vec<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return Vec::new();
        };
        let navigator = window.navigator();
        let mut locales = Vec::new();
        let langs = navigator.languages();
        for idx in 0..langs.length() {
            if let Some(raw) = langs.get(idx).as_string() {
                let trimmed = raw.trim();
                if !trimmed.is_empty() && !locales.iter().any(|existing| existing == trimmed) {
                    locales.push(trimmed.to_string());
                }
            }
        }
        if let Some(primary) = navigator.language() {
            let trimmed = primary.trim();
            if !trimmed.is_empty() && !locales.iter().any(|existing| existing == trimmed) {
                locales.push(trimmed.to_string());
            }
        }
        locales
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        Vec::new()
    }
}

impl I18nEngine {
    pub fn new(default_locale: &str) -> Result<Self, I18nError> {
        let parsed = Locale::parse(default_locale)?;
        let state = EngineState::new(parsed.clone(), parsed);
        let initial_loader = draki_runtime::mock_io::global_hub()
            .map(|hub| Arc::new(MockIoCatalogLoader::new(hub)) as Arc<dyn CatalogFileLoader>);
        Ok(Self {
            inner: Arc::new(EngineInner {
                state: RwLock::new(state),
                listeners: Mutex::new(Vec::new()),
                app_handle: Mutex::new(None),
                allowed_roots: Mutex::new(Vec::new()),
                loader: Mutex::new(initial_loader),
            }),
        })
    }

    /// Discovers and loads all external locale catalog files (`.json`, `.yml`, `.yaml`, `.toml`,
    /// including namespaced `<locale>/<ns>.*` subdirectories and `rust-i18n` `_version: 2` files)
    /// from `locales_dir`, configuring `locales_dir` as an allowed root and validating ICU syntax
    /// and cross-locale placeholder parity.
    pub fn from_locales_dir(
        locales_dir: impl AsRef<Path>,
        default_locale: &str,
    ) -> Result<Self, I18nError> {
        let dir_path = locales_dir.as_ref().to_path_buf();
        let engine = Self::new(default_locale)?;
        engine.set_allowed_roots(vec![dir_path.clone()]);
        engine.load_locales_dir(&dir_path)?;
        engine.validate_catalogs(true)?;
        Ok(engine)
    }

    /// Creates an [`I18nEngine`] whose `default_locale` is `fallback` and whose initial
    /// `current_locale` is initialized from [`CatalogFileLoader::system_locales`] (automatically
    /// routing through [`MockIoHub`] when Mock IO is active).
    pub fn with_system_locale(fallback: &str) -> Result<Self, I18nError> {
        let loader = active_catalog_loader(&None);
        let preferred = loader.system_locales();
        Self::from_preferred_locales(&preferred, fallback)
    }

    /// Creates an [`I18nEngine`] whose `default_locale` is `fallback` and whose initial
    /// `current_locale` is initialized from [`detect_web_locales`] when a valid BCP-47 locale is
    /// reported by the browser (or [`MockIoHub::i18n_system_locale`] when Mock IO is active).
    pub fn with_web_navigator_locale(fallback: &str) -> Result<Self, I18nError> {
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            let preferred: Vec<String> = hub.i18n_system_locale().into_iter().collect();
            return Self::from_preferred_locales(&preferred, fallback);
        }
        let detected = detect_web_locales();
        Self::from_preferred_locales(&detected, fallback)
    }

    /// Creates an [`I18nEngine`] using `fallback` as the default locale and selecting the first
    /// valid BCP-47 or POSIX locale from `preferred` as the initial active locale.
    pub fn from_preferred_locales(preferred: &[String], fallback: &str) -> Result<Self, I18nError> {
        let fallback_locale = Locale::parse(fallback)?;
        let current_locale = preferred
            .iter()
            .find_map(|raw| {
                let trimmed = raw.trim();
                if trimmed.eq_ignore_ascii_case("system") || trimmed.eq_ignore_ascii_case("auto") {
                    return None;
                }
                normalize_posix_locale_tag(trimmed).and_then(|tag| Locale::parse(&tag).ok())
            })
            .unwrap_or_else(|| fallback_locale.clone());
        let state = EngineState::new(fallback_locale, current_locale);
        let initial_loader = draki_runtime::mock_io::global_hub()
            .map(|hub| Arc::new(MockIoCatalogLoader::new(hub)) as Arc<dyn CatalogFileLoader>);
        Ok(Self {
            inner: Arc::new(EngineInner {
                state: RwLock::new(state),
                listeners: Mutex::new(Vec::new()),
                app_handle: Mutex::new(None),
                allowed_roots: Mutex::new(Vec::new()),
                loader: Mutex::new(initial_loader),
            }),
        })
    }

    /// Overrides the [`CatalogFileLoader`] used by this engine for `load_catalog_file` and `load_locales_dir`.
    pub fn with_catalog_loader(self, loader: Arc<dyn CatalogFileLoader>) -> Self {
        *lock_or_recover(&self.inner.loader) = Some(loader);
        self
    }

    fn resolve_loader(&self) -> Arc<dyn CatalogFileLoader> {
        let guard = lock_or_recover(&self.inner.loader);
        active_catalog_loader(&guard)
    }

    pub(crate) fn attach_handle(&self, handle: AppHandle) {
        *lock_or_recover(&self.inner.app_handle) = Some(handle);
    }

    pub(crate) fn detach_handle(&self) {
        *lock_or_recover(&self.inner.app_handle) = None;
    }

    pub fn add_listener(&self, listener: Arc<dyn I18nEventListener>) {
        lock_or_recover(&self.inner.listeners).push(listener);
    }

    pub fn set_missing_key_policy(&self, policy: MissingKeyPolicy) {
        write_or_recover(&self.inner.state).missing_key_policy = policy;
    }

    pub fn missing_key_policy(&self) -> MissingKeyPolicy {
        read_or_recover(&self.inner.state)
            .missing_key_policy
            .clone()
    }

    pub fn default_locale(&self) -> Locale {
        read_or_recover(&self.inner.state).default_locale.clone()
    }

    pub fn current_locale(&self) -> Locale {
        read_or_recover(&self.inner.state).current_locale.clone()
    }

    pub fn direction(&self) -> TextDirection {
        let guard = read_or_recover(&self.inner.state);
        resolve_direction_locked(&guard, &guard.current_locale)
    }

    pub fn direction_for(&self, locale: &str) -> Result<TextDirection, I18nError> {
        let parsed = Locale::parse(locale)?;
        let guard = read_or_recover(&self.inner.state);
        Ok(resolve_direction_locked(&guard, &parsed))
    }

    pub fn set_direction_override(
        &self,
        locale: &str,
        direction: TextDirection,
    ) -> Result<(), I18nError> {
        let parsed = Locale::parse(locale)?;
        write_or_recover(&self.inner.state)
            .direction_overrides
            .insert(parsed, direction);
        Ok(())
    }

    pub fn clear_direction_override(&self, locale: &str) -> Result<bool, I18nError> {
        let parsed = Locale::parse(locale)?;
        let removed = write_or_recover(&self.inner.state)
            .direction_overrides
            .remove(&parsed)
            .is_some();
        Ok(removed)
    }

    pub fn available_locales(&self) -> Vec<Locale> {
        let guard = read_or_recover(&self.inner.state);
        let mut locales: BTreeSet<Locale> = guard.catalogs.keys().cloned().collect();
        locales.extend(guard.overrides.keys().cloned());
        locales.into_iter().collect()
    }

    /// Negotiates the best supported catalog [`Locale`] for `requested` (handling `"system"`,
    /// `"auto"`, POSIX `zh_CN.UTF-8` tags, and extended BCP-47 fallback chains against loaded locales).
    pub fn negotiate_locale(&self, requested: &str) -> Locale {
        let available = self.available_locales();
        let fallback = self.default_locale();
        let trimmed = requested.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("system")
            || trimmed.eq_ignore_ascii_case("auto")
        {
            let sys_tags = self.resolve_loader().system_locales();
            if !sys_tags.is_empty() {
                return negotiate_locales(&sys_tags, &available, &fallback);
            }
            return fallback;
        }
        negotiate_locale(trimmed, &available, &fallback)
    }

    /// Negotiates `requested` against loaded locales (resolving `"system"` and POSIX tags)
    /// and switches the active locale to the negotiated target.
    pub fn set_negotiated_locale(&self, requested: &str) -> Result<Locale, I18nError> {
        let resolved = self.negotiate_locale(requested);
        self.set_locale(resolved.as_str())
    }

    /// Switches the active locale, updates the cached lookup chain, and notifies listeners / host
    /// when the locale changes.
    pub fn set_locale(&self, locale: &str) -> Result<Locale, I18nError> {
        let next = Locale::parse(locale)?;
        let change_event = {
            let mut guard = write_or_recover(&self.inner.state);
            if guard.current_locale == next {
                None
            } else {
                guard.active_chain = next.extended_lookup_chain(Some(&guard.default_locale));
                let from = std::mem::replace(&mut guard.current_locale, next.clone());
                let direction = resolve_direction_locked(&guard, &next);
                Some(I18nEvent::LocaleChanged {
                    from,
                    to: next.clone(),
                    direction,
                })
            }
        };
        if let Some(event) = change_event {
            self.emit_event(&event);
        }
        Ok(next)
    }

    fn merge_flat_entries(
        &self,
        parsed: Locale,
        entries: BTreeMap<String, String>,
    ) -> Result<usize, I18nError> {
        let key_count = entries.len();
        {
            let mut guard = write_or_recover(&self.inner.state);
            let slot = guard.catalogs.entry(parsed.clone()).or_default();
            for key in entries.keys() {
                if !slot.contains_key(key) {
                    check_flat_key_collision(parsed.as_str(), slot, key, "")?;
                }
            }
            slot.extend(entries);
        }
        self.emit_event(&I18nEvent::CatalogLoaded {
            locale: parsed,
            key_count,
        });
        Ok(key_count)
    }

    /// Loads or merges pre-flattened key/template pairs into `locale`.
    pub fn load_catalog_map(
        &self,
        locale: &str,
        entries: BTreeMap<String, String>,
    ) -> Result<usize, I18nError> {
        let parsed = Locale::parse(locale)?;
        let mut checked = BTreeMap::new();
        for (key, val) in entries {
            validate_key(&key)?;
            check_flat_key_collision(parsed.as_str(), &checked, &key, "")?;
            checked.insert(key, val);
        }
        self.merge_flat_entries(parsed, checked)
    }

    /// Loads a JSON, YAML, or TOML catalog string into `locale`.
    pub fn load_catalog_str(
        &self,
        locale: &str,
        format: CatalogFormat,
        raw: &str,
    ) -> Result<usize, I18nError> {
        self.load_catalog_str_with_prefix(locale, format, "", raw)
    }

    /// Loads a JSON, YAML, or TOML catalog string into `locale` under a dot-separated `prefix`
    /// namespace (e.g. `"settings"` for `locales/en/settings.yml`).
    pub fn load_catalog_str_with_prefix(
        &self,
        locale: &str,
        format: CatalogFormat,
        prefix: &str,
        raw: &str,
    ) -> Result<usize, I18nError> {
        let parsed = Locale::parse(locale)?;
        match parse_catalog_document(parsed.as_str(), format, raw, prefix)? {
            ParsedCatalog::Single(flat) => self.merge_flat_entries(parsed, flat),
            ParsedCatalog::MultiV2(mut by_locale) => {
                let entries = by_locale.remove(&parsed).unwrap_or_default();
                self.merge_flat_entries(parsed, entries)
            }
        }
    }

    /// Loads a `rust-i18n` `_version: 2` multi-locale shared catalog string across all locales it defines.
    pub fn load_shared_catalog_str(
        &self,
        format: CatalogFormat,
        raw: &str,
    ) -> Result<usize, I18nError> {
        match parse_catalog_document("shared", format, raw, "")? {
            ParsedCatalog::MultiV2(by_locale) => {
                let mut total = 0usize;
                for (loc, entries) in by_locale {
                    total += self.merge_flat_entries(loc, entries)?;
                }
                Ok(total)
            }
            ParsedCatalog::Single(_) => Err(I18nError::CatalogFormat {
                locale: "shared".to_string(),
                reason: "shared multi-locale catalog must declare `_version: 2`".to_string(),
            }),
        }
    }

    /// Dynamically loads a JSON catalog (supporting nested object flattening) into `locale`.
    pub fn load_catalog_json(&self, locale: &str, raw_json: &str) -> Result<usize, I18nError> {
        self.load_catalog_str(locale, CatalogFormat::Json, raw_json)
    }

    /// Dynamically loads a YAML catalog (`.yml` / `.yaml`, supporting nested mappings and block scalars) into `locale`.
    pub fn load_catalog_yaml(&self, locale: &str, raw_yaml: &str) -> Result<usize, I18nError> {
        self.load_catalog_str(locale, CatalogFormat::Yaml, raw_yaml)
    }

    /// Dynamically loads a TOML catalog (`.toml`, supporting tables, dotted keys, and multiline strings) into `locale`.
    pub fn load_catalog_toml(&self, locale: &str, raw_toml: &str) -> Result<usize, I18nError> {
        self.load_catalog_str(locale, CatalogFormat::Toml, raw_toml)
    }

    /// Restricts [`Self::load_catalog_file`] and [`Self::load_locales_dir`] (plus `load_file` /
    /// `load_dir` plugin commands) to paths whose canonical location sits inside one of `roots`.
    /// An empty list rejects every filesystem load.
    pub fn set_allowed_roots(&self, roots: Vec<PathBuf>) {
        *lock_or_recover(&self.inner.allowed_roots) = roots;
    }

    /// Dynamically loads a `.json`, `.yml`, `.yaml`, or `.toml` catalog file from disk into `locale`.
    ///
    /// On `wasm32`, returns a clean [`I18nError::Io`] (`ErrorKind::Unsupported`) error instead
    /// of attempting filesystem I/O. On native targets the path must sit inside a configured
    /// allowed root, must not traverse symlinks or `..`, and must be a regular file at most 4 MiB.
    pub fn load_catalog_file(
        &self,
        locale: &str,
        path: impl AsRef<Path>,
    ) -> Result<usize, I18nError> {
        let parsed = Locale::parse(locale)?;
        let path_ref = path.as_ref();
        let format = CatalogFormat::from_path(path_ref).unwrap_or(CatalogFormat::Json);
        let roots = lock_or_recover(&self.inner.allowed_roots).clone();
        let loader = self.resolve_loader();
        let raw = loader.read_catalog_file(path_ref, &roots)?;
        self.load_catalog_str(parsed.as_str(), format, &raw)
    }

    /// Discovers and loads all external locale catalog files (`.json`, `.yml`, `.yaml`, `.toml`)
    /// inside `locales_dir`, supporting:
    /// - `<locales_dir>/<locale>.{json,yml,yaml,toml}`
    /// - `<locales_dir>/<locale>/<namespace>.{json,yml,yaml,toml}` (including nested subdirectories and `index.*`)
    /// - `rust-i18n` `_version: 1` and `_version: 2` multi-locale files
    pub fn load_locales_dir(&self, locales_dir: impl AsRef<Path>) -> Result<usize, I18nError> {
        let dir_ref = locales_dir.as_ref();
        let roots = lock_or_recover(&self.inner.allowed_roots).clone();
        let loader = self.resolve_loader();
        let discovered = loader.list_locale_files(dir_ref, &roots)?;

        if discovered.is_empty() {
            return Err(I18nError::CatalogValidation {
                reason: format!(
                    "no locale catalog files (.json, .yml, .yaml, .toml) found in `{}`",
                    dir_ref.display()
                ),
            });
        }

        let mut seen_top_locale_files: BTreeMap<Locale, (PathBuf, String)> = BTreeMap::new();
        let mut seen_locale_dirs: BTreeMap<Locale, String> = BTreeMap::new();
        let mut seen_namespace_stems: BTreeMap<(Locale, String), PathBuf> = BTreeMap::new();
        let mut staged: BTreeMap<Locale, BTreeMap<String, String>> = BTreeMap::new();

        for item in discovered {
            let components: Vec<String> = item
                .relative_path
                .components()
                .filter_map(|c| match c {
                    Component::Normal(os) => os.to_str().map(ToString::to_string),
                    _ => None,
                })
                .collect();
            if components.is_empty() {
                continue;
            }

            let raw = loader.read_catalog_file(&item.path, &roots)?;

            if components.len() == 1 {
                let file_name = &components[0];
                let stem = Path::new(file_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(file_name);

                let parsed_doc = parse_catalog_document(stem, item.format, &raw, "")?;
                match parsed_doc {
                    ParsedCatalog::MultiV2(by_locale) => {
                        for (loc, entries) in by_locale {
                            merge_staged_entries(
                                &loc,
                                entries,
                                staged.entry(loc.clone()).or_default(),
                            )?;
                        }
                    }
                    ParsedCatalog::Single(flat) => {
                        let locale = Locale::parse(stem)?;
                        if let Some((prev, _)) = seen_top_locale_files.get(&locale) {
                            return Err(I18nError::CatalogFormat {
                                locale: locale.as_str().to_string(),
                                reason: format!(
                                    "duplicate top-level locale files `{}` and `{}` both canonicalize to `{locale}`",
                                    prev.display(),
                                    item.relative_path.display()
                                ),
                            });
                        }
                        if let Some(prev_dir) = seen_locale_dirs.get(&locale)
                            && prev_dir != stem
                        {
                            return Err(I18nError::CatalogFormat {
                                locale: locale.as_str().to_string(),
                                reason: format!(
                                    "duplicate locale sources `{prev_dir}/` and `{}` both canonicalize to `{locale}`",
                                    item.relative_path.display()
                                ),
                            });
                        }
                        seen_top_locale_files.insert(
                            locale.clone(),
                            (item.relative_path.clone(), stem.to_string()),
                        );
                        merge_staged_entries(
                            &locale,
                            flat,
                            staged.entry(locale.clone()).or_default(),
                        )?;
                    }
                }
            } else {
                let dir_name = &components[0];
                let locale = Locale::parse(dir_name)?;
                if let Some(prev_dir) = seen_locale_dirs.get(&locale)
                    && prev_dir != dir_name
                {
                    return Err(I18nError::CatalogFormat {
                        locale: locale.as_str().to_string(),
                        reason: format!(
                            "duplicate locale directories `{prev_dir}/` and `{dir_name}/` both canonicalize to `{locale}`"
                        ),
                    });
                }
                if let Some((prev_file, prev_stem)) = seen_top_locale_files.get(&locale)
                    && prev_stem != dir_name
                {
                    return Err(I18nError::CatalogFormat {
                        locale: locale.as_str().to_string(),
                        reason: format!(
                            "duplicate locale sources `{}` and `{dir_name}/` both canonicalize to `{locale}`",
                            prev_file.display()
                        ),
                    });
                }
                seen_locale_dirs
                    .entry(locale.clone())
                    .or_insert_with(|| dir_name.clone());

                let Some(file_name) = components.last() else {
                    continue;
                };
                let stem = Path::new(file_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(file_name);

                let mut stem_id_parts = components[1..components.len() - 1].to_vec();
                stem_id_parts.push(stem.to_string());
                let stem_id = stem_id_parts.join(".");

                if let Some(prev) = seen_namespace_stems.get(&(locale.clone(), stem_id.clone())) {
                    return Err(I18nError::CatalogFormat {
                        locale: locale.as_str().to_string(),
                        reason: format!(
                            "duplicate namespace locale files `{}` and `{}` resolve to `{stem_id}`",
                            prev.display(),
                            item.relative_path.display()
                        ),
                    });
                }
                seen_namespace_stems.insert((locale.clone(), stem_id), item.relative_path.clone());

                let mut ns_parts = components[1..components.len() - 1].to_vec();
                if stem != "index" {
                    ns_parts.push(stem.to_string());
                }
                let namespace = ns_parts.join(".");

                match parse_catalog_document(locale.as_str(), item.format, &raw, &namespace)? {
                    ParsedCatalog::Single(flat) => {
                        merge_staged_entries(
                            &locale,
                            flat,
                            staged.entry(locale.clone()).or_default(),
                        )?;
                    }
                    ParsedCatalog::MultiV2(_) => {
                        return Err(I18nError::CatalogFormat {
                            locale: locale.as_str().to_string(),
                            reason: format!(
                                "namespaced locale file `{}` must not declare `_version: 2`",
                                item.relative_path.display()
                            ),
                        });
                    }
                }
            }
        }

        if staged.is_empty() {
            return Err(I18nError::CatalogValidation {
                reason: format!(
                    "locale catalog files in `{}` did not define any locales",
                    dir_ref.display()
                ),
            });
        }

        let mut total_keys = 0usize;
        for (locale, entries) in staged {
            total_keys += self.merge_flat_entries(locale, entries)?;
        }
        Ok(total_keys)
    }

    /// Inspects all loaded catalogs, validating ICU message syntax on every entry and returning
    /// structured missing-key, extra-key, and cross-locale placeholder-mismatch diagnostics.
    pub fn diagnose_catalogs(&self) -> Result<CatalogDiagnostics, I18nError> {
        let (default_locale, snapshot) = {
            let guard = read_or_recover(&self.inner.state);
            (guard.default_locale.clone(), guard.catalogs.clone())
        };

        if snapshot.is_empty() {
            return Err(I18nError::CatalogValidation {
                reason: "no locale catalogs are loaded".to_string(),
            });
        }
        let Some(default_entries) = snapshot.get(&default_locale) else {
            let loaded: Vec<String> = snapshot.keys().map(ToString::to_string).collect();
            return Err(I18nError::CatalogValidation {
                reason: format!(
                    "default locale `{default_locale}` is not defined in loaded catalogs [{}]",
                    loaded.join(", ")
                ),
            });
        };

        let locales: Vec<Locale> = snapshot.keys().cloned().collect();
        let mut all_keys_set = BTreeSet::new();
        let mut placeholders_by_locale: BTreeMap<Locale, BTreeMap<String, Vec<String>>> =
            BTreeMap::new();

        for (locale, entries) in &snapshot {
            let mut per_key = BTreeMap::new();
            for (key, template) in entries {
                all_keys_set.insert(key.clone());
                let vars = extract_placeholders(template)?;
                per_key.insert(key.clone(), vars.into_iter().collect());
            }
            placeholders_by_locale.insert(locale.clone(), per_key);
        }

        let keys: Vec<String> = all_keys_set.into_iter().collect();
        let mut missing_keys: BTreeMap<Locale, Vec<String>> = BTreeMap::new();
        let mut extra_keys: BTreeMap<Locale, Vec<String>> = BTreeMap::new();

        for (locale, entries) in &snapshot {
            let missing: Vec<String> = keys
                .iter()
                .filter(|k| !entries.contains_key(*k))
                .cloned()
                .collect();
            if !missing.is_empty() {
                missing_keys.insert(locale.clone(), missing);
            }
            if *locale != default_locale {
                let extras: Vec<String> = entries
                    .keys()
                    .filter(|k| !default_entries.contains_key(*k))
                    .cloned()
                    .collect();
                if !extras.is_empty() {
                    extra_keys.insert(locale.clone(), extras);
                }
            }
        }

        let mut ordered_locales = Vec::with_capacity(locales.len());
        ordered_locales.push(default_locale.clone());
        for loc in &locales {
            if *loc != default_locale {
                ordered_locales.push(loc.clone());
            }
        }

        let mut placeholder_mismatches = Vec::new();
        for key in &keys {
            let mut ref_locale: Option<&Locale> = None;
            let mut ref_vars: Option<&Vec<String>> = None;

            for loc in &ordered_locales {
                let Some(vars) = placeholders_by_locale.get(loc).and_then(|m| m.get(key)) else {
                    continue;
                };
                match (ref_locale, ref_vars) {
                    (None, None) => {
                        ref_locale = Some(loc);
                        ref_vars = Some(vars);
                    }
                    (Some(expected_loc), Some(expected_vars)) => {
                        if vars != expected_vars {
                            placeholder_mismatches.push(PlaceholderMismatch {
                                key: key.clone(),
                                expected_locale: expected_loc.clone(),
                                expected: expected_vars.clone(),
                                actual_locale: loc.clone(),
                                actual: vars.clone(),
                            });
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }

        Ok(CatalogDiagnostics {
            locales,
            default_locale,
            keys,
            missing_keys,
            extra_keys,
            placeholder_mismatches,
        })
    }

    /// Validates all loaded catalogs for ICU syntax, cross-locale placeholder parity, and
    /// (when `allow_partial_locales` is `false`) complete key parity across every locale.
    pub fn validate_catalogs(&self, allow_partial_locales: bool) -> Result<(), I18nError> {
        let diag = self.diagnose_catalogs()?;
        if !allow_partial_locales && let Some((locale, missing)) = diag.missing_keys.iter().next() {
            return Err(I18nError::CatalogValidation {
                reason: format!(
                    "locale `{locale}` is missing required translation key(s): {}",
                    missing.join(", ")
                ),
            });
        }
        if !diag.placeholder_mismatches.is_empty() {
            let details: Vec<String> = diag
                .placeholder_mismatches
                .iter()
                .map(|m| {
                    format!(
                        "placeholder mismatch for key `{}` [{}]: locale `{}` expects {{{}}} but locale `{}` uses {{{}}}",
                        m.key,
                        m.diagnostic_id(),
                        m.expected_locale,
                        m.expected.join(", "),
                        m.actual_locale,
                        m.actual.join(", ")
                    )
                })
                .collect();
            return Err(I18nError::CatalogValidation {
                reason: details.join("; "),
            });
        }
        Ok(())
    }

    /// Removes all loaded catalog entries, overrides, and direction overrides for `locale`.
    pub fn unload_locale(&self, locale: &str) -> Result<bool, I18nError> {
        let parsed = Locale::parse(locale)?;
        let removed = {
            let mut guard = write_or_recover(&self.inner.state);
            let c = guard.catalogs.remove(&parsed).is_some();
            let o = guard.overrides.remove(&parsed).is_some();
            let d = guard.direction_overrides.remove(&parsed).is_some();
            c || o || d
        };
        Ok(removed)
    }

    /// Installs an OTA runtime translation override taking priority over loaded catalogs.
    pub fn set_override(
        &self,
        locale: &str,
        key: &str,
        template: impl Into<String>,
    ) -> Result<(), I18nError> {
        let parsed = Locale::parse(locale)?;
        validate_key(key)?;
        let template_str = template.into();
        {
            let mut guard = write_or_recover(&self.inner.state);
            guard
                .overrides
                .entry(parsed.clone())
                .or_default()
                .insert(key.to_string(), template_str);
        }
        self.emit_event(&I18nEvent::OverrideUpdated {
            locale: parsed,
            key: key.to_string(),
        });
        Ok(())
    }

    /// Removes a single runtime override for `(locale, key)`.
    pub fn remove_override(&self, locale: &str, key: &str) -> Result<bool, I18nError> {
        let parsed = Locale::parse(locale)?;
        validate_key(key)?;
        let removed = {
            let mut guard = write_or_recover(&self.inner.state);
            let mut did_remove = false;
            let mut empty = false;
            if let Some(map) = guard.overrides.get_mut(&parsed) {
                did_remove = map.remove(key).is_some();
                empty = map.is_empty();
            }
            if empty {
                guard.overrides.remove(&parsed);
            }
            did_remove
        };
        if removed {
            self.emit_event(&I18nEvent::OverrideRemoved {
                locale: parsed,
                key: key.to_string(),
            });
        }
        Ok(removed)
    }

    /// Clears runtime overrides for a single `locale` or across all locales when `None`.
    pub fn clear_overrides(&self, locale: Option<&str>) -> Result<usize, I18nError> {
        let target = locale.map(Locale::parse).transpose()?;
        let cleared = {
            let mut guard = write_or_recover(&self.inner.state);
            match &target {
                Some(loc) => guard.overrides.remove(loc).map_or(0, |m| m.len()),
                None => {
                    let total: usize = guard.overrides.values().map(BTreeMap::len).sum();
                    guard.overrides.clear();
                    total
                }
            }
        };
        self.emit_event(&I18nEvent::OverridesCleared {
            locale: target,
            cleared,
        });
        Ok(cleared)
    }

    /// Returns `true` if `key` resolves in the current locale's fallback chain.
    pub fn has_key(&self, key: &str) -> bool {
        let guard = read_or_recover(&self.inner.state);
        lookup_active_ref_locked(&guard, key).is_some()
    }

    /// Returns `true` if `key` resolves for `locale` along its fallback chain.
    pub fn has_key_for(&self, locale: &str, key: &str) -> Result<bool, I18nError> {
        let parsed = Locale::parse(locale)?;
        let guard = read_or_recover(&self.inner.state);
        Ok(lookup_for_locale_locked(&guard, &parsed, key).is_some())
    }

    /// Returns the raw template resolved for `key` in the current locale without formatting.
    pub fn resolve_raw(&self, key: &str) -> Option<String> {
        let guard = read_or_recover(&self.inner.state);
        lookup_active_ref_locked(&guard, key).map(|(_, tpl)| tpl.to_string())
    }

    /// Resolves and formats `key` in the current locale with no interpolation arguments.
    ///
    /// Fast-paths templates without `{...}` ICU braces so static lookups perform a single
    /// `String` allocation with zero `Locale` cloning or parser overhead.
    pub fn translate(&self, key: &str) -> String {
        self.t_with_args(key, &[])
    }

    /// Short alias for [`Self::translate`].
    #[inline]
    pub fn t(&self, key: &str) -> String {
        self.t_with_args(key, &[])
    }

    /// Resolves and formats `key` in the current locale with typed `args`, falling back gracefully
    /// to the raw template if runtime ICU syntax fails or to [`MissingKeyPolicy`] if `key` is absent.
    ///
    /// Fast-paths templates without `{...}` ICU braces so non-interpolated translations allocate
    /// only the returned `String`.
    pub fn t_with_args(&self, key: &str, args: &[(&str, FormatValue)]) -> String {
        let miss = {
            let guard = read_or_recover(&self.inner.state);
            if let Some((resolved_loc, tpl)) = lookup_active_ref_locked(&guard, key) {
                if !has_icu_braces(tpl) {
                    return tpl.to_string();
                }
                return format_template(resolved_loc, tpl, args)
                    .unwrap_or_else(|_| tpl.to_string());
            }
            (
                guard.current_locale.clone(),
                guard.missing_key_policy.resolve(key),
            )
        };
        self.emit_event(&I18nEvent::MissingKey {
            locale: miss.0,
            key: key.to_string(),
        });
        miss.1
    }

    /// Resolves and formats `key` in the current locale using ICU message formatting.
    pub fn format(&self, key: &str, args: &[(&str, FormatValue)]) -> Result<String, I18nError> {
        let miss = {
            let guard = read_or_recover(&self.inner.state);
            if let Some((resolved_loc, tpl)) = lookup_active_ref_locked(&guard, key) {
                if !has_icu_braces(tpl) {
                    return Ok(tpl.to_string());
                }
                return format_template(resolved_loc, tpl, args);
            }
            (
                guard.current_locale.clone(),
                guard.missing_key_policy.resolve(key),
            )
        };
        self.emit_event(&I18nEvent::MissingKey {
            locale: miss.0,
            key: key.to_string(),
        });
        Ok(miss.1)
    }

    /// Resolves and formats `key` for an explicit `locale` without changing the active locale.
    pub fn format_for(
        &self,
        locale: &str,
        key: &str,
        args: &[(&str, FormatValue)],
    ) -> Result<String, I18nError> {
        let parsed = Locale::parse(locale)?;
        let fallback_str = {
            let guard = read_or_recover(&self.inner.state);
            if let Some((resolved_loc, tpl)) = lookup_for_locale_locked(&guard, &parsed, key) {
                if !has_icu_braces(tpl) {
                    return Ok(tpl.to_string());
                }
                return format_template(&resolved_loc, tpl, args);
            }
            guard.missing_key_policy.resolve(key)
        };
        self.emit_event(&I18nEvent::MissingKey {
            locale: parsed,
            key: key.to_string(),
        });
        Ok(fallback_str)
    }

    /// Resolves and formats `key` with owned `(String, FormatValue)` arguments.
    pub fn format_owned(
        &self,
        locale: Option<&str>,
        key: &str,
        args: &[(String, FormatValue)],
    ) -> Result<String, I18nError> {
        let explicit = locale.map(Locale::parse).transpose()?;
        let miss = {
            let guard = read_or_recover(&self.inner.state);
            match explicit {
                None => {
                    if let Some((resolved_loc, tpl)) = lookup_active_ref_locked(&guard, key) {
                        if !has_icu_braces(tpl) {
                            return Ok(tpl.to_string());
                        }
                        return format_template_owned(resolved_loc, tpl, args);
                    }
                    (
                        guard.current_locale.clone(),
                        guard.missing_key_policy.resolve(key),
                    )
                }
                Some(target) => {
                    if let Some((resolved_loc, tpl)) =
                        lookup_for_locale_locked(&guard, &target, key)
                    {
                        if !has_icu_braces(tpl) {
                            return Ok(tpl.to_string());
                        }
                        return format_template_owned(&resolved_loc, tpl, args);
                    }
                    (target, guard.missing_key_policy.resolve(key))
                }
            }
        };
        self.emit_event(&I18nEvent::MissingKey {
            locale: miss.0,
            key: key.to_string(),
        });
        Ok(miss.1)
    }

    fn emit_event(&self, event: &I18nEvent) {
        let listeners: Vec<Arc<dyn I18nEventListener>> =
            lock_or_recover(&self.inner.listeners).clone();
        for listener in listeners {
            listener.on_i18n_event(event);
        }

        let handle = lock_or_recover(&self.inner.app_handle).clone();
        if let Some(app_handle) = handle {
            let pe = event.to_plugin_event();
            let _ = app_handle.emit_plugin_event(pe.plugin, pe.kind, pe.payload);
        }
    }
}

fn merge_staged_entries(
    locale: &Locale,
    incoming: BTreeMap<String, String>,
    target: &mut BTreeMap<String, String>,
) -> Result<(), I18nError> {
    for (k, v) in incoming {
        check_flat_key_collision(locale.as_str(), target, &k, " across external locale files")?;
        target.insert(k, v);
    }
    Ok(())
}

fn resolve_direction_locked(state: &EngineState, locale: &Locale) -> TextDirection {
    let chain = locale.fallback_chain(None);
    for candidate in &chain {
        if let Some(&dir) = state.direction_overrides.get(candidate) {
            return dir;
        }
    }
    locale.default_direction()
}

#[inline]
fn lookup_active_ref_locked<'a>(
    state: &'a EngineState,
    key: &str,
) -> Option<(&'a Locale, &'a str)> {
    for loc in &state.active_chain {
        if let Some(tpl) = state.overrides.get(loc).and_then(|m| m.get(key)) {
            return Some((loc, tpl.as_str()));
        }
        if let Some(tpl) = state.catalogs.get(loc).and_then(|m| m.get(key)) {
            return Some((loc, tpl.as_str()));
        }
    }
    None
}

fn lookup_for_locale_locked<'a>(
    state: &'a EngineState,
    target: &Locale,
    key: &str,
) -> Option<(Locale, &'a str)> {
    if *target == state.current_locale {
        return lookup_active_ref_locked(state, key).map(|(loc, tpl)| (loc.clone(), tpl));
    }
    for loc in target.extended_lookup_chain(Some(&state.default_locale)) {
        if let Some(tpl) = state.overrides.get(&loc).and_then(|m| m.get(key)) {
            return Some((loc, tpl.as_str()));
        }
        if let Some(tpl) = state.catalogs.get(&loc).and_then(|m| m.get(key)) {
            return Some((loc, tpl.as_str()));
        }
    }
    None
}

fn validate_key(key: &str) -> Result<(), I18nError> {
    if key.is_empty() || key.trim().is_empty() {
        return Err(I18nError::InvalidKey {
            reason: "translation key must not be empty or whitespace-only".to_string(),
        });
    }
    if key != key.trim() {
        return Err(I18nError::InvalidKey {
            reason: "translation key must not have leading or trailing whitespace".to_string(),
        });
    }
    if key.chars().any(char::is_control) {
        return Err(I18nError::InvalidKey {
            reason: "translation key must not contain control characters".to_string(),
        });
    }
    if key.starts_with('.') || key.ends_with('.') || key.contains("..") {
        return Err(I18nError::InvalidKey {
            reason: "translation key must not have empty dot-separated segments".to_string(),
        });
    }
    for seg in key.split('.') {
        if seg.is_empty() || seg != seg.trim() {
            return Err(I18nError::InvalidKey {
                reason: "translation key segments must not have leading or trailing whitespace"
                    .to_string(),
            });
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn verify_no_symlink_components(
    canon_root: &Path,
    rel: &Path,
    err_path: &Path,
) -> Result<(), I18nError> {
    let mut cursor = canon_root.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(seg) = comp else {
            continue;
        };
        cursor.push(seg);
        match std::fs::symlink_metadata(&cursor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(I18nError::Io {
                    path: err_path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "catalog path must not traverse symlinks",
                    ),
                });
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(source) => {
                return Err(I18nError::Io {
                    path: err_path.to_path_buf(),
                    source,
                });
            }
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_catalog_dir(dir: &Path, roots: &[PathBuf]) -> Result<PathBuf, I18nError> {
    if roots.is_empty() {
        return Err(I18nError::Io {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "load_dir is disabled until allowed roots are configured",
            ),
        });
    }
    reject_parent_dir_traversal(dir)?;
    if let Ok(meta) = std::fs::symlink_metadata(dir)
        && meta.file_type().is_symlink()
    {
        return Err(I18nError::Io {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "locales directory path must not be a symlink",
            ),
        });
    }
    for root in roots {
        if let Ok(rel) = dir.strip_prefix(root)
            && let Ok(canon_root) = std::fs::canonicalize(root)
        {
            verify_no_symlink_components(&canon_root, rel, dir)?;
        }
    }
    let canon_dir = std::fs::canonicalize(dir).map_err(|source| I18nError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let mut matched_root: Option<PathBuf> = None;
    for root in roots {
        if let Ok(meta) = std::fs::symlink_metadata(root)
            && meta.file_type().is_symlink()
        {
            continue;
        }
        if let Ok(canon_root) = std::fs::canonicalize(root)
            && canon_dir.starts_with(&canon_root)
        {
            matched_root = Some(canon_root);
            break;
        }
    }
    let Some(canon_root) = matched_root else {
        return Err(I18nError::Io {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "locales directory is outside the allowed roots",
            ),
        });
    };
    if let Ok(rel) = canon_dir.strip_prefix(&canon_root) {
        verify_no_symlink_components(&canon_root, rel, dir)?;
    }
    let meta = std::fs::metadata(&canon_dir).map_err(|source| I18nError::Io {
        path: canon_dir.clone(),
        source,
    })?;
    if !meta.is_dir() {
        return Err(I18nError::Io {
            path: canon_dir,
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "locales path is not a directory",
            ),
        });
    }
    Ok(canon_dir)
}

#[cfg(not(target_arch = "wasm32"))]
fn collect_fs_locale_files(
    root_dir: &Path,
    current_dir: &Path,
    out: &mut Vec<DiscoveredLocaleFile>,
) -> Result<(), I18nError> {
    let read_dir = std::fs::read_dir(current_dir).map_err(|source| I18nError::Io {
        path: current_dir.to_path_buf(),
        source,
    })?;
    let mut entries = Vec::new();
    for entry_res in read_dir {
        let entry = entry_res.map_err(|source| I18nError::Io {
            path: current_dir.to_path_buf(),
            source,
        })?;
        entries.push(entry);
    }
    entries.sort_by_key(std::fs::DirEntry::file_name);

    for entry in entries {
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let sym_meta = std::fs::symlink_metadata(&path).map_err(|source| I18nError::Io {
            path: path.clone(),
            source,
        })?;
        if sym_meta.file_type().is_symlink() {
            return Err(I18nError::Io {
                path,
                source: std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "catalog path must not be a symlink",
                ),
            });
        }
        if sym_meta.is_dir() {
            collect_fs_locale_files(root_dir, &path, out)?;
        } else if sym_meta.is_file()
            && let Some(format) = CatalogFormat::from_path(&path)
        {
            if sym_meta.len() > MAX_CATALOG_FILE_BYTES {
                return Err(I18nError::Io {
                    path,
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "catalog file exceeds 4 MiB",
                    ),
                });
            }
            let rel = path.strip_prefix(root_dir).unwrap_or(&path).to_path_buf();
            out.push(DiscoveredLocaleFile {
                path,
                relative_path: rel,
                format,
            });
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_catalog_file(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, I18nError> {
    if roots.is_empty() {
        return Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "load_file is disabled until allowed roots are configured",
            ),
        });
    }
    reject_parent_dir_traversal(path)?;
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "catalog path must not be a symlink",
            ),
        });
    }
    for root in roots {
        if let Ok(rel) = path.strip_prefix(root)
            && let Ok(canon_root) = std::fs::canonicalize(root)
        {
            verify_no_symlink_components(&canon_root, rel, path)?;
        }
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canon_parent = std::fs::canonicalize(parent).map_err(|source| I18nError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut matched_root: Option<PathBuf> = None;
    for root in roots {
        if let Ok(meta) = std::fs::symlink_metadata(root)
            && meta.file_type().is_symlink()
        {
            continue;
        }
        if let Ok(canon_root) = std::fs::canonicalize(root)
            && canon_parent.starts_with(&canon_root)
        {
            matched_root = Some(canon_root);
            break;
        }
    }
    let Some(canon_root) = matched_root else {
        return Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "catalog path is outside the allowed roots",
            ),
        });
    };
    let file_name = path.file_name().ok_or_else(|| I18nError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "catalog path has no file name",
        ),
    })?;
    let full = canon_parent.join(file_name);
    if let Ok(rel) = full.strip_prefix(&canon_root) {
        verify_no_symlink_components(&canon_root, rel, path)?;
    }
    let sym_meta = std::fs::symlink_metadata(&full).map_err(|source| I18nError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if sym_meta.file_type().is_symlink() {
        return Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "catalog path must not be a symlink",
            ),
        });
    }
    if !sym_meta.is_file() {
        return Err(I18nError::Io {
            path: full,
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "catalog path is not a regular file",
            ),
        });
    }
    if sym_meta.len() > MAX_CATALOG_FILE_BYTES {
        return Err(I18nError::Io {
            path: full,
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "catalog file exceeds 4 MiB",
            ),
        });
    }
    Ok(full)
}
