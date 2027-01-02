//! Engine-agnostic deterministic drag-and-drop state machine and event bus.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::collision::{BuiltinCollision, CollisionContext, CollisionDetector};
use crate::geometry::{Delta, Point, Rect, Transform};
use crate::modifier::{BuiltinModifier, DragModifier, ModifierContext, apply_modifiers};
use crate::sensor::{
    ActivationConstraint, KeyboardKey, KeyboardSensorConfig, PendingOutcome, PendingPointerDrag,
    PointerSensorConfig, SensorConfig,
};
use crate::sortable::{SortableContainer, SortingContext, SortingStrategy};
use crate::types::{
    AutoScrollConfig, AutoScrollVelocity, DndEvent, DragCancelEvent, DragCancelReason, DragData,
    DragEndEvent, DragId, DragMoveEvent, DragOverEvent, DragStartEvent, DraggableNode,
    DroppableNode,
};

/// Observer interface notified synchronously whenever [`DndEngine`] emits a lifecycle event.
pub trait DndEventListener: Send + Sync {
    fn on_dnd_event(&self, event: &DndEvent);
}

/// Null Object implementation of [`DndEventListener`] that ignores all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullDndEventListener;

impl DndEventListener for NullDndEventListener {
    fn on_dnd_event(&self, _event: &DndEvent) {}
}

/// Declarative configuration for a [`DndEngine`] / `DndContext`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DndConfig {
    pub id: DragId,
    pub sensors: Vec<SensorConfig>,
    pub collision: BuiltinCollision,
    pub modifiers: Vec<BuiltinModifier>,
    pub auto_scroll: AutoScrollConfig,
}

impl Default for DndConfig {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            sensors: vec![
                SensorConfig::Pointer(PointerSensorConfig::default()),
                SensorConfig::Keyboard(KeyboardSensorConfig::default()),
            ],
            collision: BuiltinCollision::RectIntersection,
            modifiers: Vec::new(),
            auto_scroll: AutoScrollConfig::default(),
        }
    }
}

impl DndConfig {
    pub fn new(id: impl Into<DragId>) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    pub fn with_sensors(mut self, sensors: Vec<SensorConfig>) -> Self {
        self.sensors = sensors;
        self
    }

    pub fn with_collision(mut self, collision: BuiltinCollision) -> Self {
        self.collision = collision;
        self
    }

    pub fn with_modifiers(mut self, modifiers: Vec<BuiltinModifier>) -> Self {
        self.modifiers = modifiers;
        self
    }

    pub fn with_auto_scroll(mut self, auto_scroll: AutoScrollConfig) -> Self {
        self.auto_scroll = auto_scroll;
        self
    }

    pub fn pointer_sensor(&self) -> Option<PointerSensorConfig> {
        self.sensors.iter().find_map(|s| match s {
            SensorConfig::Pointer(cfg) => Some(*cfg),
            SensorConfig::Keyboard(_) => None,
        })
    }

    pub fn keyboard_sensor(&self) -> Option<KeyboardSensorConfig> {
        self.sensors.iter().find_map(|s| match s {
            SensorConfig::Keyboard(cfg) => Some(*cfg),
            SensorConfig::Pointer(_) => None,
        })
    }
}

/// Live active drag state maintained while a drag gesture is in flight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveDrag {
    pub id: DragId,
    pub data: DragData,
    pub initial_rect: Rect,
    pub origin: Point,
    pub pointer: Point,
    pub transform: Transform,
    pub over_id: Option<DragId>,
    pub via_keyboard: bool,
}

impl ActiveDrag {
    pub fn dragging_rect(&self) -> Rect {
        self.initial_rect.translate(self.transform.delta())
    }
}

/// Serializable read-only snapshot of a [`DndEngine`] for diagnostics and plugin queries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DndSnapshot {
    pub context_id: DragId,
    pub active_id: Option<DragId>,
    pub over_id: Option<DragId>,
    pub delta: Delta,
    pub draggable_count: usize,
    pub droppable_count: usize,
    pub sortable_count: usize,
}

