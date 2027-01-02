//! Global and web keyboard shortcut plugin for Draki applications.

mod backend;
mod shortcut;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use draki_runtime::sync::lock_or_recover;
use draki_runtime::{
    AppHandle, BootContext, DrakiPlugin, EngineKind, PluginError, PluginEvent, SystemEvent,
    TargetPlatform, json_escape_string, parse_plugin_result_payload,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(not(target_arch = "wasm32"))]
pub use backend::NativeHotkeyBackend;
#[cfg(target_arch = "wasm32")]
pub use backend::WebKeydownListenerGuard;
pub use backend::{
    ChannelHotkeyEventSource, HotkeyBackend, HotkeyEventSource, InlineHotkeyDispatcher,
    InlineHotkeyGuard, MockIoHotkeyBackend, RawHotkeyEvent, WebHotkeyBackend,
};
pub use shortcut::{KeyCode, Shortcut, ShortcutModifiers, ShortcutParseError};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "global-hotkey";

/// Typed errors returned by shortcut parsing, registration, and teardown.
#[derive(Debug, Error)]
pub enum HotkeyError {
    #[error("invalid shortcut `{input}`: {reason}")]
    InvalidShortcut { input: String, reason: String },

    #[error("shortcut string must not be empty")]
    EmptyShortcut,

    #[error("duplicate shortcut registration for `{id}` ({shortcut})")]
    DuplicateShortcut { id: String, shortcut: String },

    #[error("failed to register global shortcut `{shortcut}`: {message}")]
    RegistrationFailed { shortcut: String, message: String },

    #[error("hotkey `{id}` is not registered")]
    NotRegistered { id: String },
}

impl From<ShortcutParseError> for HotkeyError {
    fn from(err: ShortcutParseError) -> Self {
        match err {
            ShortcutParseError::EmptyShortcut => Self::EmptyShortcut,
            ShortcutParseError::InvalidShortcut { input, reason } => {
                Self::InvalidShortcut { input, reason }
            }
        }
    }
}

/// Key press transition reported by a global shortcut trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyPressState {
    Pressed,
    Released,
}

/// High-level event emitted when a registered global hotkey is triggered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyEvent {
    pub id: String,
    pub shortcut: Shortcut,
    pub state: HotkeyPressState,
}

/// Policy controlling how [`GlobalHotkeyPlugin::on_boot`] handles shortcut registration conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    /// Roll back all previously registered shortcuts and fail boot with [`PluginError::InitFailed`].
    #[default]
    FailBoot,
    /// Record the failed shortcut, emit a `"registration-failed"` plugin event, log a warning to
    /// stderr, and continue registering remaining shortcuts.
    WarnAndContinue,
}

/// Conflict record captured when a shortcut fails to register under [`ConflictPolicy::WarnAndContinue`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedHotkeyRegistration {
    pub id: String,
    pub shortcut: Shortcut,
    pub error: String,
}

/// Observer notified whenever a registered global hotkey fires.
pub trait HotkeyListener: Send + Sync {
    fn on_hotkey(&self, event: &HotkeyEvent);
}

/// Null Object implementation of [`HotkeyListener`] discarding all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyHotkeyListener;

impl HotkeyListener for DummyHotkeyListener {
    fn on_hotkey(&self, _event: &HotkeyEvent) {}
}

#[derive(Debug, Clone)]
struct RegisteredEntry {
    id: String,
    shortcut: Shortcut,
}

#[derive(Deserialize)]
struct ShortcutCommandPayload {
    id: String,
    shortcut: String,
}

#[derive(Deserialize)]
struct IdCommandPayload {
    id: String,
}

fn json_string(value: &str) -> String {
    format!("\"{}\"", json_escape_string(value))
}

fn parse_id_arg(raw: &str) -> Result<String, HotkeyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(HotkeyError::InvalidShortcut {
            input: String::new(),
            reason: "hotkey id must not be empty".to_string(),
        });
    }
    if trimmed.starts_with('{') {
        let parsed: IdCommandPayload =
            serde_json::from_str(trimmed).map_err(|err| HotkeyError::InvalidShortcut {
                input: raw.to_string(),
                reason: err.to_string(),
            })?;
        let clean = parsed.id.trim();
        if clean.is_empty() {
            return Err(HotkeyError::InvalidShortcut {
                input: raw.to_string(),
                reason: "hotkey id must not be empty".to_string(),
            });
        }
        return Ok(clean.to_string());
    }
    if trimmed.starts_with('"') {
        let decoded = parse_plugin_result_payload(trimmed);
        let roundtrip = format!("\"{}\"", json_escape_string(&decoded));
        let val = if roundtrip == trimmed {
            decoded
        } else {
            serde_json::from_str::<String>(trimmed).map_err(|err| HotkeyError::InvalidShortcut {
                input: raw.to_string(),
                reason: err.to_string(),
            })?
        };
        if val.trim().is_empty() {
            return Err(HotkeyError::InvalidShortcut {
                input: raw.to_string(),
                reason: "hotkey id must not be empty".to_string(),
            });
        }
        return Ok(val);
    }
    Ok(trimmed.to_string())
}

fn dispatch_registered_hotkey(
    registry: &Mutex<HashMap<u32, RegisteredEntry>>,
    handle: Option<&AppHandle>,
    listener: &dyn HotkeyListener,
    raw: RawHotkeyEvent,
) -> Option<HotkeyEvent> {
    let entry = lock_or_recover(registry).get(&raw.native_id).cloned()?;
    let event = HotkeyEvent {
        id: entry.id,
        shortcut: entry.shortcut,
        state: raw.state,
    };
    listener.on_hotkey(&event);
    if let Some(handle) = handle {
        let payload = serde_json::to_string(&event).unwrap_or_else(|_| "{}".to_string());
        let _ = handle.emit_plugin_event(PLUGIN_NAME, "triggered", payload);
    }
    Some(event)
}

/// Draki plugin registering keyboard shortcuts on boot and releasing them on shutdown.
pub struct GlobalHotkeyPlugin {
    backend: Arc<dyn HotkeyBackend>,
    listener: Arc<dyn HotkeyListener>,
    conflict_policy: ConflictPolicy,
    configured: Vec<(String, Shortcut)>,
    registered: Arc<Mutex<HashMap<u32, RegisteredEntry>>>,
    registration_order: Vec<(String, u32)>,
    failed: Vec<FailedHotkeyRegistration>,
    handle: Option<AppHandle>,
    booted: bool,
    inline_guard: Option<InlineHotkeyGuard>,
    #[cfg(not(target_arch = "wasm32"))]
    pump: Option<draki_runtime::PluginEventPump>,
}

