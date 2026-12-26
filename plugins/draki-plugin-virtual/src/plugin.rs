//! Draki runtime plugin managing named virtualizers and dispatching virtualizer events.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, BootContext, DrakiPlugin, EngineKind, SystemEvent, TargetPlatform,
};
use serde::{Deserialize, Serialize};

use crate::commands::{VirtualCommand, parse_command, validate_id};
use crate::error::VirtualError;
use crate::options::{
    ScrollAdjustment, ScrollTarget, ScrollToOptions, VirtualItem, VirtualizerOptions,
};
use crate::range::VirtualRange;
use crate::virtualizer::Virtualizer;

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "virtual";

/// High-level events emitted by [`VirtualPlugin`] to listeners and [`draki_runtime::AppHandle`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VirtualEvent {
    RangeChanged {
        id: String,
        range: Option<VirtualRange>,
        total_size: f32,
    },
    ScrollRequested {
        id: String,
        target: ScrollTarget,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    ItemMeasured {
        id: String,
        index: usize,
        size: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        adjustment: Option<ScrollAdjustment>,
        total_size: f32,
    },
}

impl VirtualEvent {
    pub const fn event_kind(&self) -> &'static str {
        match self {
            Self::RangeChanged { .. } => "range_changed",
            Self::ScrollRequested { .. } => "scroll_requested",
            Self::ItemMeasured { .. } => "item_measured",
        }
    }
}

/// Observer interface for receiving [`VirtualEvent`] updates from [`VirtualPlugin`].
pub trait VirtualEventListener: Send + Sync {
    fn on_virtual_event(&self, event: &VirtualEvent);
}

/// Null Object implementation of [`VirtualEventListener`] that discards all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyVirtualEventListener;

impl VirtualEventListener for DummyVirtualEventListener {
    fn on_virtual_event(&self, _event: &VirtualEvent) {}
}

/// Thread-safe handle for registering, updating, and querying named virtualizers.
#[derive(Clone, Default)]
pub struct VirtualController {
    instances: Arc<Mutex<HashMap<String, Virtualizer>>>,
}

impl VirtualController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &self,
        id: impl Into<String>,
        options: VirtualizerOptions,
    ) -> Result<(), VirtualError> {
        let id = validate_id(id.into())?;
        let virtualizer = Virtualizer::new(options)?;
        {
            let mut guard = self.instances.lock().expect("virtualizers mutex poisoned");
            if guard.contains_key(&id) {
                return Err(VirtualError::DuplicateId { id });
            }
            guard.insert(id, virtualizer);
        }
        Ok(())
    }

    pub fn unregister(&self, id: &str) -> Result<(), VirtualError> {
        let removed = {
            let mut guard = self.instances.lock().expect("virtualizers mutex poisoned");
            guard.remove(id)
        };
        if removed.is_none() {
            return Err(VirtualError::UnknownId { id: id.to_string() });
        }
        Ok(())
    }

    pub fn contains(&self, id: &str) -> bool {
        let guard = self.instances.lock().expect("virtualizers mutex poisoned");
        guard.contains_key(id)
    }

    pub fn ids(&self) -> Vec<String> {
        let mut keys: Vec<String> = {
            let guard = self.instances.lock().expect("virtualizers mutex poisoned");
            guard.keys().cloned().collect()
        };
        keys.sort();
        keys
    }

    pub fn virtual_items(&self, id: &str) -> Result<Vec<VirtualItem>, VirtualError> {
        self.with_instance_mut(id, |v| Ok(v.get_virtual_items()))
    }

    pub fn total_size(&self, id: &str) -> Result<f32, VirtualError> {
        self.with_instance_mut(id, |v| Ok(v.get_total_size()))
    }

    pub fn range(&self, id: &str) -> Result<Option<VirtualRange>, VirtualError> {
        self.with_instance_mut(id, |v| Ok(v.range()))
    }

    pub fn scroll_offset(&self, id: &str) -> Result<f32, VirtualError> {
        self.with_instance_mut(id, |v| Ok(v.scroll_offset()))
    }

    pub fn viewport_size(&self, id: &str) -> Result<f32, VirtualError> {
        self.with_instance_mut(id, |v| Ok(v.viewport_size()))
    }

    pub fn is_scrolling(&self, id: &str) -> Result<bool, VirtualError> {
        self.with_instance_mut(id, |v| Ok(v.is_scrolling()))
    }

    pub fn set_offset(&self, id: &str, offset: f32) -> Result<Option<VirtualRange>, VirtualError> {
        self.with_instance_mut(id, |v| {
            v.set_scroll_offset(offset)?;
            Ok(v.range())
        })
    }

    pub fn set_viewport(&self, id: &str, size: f32) -> Result<Option<VirtualRange>, VirtualError> {
        self.with_instance_mut(id, |v| {
            v.set_viewport_size(size)?;
            Ok(v.range())
        })
    }

    pub fn set_count(&self, id: &str, count: usize) -> Result<Option<VirtualRange>, VirtualError> {
        self.with_instance_mut(id, |v| {
            v.set_count(count);
            Ok(v.range())
        })
    }

    pub fn scroll_to_index(
        &self,
        id: &str,
        index: usize,
        opts: ScrollToOptions,
    ) -> Result<ScrollTarget, VirtualError> {
        self.with_instance_mut(id, |v| v.scroll_to_index(index, opts))
    }

    pub fn scroll_to_offset(
        &self,
        id: &str,
        offset: f32,
        opts: ScrollToOptions,
    ) -> Result<ScrollTarget, VirtualError> {
        self.with_instance_mut(id, |v| Ok(v.scroll_to_offset(offset, opts)))
    }

    pub fn measure_item(
        &self,
        id: &str,
        index: usize,
        size: f32,
    ) -> Result<Option<ScrollAdjustment>, VirtualError> {
        self.with_instance_mut(id, |v| v.measure_element(index, size))
    }

    pub fn reset_measurements(&self, id: &str) -> Result<(), VirtualError> {
        self.with_instance_mut(id, |v| {
            v.measure();
            Ok(())
        })
    }

    pub(crate) fn with_instance_mut<T>(
        &self,
        id: &str,
        f: impl FnOnce(&mut Virtualizer) -> Result<T, VirtualError>,
    ) -> Result<T, VirtualError> {
        let mut guard = self.instances.lock().expect("virtualizers mutex poisoned");
        let virtualizer = guard
            .get_mut(id)
            .ok_or_else(|| VirtualError::UnknownId { id: id.to_string() })?;
        f(virtualizer)
    }
}

