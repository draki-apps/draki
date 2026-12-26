//! Declarative `draki-web-core` [`WebNode`] primitives backed by [`crate::DndEngine`].
//!
//! Annotates DOM containers with semantic `data-dnd-*` and `aria-*` attributes, mirrors the exact
//! builder API emitted by `@draki/dnd` for Iced and GPUI, and bridges [`WebPointerEvent`] /
//! [`WebKeyEvent`] inputs into the pure-Rust [`DndEngine`] without using native-only timers.

use std::cell::RefCell;
use std::rc::Rc;

use draki_web_core::{WebKeyEvent, WebNode, WebPointerEvent, WebStyle, container};

use crate::collision::BuiltinCollision;
use crate::geometry::{Delta, Point, Rect};
use crate::modifier::BuiltinModifier;
use crate::sensor::{KeyboardKey, SensorConfig};
use crate::sortable::BuiltinSortingStrategy;
use crate::state::{DndConfig, DndEngine};
use crate::types::{
    AutoScrollConfig, DndEvent, DragCancelEvent, DragCancelReason, DragData, DragEndEvent,
    DragMoveEvent, DragOverEvent, DragStartEvent,
};

/// Conversion trait accepting either a single [`SensorConfig`] or a `Vec<SensorConfig>`.
pub trait IntoSensors {
    fn into_sensors(self) -> Vec<SensorConfig>;
}

impl IntoSensors for Vec<SensorConfig> {
    fn into_sensors(self) -> Vec<SensorConfig> {
        self
    }
}

impl IntoSensors for SensorConfig {
    fn into_sensors(self) -> Vec<SensorConfig> {
        vec![self]
    }
}

/// Converts a [`WebPointerEvent`] into a logical [`Point`].
pub const fn point_from_web_pointer(event: WebPointerEvent) -> Point {
    Point::new(event.x, event.y)
}

/// Maps a DOM [`WebKeyEvent`] (`KeyboardEvent.key`) onto a [`KeyboardKey`] recognized by
/// [`DndEngine`]'s keyboard sensor.
pub fn map_web_key(event: &WebKeyEvent) -> Option<KeyboardKey> {
    match event.key.as_str() {
        " " | "Space" | "Spacebar" => Some(KeyboardKey::Space),
        "Enter" => Some(KeyboardKey::Enter),
        "Escape" | "Esc" => Some(KeyboardKey::Escape),
        "ArrowUp" | "Up" => Some(KeyboardKey::ArrowUp),
        "ArrowDown" | "Down" => Some(KeyboardKey::ArrowDown),
        "ArrowLeft" | "Left" => Some(KeyboardKey::ArrowLeft),
        "ArrowRight" | "Right" => Some(KeyboardKey::ArrowRight),
        _ => None,
    }
}

/// Stateful browser/headless session wrapper bridging [`WebPointerEvent`] and [`WebKeyEvent`]
/// inputs into a deterministic [`DndEngine`].
pub struct WebDndSession {
    engine: DndEngine,
    focused_draggable: Option<String>,
    logical_clock_ms: u64,
}

impl WebDndSession {
    pub fn new(config: DndConfig) -> Self {
        Self {
            engine: DndEngine::new(config),
            focused_draggable: None,
            logical_clock_ms: 0,
        }
    }

    pub fn engine(&self) -> &DndEngine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut DndEngine {
        &mut self.engine
    }

    pub fn focused_draggable(&self) -> Option<&str> {
        self.focused_draggable.as_deref()
    }

    pub fn set_focused_draggable(&mut self, id: Option<String>) {
        self.focused_draggable = id;
    }

    /// Processes a primary-button [`WebPointerEvent`] press at timestamp `now_ms`.
    pub fn handle_pointer_down(&mut self, event: WebPointerEvent, now_ms: u64) -> Vec<DndEvent> {
        if event.button != 0 {
            return Vec::new();
        }
        self.logical_clock_ms = self.logical_clock_ms.max(now_ms);
        let pt = point_from_web_pointer(event);
        if let Some(hit) = self
            .engine
            .draggables()
            .iter()
            .rev()
            .find(|d| d.hit_test_activator(pt))
            .map(|d| d.id.clone())
        {
            self.focused_draggable = Some(hit);
        }
        self.engine.on_pointer_down(pt, now_ms)
    }