/// Pure, engine-agnostic drag-and-drop coordinator (pointer/keyboard sensors, collision
/// detection, modifier chains, sortable displacement math, auto-scroll velocity, and events).
pub struct DndEngine {
    config: DndConfig,
    draggables: Vec<DraggableNode>,
    droppables: Vec<DroppableNode>,
    sortables: Vec<SortableContainer>,
    context_bounds: Option<Rect>,
    viewport_bounds: Option<Rect>,
    pending: Option<PendingPointerDrag>,
    active: Option<ActiveDrag>,
    custom_collision: Option<Box<dyn CollisionDetector>>,
    custom_modifiers: Vec<Box<dyn DragModifier>>,
    listener: Arc<dyn DndEventListener>,
    has_overlay: bool,
    overlay_seen_in_pass: bool,
}

impl DndEngine {
    pub fn new(config: DndConfig) -> Self {
        Self {
            config,
            draggables: Vec::new(),
            droppables: Vec::new(),
            sortables: Vec::new(),
            context_bounds: None,
            viewport_bounds: None,
            pending: None,
            active: None,
            custom_collision: None,
            custom_modifiers: Vec::new(),
            listener: Arc::new(NullDndEventListener),
            has_overlay: false,
            overlay_seen_in_pass: false,
        }
    }

