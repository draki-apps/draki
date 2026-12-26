//! `draki_runtime::DrakiPlugin` integration & multi-context registry for `draki-plugin-dnd`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use draki_runtime::{
    ALL_TARGETS, AppHandle, BootContext, DrakiPlugin, EngineKind, GUI_ENGINES, PluginError,
    SystemEvent, TargetPlatform,
};

use crate::state::{DndConfig, DndEngine, DndEventListener, DndSnapshot};
use crate::types::{DndError, DndEvent, DragCancelReason};

/// Shared registry of named [`DndEngine`] contexts, accessible both from host code and `DndPlugin`.
#[derive(Default)]
pub struct DndRegistry {
    contexts: Mutex<BTreeMap<String, Arc<Mutex<DndEngine>>>>,
    app_handle: Mutex<Option<AppHandle>>,
}

impl DndRegistry {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn attach_handle(&self, handle: AppHandle) {
        let mut guard = self.app_handle.lock().expect("dnd app_handle mutex poisoned");
        *guard = Some(handle);
    }

    pub fn detach_handle(&self) {
        let mut guard = self.app_handle.lock().expect("dnd app_handle mutex poisoned");
        *guard = None;
    }

    /// Creates or retrieves an isolated [`DndEngine`] by `config.id`.
    pub fn get_or_create(&self, config: DndConfig) -> Arc<Mutex<DndEngine>> {
        let handle = {
            self.app_handle
                .lock()
                .expect("dnd app_handle mutex poisoned")
                .clone()
        };
        let id = config.id.clone();
        let mut guard = self.contexts.lock().expect("dnd contexts mutex poisoned");
        Arc::clone(guard.entry(id).or_insert_with(|| {
            let mut engine = DndEngine::new(config);
            if let Some(h) = handle {
                engine.set_listener(Arc::new(HostBusEventBridge { handle: h }));
            }
            Arc::new(Mutex::new(engine))
        }))
    }

    /// Looks up an existing context by id.
    pub fn get(&self, context_id: &str) -> Option<Arc<Mutex<DndEngine>>> {
        let guard = self.contexts.lock().expect("dnd contexts mutex poisoned");
        guard.get(context_id).cloned()
    }

    /// Returns snapshots for all registered contexts.
    pub fn snapshots(&self) -> Vec<DndSnapshot> {
        let engines: Vec<Arc<Mutex<DndEngine>>> = {
            let guard = self.contexts.lock().expect("dnd contexts mutex poisoned");
            guard.values().cloned().collect()
        };
        engines
            .into_iter()
            .map(|e| e.lock().expect("dnd engine mutex poisoned").snapshot())
            .collect()
    }

    /// Cancels an active drag in a specific context (or all contexts when `context_id` is `None`).
    pub fn cancel(
        &self,
        context_id: Option<&str>,
        reason: DragCancelReason,
    ) -> Result<Vec<DndEvent>, DndError> {
        let targets: Vec<Arc<Mutex<DndEngine>>> = {
            let guard = self.contexts.lock().expect("dnd contexts mutex poisoned");
            if let Some(id) = context_id {
                let engine = guard.get(id).cloned().ok_or_else(|| DndError::ContextNotFound {
                    context_id: id.to_string(),
                })?;
                vec![engine]
            } else {
                guard.values().cloned().collect()
            }
        };

        let mut cancelled = Vec::new();
        for engine in targets {
            let mut eng = engine.lock().expect("dnd engine mutex poisoned");
            cancelled.extend(eng.cancel(reason));
        }
        Ok(cancelled)
    }

    /// Removes a context by id, cancelling any active drag first.
    pub fn remove(&self, context_id: &str) -> bool {
        let removed = {
            let mut guard = self.contexts.lock().expect("dnd contexts mutex poisoned");
            guard.remove(context_id)
        };
        if let Some(engine) = removed {
            let mut eng = engine.lock().expect("dnd engine mutex poisoned");
            let _ = eng.cancel(DragCancelReason::ContextReset);
            true
        } else {
            false
        }
    }

    /// Cancels and clears every registered context.
    pub fn clear(&self) {
        let engines: Vec<Arc<Mutex<DndEngine>>> = {
            let mut guard = self.contexts.lock().expect("dnd contexts mutex poisoned");
            let list = guard.values().cloned().collect();
            guard.clear();
            list
        };
        for engine in engines {
            let mut eng = engine.lock().expect("dnd engine mutex poisoned");
            let _ = eng.cancel(DragCancelReason::ContextReset);
        }
    }
}

struct HostBusEventBridge {
    handle: AppHandle,
}

impl DndEventListener for HostBusEventBridge {
    fn on_dnd_event(&self, event: &DndEvent) {
        let kind = match event {
            DndEvent::Start(_) => "drag_start",
            DndEvent::Move(_) => "drag_move",
            DndEvent::Over(_) => "drag_over",
            DndEvent::End(_) => "drag_end",
            DndEvent::Cancel(_) => "drag_cancel",
        };
        if let Ok(payload) = serde_json::to_string(event) {
            let _ = self.handle.emit_plugin_event("dnd", kind, payload);
        }
    }
}

/// Cross-engine Draki plugin registering the `"dnd"` capability on `AppLifecycle`.
pub struct DndPlugin {
    registry: Arc<DndRegistry>,
}

impl Default for DndPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl DndPlugin {
    pub fn new() -> Self {
        Self {
            registry: DndRegistry::new(),
        }
    }

    pub fn with_registry(registry: Arc<DndRegistry>) -> Self {
        Self { registry }
    }

    pub fn registry(&self) -> Arc<DndRegistry> {
        Arc::clone(&self.registry)
    }
}

impl DrakiPlugin for DndPlugin {
    fn name(&self) -> &'static str {
        "dnd"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.registry.attach_handle(ctx.handle().clone());
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_ev) = event else {
            return;
        };
        if plugin_ev.plugin != "dnd" {
            return;
        }

        match plugin_ev.kind.as_str() {
            "cancel" => {
                let target_ctx = (!plugin_ev.payload.trim().is_empty())
                    .then(|| plugin_ev.payload.trim());
                let _ = self
                    .registry
                    .cancel(target_ctx, DragCancelReason::Programmatic);
            }
            "reset" => {
                let trimmed = plugin_ev.payload.trim();
                if trimmed.is_empty() {
                    self.registry.clear();
                } else {
                    self.registry.remove(trimmed);
                }
            }
            "query_state" => {
                let snapshots = self.registry.snapshots();
                if let Ok(json) = serde_json::to_string(&snapshots) {
                    let _ = ctx
                        .handle()
                        .emit_plugin_event("dnd", "query_state_result", json);
                }
            }
            _ => {}
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.registry.clear();
        self.registry.detach_handle();
    }
}