    /// Processes a [`WebPointerEvent`] move at timestamp `now_ms`.
    pub fn handle_pointer_move(&mut self, event: WebPointerEvent, now_ms: u64) -> Vec<DndEvent> {
        self.logical_clock_ms = self.logical_clock_ms.max(now_ms);
        self.engine
            .on_pointer_move(point_from_web_pointer(event), now_ms)
    }

    /// Processes a primary-button [`WebPointerEvent`] release.
    pub fn handle_pointer_up(&mut self, event: WebPointerEvent) -> Vec<DndEvent> {
        if event.button != 0 {
            return Vec::new();
        }
        self.engine.on_pointer_up(point_from_web_pointer(event))
    }

    /// Processes a [`WebKeyEvent`] through [`DndEngine`]'s keyboard sensor.
    pub fn handle_key_down(&mut self, event: &WebKeyEvent) -> Vec<DndEvent> {
        let Some(key) = map_web_key(event) else {
            return Vec::new();
        };
        let focused = self.focused_draggable.clone();
        self.engine.on_key_down(key, focused.as_deref())
    }

    fn next_tick_ms(&mut self) -> u64 {
        self.logical_clock_ms = self.logical_clock_ms.saturating_add(16);
        self.logical_clock_ms
    }
}

fn collision_attr_name(collision: BuiltinCollision) -> &'static str {
    match collision {
        BuiltinCollision::RectIntersection => "rect_intersection",
        BuiltinCollision::ClosestCenter => "closest_center",
        BuiltinCollision::ClosestCorners => "closest_corners",
        BuiltinCollision::PointerWithin => "pointer_within",
        BuiltinCollision::PointerThenClosestCorners => "pointer_then_closest_corners",
    }
}

fn sorting_strategy_attr_name(strategy: BuiltinSortingStrategy) -> &'static str {
    match strategy {
        BuiltinSortingStrategy::VerticalList => "vertical_list",
        BuiltinSortingStrategy::HorizontalList => "horizontal_list",
        BuiltinSortingStrategy::RectSorting => "rect_sorting",
        BuiltinSortingStrategy::GridSorting => "grid_sorting",
    }
}

fn apply_drag_data_attrs<M>(mut node: WebNode<M>, data: &DragData) -> WebNode<M> {
    if let Some(group) = &data.group {
        node = node.data("dnd-group", group.clone());
    }
    if let Some(container_id) = &data.container {
        node = node.data("dnd-container", container_id.clone());
    }
    if let Some(index) = data.index {
        node = node.data("dnd-index", index.to_string());
    }
    for (key, value) in &data.attrs {
        node = node.data(format!("dnd-attr-{key}"), value.clone());
    }
    node
}

type DragStartCb<M> = Rc<dyn Fn(DragStartEvent) -> M>;
type DragMoveCb<M> = Rc<dyn Fn(DragMoveEvent) -> M>;
type DragOverCb<M> = Rc<dyn Fn(DragOverEvent) -> M>;
type DragEndCb<M> = Rc<dyn Fn(DragEndEvent) -> M>;
type DragCancelCb<M> = Rc<dyn Fn(DragCancelEvent) -> M>;

/// Declarative Web drag-and-drop arena coordinating sensors, collision detection, modifiers,
/// and pointer/keyboard event dispatch onto a [`WebNode`].
pub struct DndContext<M> {
    config: DndConfig,
    child: WebNode<M>,
    session: Option<Rc<RefCell<WebDndSession>>>,
    on_drag_start: Option<DragStartCb<M>>,
    on_drag_move: Option<DragMoveCb<M>>,
    on_drag_over: Option<DragOverCb<M>>,
    on_drag_end: Option<DragEndCb<M>>,
    on_drag_cancel: Option<DragCancelCb<M>>,
}