    pub fn config(&self) -> &DndConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: DndConfig) {
        self.config = config;
    }

    pub fn set_collision_detector<C: CollisionDetector + 'static>(&mut self, detector: C) {
        self.custom_collision = Some(Box::new(detector));
    }

    pub fn clear_custom_collision_detector(&mut self) {
        self.custom_collision = None;
    }

    pub fn add_modifier<M: DragModifier + 'static>(&mut self, modifier: M) {
        self.custom_modifiers.push(Box::new(modifier));
    }

    pub fn set_listener(&mut self, listener: Arc<dyn DndEventListener>) {
        self.listener = listener;
    }

    pub fn set_context_bounds(&mut self, bounds: Rect) {
        self.context_bounds = Some(bounds);
    }

    pub fn context_bounds(&self) -> Option<Rect> {
        self.context_bounds
    }

    pub fn set_viewport_bounds(&mut self, bounds: Rect) {
        self.viewport_bounds = Some(bounds);
    }

    pub fn viewport_bounds(&self) -> Option<Rect> {
        self.viewport_bounds
    }

    pub fn begin_layout_pass(&mut self) {
        self.overlay_seen_in_pass = false;
    }

    pub fn mark_overlay_present(&mut self) {
        self.overlay_seen_in_pass = true;
        self.has_overlay = true;
    }

    pub fn end_layout_pass(&mut self) {
        self.has_overlay = self.overlay_seen_in_pass;
    }

    pub fn set_has_overlay(&mut self, has_overlay: bool) {
        self.has_overlay = has_overlay;
        self.overlay_seen_in_pass = has_overlay;
    }

    pub fn has_overlay(&self) -> bool {
        self.has_overlay
    }

    /// Clears per-frame measured registrations before a fresh layout/draw pass while preserving active drag state.
    pub fn begin_measure_frame(&mut self) {
        self.draggables.clear();
        self.droppables.clear();
        self.sortables.clear();
    }

    /// Registers or updates a draggable node for the current layout frame.
    pub fn register_draggable(&mut self, node: DraggableNode) {
        if let Some(existing) = self.draggables.iter_mut().find(|d| d.id == node.id) {
            *existing = node;
        } else {
            self.draggables.push(node);
        }
    }

    /// Appends a [`DragHandle`] activator rect onto an already-registered draggable node.
    pub fn register_handle_rect(&mut self, draggable_id: &str, rect: Rect) {
        if let Some(node) = self.draggables.iter_mut().find(|d| d.id == draggable_id) {
            node.handle_rects.push(rect);
        }
    }

    /// Registers or updates a droppable node for the current layout frame.
    pub fn register_droppable(&mut self, node: DroppableNode) {
        if let Some(existing) = self.droppables.iter_mut().find(|d| d.id == node.id) {
            *existing = node;
        } else {
            self.droppables.push(node);
        }
    }

    /// Registers or updates a sortable container for the current layout frame.
    pub fn register_sortable(&mut self, container: SortableContainer) {
        if let Some(existing) = self.sortables.iter_mut().find(|c| c.id == container.id) {
            *existing = container;
        } else {
            self.sortables.push(container);
        }
    }

    pub fn draggables(&self) -> &[DraggableNode] {
        &self.draggables
    }

    pub fn droppables(&self) -> &[DroppableNode] {
        &self.droppables
    }

    pub fn sortables(&self) -> &[SortableContainer] {
        &self.sortables
    }

    pub fn active(&self) -> Option<&ActiveDrag> {
        self.active.as_ref()
    }

    pub fn active_id(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.id.as_str())
    }

    pub fn over_id(&self) -> Option<&str> {
        self.active.as_ref().and_then(|a| a.over_id.as_deref())
    }

    pub fn is_dragging(&self, id: &str) -> bool {
        self.active.as_ref().is_some_and(|a| a.id == id)
    }

    pub fn is_over(&self, id: &str) -> bool {
        self.over_id() == Some(id)
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn has_pending_delay(&self) -> bool {
        matches!(
            self.pending.as_ref().map(|p| p.constraint),
            Some(ActivationConstraint::Delay { .. })
        )
    }

    /// Returns `true` if `point` hovers an enabled draggable activator.
    pub fn is_over_activator(&self, point: Point) -> bool {
        self.hit_test_draggable(point).is_some()
    }

    /// Returns a read-only diagnostic snapshot of the current context state.
    pub fn snapshot(&self) -> DndSnapshot {
        DndSnapshot {
            context_id: self.config.id.clone(),
            active_id: self.active.as_ref().map(|a| a.id.clone()),
            over_id: self.active.as_ref().and_then(|a| a.over_id.clone()),
            delta: self
                .active
                .as_ref()
                .map(|a| a.transform.delta())
                .unwrap_or(Delta::ZERO),
            draggable_count: self.draggables.len(),
            droppable_count: self.droppables.len(),
            sortable_count: self.sortables.len(),
        }
    }

    /// Computes the live visual transform for a given draggable or sortable item id.
    pub fn item_transform(&self, id: &str) -> Transform {
        let Some(active) = &self.active else {
            return Transform::IDENTITY;
        };
        if active.id == id {
            return if self.has_overlay {
                Transform::IDENTITY
            } else {
                active.transform
            };
        }
        self.sortable_displacement(id)
    }

    /// Computes the overlay translation offset `(x, y)` relative to the viewport when a drag is active.
    pub fn overlay_position(&self) -> Option<Point> {
        self.active.as_ref().map(|a| {
            let rect = a.dragging_rect();
            Point::new(rect.x, rect.y)
        })
    }

    /// Computes the live sortable displacement transform for sibling `item_id`.
    pub fn sortable_displacement(&self, item_id: &str) -> Transform {
        let Some(active) = &self.active else {
            return Transform::IDENTITY;
        };
        let Some(over_id) = active.over_id.as_deref() else {
            return Transform::IDENTITY;
        };

        for container in &self.sortables {
            let (Some(active_idx), Some(over_idx), Some(item_idx)) = (
                container.index_of(&active.id),
                container.index_of(over_id),
                container.index_of(item_id),
            ) else {
                continue;
            };
            let rects: Vec<Option<Rect>> = container
                .items
                .iter()
                .map(|id| self.lookup_item_rect(id))
                .collect();
            let ctx = SortingContext {
                rects: &rects,
                active_index: active_idx,
                over_index: over_idx,
                index: item_idx,
            };
            return container.strategy.displacement(&ctx);
        }
        Transform::IDENTITY
    }

    /// Computes auto-scroll velocity in px/sec when an active drag pointer enters the edge threshold.
    pub fn auto_scroll_velocity(&self) -> AutoScrollVelocity {
        let cfg = self.config.auto_scroll;
        if !cfg.enabled || cfg.threshold_px <= 0.0 || cfg.max_speed_px_per_sec <= 0.0 {
            return AutoScrollVelocity::ZERO;
        }
        let (Some(active), Some(bounds)) = (&self.active, self.context_bounds) else {
            return AutoScrollVelocity::ZERO;
        };
        let p = active.pointer;
        let t = cfg.threshold_px;
        let max_v = cfg.max_speed_px_per_sec;

        let vx = if p.x - bounds.left() < t && p.x >= bounds.left() {
            let ratio = ((t - (p.x - bounds.left())) / t).clamp(0.0, 1.0);
            -ratio * max_v
        } else if bounds.right() - p.x < t && p.x <= bounds.right() {
            let ratio = ((t - (bounds.right() - p.x)) / t).clamp(0.0, 1.0);
            ratio * max_v
        } else {
            0.0
        };

        let vy = if p.y - bounds.top() < t && p.y >= bounds.top() {
            let ratio = ((t - (p.y - bounds.top())) / t).clamp(0.0, 1.0);
            -ratio * max_v
        } else if bounds.bottom() - p.y < t && p.y <= bounds.bottom() {
            let ratio = ((t - (bounds.bottom() - p.y)) / t).clamp(0.0, 1.0);
            ratio * max_v
        } else {
            0.0
        };

        AutoScrollVelocity { x: vx, y: vy }
    }

    /// Handles pointer press at `point` and timestamp `now_ms`.
    pub fn on_pointer_down(&mut self, point: Point, now_ms: u64) -> Vec<DndEvent> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Vec::new();
        }
        let Some(sensor) = self.config.pointer_sensor() else {
            return Vec::new();
        };
        if self.active.is_some() {
            return Vec::new();
        }
        let Some(hit_id) = self.hit_test_draggable(point).map(|d| d.id.clone()) else {
            return Vec::new();
        };

        match sensor.constraint {
            ActivationConstraint::Distance { distance } if distance <= 0.0 => {
                self.activate_drag(&hit_id, point, false)
            }
            constraint => {
                self.pending = Some(PendingPointerDrag {
                    active_id: hit_id,
                    origin: point,
                    current: point,
                    pressed_at_ms: now_ms,
                    constraint,
                });
                Vec::new()
            }
        }
    }

    /// Handles pointer movement at `point` and timestamp `now_ms`.
    pub fn on_pointer_move(&mut self, point: Point, now_ms: u64) -> Vec<DndEvent> {
        if !point.x.is_finite() || !point.y.is_finite() {
            if self.active.is_some() || self.pending.is_some() {
                return self.cancel(DragCancelReason::PointerLost);
            }
            return Vec::new();
        }
        let mut events = Vec::new();

        if let Some(mut pending) = self.pending.take() {
            let outcome = match pending.evaluate_move(point) {
                PendingOutcome::StillPending => pending.evaluate_tick(now_ms),
                other => other,
            };
            match outcome {
                PendingOutcome::StillPending => {
                    self.pending = Some(pending);
                    return events;
                }
                PendingOutcome::Abort => {
                    return events;
                }
                PendingOutcome::Activate => {
                    events.extend(self.activate_drag(&pending.active_id, pending.origin, false));
                }
            }
        }

        if self.active.is_some() {
            events.extend(self.update_active_pointer(point));
        }
        events
    }

    /// Advances delay-based pointer sensor timers without pointer movement.
    pub fn on_tick(&mut self, now_ms: u64) -> Vec<DndEvent> {
        let Some(pending) = self.pending.take() else {
            return Vec::new();
        };
        match pending.evaluate_tick(now_ms) {
            PendingOutcome::Activate => {
                let mut events = self.activate_drag(&pending.active_id, pending.origin, false);
                if pending.current != pending.origin {
                    events.extend(self.update_active_pointer(pending.current));
                }
                events
            }
            PendingOutcome::StillPending => {
                self.pending = Some(pending);
                Vec::new()
            }
            PendingOutcome::Abort => Vec::new(),
        }
    }

    /// Handles pointer release, completing any active drag or clearing a pending press.
    pub fn on_pointer_up(&mut self, point: Point) -> Vec<DndEvent> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return self.cancel(DragCancelReason::PointerLost);
        }
        self.pending = None;
        if self.active.is_none() {
            return Vec::new();
        }
        let mut events = self.update_active_pointer(point);
        events.extend(self.finish_active_drag());
        events
    }

    /// Cancels any active drag (or clears pending press) with `reason`.
    pub fn cancel(&mut self, reason: DragCancelReason) -> Vec<DndEvent> {
        let (events, listener) = self.cancel_detached(reason);
        for ev in &events {
            listener.on_dnd_event(ev);
        }
        events
    }

    /// Cancels any active drag (or clears pending press) and returns the emitted events paired
    /// with a cloned listener so callers holding a mutex can notify outside the lock scope.
    pub(crate) fn cancel_detached(
        &mut self,
        reason: DragCancelReason,
    ) -> (Vec<DndEvent>, Arc<dyn DndEventListener>) {
        self.pending = None;
        let listener = Arc::clone(&self.listener);
        let Some(active) = self.active.take() else {
            return (Vec::new(), listener);
        };
        let ev = DndEvent::Cancel(DragCancelEvent {
            active_id: active.id,
            active_data: active.data,
            reason,
        });
        (vec![ev], listener)
    }

    /// Handles keyboard input when [`KeyboardSensorConfig`] is enabled.
    pub fn on_key_down(&mut self, key: KeyboardKey, focused_id: Option<&str>) -> Vec<DndEvent> {
        let Some(kb) = self.config.keyboard_sensor() else {
            if key == KeyboardKey::Escape && (self.active.is_some() || self.pending.is_some()) {
                return self.cancel(DragCancelReason::KeyboardEscape);
            }
            return Vec::new();
        };

        if self.active.is_none() {
            if key == KeyboardKey::Escape {
                self.pending = None;
                return Vec::new();
            }
            if matches!(key, KeyboardKey::Space | KeyboardKey::Enter)
                && let Some(id) = focused_id
                && let Some(node) = self.draggables.iter().find(|d| d.id == id && !d.disabled)
            {
                self.pending = None;
                let origin = node.rect.center();
                return self.activate_drag(id, origin, true);
            }
            return Vec::new();
        }

        match key {
            KeyboardKey::Escape => self.cancel(DragCancelReason::KeyboardEscape),
            KeyboardKey::Space | KeyboardKey::Enter => self.finish_active_drag(),
            KeyboardKey::ArrowUp
            | KeyboardKey::ArrowDown
            | KeyboardKey::ArrowLeft
            | KeyboardKey::ArrowRight => {
                let next_pointer = self.next_keyboard_pointer(key, kb.step_px);
                self.update_active_pointer(next_pointer)
            }
        }
    }

    fn hit_test_draggable(&self, point: Point) -> Option<&DraggableNode> {
        // Iterate in reverse registration order so topmost/innermost visual nodes win.
        self.draggables
            .iter()
            .rev()
            .find(|node| node.hit_test_activator(point))
    }

    fn lookup_item_rect(&self, id: &str) -> Option<Rect> {
        self.draggables
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.rect)
            .or_else(|| self.droppables.iter().find(|d| d.id == id).map(|d| d.rect))
    }

    fn lookup_sortable_index(&self, id: &str) -> Option<usize> {
        self.sortables.iter().find_map(|c| c.index_of(id))
    }

    fn enriched_drag_data(&self, id: &str, base: &DragData) -> DragData {
        let mut data = base.clone();
        for container in &self.sortables {
            if let Some(idx) = container.index_of(id) {
                if data.container.is_none() {
                    data.container = Some(container.id.clone());
                }
                if data.index.is_none() {
                    data.index = Some(idx);
                }
                break;
            }
        }
        data
    }

    fn activate_drag(&mut self, id: &str, origin: Point, via_keyboard: bool) -> Vec<DndEvent> {
        let Some(node) = self.draggables.iter().find(|d| d.id == id && !d.disabled) else {
            return Vec::new();
        };
        let data = self.enriched_drag_data(id, &node.data);
        let initial_rect = node.rect;
        let mod_ctx = ModifierContext {
            active_rect: initial_rect,
            container_rect: self.context_bounds,
            viewport_rect: self.viewport_bounds,
            pointer: origin,
            origin,
        };
        let initial_transform = apply_modifiers(
            Transform::IDENTITY,
            &mod_ctx,
            &self.config.modifiers,
            &self.custom_modifiers,
        );
        let initial_over = self.resolve_collision(
            id,
            initial_rect.translate(initial_transform.delta()),
            &data,
            origin,
        );

        let active_index = data.index.or_else(|| self.lookup_sortable_index(id));
        let start_ev = DndEvent::Start(DragStartEvent {
            active_id: id.to_string(),
            active_data: data.clone(),
            active_index,
            origin,
        });

        self.active = Some(ActiveDrag {
            id: id.to_string(),
            data: data.clone(),
            initial_rect,
            origin,
            pointer: origin,
            transform: initial_transform,
            over_id: initial_over.clone(),
            via_keyboard,
        });

        self.notify(&start_ev);
        let mut out = vec![start_ev];

        if let Some(over) = initial_over {
            let over_data = self.droppable_data(&over);
            let over_index = self.lookup_sortable_index(&over);
            let over_ev = DndEvent::Over(DragOverEvent {
                active_id: id.to_string(),
                over_id: Some(over),
                active_data: data,
                over_data,
                active_index,
                over_index,
                delta: initial_transform.delta(),
            });
            self.notify(&over_ev);
            out.push(over_ev);
        }
        out
    }

    fn update_active_pointer(&mut self, pointer: Point) -> Vec<DndEvent> {
        let Some(current) = self.active.clone() else {
            return Vec::new();
        };

        let raw_delta = pointer.delta_from(current.origin);
        let mod_ctx = ModifierContext {
            active_rect: current.initial_rect,
            container_rect: self.context_bounds,
            viewport_rect: self.viewport_bounds,
            pointer,
            origin: current.origin,
        };
        let transform = apply_modifiers(
            Transform::from_delta(raw_delta),
            &mod_ctx,
            &self.config.modifiers,
            &self.custom_modifiers,
        );
        let dragging_rect = current.initial_rect.translate(transform.delta());
        let next_over = self.resolve_collision(&current.id, dragging_rect, &current.data, pointer);
        let over_changed = next_over != current.over_id;

        if let Some(active) = self.active.as_mut() {
            active.pointer = pointer;
            active.transform = transform;
            active.over_id = next_over.clone();
        }

        let mut events = Vec::new();
        let move_ev = DndEvent::Move(DragMoveEvent {
            active_id: current.id.clone(),
            over_id: next_over.clone(),
            delta: transform.delta(),
            pointer,
            dragging_rect,
        });
        self.notify(&move_ev);
        events.push(move_ev);

        if over_changed {
            let active_index = current
                .data
                .index
                .or_else(|| self.lookup_sortable_index(&current.id));
            let over_data = next_over.as_deref().and_then(|id| self.droppable_data(id));
            let over_index = next_over
                .as_deref()
                .and_then(|id| self.lookup_sortable_index(id));
            let over_ev = DndEvent::Over(DragOverEvent {
                active_id: current.id,
                over_id: next_over,
                active_data: current.data,
                over_data,
                active_index,
                over_index,
                delta: transform.delta(),
            });
            self.notify(&over_ev);
            events.push(over_ev);
        }

        events
    }

    fn finish_active_drag(&mut self) -> Vec<DndEvent> {
        let Some(active) = self.active.take() else {
            return Vec::new();
        };
        let active_index = active
            .data
            .index
            .or_else(|| self.lookup_sortable_index(&active.id));
        let over_data = active
            .over_id
            .as_deref()
            .and_then(|id| self.droppable_data(id));
        let over_index = active
            .over_id
            .as_deref()
            .and_then(|id| self.lookup_sortable_index(id));
        let ev = DndEvent::End(DragEndEvent {
            active_id: active.id,
            over_id: active.over_id,
            active_data: active.data,
            over_data,
            active_index,
            over_index,
            delta: active.transform.delta(),
        });
        self.notify(&ev);
        vec![ev]
    }

    fn resolve_collision(
        &self,
        active_id: &str,
        active_rect: Rect,
        active_data: &DragData,
        pointer: Point,
    ) -> Option<DragId> {
        let ctx = CollisionContext {
            active_id,
            active_rect,
            active_data,
            pointer,
            droppables: &self.droppables,
        };
        let hits = match &self.custom_collision {
            Some(detector) => detector.detect(&ctx),
            None => self.config.collision.detect(&ctx),
        };
        hits.into_iter().next().map(|c| c.id)
    }

    fn droppable_data(&self, id: &str) -> Option<DragData> {
        let drop = self.droppables.iter().find(|d| d.id == id)?;
        Some(self.enriched_drag_data(id, &drop.data))
    }

    fn next_keyboard_pointer(&self, key: KeyboardKey, step_px: f32) -> Point {
        let Some(active) = &self.active else {
            return Point::ZERO;
        };
        let current = active.pointer;

        // First, attempt directional jump to the nearest eligible droppable in the pressed direction.
        let (dir_x, dir_y) = match key {
            KeyboardKey::ArrowUp => (0.0_f32, -1.0_f32),
            KeyboardKey::ArrowDown => (0.0_f32, 1.0_f32),
            KeyboardKey::ArrowLeft => (-1.0_f32, 0.0_f32),
            KeyboardKey::ArrowRight => (1.0_f32, 0.0_f32),
            _ => (0.0, 0.0),
        };

        let mut best: Option<(f32, Point)> = None;
        for drop in &self.droppables {
            if !drop.accepts_draggable(&active.data) {
                continue;
            }
            let center = drop.rect.center();
            let dx = center.x - current.x;
            let dy = center.y - current.y;
            let forward = dx * dir_x + dy * dir_y;
            if forward <= 1.0 {
                continue;
            }
            let lateral = (dx * dir_y - dy * dir_x).abs();
            // Favor candidates well-aligned with the pressed arrow axis.
            let weighted = forward + lateral * 2.0;
            if best.is_none_or(|(best_score, _)| weighted < best_score) {
                best = Some((weighted, center));
            }
        }

        if let Some((_, target_center)) = best {
            return target_center;
        }

        let effective_step = if step_px.is_finite() && step_px > 0.0 {
            step_px
        } else {
            24.0
        };
        current.translate(Delta::new(dir_x * effective_step, dir_y * effective_step))
    }

    fn notify(&self, event: &DndEvent) {
        self.listener.on_dnd_event(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_pointer_coordinates_and_escape_during_pending_clean_up_safely() {
        let mut engine = DndEngine::new(DndConfig::new("board").with_sensors(vec![
            SensorConfig::Pointer(PointerSensorConfig::with_delay(250, 8.0)),
            SensorConfig::Keyboard(KeyboardSensorConfig::with_step(0.0)),
        ]));
        engine.register_draggable(DraggableNode::new("c1", Rect::new(0.0, 0.0, 40.0, 40.0)));

        // Non-finite pointer press is ignored cleanly.
        assert!(
            engine
                .on_pointer_down(Point::new(f32::NAN, 10.0), 0)
                .is_empty()
        );
        assert!(!engine.has_pending());
        assert!(engine.active().is_none());

        // Pending delay press cancelled by Escape does not activate a ghost drag on tick.
        assert!(engine.on_pointer_down(Point::new(10.0, 10.0), 0).is_empty());
        assert!(engine.has_pending());
        assert!(engine.on_key_down(KeyboardKey::Escape, None).is_empty());
        assert!(!engine.has_pending());
        assert!(engine.on_tick(500).is_empty());
        assert!(engine.active().is_none());

        // Keyboard sensor with 0.0 step_px falls back to 24.0px movement; non-finite move cancels.
        let started = engine.on_key_down(KeyboardKey::Space, Some("c1"));
        assert_eq!(started.len(), 1);
        let moved = engine.on_key_down(KeyboardKey::ArrowRight, Some("c1"));
        assert!(matches!(
            moved.as_slice(),
            [DndEvent::Move(m)] if (m.delta.x - 24.0).abs() < 1e-3
        ));

        let cancelled = engine.on_pointer_move(Point::new(f32::INFINITY, 20.0), 600);
        assert!(matches!(
            cancelled.as_slice(),
            [DndEvent::Cancel(c)] if c.active_id == "c1" && c.reason == DragCancelReason::PointerLost
        ));
        assert!(engine.active().is_none());
    }
}
