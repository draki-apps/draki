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
    app_handle: Arc<Mutex<Option<AppHandle>>>,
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
        let id = config.id.clone();
        let mut guard = self.contexts.lock().expect("dnd contexts mutex poisoned");
        Arc::clone(guard.entry(id).or_insert_with(|| {
            let mut engine = DndEngine::new(config);
            engine.set_listener(Arc::new(HostBusEventBridge {
                handle: Arc::clone(&self.app_handle),
            }));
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
            let (events, listener) = {
                let mut eng = engine.lock().expect("dnd engine mutex poisoned");
                eng.cancel_detached(reason)
            };
            for ev in &events {
                listener.on_dnd_event(ev);
            }
            cancelled.extend(events);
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
            let (events, listener) = {
                let mut eng = engine.lock().expect("dnd engine mutex poisoned");
                eng.cancel_detached(DragCancelReason::ContextReset)
            };
            for ev in &events {
                listener.on_dnd_event(ev);
            }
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
            let (events, listener) = {
                let mut eng = engine.lock().expect("dnd engine mutex poisoned");
                eng.cancel_detached(DragCancelReason::ContextReset)
            };
            for ev in &events {
                listener.on_dnd_event(ev);
            }
        }
    }
}

struct HostBusEventBridge {
    handle: Arc<Mutex<Option<AppHandle>>>,
}

impl DndEventListener for HostBusEventBridge {
    fn on_dnd_event(&self, event: &DndEvent) {
        let handle = {
            self.handle
                .lock()
                .expect("dnd app_handle mutex poisoned")
                .clone()
        };
        let Some(handle) = handle else {
            return;
        };
        let kind = match event {
            DndEvent::Start(_) => "drag_start",
            DndEvent::Move(_) => "drag_move",
            DndEvent::Over(_) => "drag_over",
            DndEvent::End(_) => "drag_end",
            DndEvent::Cancel(_) => "drag_cancel",
        };
        if let Ok(payload) = serde_json::to_string(event) {
            let _ = handle.emit_plugin_event("dnd", kind, payload);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Point, Rect};
    use crate::types::DraggableNode;
    use draki_runtime::{AppCommand, AppLifecycle, CommandTryRecvError, EngineKind};
    use std::sync::Weak;
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Duration;

    type CancelObservation = (String, DragCancelReason, Vec<DndSnapshot>);

    struct ReentrantSnapshotListener {
        registry: Weak<DndRegistry>,
        observed: Arc<Mutex<Vec<CancelObservation>>>,
    }

    impl DndEventListener for ReentrantSnapshotListener {
        fn on_dnd_event(&self, event: &DndEvent) {
            if let DndEvent::Cancel(cancel) = event {
                let snapshots = self
                    .registry
                    .upgrade()
                    .expect("registry must remain alive during callback")
                    .snapshots();
                let mut guard = self
                    .observed
                    .lock()
                    .expect("reentrant observed mutex poisoned");
                guard.push((cancel.active_id.clone(), cancel.reason, snapshots));
            }
        }
    }

    #[test]
    fn reentrant_listener_calling_snapshots_during_cancel_remove_and_clear_does_not_deadlock() {
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let registry = DndRegistry::new();
            let observed = Arc::new(Mutex::new(Vec::new()));
            let listener: Arc<dyn DndEventListener> = Arc::new(ReentrantSnapshotListener {
                registry: Arc::downgrade(&registry),
                observed: Arc::clone(&observed),
            });

            let start_drag = |ctx_id: &str, card_id: &str| {
                let engine = registry.get_or_create(DndConfig::new(ctx_id));
                let mut eng = engine.lock().expect("dnd engine mutex poisoned");
                eng.set_listener(Arc::clone(&listener));
                eng.register_draggable(DraggableNode::new(
                    card_id,
                    Rect::new(0.0, 0.0, 40.0, 40.0),
                ));
                let events = eng.on_pointer_down(Point::new(10.0, 10.0), 0);
                assert!(matches!(
                    events.as_slice(),
                    [DndEvent::Start(s)] if s.active_id == card_id
                ));
            };

            start_drag("ctx-cancel", "c1");
            let cancelled = registry
                .cancel(Some("ctx-cancel"), DragCancelReason::Programmatic)
                .unwrap();
            assert!(matches!(
                cancelled.as_slice(),
                [DndEvent::Cancel(c)]
                    if c.active_id == "c1" && c.reason == DragCancelReason::Programmatic
            ));

            start_drag("ctx-remove", "c2");
            assert!(registry.remove("ctx-remove"));

            start_drag("ctx-clear", "c3");
            registry.clear();

            let records = observed
                .lock()
                .expect("reentrant observed mutex poisoned")
                .clone();
            assert_eq!(records.len(), 3);

            assert_eq!(records[0].0, "c1");
            assert_eq!(records[0].1, DragCancelReason::Programmatic);
            assert_eq!(records[0].2.len(), 1);
            assert_eq!(records[0].2[0].context_id, "ctx-cancel");
            assert_eq!(records[0].2[0].active_id, None);

            assert_eq!(records[1].0, "c2");
            assert_eq!(records[1].1, DragCancelReason::ContextReset);
            assert_eq!(records[1].2.len(), 1);
            assert_eq!(records[1].2[0].context_id, "ctx-cancel");

            assert_eq!(records[2].0, "c3");
            assert_eq!(records[2].1, DragCancelReason::ContextReset);
            assert!(records[2].2.is_empty());

            assert!(registry.snapshots().is_empty());
            let _ = done_tx.send(());
        });