impl<M: 'static> DndContext<M> {
    pub fn new(id: impl Into<String>, child: WebNode<M>) -> Self {
        Self {
            config: DndConfig::new(id),
            child,
            session: None,
            on_drag_start: None,
            on_drag_move: None,
            on_drag_over: None,
            on_drag_end: None,
            on_drag_cancel: None,
        }
    }

    pub fn sensors(mut self, sensors: impl IntoSensors) -> Self {
        self.config.sensors = sensors.into_sensors();
        self
    }

    pub fn collision(mut self, collision: BuiltinCollision) -> Self {
        self.config.collision = collision;
        self
    }

    pub fn modifiers(mut self, modifiers: Vec<BuiltinModifier>) -> Self {
        self.config.modifiers = modifiers;
        self
    }

    pub fn auto_scroll(mut self, auto_scroll: AutoScrollConfig) -> Self {
        self.config.auto_scroll = auto_scroll;
        self
    }

    pub fn with_session(mut self, session: Rc<RefCell<WebDndSession>>) -> Self {
        self.session = Some(session);
        self
    }

    pub fn on_drag_start<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragStartEvent) -> M + 'static,
    {
        self.on_drag_start = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_move<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragMoveEvent) -> M + 'static,
    {
        self.on_drag_move = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_over<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragOverEvent) -> M + 'static,
    {
        self.on_drag_over = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_end<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragEndEvent) -> M + 'static,
    {
        self.on_drag_end = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_cancel<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragCancelEvent) -> M + 'static,
    {
        self.on_drag_cancel = Some(Rc::new(cb));
        self
    }

    pub fn config(&self) -> &DndConfig {
        &self.config
    }

    pub fn into_web_node(self) -> WebNode<M> {
        let context_id = self.config.id.clone();
        let collision_name = collision_attr_name(self.config.collision);
        let auto_scroll_enabled = self.config.auto_scroll.enabled;

        let session = self
            .session
            .unwrap_or_else(|| Rc::new(RefCell::new(WebDndSession::new(self.config.clone()))));
        session.borrow_mut().engine_mut().set_config(self.config);

        let mut node = container(self.child)
            .data("dnd-context", context_id.clone())
            .data("dnd-collision", collision_name)
            .role("region")
            .aria("roledescription", "drag and drop context");

        if auto_scroll_enabled {
            node = node.data("dnd-auto-scroll", "true");
        }

        if let Some(cb) = self.on_drag_start.clone() {
            let session_ref = Rc::clone(&session);
            let ctx_id = context_id.clone();
            node = node.on_pointer_down(move |ev: WebPointerEvent| {
                let start_ev = {
                    let mut st = session_ref.borrow_mut();
                    let now_ms = st.next_tick_ms();
                    let emitted = st.handle_pointer_down(ev, now_ms);
                    emitted
                        .into_iter()
                        .find_map(|item| match item {
                            DndEvent::Start(s) => Some(s),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            let active_id = st
                                .focused_draggable()
                                .map(ToString::to_string)
                                .unwrap_or_else(|| ctx_id.clone());
                            DragStartEvent {
                                active_id,
                                active_data: DragData::default(),
                                active_index: None,
                                origin: point_from_web_pointer(ev),
                            }
                        })
                };
                cb(start_ev)
            });
        }

        if self.on_drag_move.is_some() || self.on_drag_over.is_some() {
            let session_ref = Rc::clone(&session);
            let on_move = self.on_drag_move.clone();
            let on_over = self.on_drag_over.clone();
            let ctx_id = context_id.clone();
            node = node.on_pointer_move(move |ev: WebPointerEvent| {
                let (move_ev, over_ev, snapshot_id, snapshot_over, snapshot_delta) = {
                    let mut st = session_ref.borrow_mut();
                    let now_ms = st.next_tick_ms();
                    let emitted = st.handle_pointer_move(ev, now_ms);
                    let mut found_move = None;
                    let mut found_over = None;
                    for item in emitted {
                        match item {
                            DndEvent::Move(m) => found_move = Some(m),
                            DndEvent::Over(o) => found_over = Some(o),
                            _ => {}
                        }
                    }
                    let snap = st.engine().snapshot();
                    (
                        found_move,
                        found_over,
                        snap.active_id.unwrap_or_else(|| ctx_id.clone()),
                        snap.over_id,
                        snap.delta,
                    )
                };

                if let (Some(cb), Some(event)) = (&on_over, over_ev) {
                    return cb(event);
                }

                if let Some(cb) = &on_move {
                    let event = move_ev.unwrap_or_else(|| {
                        let pt = point_from_web_pointer(ev);
                        DragMoveEvent {
                            active_id: snapshot_id,
                            over_id: snapshot_over,
                            delta: snapshot_delta,
                            pointer: pt,
                            dragging_rect: Rect::new(pt.x, pt.y, 0.0, 0.0),
                        }
                    });
                    return cb(event);
                }

                let cb = on_over
                    .as_ref()
                    .expect("on_drag_over must be present when on_drag_move is absent");
                cb(DragOverEvent {
                    active_id: snapshot_id,
                    over_id: snapshot_over,
                    active_data: DragData::default(),
                    over_data: None,
                    active_index: None,
                    over_index: None,
                    delta: snapshot_delta,
                })
            });
        }

        if let Some(cb) = self.on_drag_end.clone() {
            let session_ref = Rc::clone(&session);
            let ctx_id = context_id.clone();
            node = node.on_pointer_up(move |ev: WebPointerEvent| {
                let end_ev = {
                    let mut st = session_ref.borrow_mut();
                    let prev_snap = st.engine().snapshot();
                    let emitted = st.handle_pointer_up(ev);
                    emitted
                        .into_iter()
                        .find_map(|item| match item {
                            DndEvent::End(e) => Some(e),
                            _ => None,
                        })
                        .unwrap_or(DragEndEvent {
                            active_id: prev_snap.active_id.unwrap_or_else(|| ctx_id.clone()),
                            over_id: prev_snap.over_id,
                            active_data: DragData::default(),
                            over_data: None,
                            active_index: None,
                            over_index: None,
                            delta: prev_snap.delta,
                        })
                };
                cb(end_ev)
            });
        }

        if let Some(cb) = self.on_drag_cancel.clone() {
            let session_ref = Rc::clone(&session);
            let ctx_id = context_id;
            node = node.on_key_down(move |ev: WebKeyEvent| {
                let cancel_ev = {
                    let mut st = session_ref.borrow_mut();
                    let emitted = st.handle_key_down(&ev);
                    emitted
                        .into_iter()
                        .find_map(|item| match item {
                            DndEvent::Cancel(c) => Some(c),
                            _ => None,
                        })
                        .unwrap_or_else(|| DragCancelEvent {
                            active_id: st
                                .engine()
                                .active_id()
                                .or_else(|| st.focused_draggable())
                                .map(ToString::to_string)
                                .unwrap_or_else(|| ctx_id.clone()),
                            active_data: DragData::default(),
                            reason: DragCancelReason::KeyboardEscape,
                        })
                };
                cb(cancel_ev)
            });
        }

        node
    }
}