/// Engine-agnostic Draki plugin managing named [`Virtualizer`] instances across all targets.
pub struct VirtualPlugin<L = DummyVirtualEventListener>
where
    L: VirtualEventListener + ?Sized + 'static,
{
    controller: VirtualController,
    listener: Arc<L>,
}

impl VirtualPlugin<DummyVirtualEventListener> {
    pub fn new() -> Self {
        Self {
            controller: VirtualController::new(),
            listener: Arc::new(DummyVirtualEventListener),
        }
    }
}

impl Default for VirtualPlugin<DummyVirtualEventListener> {
    fn default() -> Self {
        Self::new()
    }
}

impl<L> VirtualPlugin<L>
where
    L: VirtualEventListener + ?Sized + 'static,
{
    pub fn with_listener<NewL>(self, listener: Arc<NewL>) -> VirtualPlugin<NewL>
    where
        NewL: VirtualEventListener + ?Sized + 'static,
    {
        VirtualPlugin {
            controller: self.controller,
            listener,
        }
    }

    pub fn with_virtualizer(
        self,
        id: impl Into<String>,
        options: VirtualizerOptions,
    ) -> Result<Self, VirtualError> {
        self.controller.register(id, options)?;
        Ok(self)
    }

    pub fn register(
        &self,
        id: impl Into<String>,
        options: VirtualizerOptions,
    ) -> Result<(), VirtualError> {
        self.controller.register(id, options)
    }

    pub fn unregister(&self, id: &str) -> Result<(), VirtualError> {
        self.controller.unregister(id)
    }

    pub fn controller(&self) -> VirtualController {
        self.controller.clone()
    }

    fn emit_events(&self, ctx: &BootContext, events: Vec<VirtualEvent>) {
        for event in events {
            self.listener.on_virtual_event(&event);
            let payload =
                serde_json::to_string(&event).expect("VirtualEvent serialization cannot fail");
            let _ = ctx
                .handle()
                .emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
        }
    }

    fn execute_command(&self, cmd: VirtualCommand) -> Result<Vec<VirtualEvent>, VirtualError> {
        match cmd {
            VirtualCommand::ScrollToIndex { id, index, options } => {
                self.controller.with_instance_mut(&id, |v| {
                    let prev_range = v.range();
                    let target = v.scroll_to_index(index, options)?;
                    let next_range = v.range();
                    let total_size = v.get_total_size();
                    let mut events = vec![VirtualEvent::ScrollRequested {
                        id: id.clone(),
                        target,
                        index: Some(index),
                    }];
                    if next_range != prev_range {
                        events.push(VirtualEvent::RangeChanged {
                            id: id.clone(),
                            range: next_range,
                            total_size,
                        });
                    }
                    Ok(events)
                })
            }
            VirtualCommand::ScrollToOffset {
                id,
                offset,
                options,
            } => self.controller.with_instance_mut(&id, |v| {
                let prev_range = v.range();
                let target = v.scroll_to_offset(offset, options);
                let next_range = v.range();
                let total_size = v.get_total_size();
                let mut events = vec![VirtualEvent::ScrollRequested {
                    id: id.clone(),
                    target,
                    index: None,
                }];
                if next_range != prev_range {
                    events.push(VirtualEvent::RangeChanged {
                        id: id.clone(),
                        range: next_range,
                        total_size,
                    });
                }
                Ok(events)
            }),
            VirtualCommand::SetOffset {
                id,
                offset,
                is_scrolling,
            } => self.controller.with_instance_mut(&id, |v| {
                let prev_range = v.range();
                v.set_scroll_offset(offset)?;
                if let Some(scrolling) = is_scrolling {
                    v.set_is_scrolling(scrolling);
                }
                let next_range = v.range();
                if next_range != prev_range {
                    let total_size = v.get_total_size();
                    return Ok(vec![VirtualEvent::RangeChanged {
                        id: id.clone(),
                        range: next_range,
                        total_size,
                    }]);
                }
                Ok(Vec::new())
            }),
            VirtualCommand::SetViewport { id, size } => {
                self.controller.with_instance_mut(&id, |v| {
                    let prev_range = v.range();
                    v.set_viewport_size(size)?;
                    let next_range = v.range();
                    if next_range != prev_range {
                        let total_size = v.get_total_size();
                        return Ok(vec![VirtualEvent::RangeChanged {
                            id: id.clone(),
                            range: next_range,
                            total_size,
                        }]);
                    }
                    Ok(Vec::new())
                })
            }
            VirtualCommand::SetCount { id, count } => self.controller.with_instance_mut(&id, |v| {
                let prev_range = v.range();
                let prev_total = v.get_total_size();
                v.set_count(count);
                let next_range = v.range();
                let next_total = v.get_total_size();
                if next_range != prev_range || next_total != prev_total {
                    return Ok(vec![VirtualEvent::RangeChanged {
                        id: id.clone(),
                        range: next_range,
                        total_size: next_total,
                    }]);
                }
                Ok(Vec::new())
            }),
            VirtualCommand::MeasureItem { id, index, size } => {
                self.controller.with_instance_mut(&id, |v| {
                    let prev_range = v.range();
                    let adjustment = v.measure_element(index, size)?;
                    let next_range = v.range();
                    let total_size = v.get_total_size();
                    let mut events = vec![VirtualEvent::ItemMeasured {
                        id: id.clone(),
                        index,
                        size,
                        adjustment,
                        total_size,
                    }];
                    if next_range != prev_range {
                        events.push(VirtualEvent::RangeChanged {
                            id: id.clone(),
                            range: next_range,
                            total_size,
                        });
                    }
                    Ok(events)
                })
            }
            VirtualCommand::ResetMeasurements { id } => {
                self.controller.with_instance_mut(&id, |v| {
                    let prev_range = v.range();
                    let prev_total = v.get_total_size();
                    v.measure();
                    let next_range = v.range();
                    let next_total = v.get_total_size();
                    if next_range != prev_range || next_total != prev_total {
                        return Ok(vec![VirtualEvent::RangeChanged {
                            id: id.clone(),
                            range: next_range,
                            total_size: next_total,
                        }]);
                    }
                    Ok(Vec::new())
                })
            }
        }
    }
}

impl<L> DrakiPlugin for VirtualPlugin<L>
where
    L: VirtualEventListener + ?Sized + 'static,
{
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME {
            return;
        }
        let Some(parsed) = parse_command(&plugin_event.kind, &plugin_event.payload) else {
            return;
        };

        match parsed.and_then(|cmd| self.execute_command(cmd)) {
            Ok(events) => self.emit_events(ctx, events),
            Err(err) => {
                let payload = serde_json::json!({
                    "command": plugin_event.kind,
                    "message": err.to_string(),
                })
                .to_string();
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "error", payload);
            }
        }
    }
}