        match done_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {}
            Err(RecvTimeoutError::Timeout) => panic!("reentrant DndEventListener deadlocked"),
        }
        worker.join().expect("worker thread panicked");
    }

    #[test]
    fn pre_boot_registry_contexts_bridge_events_after_plugin_boot_and_detach_on_shutdown() {
        let registry = DndRegistry::new();
        let pre_boot_engine = registry.get_or_create(DndConfig::new("pre-boot-board"));
        {
            let mut eng = pre_boot_engine.lock().expect("dnd engine mutex poisoned");
            eng.register_draggable(DraggableNode::new(
                "card-1",
                Rect::new(0.0, 0.0, 60.0, 40.0),
            ));
            // Drag before boot runs cleanly without panicking even though AppHandle is not attached yet.
            let started = eng.on_pointer_down(Point::new(10.0, 10.0), 0);
            assert!(matches!(
                started.as_slice(),
                [DndEvent::Start(s)] if s.active_id == "card-1"
            ));
            let ended = eng.on_pointer_up(Point::new(20.0, 20.0));
            assert!(matches!(
                ended.as_slice(),
                [DndEvent::Move(_), DndEvent::End(e)] if e.active_id == "card-1"
            ));
        }

        let plugin = DndPlugin::with_registry(Arc::clone(&registry));
        let mut lifecycle =
            AppLifecycle::new("PreBootDnd", "dev.draki.preboot.dnd", EngineKind::Iced);
        let cmd_rx = lifecycle.command_receiver();
        lifecycle.register_plugin(plugin).unwrap();
        lifecycle.boot().unwrap();

        // Trigger a drag on the pre-boot context now that the plugin has booted.
        {
            let mut eng = pre_boot_engine.lock().expect("dnd engine mutex poisoned");
            let started = eng.on_pointer_down(Point::new(10.0, 10.0), 100);
            assert!(matches!(
                started.as_slice(),
                [DndEvent::Start(s)] if s.active_id == "card-1"
            ));
        }

        match cmd_rx.try_recv().expect("pre-boot context must emit drag_start") {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, "dnd");
                assert_eq!(pe.kind, "drag_start");
                let decoded: DndEvent = serde_json::from_str(&pe.payload).unwrap();
                assert!(matches!(decoded, DndEvent::Start(s) if s.active_id == "card-1"));
            }
            other => panic!("expected AppCommand::Plugin(drag_start), got {other:?}"),
        }

        // Shutdown cancels active drags (emitting drag_cancel), clears contexts, and detaches AppHandle.
        lifecycle.shutdown();
        match cmd_rx
            .try_recv()
            .expect("shutdown must emit drag_cancel before detaching handle")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, "dnd");
                assert_eq!(pe.kind, "drag_cancel");
                let decoded: DndEvent = serde_json::from_str(&pe.payload).unwrap();
                assert!(matches!(
                    decoded,
                    DndEvent::Cancel(c)
                        if c.active_id == "card-1" && c.reason == DragCancelReason::ContextReset
                ));
            }
            other => panic!("expected AppCommand::Plugin(drag_cancel), got {other:?}"),
        }
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
        assert!(registry.snapshots().is_empty());

        // Subsequent drag on the detached engine emits nothing on the old AppHandle.
        {
            let mut eng = pre_boot_engine.lock().expect("dnd engine mutex poisoned");
            let started = eng.on_pointer_down(Point::new(10.0, 10.0), 200);
            assert!(matches!(
                started.as_slice(),
                [DndEvent::Start(s)] if s.active_id == "card-1"
            ));
        }
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
    }
}