impl<M: 'static> From<DndContext<M>> for WebNode<M> {
    fn from(widget: DndContext<M>) -> Self {
        widget.into_web_node()
    }
}

/// Marks a [`WebNode`] subtree as draggable inside an enclosing [`DndContext`].
pub struct Draggable<M> {
    id: String,
    disabled: bool,
    handle_only: bool,
    dragging_opacity: f32,
    data: DragData,
    child: WebNode<M>,
}

impl<M> Draggable<M> {
    pub fn new(id: impl Into<String>, child: WebNode<M>) -> Self {
        Self {
            id: id.into(),
            disabled: false,
            handle_only: false,
            dragging_opacity: 0.35,
            data: DragData::default(),
            child,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn handle_only(mut self, handle_only: bool) -> Self {
        self.handle_only = handle_only;
        self
    }

    pub fn dragging_opacity(mut self, opacity: f32) -> Self {
        self.dragging_opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn data(mut self, data: DragData) -> Self {
        self.data = data;
        self
    }

    pub fn into_web_node(self) -> WebNode<M> {
        let can_drag_self = !self.disabled && !self.handle_only;
        let mut node = container(self.child)
            .data("dnd-draggable", self.id)
            .data("dnd-dragging-opacity", format!("{:.3}", self.dragging_opacity))
            .attr("draggable", if can_drag_self { "true" } else { "false" })
            .aria("roledescription", "draggable")
            .aria("disabled", if self.disabled { "true" } else { "false" });

        if self.handle_only {
            node = node.data("dnd-handle-only", "true");
        }
        if !self.disabled {
            node = node.attr("tabindex", "0");
        }
        if can_drag_self {
            node = node.style(
                WebStyle::new()
                    .cursor("grab")
                    .custom_prop("user-select", "none"),
            );
        }
        apply_drag_data_attrs(node, &self.data)
    }
}

impl<M> From<Draggable<M>> for WebNode<M> {
    fn from(widget: Draggable<M>) -> Self {
        widget.into_web_node()
    }
}

/// Designates an explicit activator handle inside a [`Draggable`] or [`SortableItem`].
pub struct DragHandle<M> {
    disabled: bool,
    child: WebNode<M>,
}

impl<M> DragHandle<M> {
    pub fn new(child: WebNode<M>) -> Self {
        Self {
            disabled: false,
            child,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn into_web_node(self) -> WebNode<M> {
        let mut node = container(self.child)
            .data("dnd-handle", "true")
            .attr("draggable", if self.disabled { "false" } else { "true" })
            .aria("roledescription", "drag handle")
            .aria("disabled", if self.disabled { "true" } else { "false" });

        if !self.disabled {
            node = node.attr("tabindex", "0").style(
                WebStyle::new()
                    .cursor("grab")
                    .custom_prop("user-select", "none"),
            );
        }
        node
    }
}

impl<M> From<DragHandle<M>> for WebNode<M> {
    fn from(widget: DragHandle<M>) -> Self {
        widget.into_web_node()
    }
}

/// Marks a [`WebNode`] subtree as a drop target inside an enclosing [`DndContext`].
pub struct Droppable<M> {
    id: String,
    disabled: bool,
    accepts: Vec<String>,
    data: DragData,
    on_drop: Option<DragEndCb<M>>,
    child: WebNode<M>,
}

impl<M: 'static> Droppable<M> {
    pub fn new(id: impl Into<String>, child: WebNode<M>) -> Self {
        Self {
            id: id.into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
            child,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn accepts(mut self, groups: Vec<String>) -> Self {
        self.accepts = groups;
        self
    }

    pub fn data(mut self, data: DragData) -> Self {
        self.data = data;
        self
    }

    pub fn on_drop<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragEndEvent) -> M + 'static,
    {
        self.on_drop = Some(Rc::new(cb));
        self
    }

    pub fn into_web_node(self) -> WebNode<M> {
        let id = self.id;
        let data = self.data;
        let mut node = container(self.child)
            .data("dnd-droppable", id.clone())
            .aria("roledescription", "drop target")
            .aria("disabled", if self.disabled { "true" } else { "false" });

        if !self.accepts.is_empty() {
            node = node.data("dnd-accepts", self.accepts.join(","));
        }

        node = apply_drag_data_attrs(node, &data);

        if !self.disabled
            && let Some(cb) = self.on_drop
        {
            let target_id = id;
            let target_data = data;
            node = node.on_pointer_up(move |ev: WebPointerEvent| {
                cb(DragEndEvent {
                    active_id: String::new(),
                    over_id: Some(target_id.clone()),
                    active_data: DragData::default(),
                    over_data: Some(target_data.clone()),
                    active_index: None,
                    over_index: target_data.index,
                    delta: Delta::new(ev.x, ev.y),
                })
            });
        }

        node
    }
}

impl<M: 'static> From<Droppable<M>> for WebNode<M> {
    fn from(widget: Droppable<M>) -> Self {
        widget.into_web_node()
    }
}

/// Declares an ordered sortable container & sorting strategy for descendant [`SortableItem`]s.
pub struct SortableContext<M> {
    id: String,
    items: Vec<String>,
    strategy: BuiltinSortingStrategy,
    child: WebNode<M>,
}

impl<M> SortableContext<M> {
    pub fn new(id: impl Into<String>, items: Vec<String>, child: WebNode<M>) -> Self {
        Self {
            id: id.into(),
            items,
            strategy: BuiltinSortingStrategy::VerticalList,
            child,
        }
    }

    pub fn strategy(mut self, strategy: BuiltinSortingStrategy) -> Self {
        self.strategy = strategy;
        self
    }

    pub fn into_web_node(self) -> WebNode<M> {
        let encoded_items =
            serde_json::to_string(&self.items).unwrap_or_else(|_| "[]".to_string());
        container(self.child)
            .data("dnd-sortable-context", self.id)
            .data("dnd-sortable-items", encoded_items)
            .data("dnd-sorting-strategy", sorting_strategy_attr_name(self.strategy))
            .aria("roledescription", "sortable list")
    }
}

impl<M> From<SortableContext<M>> for WebNode<M> {
    fn from(widget: SortableContext<M>) -> Self {
        widget.into_web_node()
    }
}

/// Composes draggable + droppable semantics for an item participating in a [`SortableContext`].
pub struct SortableItem<M> {
    id: String,
    disabled: bool,
    handle_only: bool,
    dragging_opacity: f32,
    data: DragData,
    child: WebNode<M>,
}

impl<M> SortableItem<M> {
    pub fn new(id: impl Into<String>, child: WebNode<M>) -> Self {
        Self {
            id: id.into(),
            disabled: false,
            handle_only: false,
            dragging_opacity: 0.35,
            data: DragData::default(),
            child,
        }
    }

    pub fn with_options(
        id: impl Into<String>,
        disabled: bool,
        handle_only: bool,
        dragging_opacity: f32,
        data: DragData,
        child: WebNode<M>,
    ) -> Self {
        Self {
            id: id.into(),
            disabled,
            handle_only,
            dragging_opacity: dragging_opacity.clamp(0.0, 1.0),
            data,
            child,
        }
    }

    pub fn into_web_node(self) -> WebNode<M> {
        let can_drag_self = !self.disabled && !self.handle_only;
        let mut node = container(self.child)
            .data("dnd-sortable-item", self.id.clone())
            .data("dnd-draggable", self.id.clone())
            .data("dnd-droppable", self.id)
            .data("dnd-dragging-opacity", format!("{:.3}", self.dragging_opacity))
            .attr("draggable", if can_drag_self { "true" } else { "false" })
            .aria("roledescription", "sortable")
            .aria("disabled", if self.disabled { "true" } else { "false" });

        if self.handle_only {
            node = node.data("dnd-handle-only", "true");
        }
        if !self.disabled {
            node = node.attr("tabindex", "0");
        }
        if can_drag_self {
            node = node.style(
                WebStyle::new()
                    .cursor("grab")
                    .custom_prop("user-select", "none"),
            );
        }
        apply_drag_data_attrs(node, &self.data)
    }
}

impl<M> From<SortableItem<M>> for WebNode<M> {
    fn from(widget: SortableItem<M>) -> Self {
        widget.into_web_node()
    }
}

/// Floating overlay wrapper rendering a dragged preview above sibling & scroll layers.
pub struct DragOverlay<M> {
    child: WebNode<M>,
}

impl<M> DragOverlay<M> {
    pub fn new(child: WebNode<M>) -> Self {
        Self { child }
    }

    pub fn into_web_node(self) -> WebNode<M> {
        container(self.child)
            .data("dnd-overlay", "true")
            .aria("roledescription", "drag overlay")
            .aria("hidden", "true")
            .style(
                WebStyle::new()
                    .position("fixed")
                    .z_index(9999)
                    .custom_prop("pointer-events", "none"),
            )
    }
}

impl<M> From<DragOverlay<M>> for WebNode<M> {
    fn from(widget: DragOverlay<M>) -> Self {
        widget.into_web_node()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::DndPlugin;
    use crate::sensor::{KeyboardSensorConfig, PointerSensorConfig};
    use crate::types::{DraggableNode, DroppableNode};
    use draki_runtime::{DrakiPlugin, EngineKind, GUI_ENGINES};
    use draki_web_core::{column, render_tree, text};

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Start(String),
        Move(f32, f32),
        Over(Option<String>),
        End(Option<String>),
        Cancel(DragCancelReason),
        Drop(Option<String>),
    }

    #[test]
    fn dnd_plugin_declares_gui_engines_including_web() {
        let plugin = DndPlugin::new();
        assert_eq!(plugin.supported_engines(), GUI_ENGINES);
        assert!(plugin.metadata().supports_engine(EngineKind::Web));
        assert!(plugin.metadata().supports_engine(EngineKind::Iced));
        assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
        assert!(!plugin.metadata().supports_engine(EngineKind::Tui));
    }

    #[test]
    fn all_seven_web_dnd_widgets_emit_semantic_data_and_aria_attributes() {
        let item_data = DragData::new()
            .with_group("card")
            .with_container("todo")
            .with_index(0)
            .with_attr("priority", "high");

        let root: WebNode<TestMsg> = DndContext::new(
            "board",
            column(vec![
                SortableContext::new(
                    "todo",
                    vec!["card-1".into(), "card-2".into()],
                    column(vec![
                        SortableItem::new("card-1", text("First")).into_web_node(),
                        SortableItem::with_options(
                            "card-2",
                            false,
                            true,
                            0.5,
                            item_data.clone(),
                            column(vec![
                                DragHandle::new(text("::")).into_web_node(),
                                text("Second"),
                            ]),
                        )
                        .into_web_node(),
                    ]),
                )
                .strategy(BuiltinSortingStrategy::GridSorting)
                .into_web_node(),
                Draggable::new("free-card", text("Free"))
                    .disabled(true)
                    .dragging_opacity(1.5)
                    .data(item_data.clone())
                    .into_web_node(),
                Droppable::new("done", text("Done"))
                    .accepts(vec!["card".into()])
                    .data(item_data)
                    .on_drop(|ev| TestMsg::Drop(ev.over_id))
                    .into_web_node(),
                DragOverlay::new(text("Preview")).into_web_node(),
            ]),
        )
        .sensors(vec![
            SensorConfig::Pointer(PointerSensorConfig::with_distance(4.0)),
            SensorConfig::Keyboard(KeyboardSensorConfig::with_step(16.0)),
        ])
        .collision(BuiltinCollision::ClosestCorners)
        .modifiers(vec![BuiltinModifier::RestrictToVerticalAxis])
        .auto_scroll(AutoScrollConfig {
            enabled: true,
            threshold_px: 32.0,
            max_speed_px_per_sec: 400.0,
        })
        .on_drag_start(|ev| TestMsg::Start(ev.active_id))
        .on_drag_move(|ev| TestMsg::Move(ev.delta.x, ev.delta.y))
        .on_drag_over(|ev| TestMsg::Over(ev.over_id))
        .on_drag_end(|ev| TestMsg::End(ev.over_id))
        .on_drag_cancel(|ev| TestMsg::Cancel(ev.reason))
        .into();

        let rendered = render_tree(&root, None);

        let ctx_els = rendered.find_by_attr("data-dnd-context", "board");
        assert_eq!(ctx_els.len(), 1);
        assert_eq!(
            ctx_els[0].attrs.get("data-dnd-collision").map(String::as_str),
            Some("closest_corners")
        );
        assert_eq!(
            ctx_els[0].attrs.get("data-dnd-auto-scroll").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            ctx_els[0].attrs.get("aria-roledescription").map(String::as_str),
            Some("drag and drop context")
        );

        let sortable_ctx = rendered.find_by_attr("data-dnd-sortable-context", "todo");
        assert_eq!(sortable_ctx.len(), 1);
        assert_eq!(
            sortable_ctx[0]
                .attrs
                .get("data-dnd-sorting-strategy")
                .map(String::as_str),
            Some("grid_sorting")
        );
        assert_eq!(
            sortable_ctx[0]
                .attrs
                .get("data-dnd-sortable-items")
                .map(String::as_str),
            Some("[\"card-1\",\"card-2\"]")
        );

        let item1 = rendered.find_by_attr("data-dnd-sortable-item", "card-1");
        assert_eq!(item1.len(), 1);
        assert_eq!(
            item1[0].attrs.get("draggable").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            item1[0].attrs.get("aria-disabled").map(String::as_str),
            Some("false")
        );

        let item2 = rendered.find_by_attr("data-dnd-sortable-item", "card-2");
        assert_eq!(item2.len(), 1);
        assert_eq!(
            item2[0].attrs.get("data-dnd-handle-only").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            item2[0].attrs.get("draggable").map(String::as_str),
            Some("false")
        );
        assert_eq!(
            item2[0].attrs.get("data-dnd-attr-priority").map(String::as_str),
            Some("high")
        );

        let handles = rendered.find_by_attr("data-dnd-handle", "true");
        assert_eq!(handles.len(), 1);
        assert_eq!(
            handles[0].attrs.get("draggable").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            handles[0]
                .attrs
                .get("aria-roledescription")
                .map(String::as_str),
            Some("drag handle")
        );

        let disabled_free = rendered.find_by_attr("data-dnd-draggable", "free-card");
        assert_eq!(disabled_free.len(), 1);
        assert_eq!(
            disabled_free[0].attrs.get("aria-disabled").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            disabled_free[0].attrs.get("draggable").map(String::as_str),
            Some("false")
        );
        assert_eq!(
            disabled_free[0]
                .attrs
                .get("data-dnd-dragging-opacity")
                .map(String::as_str),
            Some("1.000")
        );

        let droppable = rendered.find_by_attr("data-dnd-droppable", "done");
        assert_eq!(droppable.len(), 1);
        let drop_handler = rendered
            .handlers
            .get(&droppable[0].draki_id)
            .and_then(|h| h.on_pointer_up.as_ref())
            .expect("enabled Droppable with on_drop must attach on_pointer_up");
        assert_eq!(
            drop_handler(WebPointerEvent {
                x: 10.0,
                y: 12.0,
                button: 0,
            }),
            TestMsg::Drop(Some("done".to_string()))
        );
        assert_eq!(
            droppable[0].attrs.get("data-dnd-accepts").map(String::as_str),
            Some("card")
        );

        let overlays = rendered.find_by_attr("data-dnd-overlay", "true");
        assert_eq!(overlays.len(), 1);
        assert_eq!(
            overlays[0]
                .attrs
                .get("aria-roledescription")
                .map(String::as_str),
            Some("drag overlay")
        );
    }

    #[test]
    fn web_dnd_session_and_node_handlers_drive_pointer_and_keyboard_flows() {
        let session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new("kanban"))));
        {
            let mut st = session.borrow_mut();
            st.engine_mut()
                .register_draggable(DraggableNode::new("c1", Rect::new(0.0, 0.0, 100.0, 40.0)));
            st.engine_mut()
                .register_droppable(DroppableNode::new("col-done", Rect::new(200.0, 0.0, 120.0, 120.0)));
        }

        let node: WebNode<TestMsg> = DndContext::new("kanban", text("Cards"))
            .sensors(SensorConfig::Pointer(PointerSensorConfig::immediate()))
            .with_session(Rc::clone(&session))
            .on_drag_start(|ev| TestMsg::Start(ev.active_id))
            .on_drag_move(|ev| TestMsg::Move(ev.delta.x, ev.delta.y))
            .on_drag_end(|ev| TestMsg::End(ev.over_id))
            .on_drag_cancel(|ev| TestMsg::Cancel(ev.reason))
            .into_web_node();

        let rendered = render_tree(&node, None);
        let ctx_id = rendered
            .find_by_attr("data-dnd-context", "kanban")
            .first()
            .expect("context element must exist")
            .draki_id
            .clone();
        let handlers = rendered
            .handlers
            .get(&ctx_id)
            .expect("DndContext must attach WebHandlers");

        let start_msg = (handlers.on_pointer_down.as_ref().unwrap())(WebPointerEvent {
            x: 20.0,
            y: 20.0,
            button: 0,
        });
        assert_eq!(start_msg, TestMsg::Start("c1".to_string()));
        assert_eq!(session.borrow().engine().active_id(), Some("c1"));

        let move_msg = (handlers.on_pointer_move.as_ref().unwrap())(WebPointerEvent {
            x: 220.0,
            y: 20.0,
            button: 0,
        });
        assert_eq!(move_msg, TestMsg::Move(200.0, 0.0));
        assert_eq!(session.borrow().engine().over_id(), Some("col-done"));

        let end_msg = (handlers.on_pointer_up.as_ref().unwrap())(WebPointerEvent {
            x: 220.0,
            y: 20.0,
            button: 0,
        });
        assert_eq!(end_msg, TestMsg::End(Some("col-done".to_string())));
        assert!(session.borrow().engine().active().is_none());

        // Start again and cancel via Escape keyboard event.
        let _ = (handlers.on_pointer_down.as_ref().unwrap())(WebPointerEvent {
            x: 20.0,
            y: 20.0,
            button: 0,
        });
        assert_eq!(session.borrow().engine().active_id(), Some("c1"));
        let cancel_msg = (handlers.on_key_down.as_ref().unwrap())(WebKeyEvent {
            key: "Escape".to_string(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        });
        assert_eq!(cancel_msg, TestMsg::Cancel(DragCancelReason::KeyboardEscape));
        assert!(session.borrow().engine().active().is_none());

        assert_eq!(
            map_web_key(&WebKeyEvent {
                key: " ".to_string(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false,
            }),
            Some(KeyboardKey::Space)
        );
        assert_eq!(
            map_web_key(&WebKeyEvent {
                key: "ArrowDown".to_string(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false,
            }),
            Some(KeyboardKey::ArrowDown)
        );
        assert_eq!(
            map_web_key(&WebKeyEvent {
                key: "Tab".to_string(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false,
            }),
            None
        );
    }
}