impl GlobalHotkeyPlugin {
    /// Creates a global hotkey plugin backed by the native desktop [`NativeHotkeyBackend`],
    /// automatically routing through [`MockIoHotkeyBackend`] when
    /// [`draki_runtime::mock_io::global_hub()`] is active.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Self {
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            return Self::with_backend(Arc::new(MockIoHotkeyBackend::new(hub)));
        }
        Self::with_backend(Arc::new(NativeHotkeyBackend::new()))
    }

    /// Creates a web-compatible hotkey plugin backed by [`WebHotkeyBackend`].
    pub fn web() -> Self {
        Self::with_backend(Arc::new(WebHotkeyBackend::new()))
    }

    /// Creates a global hotkey plugin backed by a custom [`HotkeyBackend`].
    pub fn with_backend(backend: Arc<dyn HotkeyBackend>) -> Self {
        Self {
            backend,
            listener: Arc::new(DummyHotkeyListener),
            conflict_policy: ConflictPolicy::default(),
            configured: Vec::new(),
            registered: Arc::new(Mutex::new(HashMap::new())),
            registration_order: Vec::new(),
            failed: Vec::new(),
            handle: None,
            booted: false,
            inline_guard: None,
            #[cfg(not(target_arch = "wasm32"))]
            pump: None,
        }
    }

    /// Registers a [`HotkeyListener`] to observe hotkey triggers alongside [`AppHandle`].
    pub fn with_listener(mut self, listener: Arc<dyn HotkeyListener>) -> Self {
        self.listener = listener;
        self
    }

    /// Configures how [`DrakiPlugin::on_boot`] handles OS shortcut registration conflicts.
    pub fn with_conflict_policy(mut self, policy: ConflictPolicy) -> Self {
        self.conflict_policy = policy;
        self
    }

    /// Returns the configured [`ConflictPolicy`].
    pub fn conflict_policy(&self) -> ConflictPolicy {
        self.conflict_policy
    }

    /// Returns shortcuts that failed to register during boot under [`ConflictPolicy::WarnAndContinue`].
    pub fn failed_registrations(&self) -> &[FailedHotkeyRegistration] {
        &self.failed
    }

    /// Returns `true` when `id` is currently registered and active on the underlying backend.
    pub fn is_registered(&self, id: &str) -> bool {
        self.registration_order
            .iter()
            .any(|(registered_id, _)| registered_id == id)
    }

    /// Returns all currently active `(id, shortcut)` bindings in registration order.
    pub fn active_shortcuts(&self) -> Vec<(String, Shortcut)> {
        let guard = lock_or_recover(&self.registered);
        self.registration_order
            .iter()
            .filter_map(|(id, native_id)| {
                guard
                    .get(native_id)
                    .map(|entry| (id.clone(), entry.shortcut))
            })
            .collect()
    }

    /// Parses and stages a shortcut to be registered during [`DrakiPlugin::on_boot`].
    pub fn register(
        &mut self,
        id: impl Into<String>,
        shortcut: &str,
    ) -> Result<&mut Self, HotkeyError> {
        let parsed = Shortcut::parse(shortcut)?;
        self.register_shortcut(id, parsed)
    }

    /// Stages a pre-parsed [`Shortcut`], rejecting empty IDs and duplicate IDs or bindings.
    pub fn register_shortcut(
        &mut self,
        id: impl Into<String>,
        shortcut: Shortcut,
    ) -> Result<&mut Self, HotkeyError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(HotkeyError::InvalidShortcut {
                input: shortcut.to_string(),
                reason: "hotkey id must not be empty".to_string(),
            });
        }
        if self.has_conflict_excluding(&id, shortcut, None) {
            return Err(HotkeyError::DuplicateShortcut {
                id,
                shortcut: shortcut.to_string(),
            });
        }
        self.configured.push((id, shortcut));
        Ok(self)
    }

    /// Registers a shortcut immediately on the active backend when already booted, or stages it
    /// for boot when called pre-boot. Surfaces real OS registration errors without mutating maps.
    pub fn register_live(
        &mut self,
        id: impl Into<String>,
        shortcut: &str,
    ) -> Result<(), HotkeyError> {
        let parsed = Shortcut::parse(shortcut)?;
        self.register_live_shortcut(id, parsed)
    }

    /// Registers a pre-parsed [`Shortcut`] immediately when booted (or stages it pre-boot),
    /// rejecting duplicates and keeping internal maps untouched if the OS backend rejects it.
    pub fn register_live_shortcut(
        &mut self,
        id: impl Into<String>,
        shortcut: Shortcut,
    ) -> Result<(), HotkeyError> {
        let id = id.into();
        if !self.booted {
            self.register_shortcut(id, shortcut)?;
            return Ok(());
        }
        if id.trim().is_empty() {
            return Err(HotkeyError::InvalidShortcut {
                input: shortcut.to_string(),
                reason: "hotkey id must not be empty".to_string(),
            });
        }
        if self.has_conflict_excluding(&id, shortcut, None) {
            return Err(HotkeyError::DuplicateShortcut {
                id,
                shortcut: shortcut.to_string(),
            });
        }

        let native_id = self.backend.register(&shortcut)?;
        {
            let mut guard = lock_or_recover(&self.registered);
            guard.insert(
                native_id,
                RegisteredEntry {
                    id: id.clone(),
                    shortcut,
                },
            );
        }
        self.registration_order.push((id.clone(), native_id));
        self.configured.push((id.clone(), shortcut));
        self.failed.retain(|entry| entry.id != id);
        Ok(())
    }

    /// Atomically rebinds an existing shortcut `id` to a new accelerator string at runtime (or in
    /// pre-boot staging), preserving the previous binding if OS registration of the new one fails.
    pub fn rebind(&mut self, id: &str, shortcut: &str) -> Result<(), HotkeyError> {
        let parsed = Shortcut::parse(shortcut)?;
        self.rebind_shortcut(id, parsed)
    }

    /// Atomically rebinds an existing shortcut `id` to a pre-parsed [`Shortcut`].
    ///
    /// When booted and `id` is currently active:
    /// 1. Registers the new shortcut on the backend first (unless unchanged).
    /// 2. Unregisters the old `native_id` (rolling back the new registration if unregister fails).
    /// 3. Atomically swaps `old_native_id -> new_native_id` in all internal maps without leaking IDs.
    pub fn rebind_shortcut(&mut self, id: &str, shortcut: Shortcut) -> Result<(), HotkeyError> {
        if id.trim().is_empty() {
            return Err(HotkeyError::InvalidShortcut {
                input: shortcut.to_string(),
                reason: "hotkey id must not be empty".to_string(),
            });
        }

        if !self.booted {
            let Some(cfg_pos) = self
                .configured
                .iter()
                .position(|(existing_id, _)| existing_id == id)
            else {
                return Err(HotkeyError::NotRegistered { id: id.to_string() });
            };
            if self.has_conflict_excluding(id, shortcut, Some(id)) {
                return Err(HotkeyError::DuplicateShortcut {
                    id: id.to_string(),
                    shortcut: shortcut.to_string(),
                });
            }
            self.configured[cfg_pos].1 = shortcut;
            return Ok(());
        }

        if let Some(order_pos) = self
            .registration_order
            .iter()
            .position(|(registered_id, _)| registered_id == id)
        {
            if self.has_conflict_excluding(id, shortcut, Some(id)) {
                return Err(HotkeyError::DuplicateShortcut {
                    id: id.to_string(),
                    shortcut: shortcut.to_string(),
                });
            }

            let old_native_id = self.registration_order[order_pos].1;
            let current_shortcut = {
                let guard = lock_or_recover(&self.registered);
                guard.get(&old_native_id).map(|entry| entry.shortcut)
            };
            if current_shortcut == Some(shortcut) {
                return Ok(());
            }

            let new_native_id = self.backend.register(&shortcut)?;
            if let Err(unreg_err) = self.backend.unregister(old_native_id) {
                let _ = self.backend.unregister(new_native_id);
                return Err(unreg_err);
            }

            {
                let mut guard = lock_or_recover(&self.registered);
                guard.remove(&old_native_id);
                guard.insert(
                    new_native_id,
                    RegisteredEntry {
                        id: id.to_string(),
                        shortcut,
                    },
                );
            }
            self.registration_order[order_pos].1 = new_native_id;
            if let Some((_, cfg_sc)) = self.configured.iter_mut().find(|(cfg_id, _)| cfg_id == id) {
                *cfg_sc = shortcut;
            } else {
                self.configured.push((id.to_string(), shortcut));
            }
            self.failed.retain(|entry| entry.id != id);
            return Ok(());
        }

        // Support healing a shortcut that previously failed under ConflictPolicy::WarnAndContinue.
        if let Some(cfg_pos) = self.configured.iter().position(|(cfg_id, _)| cfg_id == id) {
            if self.has_conflict_excluding(id, shortcut, Some(id)) {
                return Err(HotkeyError::DuplicateShortcut {
                    id: id.to_string(),
                    shortcut: shortcut.to_string(),
                });
            }
            let new_native_id = self.backend.register(&shortcut)?;
            {
                let mut guard = lock_or_recover(&self.registered);
                guard.insert(
                    new_native_id,
                    RegisteredEntry {
                        id: id.to_string(),
                        shortcut,
                    },
                );
            }
            self.registration_order
                .push((id.to_string(), new_native_id));
            self.configured[cfg_pos].1 = shortcut;
            self.failed.retain(|entry| entry.id != id);
            return Ok(());
        }

        Err(HotkeyError::NotRegistered { id: id.to_string() })
    }

    /// Unregisters an active shortcut by its logical identifier.
    /// Keeps internal state intact if the backend fails to unregister.
    pub fn unregister_by_id(&mut self, id: &str) -> Result<(), HotkeyError> {
        let Some(pos) = self
            .registration_order
            .iter()
            .position(|(registered_id, _)| registered_id == id)
        else {
            return Err(HotkeyError::NotRegistered { id: id.to_string() });
        };

        let native_id = self.registration_order[pos].1;
        self.backend.unregister(native_id)?;

        self.registration_order.remove(pos);
        self.configured.retain(|(cfg_id, _)| cfg_id != id);
        self.failed.retain(|entry| entry.id != id);
        lock_or_recover(&self.registered).remove(&native_id);
        Ok(())
    }

    /// Dispatches a [`RawHotkeyEvent`] synchronously to the registered listener and [`AppHandle`].
    ///
    /// Useful on `TargetPlatform::Wasm` where no background OS thread pump
    /// is spawned.
    pub fn dispatch_raw_event(&self, raw: RawHotkeyEvent) -> Option<HotkeyEvent> {
        dispatch_registered_hotkey(
            &self.registered,
            self.handle.as_ref(),
            self.listener.as_ref(),
            raw,
        )
    }

    /// Returns `true` when a background OS hotkey pump thread is active.
    pub fn has_active_pump(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pump.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    /// Returns `true` when an inline web/WASM event subscription is currently attached.
    pub fn has_inline_dispatch(&self) -> bool {
        self.inline_guard.is_some()
    }

    fn has_conflict_excluding(
        &self,
        candidate_id: &str,
        candidate_shortcut: Shortcut,
        exclude_id: Option<&str>,
    ) -> bool {
        let is_failed_entry = |id: &str| self.failed.iter().any(|f| f.id == id);
        let configured_conflict = self
            .configured
            .iter()
            .filter(|(existing_id, _)| Some(existing_id.as_str()) != exclude_id)
            .any(|(existing_id, existing_sc)| {
                existing_id == candidate_id
                    || (!is_failed_entry(existing_id) && *existing_sc == candidate_shortcut)
            });
        if configured_conflict {
            return true;
        }
        let guard = lock_or_recover(&self.registered);
        guard
            .values()
            .filter(|entry| Some(entry.id.as_str()) != exclude_id)
            .any(|entry| entry.id == candidate_id || entry.shortcut == candidate_shortcut)
    }

    fn handle_plugin_command(&mut self, ctx: &BootContext, event: &PluginEvent) {
        if event.kind.ends_with("_result")
            || matches!(
                event.kind.as_str(),
                "triggered" | "registration-failed" | "error"
            )
        {
            return;
        }

        if event.kind == "simulate_trigger" {
            if draki_runtime::mock_io::global_hub().is_none() {
                return;
            }
            let Some((target_id, press_state)) = parse_simulate_trigger_payload(&event.payload)
            else {
                return;
            };
            let native_id = {
                let guard = lock_or_recover(&self.registered);
                guard
                    .iter()
                    .find_map(|(&native_id, entry)| (entry.id == target_id).then_some(native_id))
            };
            if let Some(native_id) = native_id {
                let _ = dispatch_registered_hotkey(
                    &self.registered,
                    Some(ctx.handle()),
                    self.listener.as_ref(),
                    RawHotkeyEvent {
                        native_id,
                        state: press_state,
                    },
                );
            }
            return;
        }

        let outcome: Result<Option<(&'static str, String)>, HotkeyError> = match event.kind.as_str()
        {
            "register" => serde_json::from_str::<ShortcutCommandPayload>(&event.payload)
                .map_err(|err| HotkeyError::InvalidShortcut {
                    input: event.payload.clone(),
                    reason: err.to_string(),
                })
                .and_then(|req| {
                    let parsed = Shortcut::parse_for_platform(&req.shortcut, ctx.target())?;
                    self.register_live_shortcut(req.id.clone(), parsed)?;
                    Ok(Some(("register_result", json_string(&req.id))))
                }),
            "rebind" => serde_json::from_str::<ShortcutCommandPayload>(&event.payload)
                .map_err(|err| HotkeyError::InvalidShortcut {
                    input: event.payload.clone(),
                    reason: err.to_string(),
                })
                .and_then(|req| {
                    let parsed = Shortcut::parse_for_platform(&req.shortcut, ctx.target())?;
                    self.rebind_shortcut(&req.id, parsed)?;
                    Ok(Some(("rebind_result", json_string(&req.id))))
                }),
            "unregister" => parse_id_arg(&event.payload).and_then(|id| {
                self.unregister_by_id(&id)?;
                Ok(Some(("unregister_result", json_string(&id))))
            }),
            _ => Ok(None),
        };

        match outcome {
            Ok(Some((result_kind, payload))) => {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, result_kind, payload);
            }
            Ok(None) => {}
            Err(err) => {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
            }
        }
    }

    fn teardown(&mut self) {
        self.inline_guard = None;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(mut pump) = self.pump.take() {
            pump.stop();
        }
        while let Some((_, native_id)) = self.registration_order.pop() {
            lock_or_recover(&self.registered).remove(&native_id);
            let _ = self.backend.unregister(native_id);
        }
        lock_or_recover(&self.registered).clear();
        self.failed.clear();
        self.handle = None;
        self.booted = false;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for GlobalHotkeyPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GlobalHotkeyPlugin {
    fn drop(&mut self) {
        self.teardown();
    }
}

impl DrakiPlugin for GlobalHotkeyPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.backend.supported_engines()
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        if self.booted {
            return Ok(());
        }
        self.failed.clear();

        let mut registered_so_far: Vec<(String, u32, Shortcut)> =
            Vec::with_capacity(self.configured.len());
        for (id, shortcut) in &self.configured {
            match self.backend.register(shortcut) {
                Ok(native_id) => registered_so_far.push((id.clone(), native_id, *shortcut)),
                Err(err) => match self.conflict_policy {
                    ConflictPolicy::FailBoot => {
                        for (_, prev_id, _) in registered_so_far.into_iter().rev() {
                            let _ = self.backend.unregister(prev_id);
                        }
                        return Err(PluginError::InitFailed {
                            plugin: PLUGIN_NAME,
                            message: err.to_string(),
                        });
                    }
                    ConflictPolicy::WarnAndContinue => {
                        let error_msg = err.to_string();
                        eprintln!(
                            "[{PLUGIN_NAME}] warning: failed to register shortcut `{id}` ({shortcut}): {error_msg}"
                        );
                        let failure = FailedHotkeyRegistration {
                            id: id.clone(),
                            shortcut: *shortcut,
                            error: error_msg,
                        };
                        let payload =
                            serde_json::to_string(&failure).unwrap_or_else(|_| "{}".to_string());
                        let _ = ctx.handle().emit_plugin_event(
                            PLUGIN_NAME,
                            "registration-failed",
                            payload,
                        );
                        self.failed.push(failure);
                    }
                },
            }
        }

        {
            let mut guard = lock_or_recover(&self.registered);
            guard.clear();
            for (id, native_id, shortcut) in &registered_so_far {
                guard.insert(
                    *native_id,
                    RegisteredEntry {
                        id: id.clone(),
                        shortcut: *shortcut,
                    },
                );
            }
        }
        self.registration_order = registered_so_far
            .into_iter()
            .map(|(id, native_id, _)| (id, native_id))
            .collect();
        self.handle = Some(ctx.handle().clone());

        let skip_pump = cfg!(target_arch = "wasm32") || !ctx.target().is_desktop();
        if skip_pump {
            let registry = Arc::clone(&self.registered);
            let handle = ctx.handle().clone();
            let listener = Arc::clone(&self.listener);
            let dispatcher: InlineHotkeyDispatcher = Arc::new(move |raw| {
                let _ =
                    dispatch_registered_hotkey(&registry, Some(&handle), listener.as_ref(), raw);
            });
            match self.backend.start_inline_dispatch(dispatcher) {
                Ok(guard) => {
                    self.inline_guard = guard;
                    self.booted = true;
                    return Ok(());
                }
                Err(err) => {
                    self.teardown();
                    return Err(PluginError::InitFailed {
                        plugin: PLUGIN_NAME,
                        message: err.to_string(),
                    });
                }
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let source = self.backend.event_source();
            let registry = Arc::clone(&self.registered);
            let handle = ctx.handle().clone();
            let listener = Arc::clone(&self.listener);
            match draki_runtime::PluginEventPump::start("draki-hotkey-pump", move |stop_rx| {
                while let Some(raw) = source.wait_event(&stop_rx) {
                    let _ = dispatch_registered_hotkey(
                        &registry,
                        Some(&handle),
                        listener.as_ref(),
                        raw,
                    );
                }
            }) {
                Ok(pump) => {
                    self.pump = Some(pump);
                    self.booted = true;
                    Ok(())
                }
                Err(err) => {
                    self.teardown();
                    Err(PluginError::InitFailed {
                        plugin: PLUGIN_NAME,
                        message: HotkeyError::RegistrationFailed {
                            shortcut: "<pump>".to_string(),
                            message: err.to_string(),
                        }
                        .to_string(),
                    })
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.booted = true;
            Ok(())
        }
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME {
            return;
        }
        self.handle_plugin_command(ctx, plugin_event);
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.teardown();
    }
}

fn parse_simulate_trigger_payload(raw: &str) -> Option<(String, HotkeyPressState)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') {
        let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
        let id = val.get("id")?.as_str()?.trim();
        if id.is_empty() {
            return None;
        }
        let state = match val.get("state").and_then(|s| s.as_str()) {
            None | Some("pressed") => HotkeyPressState::Pressed,
            Some("released") => HotkeyPressState::Released,
            Some(_) => return None,
        };
        return Some((id.to_string(), state));
    }
    if trimmed.starts_with('"') {
        let id: String = serde_json::from_str(trimmed).ok()?;
        let id = id.trim();
        return (!id.is_empty()).then(|| (id.to_string(), HotkeyPressState::Pressed));
    }
    Some((trimmed.to_string(), HotkeyPressState::Pressed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::{ALL_TARGETS, AppCommand, AppLifecycle, EngineKind, GUI_ENGINES};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    struct MockHotkeyBackend {
        next_id: AtomicU32,
        fail_on_key: Mutex<Option<KeyCode>>,
        fail_unregister_id: Mutex<Option<u32>>,
        registered_log: Arc<Mutex<Vec<(u32, Shortcut)>>>,
        unregistered_log: Arc<Mutex<Vec<u32>>>,
        event_rx: Mutex<Option<flume::Receiver<RawHotkeyEvent>>>,
    }

    impl MockHotkeyBackend {
        fn new(event_rx: flume::Receiver<RawHotkeyEvent>) -> Self {
            Self {
                next_id: AtomicU32::new(100),
                fail_on_key: Mutex::new(None),
                fail_unregister_id: Mutex::new(None),
                registered_log: Arc::new(Mutex::new(Vec::new())),
                unregistered_log: Arc::new(Mutex::new(Vec::new())),
                event_rx: Mutex::new(Some(event_rx)),
            }
        }

        fn with_fail_key(event_rx: flume::Receiver<RawHotkeyEvent>, key: KeyCode) -> Self {
            let backend = Self::new(event_rx);
            *lock_or_recover(&backend.fail_on_key) = Some(key);
            backend
        }
    }

    impl HotkeyBackend for MockHotkeyBackend {
        fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
            if *lock_or_recover(&self.fail_on_key) == Some(shortcut.key()) {
                return Err(HotkeyError::RegistrationFailed {
                    shortcut: shortcut.to_string(),
                    message: "simulated OS conflict".to_string(),
                });
            }
            let id = self.next_id.fetch_add(1, Ordering::SeqCst);
            lock_or_recover(&self.registered_log).push((id, *shortcut));
            Ok(id)
        }

        fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
            let should_fail = *lock_or_recover(&self.fail_unregister_id) == Some(native_id);
            if should_fail {
                return Err(HotkeyError::RegistrationFailed {
                    shortcut: native_id.to_string(),
                    message: "simulated unregister failure".to_string(),
                });
            }
            lock_or_recover(&self.unregistered_log).push(native_id);
            Ok(())
        }

        fn event_source(&self) -> Box<dyn HotkeyEventSource> {
            let rx = lock_or_recover(&self.event_rx)
                .take()
                .unwrap_or_else(|| flume::bounded(1).1);
            Box::new(ChannelHotkeyEventSource::new(rx))
        }
    }

    struct RecordingHotkeyListener {
        events: Arc<Mutex<Vec<HotkeyEvent>>>,
        notify_tx: flume::Sender<()>,
    }

    impl HotkeyListener for RecordingHotkeyListener {
        fn on_hotkey(&self, event: &HotkeyEvent) {
            lock_or_recover(&self.events).push(event.clone());
            self.notify_tx
                .send(())
                .expect("test hotkey listener notify channel unexpectedly closed");
        }
    }

    #[test]
    fn shortcut_parser_covers_all_modifiers_platform_resolution_keys_display_and_errors() {
        let mac_cmd = Shortcut::parse_for_platform("CmdOrCtrl+Shift+S", TargetPlatform::Macos)
            .expect("CmdOrCtrl+Shift+S must parse on macOS");
        assert_eq!(
            mac_cmd,
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyS
            )
        );
        assert_eq!(mac_cmd.to_string(), "Meta+Shift+S");

        for target in [
            TargetPlatform::Linux,
            TargetPlatform::Windows,
            TargetPlatform::Wasm,
        ] {
            let non_mac = Shortcut::parse_for_platform("cmdorctrl+shift+s", target)
                .expect("lowercase CmdOrCtrl+Shift+S must parse on non-macOS");
            assert_eq!(
                non_mac,
                Shortcut::new(
                    ShortcutModifiers::CONTROL.union(ShortcutModifiers::SHIFT),
                    KeyCode::KeyS
                )
            );
            assert_eq!(non_mac.to_string(), "Ctrl+Shift+S");
        }

        let all_mods = Shortcut::parse_for_platform(
            "Super + Control + Option + Shift + F12",
            TargetPlatform::Windows,
        )
        .expect("all four modifiers with spaces and F12 must parse");
        assert_eq!(
            all_mods,
            Shortcut::new(
                ShortcutModifiers::META
                    .union(ShortcutModifiers::CONTROL)
                    .union(ShortcutModifiers::ALT)
                    .union(ShortcutModifiers::SHIFT),
                KeyCode::F12
            )
        );
        assert_eq!(all_mods.to_string(), "Meta+Ctrl+Alt+Shift+F12");
        assert_eq!(all_mods.to_string().parse::<Shortcut>().unwrap(), all_mods);

        let special_cases = [
            ("Alt+Space", KeyCode::Space, "Alt+Space"),
            ("Ctrl+Enter", KeyCode::Enter, "Ctrl+Enter"),
            ("Ctrl+Return", KeyCode::Enter, "Ctrl+Enter"),
            ("Escape", KeyCode::Escape, "Escape"),
            ("Esc", KeyCode::Escape, "Escape"),
            ("Shift+Tab", KeyCode::Tab, "Shift+Tab"),
            ("Command+Backspace", KeyCode::Backspace, "Meta+Backspace"),
            ("Ctrl+ArrowUp", KeyCode::ArrowUp, "Ctrl+ArrowUp"),
            ("Ctrl+Up", KeyCode::ArrowUp, "Ctrl+ArrowUp"),
            ("Ctrl+ArrowDown", KeyCode::ArrowDown, "Ctrl+ArrowDown"),
            ("Ctrl+Down", KeyCode::ArrowDown, "Ctrl+ArrowDown"),
            ("Ctrl+ArrowLeft", KeyCode::ArrowLeft, "Ctrl+ArrowLeft"),
            ("Ctrl+Left", KeyCode::ArrowLeft, "Ctrl+ArrowLeft"),
            ("Ctrl+ArrowRight", KeyCode::ArrowRight, "Ctrl+ArrowRight"),
            ("Ctrl+Right", KeyCode::ArrowRight, "Ctrl+ArrowRight"),
            ("Alt+9", KeyCode::Digit9, "Alt+9"),
            ("Alt+Digit0", KeyCode::Digit0, "Alt+0"),
            ("CommandOrControl+KeyA", KeyCode::KeyA, "Ctrl+A"),
            ("Super+Option+Delete", KeyCode::Delete, "Meta+Alt+Delete"),
            ("Mod+Option+Delete", KeyCode::Delete, "Ctrl+Alt+Delete"),
            ("Ctrl+/", KeyCode::Slash, "Ctrl+/"),
            ("Ctrl+`", KeyCode::Backquote, "Ctrl+`"),
            ("Ctrl+[", KeyCode::BracketLeft, "Ctrl+["),
            ("Ctrl+]", KeyCode::BracketRight, "Ctrl+]"),
            ("F1", KeyCode::F1, "F1"),
        ];
        for (input, expected_key, expected_display) in special_cases {
            let parsed = Shortcut::parse_for_platform(input, TargetPlatform::Linux)
                .unwrap_or_else(|err| panic!("failed to parse `{input}`: {err}"));
            assert_eq!(parsed.key(), expected_key);
            assert_eq!(parsed.to_string(), expected_display);
            assert_eq!(
                Shortcut::parse_for_platform(&parsed.to_string(), TargetPlatform::Linux).unwrap(),
                parsed
            );
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            use global_hotkey::hotkey::{Code, Modifiers};
            let native = crate::shortcut::to_native_hotkey(all_mods);
            assert_eq!(
                native.mods,
                Modifiers::META | Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT
            );
            assert_eq!(native.key, Code::F12);
        }

        assert!(matches!(
            Shortcut::parse_for_platform("   ", TargetPlatform::Macos),
            Err(ShortcutParseError::EmptyShortcut)
        ));

        let invalid_cases = [
            ("Ctrl+Shift", TargetPlatform::Macos, "non-modifier main key"),
            (
                "Ctrl+Control+A",
                TargetPlatform::Macos,
                "duplicate modifier",
            ),
            (
                "CmdOrCtrl+Cmd+S",
                TargetPlatform::Macos,
                "duplicate modifier",
            ),
            (
                "CmdOrCtrl+Ctrl+S",
                TargetPlatform::Linux,
                "duplicate modifier",
            ),
            ("Ctrl+A+B", TargetPlatform::Macos, "multiple main keys"),
            ("Ctrl+A+Shift", TargetPlatform::Macos, "before the main key"),
            ("Ctrl++A", TargetPlatform::Macos, "empty token"),
            ("Ctrl+A+", TargetPlatform::Macos, "empty token"),
            ("+A", TargetPlatform::Macos, "empty token"),
            (
                "Ctrl+UnknownKey",
                TargetPlatform::Macos,
                "unrecognized modifier or key",
            ),
        ];
        for (invalid, target, expected_reason) in invalid_cases {
            let err = Shortcut::parse_for_platform(invalid, target)
                .expect_err(&format!("`{invalid}` must be rejected"));
            assert!(
                matches!(
                    err,
                    ShortcutParseError::InvalidShortcut { ref input, ref reason }
                        if input == invalid && reason.contains(expected_reason)
                ),
                "unexpected error for `{invalid}`: {err:?}"
            );
        }
    }

    #[test]
    fn rejects_empty_id_duplicate_id_and_duplicate_shortcut_bindings() {
        let (_, rx) = flume::bounded(1);
        let backend = Arc::new(MockHotkeyBackend::new(rx));
        let mut plugin = GlobalHotkeyPlugin::with_backend(backend);

        let empty_id = plugin
            .register("   ", "Shift+A")
            .err()
            .expect("empty hotkey id must fail");
        assert!(matches!(
            empty_id,
            HotkeyError::InvalidShortcut { ref reason, .. } if reason.contains("must not be empty")
        ));

        plugin.register("capture", "Ctrl+Shift+S").unwrap();

        let dup_id = plugin
            .register("capture", "Ctrl+Shift+K")
            .err()
            .expect("duplicate logical id must fail");
        assert!(matches!(
            dup_id,
            HotkeyError::DuplicateShortcut { ref id, .. } if id == "capture"
        ));

        let dup_binding = plugin
            .register("other", "Control+Shift+S")
            .err()
            .expect("duplicate shortcut combination must fail");
        assert!(matches!(
            dup_binding,
            HotkeyError::DuplicateShortcut { ref id, .. } if id == "other"
        ));
    }

    #[test]
    fn forwards_triggers_ignores_unknown_ids_and_unregisters_in_reverse_order() {
        let (event_tx, event_rx) = flume::bounded(8);
        let (seen_tx, seen_rx) = flume::bounded(8);
        let backend = Arc::new(MockHotkeyBackend::new(event_rx));
        let registered_log = Arc::clone(&backend.registered_log);
        let unregistered_log = Arc::clone(&backend.unregistered_log);
        let recorded = Arc::new(Mutex::new(Vec::new()));

        let first_sc = Shortcut::parse_for_platform("Cmd+Shift+S", TargetPlatform::Macos).unwrap();
        let second_sc = Shortcut::parse_for_platform("Alt+F5", TargetPlatform::Macos).unwrap();

        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>)
                .with_listener(Arc::new(RecordingHotkeyListener {
                    events: Arc::clone(&recorded),
                    notify_tx: seen_tx,
                }));
        plugin.register_shortcut("screenshot", first_sc).unwrap();
        plugin.register_shortcut("refresh", second_sc).unwrap();

        let expected_events = vec![
            HotkeyEvent {
                id: "screenshot".to_string(),
                shortcut: first_sc,
                state: HotkeyPressState::Pressed,
            },
            HotkeyEvent {
                id: "refresh".to_string(),
                shortcut: second_sc,
                state: HotkeyPressState::Released,
            },
        ];

        let (first_native_id, second_native_id);
        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "HotkeyApp",
                "dev.draki.hotkeys",
                EngineKind::Gpui,
                TargetPlatform::Macos,
                16,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(plugin).unwrap();
            host.boot().unwrap();
            // Second boot is an idempotent no-op.
            host.boot().unwrap();

            let registered_snapshot = lock_or_recover(&registered_log).clone();
            assert_eq!(registered_snapshot.len(), 2);
            assert_eq!(registered_snapshot[0].1, first_sc);
            assert_eq!(registered_snapshot[1].1, second_sc);
            first_native_id = registered_snapshot[0].0;
            second_native_id = registered_snapshot[1].0;

            // Unknown native ID must be silently ignored by the pump.
            event_tx
                .send(RawHotkeyEvent {
                    native_id: u32::MAX,
                    state: HotkeyPressState::Pressed,
                })
                .unwrap();
            event_tx
                .send(RawHotkeyEvent {
                    native_id: first_native_id,
                    state: HotkeyPressState::Pressed,
                })
                .unwrap();
            event_tx
                .send(RawHotkeyEvent {
                    native_id: second_native_id,
                    state: HotkeyPressState::Released,
                })
                .unwrap();

            for expected in &expected_events {
                seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                let cmd = cmd_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                match cmd {
                    AppCommand::Plugin(pe) => {
                        assert_eq!(pe.plugin, PLUGIN_NAME);
                        assert_eq!(pe.kind, "triggered");
                        let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                        assert_eq!(decoded, *expected);
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
            }
        }

        // Shutdown/Drop must unregister in strict reverse registration order.
        assert_eq!(
            *lock_or_recover(&unregistered_log),
            vec![second_native_id, first_native_id]
        );
        assert_eq!(*lock_or_recover(&recorded), expected_events);
    }

    #[test]
    fn unregister_by_id_handles_not_registered_backend_errors_and_re_registration() {
        let (_event_tx, event_rx) = flume::bounded(4);
        let backend = Arc::new(MockHotkeyBackend::new(event_rx));
        let registered_log = Arc::clone(&backend.registered_log);
        let unregistered_log = Arc::clone(&backend.unregistered_log);

        let sc_a = Shortcut::parse_for_platform("Ctrl+A", TargetPlatform::Linux).unwrap();
        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>);
        plugin.register_shortcut("alpha", sc_a).unwrap();

        assert!(matches!(
            plugin.unregister_by_id("missing"),
            Err(HotkeyError::NotRegistered { ref id }) if id == "missing"
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "UnregApp",
            "dev.draki.unreg",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        let booted_ctx = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&booted_ctx);
        host.on_boot(move |ctx| {
            *lock_or_recover(&slot) = Some(ctx.clone());
            Ok(())
        });
        host.boot().unwrap();
        let ctx = lock_or_recover(&booted_ctx).take().unwrap();

        plugin.on_boot(&ctx).unwrap();
        let native_id = lock_or_recover(&registered_log)[0].0;

        // Simulated backend unregister error must preserve internal tracking so retry succeeds.
        *lock_or_recover(&backend.fail_unregister_id) = Some(native_id);
        assert!(matches!(
            plugin.unregister_by_id("alpha"),
            Err(HotkeyError::RegistrationFailed { .. })
        ));

        *lock_or_recover(&backend.fail_unregister_id) = None;
        plugin
            .unregister_by_id("alpha")
            .expect("retry after transient backend failure must succeed");
        assert!(matches!(
            plugin.unregister_by_id("alpha"),
            Err(HotkeyError::NotRegistered { ref id }) if id == "alpha"
        ));

        // Unregistered ID/shortcut can now be cleanly re-staged.
        plugin.register_shortcut("alpha", sc_a).unwrap();

        // Shutdown must NOT double-unregister already-unregistered native_id.
        plugin.on_shutdown(&ctx);
        assert_eq!(*lock_or_recover(&unregistered_log), vec![native_id]);
    }

    #[test]
    fn boot_failure_rolls_back_multiple_hotkeys_in_reverse_and_declares_gui_engines() {
        let (_, event_rx) = flume::bounded(1);
        let backend = Arc::new(MockHotkeyBackend::with_fail_key(event_rx, KeyCode::KeyC));
        let registered_log = Arc::clone(&backend.registered_log);
        let unregistered_log = Arc::clone(&backend.unregistered_log);

        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>);
        plugin
            .register_shortcut(
                "first",
                Shortcut::parse_for_platform("Ctrl+A", TargetPlatform::Linux).unwrap(),
            )
            .unwrap();
        plugin
            .register_shortcut(
                "second",
                Shortcut::parse_for_platform("Ctrl+B", TargetPlatform::Linux).unwrap(),
            )
            .unwrap();
        plugin
            .register_shortcut(
                "third",
                Shortcut::parse_for_platform("Ctrl+C", TargetPlatform::Linux).unwrap(),
            )
            .unwrap();

        let mut host = AppLifecycle::with_target_and_capacity(
            "RollbackApp",
            "dev.draki.rollback",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        host.register_plugin(plugin).unwrap();

        let err = host
            .boot()
            .expect_err("third hotkey failure must fail boot");
        assert!(matches!(
            err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ..
            }
        ));

        let reg_ids: Vec<u32> = lock_or_recover(&registered_log)
            .iter()
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(reg_ids.len(), 2);
        assert_eq!(
            *lock_or_recover(&unregistered_log),
            vec![reg_ids[1], reg_ids[0]]
        );

        let web_plugin = GlobalHotkeyPlugin::web();
        assert_eq!(web_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(web_plugin.supported_engines(), GUI_ENGINES);
        let meta = web_plugin.metadata();
        assert!(meta.supports_target(TargetPlatform::Wasm));
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));
    }

    #[test]
    fn web_hotkey_backend_matches_shortcuts_and_skips_os_pump_on_web_engine() {
        let backend = Arc::new(WebHotkeyBackend::new());
        let save_sc = Shortcut::parse_for_platform("Ctrl+Shift+S", TargetPlatform::Wasm).unwrap();
        let palette_sc = Shortcut::parse_for_platform("Meta+K", TargetPlatform::Wasm).unwrap();

        assert_eq!(
            WebHotkeyBackend::parse_dom_key_code("KeyS", "s"),
            Some(KeyCode::KeyS)
        );
        assert_eq!(
            WebHotkeyBackend::parse_dom_key_code("", " "),
            Some(KeyCode::Space)
        );
        assert_eq!(
            WebHotkeyBackend::parse_dom_key_code("F12", "F12"),
            Some(KeyCode::F12)
        );
        assert_eq!(
            WebHotkeyBackend::parse_dom_key_code("", "?"),
            Some(KeyCode::Slash)
        );
        assert_eq!(
            WebHotkeyBackend::parse_dom_key_code("", "!"),
            Some(KeyCode::Digit1)
        );
        assert_eq!(
            WebHotkeyBackend::parse_dom_key_code("Unknown", "Dead"),
            None
        );

        let recorded = Arc::new(Mutex::new(Vec::new()));
        let (seen_tx, _seen_rx) = flume::bounded(8);
        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>)
                .with_listener(Arc::new(RecordingHotkeyListener {
                    events: Arc::clone(&recorded),
                    notify_tx: seen_tx,
                }));
        plugin.register_shortcut("save", save_sc).unwrap();
        plugin.register_shortcut("palette", palette_sc).unwrap();

        // Boot directly against a Web/Wasm BootContext so we can verify `has_active_pump() == false`.
        let mut web_host = AppLifecycle::with_target_and_capacity(
            "WebHotkeys",
            "dev.draki.webhotkeys",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let cmd_rx = web_host.command_receiver();
        let booted_ctx = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&booted_ctx);
        web_host.on_boot(move |ctx| {
            *lock_or_recover(&slot) = Some(ctx.clone());
            Ok(())
        });
        web_host.boot().unwrap();
        let ctx = lock_or_recover(&booted_ctx).take().unwrap();

        plugin.on_boot(&ctx).expect("web hotkey boot must succeed");
        assert!(
            !plugin.has_active_pump(),
            "TargetPlatform::Wasm must NEVER spawn HotkeyEventPump OS thread"
        );
        assert!(
            plugin.has_inline_dispatch(),
            "TargetPlatform::Wasm must attach inline dispatch guard on boot"
        );
        // Second boot is an idempotent no-op without re-registering shortcuts.
        plugin.on_boot(&ctx).expect("second web boot is idempotent");
        assert_eq!(backend.registered_shortcuts().len(), 2);

        // Non-matching modifiers or key return None.
        assert_eq!(
            backend.dispatch_key_event(KeyCode::KeyS, true, false, false, false),
            None
        );
        assert_eq!(
            backend.dispatch_key_event(KeyCode::KeyX, true, false, true, false),
            None
        );

        // Matching Ctrl+Shift+S dispatches IMMEDIATELY inline to listener + AppHandle without
        // enqueuing into the undrained bounded channel.
        let raw_save = backend
            .dispatch_key_event(KeyCode::KeyS, true, false, true, false)
            .expect("Ctrl+Shift+S must match");
        assert_eq!(raw_save.state, HotkeyPressState::Pressed);
        assert_eq!(
            backend.try_recv_event(),
            None,
            "inline dispatch must not pile up undrained events in the channel"
        );

        let expected_save = HotkeyEvent {
            id: "save".to_string(),
            shortcut: save_sc,
            state: HotkeyPressState::Pressed,
        };
        assert_eq!(*lock_or_recover(&recorded), vec![expected_save.clone()]);
        match cmd_rx.try_recv().expect("expected triggered plugin event") {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "triggered");
                let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(decoded, expected_save);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        // Manual dispatch_raw_event also works directly for Meta+K.
        let palette_id = backend
            .registered_shortcuts()
            .into_iter()
            .find_map(|(id, sc)| (sc == palette_sc).then_some(id))
            .expect("palette shortcut registered");
        let manual = plugin
            .dispatch_raw_event(RawHotkeyEvent {
                native_id: palette_id,
                state: HotkeyPressState::Released,
            })
            .expect("dispatch_raw_event resolves registered shortcut");
        assert_eq!(manual.id, "palette");
        assert_eq!(manual.shortcut, palette_sc);
        assert_eq!(manual.state, HotkeyPressState::Released);
        match cmd_rx
            .try_recv()
            .expect("manual dispatch_raw_event must emit triggered plugin event")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "triggered");
                let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(decoded, manual);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        // Teardown detaches inline dispatch and unregisters all bindings cleanly.
        let recorded_before_shutdown = lock_or_recover(&recorded).len();
        plugin.on_shutdown(&ctx);
        assert!(!plugin.has_inline_dispatch());
        assert!(backend.registered_shortcuts().is_empty());
        assert_eq!(
            backend.dispatch_key_event(KeyCode::KeyS, true, false, true, false),
            None
        );

        let reregistered_id = backend.register(&save_sc).unwrap();
        let after_shutdown = backend
            .dispatch_key_event(KeyCode::KeyS, true, false, true, false)
            .expect("re-registered shortcut must match directly on backend");
        assert_eq!(after_shutdown.native_id, reregistered_id);
        assert_eq!(backend.try_recv_event(), Some(after_shutdown));
        assert_eq!(lock_or_recover(&recorded).len(), recorded_before_shutdown);
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );
        backend.unregister(reregistered_id).unwrap();

        let mut lifecycle_web = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.webapp",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let mut web_hotkey_plugin = GlobalHotkeyPlugin::web();
        web_hotkey_plugin.register("quick_open", "Ctrl+P").unwrap();
        lifecycle_web
            .register_plugin(web_hotkey_plugin)
            .expect("register GlobalHotkeyPlugin::web()");
        lifecycle_web
            .boot()
            .expect("boot GlobalHotkeyPlugin::web()");
        lifecycle_web.shutdown();
    }

    #[test]
    fn web_inline_dispatch_handles_burst_without_channel_stall_and_native_backend_is_desktop_only()
    {
        use std::sync::atomic::AtomicUsize;

        struct CountingHotkeyListener(Arc<AtomicUsize>);
        impl HotkeyListener for CountingHotkeyListener {
            fn on_hotkey(&self, _event: &HotkeyEvent) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let backend = Arc::new(WebHotkeyBackend::new());
        let hits = Arc::new(AtomicUsize::new(0));
        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>)
                .with_listener(Arc::new(CountingHotkeyListener(Arc::clone(&hits))));
        plugin
            .register_shortcut(
                "burst",
                Shortcut::parse_for_platform("Ctrl+K", TargetPlatform::Wasm).unwrap(),
            )
            .unwrap();

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebBurst",
            "dev.draki.webburst",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            256,
        );
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        for _ in 0..200 {
            assert!(
                backend
                    .dispatch_key_event(KeyCode::KeyK, true, false, false, false)
                    .is_some()
            );
        }
        assert_eq!(hits.load(Ordering::SeqCst), 200);
        assert_eq!(backend.try_recv_event(), None);
        host.shutdown();

        #[cfg(not(target_arch = "wasm32"))]
        {
            use draki_runtime::{DESKTOP_TARGETS, NATIVE_GUI_ENGINES};

            let native_plugin = GlobalHotkeyPlugin::new();
            assert_eq!(native_plugin.supported_targets(), DESKTOP_TARGETS);
            assert_eq!(native_plugin.supported_engines(), NATIVE_GUI_ENGINES);
            assert!(
                !native_plugin
                    .metadata()
                    .supports_target(TargetPlatform::Wasm)
            );
            let mut wasm_host = AppLifecycle::with_target_and_capacity(
                "WebRejectNative",
                "dev.draki.webrejectnative",
                EngineKind::Gpui,
                TargetPlatform::Wasm,
                4,
            );
            assert!(matches!(
                wasm_host.register_plugin(native_plugin),
                Err(PluginError::UnsupportedPlatform {
                    plugin: PLUGIN_NAME,
                    target: TargetPlatform::Wasm,
                })
            ));
        }
    }

    #[test]
    fn web_on_boot_rolls_back_registered_shortcuts_when_inline_dispatch_fails() {
        struct FailingInlineBackend {
            inner: WebHotkeyBackend,
        }

        impl HotkeyBackend for FailingInlineBackend {
            fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
                self.inner.register(shortcut)
            }

            fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
                self.inner.unregister(native_id)
            }

            fn event_source(&self) -> Box<dyn HotkeyEventSource> {
                self.inner.event_source()
            }

            fn start_inline_dispatch(
                &self,
                _dispatcher: InlineHotkeyDispatcher,
            ) -> Result<Option<InlineHotkeyGuard>, HotkeyError> {
                Err(HotkeyError::RegistrationFailed {
                    shortcut: "<keydown>".to_string(),
                    message: "simulated keydown attach failure".to_string(),
                })
            }
        }

        let failing = Arc::new(FailingInlineBackend {
            inner: WebHotkeyBackend::new(),
        });
        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&failing) as Arc<dyn HotkeyBackend>);
        plugin
            .register_shortcut(
                "first",
                Shortcut::parse_for_platform("Ctrl+A", TargetPlatform::Wasm).unwrap(),
            )
            .unwrap();
        plugin
            .register_shortcut(
                "second",
                Shortcut::parse_for_platform("Ctrl+B", TargetPlatform::Wasm).unwrap(),
            )
            .unwrap();

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebInlineRollback",
            "dev.draki.webinlinerollback",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        host.register_plugin(plugin).unwrap();

        let err = host
            .boot()
            .expect_err("start_inline_dispatch failure must fail plugin boot");
        assert!(matches!(
            err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message,
            } if message.contains("simulated keydown attach failure")
        ));
        assert!(
            failing.inner.registered_shortcuts().is_empty(),
            "failed start_inline_dispatch must roll back all already-registered shortcuts"
        );
    }

    #[test]
    fn conflict_policy_default_fail_boot_rolls_back_and_warn_and_continue_keeps_working_shortcuts()
    {
        assert_eq!(ConflictPolicy::default(), ConflictPolicy::FailBoot);

        let (_fail_tx, fail_rx) = flume::bounded(4);
        let fail_backend = Arc::new(MockHotkeyBackend::with_fail_key(fail_rx, KeyCode::Space));

        let sc_first = Shortcut::parse_for_platform("Ctrl+A", TargetPlatform::Macos).unwrap();
        let sc_conflict = Shortcut::parse_for_platform("Cmd+Space", TargetPlatform::Macos).unwrap();
        let sc_third = Shortcut::parse_for_platform("Alt+K", TargetPlatform::Macos).unwrap();

        let mut fail_plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&fail_backend) as Arc<dyn HotkeyBackend>)
                .with_conflict_policy(ConflictPolicy::FailBoot);
        assert_eq!(fail_plugin.conflict_policy(), ConflictPolicy::FailBoot);
        fail_plugin.register_shortcut("first", sc_first).unwrap();
        fail_plugin
            .register_shortcut("launcher", sc_conflict)
            .unwrap();
        fail_plugin.register_shortcut("third", sc_third).unwrap();

        let mut fail_host = AppLifecycle::with_target_and_capacity(
            "FailBootPolicyApp",
            "dev.draki.failbootpolicy",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let fail_cmd_rx = fail_host.command_receiver();
        let fail_ctx_slot = Arc::new(Mutex::new(None));
        {
            let slot = Arc::clone(&fail_ctx_slot);
            fail_host.on_boot(move |ctx| {
                *lock_or_recover(&slot) = Some(ctx.clone());
                Ok(())
            });
        }
        fail_host.boot().unwrap();
        let fail_ctx = lock_or_recover(&fail_ctx_slot).take().unwrap();

        let boot_err = fail_plugin
            .on_boot(&fail_ctx)
            .expect_err("FailBoot must abort on registration conflict");
        assert!(matches!(
            boot_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message,
            } if message.contains("simulated OS conflict")
        ));
        assert!(fail_plugin.failed_registrations().is_empty());
        assert!(!fail_plugin.has_active_pump());
        assert_eq!(
            lock_or_recover(&fail_backend.registered_log).len(),
            1,
            "third shortcut must not be attempted after FailBoot conflict"
        );
        assert_eq!(
            lock_or_recover(&fail_backend.unregistered_log).len(),
            1,
            "first shortcut must be rolled back under FailBoot"
        );
        assert_eq!(
            fail_cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "FailBoot must not emit registration-failed plugin events"
        );

        let (event_tx, event_rx) = flume::bounded(8);
        let (seen_tx, seen_rx) = flume::bounded(8);
        let warn_backend = Arc::new(MockHotkeyBackend::with_fail_key(event_rx, KeyCode::Space));
        let registered_log = Arc::clone(&warn_backend.registered_log);
        let unregistered_log = Arc::clone(&warn_backend.unregistered_log);
        let recorded = Arc::new(Mutex::new(Vec::new()));

        let mut warn_plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&warn_backend) as Arc<dyn HotkeyBackend>)
                .with_conflict_policy(ConflictPolicy::WarnAndContinue)
                .with_listener(Arc::new(RecordingHotkeyListener {
                    events: Arc::clone(&recorded),
                    notify_tx: seen_tx,
                }));
        assert_eq!(
            warn_plugin.conflict_policy(),
            ConflictPolicy::WarnAndContinue
        );
        warn_plugin.register_shortcut("first", sc_first).unwrap();
        warn_plugin
            .register_shortcut("launcher", sc_conflict)
            .unwrap();
        warn_plugin.register_shortcut("third", sc_third).unwrap();

        let mut warn_host = AppLifecycle::with_target_and_capacity(
            "WarnContinueApp",
            "dev.draki.warncontinue",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let warn_cmd_rx = warn_host.command_receiver();
        let warn_ctx_slot = Arc::new(Mutex::new(None));
        {
            let slot = Arc::clone(&warn_ctx_slot);
            warn_host.on_boot(move |ctx| {
                *lock_or_recover(&slot) = Some(ctx.clone());
                Ok(())
            });
        }
        warn_host.boot().unwrap();
        let warn_ctx = lock_or_recover(&warn_ctx_slot).take().unwrap();

        warn_plugin
            .on_boot(&warn_ctx)
            .expect("WarnAndContinue must succeed despite conflicting shortcut");
        assert!(warn_plugin.has_active_pump());

        let failures = warn_plugin.failed_registrations();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].id, "launcher");
        assert_eq!(failures[0].shortcut, sc_conflict);
        assert!(failures[0].error.contains("simulated OS conflict"));

        match warn_cmd_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("expected registration-failed plugin event")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "registration-failed");
                let raw_json: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(raw_json["id"], "launcher");
                assert!(raw_json.get("shortcut").is_some());
                assert!(
                    raw_json["error"]
                        .as_str()
                        .unwrap()
                        .contains("simulated OS conflict")
                );
                let decoded: FailedHotkeyRegistration = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(decoded, failures[0]);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        // Verify previously registered shortcuts were NOT rolled back and remaining ones registered.
        assert!(lock_or_recover(&unregistered_log).is_empty());
        let reg_snapshot = lock_or_recover(&registered_log).clone();
        assert_eq!(reg_snapshot.len(), 2);
        let (first_native_id, first_reg_sc) = reg_snapshot[0];
        let (third_native_id, third_reg_sc) = reg_snapshot[1];
        assert_eq!(first_reg_sc, sc_first);
        assert_eq!(third_reg_sc, sc_third);

        event_tx
            .send(RawHotkeyEvent {
                native_id: first_native_id,
                state: HotkeyPressState::Pressed,
            })
            .unwrap();
        event_tx
            .send(RawHotkeyEvent {
                native_id: third_native_id,
                state: HotkeyPressState::Released,
            })
            .unwrap();

        for (expected_id, expected_sc, expected_state) in [
            ("first", sc_first, HotkeyPressState::Pressed),
            ("third", sc_third, HotkeyPressState::Released),
        ] {
            seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            match warn_cmd_rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "triggered");
                    let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(decoded.id, expected_id);
                    assert_eq!(decoded.shortcut, expected_sc);
                    assert_eq!(decoded.state, expected_state);
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }

        warn_plugin.on_shutdown(&warn_ctx);
        assert!(warn_plugin.failed_registrations().is_empty());
        assert_eq!(
            *lock_or_recover(&unregistered_log),
            vec![third_native_id, first_native_id]
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn mock_io_routes_new_journals_registrations_and_gates_simulate_trigger() {
        use draki_runtime::mock_io::{MockIoHub, install_scoped};

        let hub = Arc::new(MockIoHub::new());
        let sc = Shortcut::parse_for_platform("Ctrl+Shift+K", TargetPlatform::Linux).unwrap();

        {
            let _guard = install_scoped(Arc::clone(&hub));
            let mut plugin = GlobalHotkeyPlugin::new();
            assert_eq!(plugin.supported_targets(), ALL_TARGETS);
            assert_eq!(plugin.supported_engines(), GUI_ENGINES);
            plugin.register_shortcut("palette", sc).unwrap();

            let mut host = AppLifecycle::with_target_and_capacity(
                "MockHotkey",
                "dev.draki.mockhotkey",
                EngineKind::Gpui,
                TargetPlatform::Wasm,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin)
                .expect("mock global hotkey must register on ALL_TARGETS");
            host.boot().expect("boot mock global hotkey");

            assert_eq!(
                hub.global_hotkey_snapshot().registered,
                vec![sc.to_string()]
            );

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "simulate_trigger",
                "palette",
            )));
            match rx.try_recv().expect("expected triggered event") {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "triggered");
                    let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(
                        decoded,
                        HotkeyEvent {
                            id: "palette".to_string(),
                            shortcut: sc,
                            state: HotkeyPressState::Pressed,
                        }
                    );
                }
                other => panic!("expected triggered PluginEvent, got {other:?}"),
            }

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "simulate_trigger",
                r#"{"id":"palette","state":"released"}"#,
            )));
            match rx.try_recv().expect("expected released triggered event") {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "triggered");
                    let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(decoded.state, HotkeyPressState::Released);
                }
                other => panic!("expected triggered PluginEvent, got {other:?}"),
            }

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "simulate_trigger",
                "nonexistent",
            )));
            assert!(rx.try_recv().is_err());

            drop(host);
        }

        assert!(hub.global_hotkey_snapshot().registered.is_empty());
        let journal = hub.journal();
        assert_eq!(journal.len(), 2);
        assert_eq!(journal[0].seq, 1);
        assert_eq!(journal[0].plugin, "global_hotkey");
        assert_eq!(journal[0].op, "register");
        assert_eq!(journal[1].seq, 2);
        assert_eq!(journal[1].op, "unregister");

        let mut web_plugin = GlobalHotkeyPlugin::web();
        web_plugin.register_shortcut("palette", sc).unwrap();
        let mut host = AppLifecycle::with_target_and_capacity(
            "NoMockHotkey",
            "dev.draki.nomockhotkey",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let rx = host.command_receiver();
        host.register_plugin(web_plugin).unwrap();
        host.boot().unwrap();
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "simulate_trigger",
            "palette",
        )));
        assert!(
            rx.try_recv().is_err(),
            "simulate_trigger must be a no-op when mock_io is inactive"
        );
    }

    #[test]
    fn global_hotkey_plugin_recovers_from_poisoned_registered_mutex() {
        let backend = Arc::new(WebHotkeyBackend::new());
        let sc_a = Shortcut::parse_for_platform("Ctrl+A", TargetPlatform::Wasm).unwrap();
        let sc_b = Shortcut::parse_for_platform("Ctrl+B", TargetPlatform::Wasm).unwrap();
        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>);
        plugin.register_shortcut("alpha", sc_a).unwrap();
        plugin.register_shortcut("beta", sc_b).unwrap();

        // Poison `plugin.registered` before boot and verify boot, dispatch, unregister, and drop recover.
        let reg_poison = Arc::clone(&plugin.registered);
        let _ = std::thread::spawn(move || {
            let _guard = reg_poison.lock().unwrap();
            panic!("intentional poison of GlobalHotkeyPlugin.registered");
        })
        .join();
        assert!(plugin.registered.is_poisoned());

        let mut host = AppLifecycle::with_target_and_capacity(
            "PoisonedHotkeyPlugin",
            "dev.draki.poisonhotkey",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let booted_ctx = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&booted_ctx);
        host.on_boot(move |ctx| {
            *slot.lock().unwrap() = Some(ctx.clone());
            Ok(())
        });
        host.boot().unwrap();
        let ctx = booted_ctx.lock().unwrap().take().unwrap();

        plugin.on_boot(&ctx).expect("on_boot after poison");
        assert!(
            backend
                .dispatch_key_event(KeyCode::KeyA, true, false, false, false)
                .is_some()
        );
        plugin
            .unregister_by_id("alpha")
            .expect("unregister_by_id after poison");
        drop(plugin);
        assert!(backend.registered_shortcuts().is_empty());
    }

    #[test]
    fn live_register_rebind_unregister_atomic_rollback_and_poison_recovery() {
        let (_event_tx, event_rx) = flume::bounded(8);
        let backend = Arc::new(MockHotkeyBackend::with_fail_key(event_rx, KeyCode::KeyX));
        let registered_log = Arc::clone(&backend.registered_log);
        let unregistered_log = Arc::clone(&backend.unregistered_log);

        let sc_a = Shortcut::parse_for_platform("Ctrl+A", TargetPlatform::Linux).unwrap();
        let sc_b = Shortcut::parse_for_platform("Ctrl+B", TargetPlatform::Linux).unwrap();
        let sc_c = Shortcut::parse_for_platform("Ctrl+C", TargetPlatform::Linux).unwrap();
        let sc_conflict = Shortcut::parse_for_platform("Ctrl+X", TargetPlatform::Linux).unwrap();

        let mut plugin =
            GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>)
                .with_conflict_policy(ConflictPolicy::WarnAndContinue);
        plugin.register_shortcut("alpha", sc_a).unwrap();
        // Pre-boot rebind updates staged shortcut before boot.
        plugin.rebind_shortcut("alpha", sc_b).unwrap();
        plugin.register_shortcut("broken", sc_conflict).unwrap();

        let mut host = AppLifecycle::with_target_and_capacity(
            "LiveRebind",
            "dev.draki.liverebind",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            32,
        );
        let cmd_rx = host.command_receiver();
        let ctx_slot = Arc::new(Mutex::new(None));
        {
            let slot = Arc::clone(&ctx_slot);
            host.on_boot(move |ctx| {
                *lock_or_recover(&slot) = Some(ctx.clone());
                Ok(())
            });
        }
        host.boot().unwrap();
        let ctx = lock_or_recover(&ctx_slot).take().unwrap();

        plugin.on_boot(&ctx).unwrap();
        let _ = cmd_rx.try_iter().count(); // drain registration-failed for "broken"
        assert_eq!(plugin.active_shortcuts(), vec![("alpha".to_string(), sc_b)]);
        assert_eq!(plugin.failed_registrations().len(), 1);
        let id_b = lock_or_recover(&registered_log)[0].0;

        // 1. Live rebind to an OS-conflicting shortcut (KeyX) fails and keeps `alpha -> Ctrl+B` active!
        let conflict_err = plugin
            .rebind_shortcut("alpha", sc_conflict)
            .expect_err("rebind onto OS-conflicting key must fail");
        assert!(matches!(
            conflict_err,
            HotkeyError::RegistrationFailed { .. }
        ));
        assert_eq!(
            plugin.active_shortcuts(),
            vec![("alpha".to_string(), sc_b)],
            "failed rebind must keep previous shortcut active"
        );
        assert!(
            plugin
                .dispatch_raw_event(RawHotkeyEvent {
                    native_id: id_b,
                    state: HotkeyPressState::Pressed,
                })
                .is_some()
        );
        let _ = cmd_rx.try_iter().count();

        // 2. If unregistering old native_id fails during rebind, new native_id is rolled back cleanly!
        *lock_or_recover(&backend.fail_unregister_id) = Some(id_b);
        let unreg_fail = plugin
            .rebind_shortcut("alpha", sc_c)
            .expect_err("unregister failure during rebind must roll back new registration");
        assert!(matches!(unreg_fail, HotkeyError::RegistrationFailed { .. }));
        let rolled_back_new_id = lock_or_recover(&registered_log)[1].0;
        assert_eq!(
            *lock_or_recover(&unregistered_log),
            vec![rolled_back_new_id],
            "newly allocated native_id must be rolled back if old unregister fails"
        );
        assert_eq!(plugin.active_shortcuts(), vec![("alpha".to_string(), sc_b)]);
        *lock_or_recover(&backend.fail_unregister_id) = None;

        // 3. Successful atomic rebind swaps `Ctrl+B -> Ctrl+C` and releases old `id_b`.
        plugin
            .rebind_shortcut("alpha", sc_c)
            .expect("atomic live rebind succeeds");
        assert_eq!(plugin.active_shortcuts(), vec![("alpha".to_string(), sc_c)]);
        assert!(lock_or_recover(&unregistered_log).contains(&id_b));
        assert!(
            plugin
                .dispatch_raw_event(RawHotkeyEvent {
                    native_id: id_b,
                    state: HotkeyPressState::Pressed,
                })
                .is_none(),
            "stale native_id must no longer dispatch after rebind"
        );

        // 4. Healing a WarnAndContinue failed entry ("broken") via `rebind` activates it and clears failed list.
        plugin
            .rebind_shortcut("broken", sc_a)
            .expect("rebind heals WarnAndContinue failed entry");
        assert!(plugin.failed_registrations().is_empty());
        assert!(plugin.is_registered("broken"));

        // 5. Event bus commands: register, rebind, unregister + poison recovery on `self.registered`.
        {
            let reg_arc = Arc::clone(&plugin.registered);
            let _ = std::thread::spawn(move || {
                let _g = reg_arc.lock().unwrap();
                panic!("poison plugin registered mutex");
            })
            .join();
        }
        assert!(plugin.registered.lock().is_err());

        plugin.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "register",
                r#"{"id":"live_bus","shortcut":"CmdOrCtrl+Shift+P"}"#,
            )),
        );
        assert!(plugin.is_registered("live_bus"));

        plugin.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "rebind",
                r#"{"id":"live_bus","shortcut":"Alt+F9"}"#,
            )),
        );
        plugin.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "unregister", "live_bus")),
        );
        assert!(!plugin.is_registered("live_bus"));

        let bus_events: Vec<AppCommand> = cmd_rx.try_iter().collect();
        assert_eq!(
            bus_events,
            vec![
                AppCommand::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "register_result",
                    "\"live_bus\""
                )),
                AppCommand::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "rebind_result",
                    "\"live_bus\""
                )),
                AppCommand::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "unregister_result",
                    "\"live_bus\""
                )),
            ]
        );

        // Teardown survives poisoned mutex and unregisters every active hotkey without panicking.
        plugin.on_shutdown(&ctx);
        assert!(plugin.active_shortcuts().is_empty());
    }
}
