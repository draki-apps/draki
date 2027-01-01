use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{AppHandle, PluginEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::I18nError;
use crate::format::{FormatValue, format_template, format_template_owned};
use crate::locale::{Locale, TextDirection};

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
    catalogs: BTreeMap<Locale, BTreeMap<String, String>>,
    overrides: BTreeMap<Locale, BTreeMap<String, String>>,
    direction_overrides: BTreeMap<Locale, TextDirection>,
    missing_key_policy: MissingKeyPolicy,
}

#[cfg(not(target_arch = "wasm32"))]
const MAX_CATALOG_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Pluggable loader for reading i18n catalog files and querying the system locale.
pub trait CatalogFileLoader: Send + Sync {
    fn read_catalog_file(
        &self,
        path: &Path,
        allowed_roots: &[PathBuf],
    ) -> Result<String, I18nError>;

    fn system_locale(&self) -> Option<String>;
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
                    "loading i18n catalog files from disk is not supported on wasm32; use load_catalog_json instead",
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

    fn system_locale(&self) -> Option<String> {
        #[cfg(target_arch = "wasm32")]
        {
            detect_web_locales().into_iter().next()
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
                if let Ok(raw) = std::env::var(key)
                    && let Some(tag) = normalize_posix_locale(&raw)
                {
                    return Some(tag);
                }
            }
            None
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn normalize_posix_locale(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || matches!(trimmed, "C" | "POSIX") {
        return None;
    }
    let without_encoding = trimmed.split(['.', '@']).next().unwrap_or(trimmed);
    if without_encoding.is_empty() || matches!(without_encoding, "C" | "POSIX") {
        return None;
    }
    Some(without_encoding.replace('_', "-"))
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

impl CatalogFileLoader for MockIoCatalogLoader {
    fn read_catalog_file(
        &self,
        path: &Path,
        _allowed_roots: &[PathBuf],
    ) -> Result<String, I18nError> {
        let key = path.to_string_lossy();
        self.hub
            .i18n_read_file(&key)
            .ok_or_else(|| I18nError::Io {
                path: path.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "mock i18n catalog file not found",
                ),
            })
    }

    fn system_locale(&self) -> Option<String> {
        self.hub.i18n_system_locale()
    }
}

fn active_catalog_loader(explicit: &Option<Arc<dyn CatalogFileLoader>>) -> Arc<dyn CatalogFileLoader> {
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

/// Thread-safe, cloneable dynamic internationalization engine supporting static startup catalogs,
/// runtime JSON/file catalog loading, OTA overrides, BCP-47 fallback chains, and ICU formatting.
#[derive(Clone)]
pub struct I18nEngine {
    inner: Arc<EngineInner>,
}

impl std::fmt::Debug for I18nEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (default_locale, current_locale, catalog_count) = {
            let guard = self.inner.state.read().expect("i18n state lock poisoned");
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
        let state = EngineState {
            default_locale: parsed.clone(),
            current_locale: parsed,
            catalogs: BTreeMap::new(),
            overrides: BTreeMap::new(),
            direction_overrides: BTreeMap::new(),
            missing_key_policy: MissingKeyPolicy::default(),
        };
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

    /// Creates an [`I18nEngine`] whose `default_locale` is `fallback` and whose initial
    /// `current_locale` is initialized from [`CatalogFileLoader::system_locale`] (automatically
    /// routing through [`MockIoHub`] when Mock IO is active).
    pub fn with_system_locale(fallback: &str) -> Result<Self, I18nError> {
        let loader = active_catalog_loader(&None);
        let preferred: Vec<String> = loader.system_locale().into_iter().collect();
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
    /// valid BCP-47 locale from `preferred` as the initial active locale.
    pub fn from_preferred_locales(preferred: &[String], fallback: &str) -> Result<Self, I18nError> {
        let fallback_locale = Locale::parse(fallback)?;
        let current_locale = preferred
            .iter()
            .find_map(|raw| Locale::parse(raw).ok())
            .unwrap_or_else(|| fallback_locale.clone());
        let state = EngineState {
            default_locale: fallback_locale,
            current_locale,
            catalogs: BTreeMap::new(),
            overrides: BTreeMap::new(),
            direction_overrides: BTreeMap::new(),
            missing_key_policy: MissingKeyPolicy::default(),
        };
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

    /// Overrides the [`CatalogFileLoader`] used by this engine for `load_catalog_file`.
    pub fn with_catalog_loader(self, loader: Arc<dyn CatalogFileLoader>) -> Self {
        *self.inner.loader.lock().expect("i18n loader lock poisoned") = Some(loader);
        self
    }

    fn resolve_loader(&self) -> Arc<dyn CatalogFileLoader> {
        let guard = self.inner.loader.lock().expect("i18n loader lock poisoned");
        active_catalog_loader(&guard)
    }

    pub(crate) fn attach_handle(&self, handle: AppHandle) {
        let mut guard = self
            .inner
            .app_handle
            .lock()
            .expect("i18n app handle lock poisoned");
        *guard = Some(handle);
    }

    pub(crate) fn detach_handle(&self) {
        let mut guard = self
            .inner
            .app_handle
            .lock()
            .expect("i18n app handle lock poisoned");
        *guard = None;
    }

    pub fn add_listener(&self, listener: Arc<dyn I18nEventListener>) {
        let mut guard = self
            .inner
            .listeners
            .lock()
            .expect("i18n listeners lock poisoned");
        guard.push(listener);
    }

    pub fn set_missing_key_policy(&self, policy: MissingKeyPolicy) {
        let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
        guard.missing_key_policy = policy;
    }

    pub fn missing_key_policy(&self) -> MissingKeyPolicy {
        let guard = self.inner.state.read().expect("i18n state lock poisoned");
        guard.missing_key_policy.clone()
    }

    pub fn default_locale(&self) -> Locale {
        let guard = self.inner.state.read().expect("i18n state lock poisoned");
        guard.default_locale.clone()
    }

    pub fn current_locale(&self) -> Locale {
        let guard = self.inner.state.read().expect("i18n state lock poisoned");
        guard.current_locale.clone()
    }

    pub fn direction(&self) -> TextDirection {
        let guard = self.inner.state.read().expect("i18n state lock poisoned");
        resolve_direction_locked(&guard, &guard.current_locale)
    }

    pub fn direction_for(&self, locale: &str) -> Result<TextDirection, I18nError> {
        let parsed = Locale::parse(locale)?;
        let dir = {
            let guard = self.inner.state.read().expect("i18n state lock poisoned");
            resolve_direction_locked(&guard, &parsed)
        };
        Ok(dir)
    }

    pub fn set_direction_override(
        &self,
        locale: &str,
        direction: TextDirection,
    ) -> Result<(), I18nError> {
        let parsed = Locale::parse(locale)?;
        {
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
            guard.direction_overrides.insert(parsed, direction);
        }
        Ok(())
    }

    pub fn clear_direction_override(&self, locale: &str) -> Result<bool, I18nError> {
        let parsed = Locale::parse(locale)?;
        let removed = {
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
            guard.direction_overrides.remove(&parsed).is_some()
        };
        Ok(removed)
    }

    pub fn available_locales(&self) -> Vec<Locale> {
        let guard = self.inner.state.read().expect("i18n state lock poisoned");
        let mut locales: BTreeSet<Locale> = guard.catalogs.keys().cloned().collect();
        locales.extend(guard.overrides.keys().cloned());
        locales.into_iter().collect()
    }

    /// Switches the active locale and notifies listeners / host when the locale changes.
    pub fn set_locale(&self, locale: &str) -> Result<Locale, I18nError> {
        let next = Locale::parse(locale)?;
        let change_event = {
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
            if guard.current_locale == next {
                None
            } else {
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

    /// Loads or merges pre-flattened key/template pairs into `locale`.
    pub fn load_catalog_map(
        &self,
        locale: &str,
        entries: BTreeMap<String, String>,
    ) -> Result<usize, I18nError> {
        let parsed = Locale::parse(locale)?;
        for key in entries.keys() {
            validate_key(key)?;
        }
        let key_count = entries.len();
        {
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
            guard
                .catalogs
                .entry(parsed.clone())
                .or_default()
                .extend(entries);
        }
        self.emit_event(&I18nEvent::CatalogLoaded {
            locale: parsed,
            key_count,
        });
        Ok(key_count)
    }

    /// Dynamically loads a JSON catalog (supporting nested object flattening) into `locale`.
    pub fn load_catalog_json(&self, locale: &str, raw_json: &str) -> Result<usize, I18nError> {
        let parsed = Locale::parse(locale)?;
        let value: Value =
            serde_json::from_str(raw_json).map_err(|err| I18nError::InvalidJson {
                locale: parsed.as_str().to_string(),
                message: err.to_string(),
            })?;
        let mut flat = BTreeMap::new();
        flatten_json_catalog(&parsed, &value, "", &mut flat)?;
        let key_count = flat.len();
        {
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
            guard
                .catalogs
                .entry(parsed.clone())
                .or_default()
                .extend(flat);
        }
        self.emit_event(&I18nEvent::CatalogLoaded {
            locale: parsed,
            key_count,
        });
        Ok(key_count)
    }

    /// Restricts [`Self::load_catalog_file`] (and the `load_file` plugin event) to files whose
    /// canonical path is inside one of `roots`. An empty list rejects every load.
    pub fn set_allowed_roots(&self, roots: Vec<PathBuf>) {
        *self
            .inner
            .allowed_roots
            .lock()
            .expect("i18n allowed roots poisoned") = roots;
    }

    /// Dynamically loads a JSON catalog file from disk into `locale`.
    ///
    /// On `wasm32`, returns a clean [`I18nError::Io`] (`ErrorKind::Unsupported`) error instead
    /// of attempting filesystem I/O. On native targets the path must sit inside a configured
    /// allowed root, must not be a symlink, and must be at most 4 MiB.
    pub fn load_catalog_file(
        &self,
        locale: &str,
        path: impl AsRef<Path>,
    ) -> Result<usize, I18nError> {
        let parsed = Locale::parse(locale)?;
        let path_ref = path.as_ref();
        let roots = self
            .inner
            .allowed_roots
            .lock()
            .expect("i18n allowed roots poisoned")
            .clone();
        let loader = self.resolve_loader();
        let raw = loader.read_catalog_file(path_ref, &roots)?;
        self.load_catalog_json(parsed.as_str(), &raw)
    }

    /// Removes all loaded catalog entries, overrides, and direction overrides for `locale`.
    pub fn unload_locale(&self, locale: &str) -> Result<bool, I18nError> {
        let parsed = Locale::parse(locale)?;
        let removed = {
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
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
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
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
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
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
            let mut guard = self.inner.state.write().expect("i18n state lock poisoned");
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
        let guard = self.inner.state.read().expect("i18n state lock poisoned");
        lookup_locked(&guard, &guard.current_locale, key).is_some()
    }

    /// Returns `true` if `key` resolves for `locale` along its fallback chain.
    pub fn has_key_for(&self, locale: &str, key: &str) -> Result<bool, I18nError> {
        let parsed = Locale::parse(locale)?;
        let found = {
            let guard = self.inner.state.read().expect("i18n state lock poisoned");
            lookup_locked(&guard, &parsed, key).is_some()
        };
        Ok(found)
    }

    /// Returns the raw template resolved for `key` in the current locale without formatting.
    pub fn resolve_raw(&self, key: &str) -> Option<String> {
        let guard = self.inner.state.read().expect("i18n state lock poisoned");
        lookup_locked(&guard, &guard.current_locale, key).map(|(_, tpl)| tpl)
    }

    /// Resolves and formats `key` in the current locale with no interpolation arguments.
    pub fn translate(&self, key: &str) -> String {
        match self.format(key, &[]) {
            Ok(rendered) => rendered,
            Err(_) => self
                .resolve_raw(key)
                .unwrap_or_else(|| self.missing_key_policy().resolve(key)),
        }
    }

    /// Short alias for [`Self::translate`].
    pub fn t(&self, key: &str) -> String {
        self.translate(key)
    }

    /// Resolves and formats `key` in the current locale using ICU message formatting.
    pub fn format(&self, key: &str, args: &[(&str, FormatValue)]) -> Result<String, I18nError> {
        let (target_locale, found, policy) = {
            let guard = self.inner.state.read().expect("i18n state lock poisoned");
            let current = guard.current_locale.clone();
            let hit = lookup_locked(&guard, &current, key);
            (current, hit, guard.missing_key_policy.clone())
        };
        self.finish_format(target_locale, key, found, policy, |loc, tpl| {
            format_template(loc, tpl, args)
        })
    }

    /// Resolves and formats `key` for an explicit `locale` without changing the active locale.
    pub fn format_for(
        &self,
        locale: &str,
        key: &str,
        args: &[(&str, FormatValue)],
    ) -> Result<String, I18nError> {
        let parsed = Locale::parse(locale)?;
        let (found, policy) = {
            let guard = self.inner.state.read().expect("i18n state lock poisoned");
            let hit = lookup_locked(&guard, &parsed, key);
            (hit, guard.missing_key_policy.clone())
        };
        self.finish_format(parsed, key, found, policy, |loc, tpl| {
            format_template(loc, tpl, args)
        })
    }

    /// Resolves and formats `key` with owned `(String, FormatValue)` arguments.
    pub fn format_owned(
        &self,
        locale: Option<&str>,
        key: &str,
        args: &[(String, FormatValue)],
    ) -> Result<String, I18nError> {
        let explicit = locale.map(Locale::parse).transpose()?;
        let (target_locale, found, policy) = {
            let guard = self.inner.state.read().expect("i18n state lock poisoned");
            let target = explicit.unwrap_or_else(|| guard.current_locale.clone());
            let hit = lookup_locked(&guard, &target, key);
            (target, hit, guard.missing_key_policy.clone())
        };
        self.finish_format(target_locale, key, found, policy, |loc, tpl| {
            format_template_owned(loc, tpl, args)
        })
    }

    fn finish_format(
        &self,
        requested_locale: Locale,
        key: &str,
        found: Option<(Locale, String)>,
        policy: MissingKeyPolicy,
        render: impl FnOnce(&Locale, &str) -> Result<String, I18nError>,
    ) -> Result<String, I18nError> {
        match found {
            Some((resolved_locale, template)) => render(&resolved_locale, &template),
            None => {
                self.emit_event(&I18nEvent::MissingKey {
                    locale: requested_locale,
                    key: key.to_string(),
                });
                Ok(policy.resolve(key))
            }
        }
    }

    fn emit_event(&self, event: &I18nEvent) {
        let listeners: Vec<Arc<dyn I18nEventListener>> = {
            let guard = self
                .inner
                .listeners
                .lock()
                .expect("i18n listeners lock poisoned");
            guard.clone()
        };
        for listener in listeners {
            listener.on_i18n_event(event);
        }

        let handle = {
            let guard = self
                .inner
                .app_handle
                .lock()
                .expect("i18n app handle lock poisoned");
            guard.clone()
        };
        if let Some(app_handle) = handle {
            let pe = event.to_plugin_event();
            let _ = app_handle.emit_plugin_event(pe.plugin, pe.kind, pe.payload);
        }
    }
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

fn lookup_locked(state: &EngineState, target: &Locale, key: &str) -> Option<(Locale, String)> {
    let chain = target.fallback_chain(Some(&state.default_locale));
    for loc in chain {
        if let Some(tpl) = state.overrides.get(&loc).and_then(|m| m.get(key)) {
            return Some((loc, tpl.clone()));
        }
        if let Some(tpl) = state.catalogs.get(&loc).and_then(|m| m.get(key)) {
            return Some((loc, tpl.clone()));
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
    Ok(())
}

fn flatten_json_catalog(
    locale: &Locale,
    value: &Value,
    prefix: &str,
    out: &mut BTreeMap<String, String>,
) -> Result<(), I18nError> {
    let Value::Object(map) = value else {
        return Err(I18nError::CatalogFormat {
            locale: locale.as_str().to_string(),
            reason: if prefix.is_empty() {
                "catalog root must be a JSON object".to_string()
            } else {
                format!("entry `{prefix}` must be a string or nested object")
            },
        });
    };

    for (seg, child) in map {
        if seg.trim().is_empty()
            || seg != seg.trim()
            || seg.chars().any(char::is_control)
            || seg.starts_with('.')
            || seg.ends_with('.')
            || seg.contains("..")
        {
            return Err(I18nError::CatalogFormat {
                locale: locale.as_str().to_string(),
                reason: format!("invalid catalog key segment `{seg}`"),
            });
        }
        let full_key = if prefix.is_empty() {
            seg.clone()
        } else {
            format!("{prefix}.{seg}")
        };
        match child {
            Value::String(text) => {
                if out.contains_key(&full_key) {
                    return Err(I18nError::CatalogFormat {
                        locale: locale.as_str().to_string(),
                        reason: format!("duplicate flattened key `{full_key}`"),
                    });
                }
                out.insert(full_key, text.clone());
            }
            Value::Object(_) => {
                flatten_json_catalog(locale, child, &full_key, out)?;
            }
            other => {
                return Err(I18nError::CatalogFormat {
                    locale: locale.as_str().to_string(),
                    reason: format!(
                        "entry `{full_key}` has unsupported JSON value type `{}` (expected string or object)",
                        json_type_name(other)
                    ),
                });
            }
        }
    }
    Ok(())
}

fn json_type_name(val: &Value) -> &'static str {
    match val {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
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
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canon_parent = std::fs::canonicalize(parent).map_err(|source| I18nError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let allowed = roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .ok()
            .is_some_and(|canon_root| canon_parent.starts_with(&canon_root))
    });
    if !allowed {
        return Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "catalog path is outside the allowed roots",
            ),
        });
    }
    let file_name = path.file_name().ok_or_else(|| I18nError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "catalog path has no file name",
        ),
    })?;
    let full = canon_parent.join(file_name);
    if !full.exists() {
        return Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "catalog file not found"),
        });
    }
    if let Ok(meta) = std::fs::metadata(&full)
        && meta.len() > MAX_CATALOG_FILE_BYTES
    {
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
