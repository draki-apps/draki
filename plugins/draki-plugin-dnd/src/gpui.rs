//! Thin GPUI 0.3 [`gpui::Element`] primitives backed by [`crate::DndEngine`].
//!
//! Persists per-context [`DndEngine`] state inside GPUI's native element state tree
//! (`window.with_element_state`), coordinates descendants via a panic-safe scoped context stack,
//! and applies live sortable displacements via `window.with_element_offset` without embedding DnD
//! logic into `draki-gpui-core`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use web_time::Instant;

use gpui::{
    AnyElement, App, Bounds, CursorStyle, DispatchPhase, Element, ElementId, FocusHandle,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement as _,
    IntoElement, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Styled as _, Window, deferred, div,
    point, px,
};

use crate::collision::BuiltinCollision;
use crate::geometry::{Point, Rect};
use crate::modifier::BuiltinModifier;
use crate::sensor::{KeyboardKey, SensorConfig};
use crate::sortable::{BuiltinSortingStrategy, SortableContainer};
use crate::state::{DndConfig, DndEngine};
use crate::types::{
    AutoScrollConfig, DndEvent, DragCancelEvent, DragCancelReason, DragData, DragEndEvent,
    DragMoveEvent, DragOverEvent, DragStartEvent, DraggableNode, DroppableNode,
};

pub type DragStartCallback = Rc<dyn Fn(DragStartEvent, &mut Window, &mut App)>;
pub type DragMoveCallback = Rc<dyn Fn(DragMoveEvent, &mut Window, &mut App)>;
pub type DragOverCallback = Rc<dyn Fn(DragOverEvent, &mut Window, &mut App)>;
pub type DragEndCallback = Rc<dyn Fn(DragEndEvent, &mut Window, &mut App)>;
pub type DragCancelCallback = Rc<dyn Fn(DragCancelEvent, &mut Window, &mut App)>;

#[derive(Default)]
struct GpuiDndCallbacks {
    on_drag_start: Option<DragStartCallback>,
    on_drag_move: Option<DragMoveCallback>,
    on_drag_over: Option<DragOverCallback>,
    on_drag_end: Option<DragEndCallback>,
    on_drag_cancel: Option<DragCancelCallback>,
    drop_handlers: HashMap<String, DragEndCallback>,
}

struct GpuiDndState {
    engine: DndEngine,
    epoch: Instant,
    focus_handle: Option<FocusHandle>,
    focused_draggable: Option<String>,
    callbacks: GpuiDndCallbacks,
}

impl GpuiDndState {
    fn new(config: DndConfig) -> Self {
        Self {
            engine: DndEngine::new(config),
            epoch: Instant::now(),
            focus_handle: None,
            focused_draggable: None,
            callbacks: GpuiDndCallbacks::default(),
        }
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }
}

type SharedGpuiContext = Rc<RefCell<GpuiDndState>>;

thread_local! {
    static GPUI_CONTEXT_STACK: RefCell<Vec<SharedGpuiContext>> = const { RefCell::new(Vec::new()) };
    static GPUI_DRAGGABLE_STACK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static GPUI_SORTABLE_STACK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn current_context() -> Option<SharedGpuiContext> {
    GPUI_CONTEXT_STACK.with(|s| s.borrow().last().cloned())
}

fn current_draggable_id() -> Option<String> {
    GPUI_DRAGGABLE_STACK.with(|s| s.borrow().last().cloned())
}

fn current_sortable_id() -> Option<String> {
    GPUI_SORTABLE_STACK.with(|s| s.borrow().last().cloned())
}

fn with_context<R>(ctx: SharedGpuiContext, f: impl FnOnce() -> R) -> R {
    GPUI_CONTEXT_STACK.with(|s| s.borrow_mut().push(ctx));
    scopeguard::defer! {
        GPUI_CONTEXT_STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
    f()
}

fn with_draggable_scope<R>(id: String, f: impl FnOnce() -> R) -> R {
    GPUI_DRAGGABLE_STACK.with(|s| s.borrow_mut().push(id));
    scopeguard::defer! {
        GPUI_DRAGGABLE_STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
    f()
}

fn with_sortable_scope<R>(id: String, f: impl FnOnce() -> R) -> R {
    GPUI_SORTABLE_STACK.with(|s| s.borrow_mut().push(id));
    scopeguard::defer! {
        GPUI_SORTABLE_STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
    f()
}

fn rect_from_gpui(bounds: Bounds<Pixels>) -> Rect {
    Rect::new(
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    )
}

fn point_from_gpui(pos: gpui::Point<Pixels>) -> Point {
    Point::new(f32::from(pos.x), f32::from(pos.y))
}

fn map_gpui_key(key: &str) -> Option<KeyboardKey> {
    match key {
        "space" | " " => Some(KeyboardKey::Space),
        "enter" | "return" => Some(KeyboardKey::Enter),
        "escape" => Some(KeyboardKey::Escape),
        "up" => Some(KeyboardKey::ArrowUp),
        "down" => Some(KeyboardKey::ArrowDown),
        "left" => Some(KeyboardKey::ArrowLeft),
        "right" => Some(KeyboardKey::ArrowRight),
        _ => None,
    }
}

fn dispatch_gpui_events(
    state: &SharedGpuiContext,
    events: Vec<DndEvent>,
    window: &mut Window,
    cx: &mut App,
) {
    if events.is_empty() {
        return;
    }
    let (on_start, on_move, on_over, on_end, on_cancel, drop_handlers) = {
        let st = state.borrow();
        (
            st.callbacks.on_drag_start.clone(),
            st.callbacks.on_drag_move.clone(),
            st.callbacks.on_drag_over.clone(),
            st.callbacks.on_drag_end.clone(),
            st.callbacks.on_drag_cancel.clone(),
            st.callbacks.drop_handlers.clone(),
        )
    };

    for ev in events {
        match ev {
            DndEvent::Start(e) => {
                if let Some(cb) = &on_start {
                    cb(e, window, cx);
                }
            }
            DndEvent::Move(e) => {
                if let Some(cb) = &on_move {
                    cb(e, window, cx);
                }
            }
            DndEvent::Over(e) => {
                if let Some(cb) = &on_over {
                    cb(e, window, cx);
                }
            }
            DndEvent::End(e) => {
                if let Some(over_id) = e.over_id.as_deref()
                    && let Some(drop_cb) = drop_handlers.get(over_id)
                {
                    drop_cb(e.clone(), window, cx);
                }
                if let Some(cb) = &on_end {
                    cb(e, window, cx);
                }
            }
            DndEvent::Cancel(e) => {
                if let Some(cb) = &on_cancel {
                    cb(e, window, cx);
                }
            }
        }
    }
    window.refresh();
}

/// Headless GPUI 0.3 drag-and-drop arena coordinating sensors, collision detection, modifiers, and events.
pub struct DndContext {
    element_id: ElementId,
    config: DndConfig,
    child: Option<AnyElement>,
    on_drag_start: Option<DragStartCallback>,
    on_drag_move: Option<DragMoveCallback>,
    on_drag_over: Option<DragOverCallback>,
    on_drag_end: Option<DragEndCallback>,
    on_drag_cancel: Option<DragCancelCallback>,
}

impl DndContext {
    pub fn new(
        element_id: impl Into<ElementId>,
        context_id: impl Into<String>,
        child: impl IntoElement,
    ) -> Self {
        Self {
            element_id: element_id.into(),
            config: DndConfig::new(context_id),
            child: Some(child.into_any_element()),
            on_drag_start: None,
            on_drag_move: None,
            on_drag_over: None,
            on_drag_end: None,
            on_drag_cancel: None,
        }
    }

    pub fn sensors(mut self, sensors: Vec<SensorConfig>) -> Self {
        self.config.sensors = sensors;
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

    pub fn on_drag_start<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragStartEvent, &mut Window, &mut App) + 'static,
    {
        self.on_drag_start = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_move<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragMoveEvent, &mut Window, &mut App) + 'static,
    {
        self.on_drag_move = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_over<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragOverEvent, &mut Window, &mut App) + 'static,
    {
        self.on_drag_over = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_end<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragEndEvent, &mut Window, &mut App) + 'static,
    {
        self.on_drag_end = Some(Rc::new(cb));
        self
    }

    pub fn on_drag_cancel<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragCancelEvent, &mut Window, &mut App) + 'static,
    {
        self.on_drag_cancel = Some(Rc::new(cb));
        self
    }
}

pub struct DndContextLayoutState {
    wrapper: AnyElement,
    state_rc: SharedGpuiContext,
}

impl Element for DndContext {
    type RequestLayoutState = DndContextLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.element_id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let cfg = self.config.clone();
        let state_rc = if let Some(gid) = global_id {
            window.with_element_state(gid, |prev: Option<SharedGpuiContext>, _win| {
                let rc =
                    prev.unwrap_or_else(|| Rc::new(RefCell::new(GpuiDndState::new(cfg.clone()))));
                (Rc::clone(&rc), rc)
            })
        } else {
            Rc::new(RefCell::new(GpuiDndState::new(cfg.clone())))
        };

        let (pending_tick_events, focus_handle) = {
            let mut st = state_rc.borrow_mut();
            st.engine.set_config(cfg);
            st.callbacks.on_drag_start = self.on_drag_start.clone();
            st.callbacks.on_drag_move = self.on_drag_move.clone();
            st.callbacks.on_drag_over = self.on_drag_over.clone();
            st.callbacks.on_drag_end = self.on_drag_end.clone();
            st.callbacks.on_drag_cancel = self.on_drag_cancel.clone();
            let fh = st
                .focus_handle
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            let ms = st.now_ms();
            let evs = st.engine.on_tick(ms);
            if st.engine.has_pending_delay() {
                window.request_animation_frame();
            }
            (evs, fh)
        };
        if !pending_tick_events.is_empty() {
            let state_defer = Rc::clone(&state_rc);
            window.defer(cx, move |window, cx| {
                dispatch_gpui_events(&state_defer, pending_tick_events, window, cx);
            });
        }

        let key_state = Rc::clone(&state_rc);
        let mut root_div = div()
            .flex()
            .flex_col()
            .track_focus(&focus_handle)
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                if let Some(kb_key) = map_gpui_key(ev.keystroke.key.as_str()) {
                    let events = {
                        let mut st = key_state.borrow_mut();
                        let focused = st.focused_draggable.clone();
                        st.engine.on_key_down(kb_key, focused.as_deref())
                    };
                    if !events.is_empty() {
                        cx.stop_propagation();
                        dispatch_gpui_events(&key_state, events, window, cx);
                    }
                }
            });
        if let Some(child) = self.child.take() {
            root_div = root_div.child(child);
        }

        let mut wrapper = root_div.into_any_element();
        state_rc.borrow_mut().engine.begin_layout_pass();
        let layout_id = with_context(Rc::clone(&state_rc), || wrapper.request_layout(window, cx));
        state_rc.borrow_mut().engine.end_layout_pass();
        (layout_id, DndContextLayoutState { wrapper, state_rc })
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let vp = window.viewport_size();
        {
            let mut st = layout_state.state_rc.borrow_mut();
            st.engine.begin_measure_frame();
            st.callbacks.drop_handlers.clear();
            st.engine.set_context_bounds(rect_from_gpui(bounds));
            st.engine.set_viewport_bounds(Rect::new(
                0.0,
                0.0,
                f32::from(vp.width),
                f32::from(vp.height),
            ));
        }
        with_context(Rc::clone(&layout_state.state_rc), || {
            layout_state.wrapper.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if layout_state.state_rc.borrow().engine.active().is_some() {
            window.set_window_cursor_style(CursorStyle::ClosedHand);
        }

        let state_down = Rc::clone(&layout_state.state_rc);
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                return;
            }
            let pt = point_from_gpui(ev.position);
            let (events, needs_frame, hit_focus_handle) = {
                let mut st = state_down.borrow_mut();
                let ms = st.now_ms();
                let mut focus_to_grab = None;
                if let Some(hit) = st
                    .engine
                    .draggables()
                    .iter()
                    .rev()
                    .find(|d| d.hit_test_activator(pt))
                    .map(|d| d.id.clone())
                {
                    st.focused_draggable = Some(hit);
                    focus_to_grab = st.focus_handle.clone();
                }
                let evs = st.engine.on_pointer_down(pt, ms);
                (evs, st.engine.has_pending_delay(), focus_to_grab)
            };
            if let Some(fh) = hit_focus_handle {
                window.focus(&fh, cx);
            }
            if needs_frame {
                window.request_animation_frame();
            }
            if !events.is_empty() {
                cx.stop_propagation();
            }
            dispatch_gpui_events(&state_down, events, window, cx);
        });

        let state_move = Rc::clone(&layout_state.state_rc);
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let pt = point_from_gpui(ev.position);
            let (events, capture) = {
                let mut st = state_move.borrow_mut();
                let was_active = st.engine.active().is_some();
                let has_pending = st.engine.has_pending();
                if (was_active || has_pending) && !window.is_window_active() {
                    (st.engine.cancel(DragCancelReason::PointerLost), was_active)
                } else {
                    let ms = st.now_ms();
                    let evs = st.engine.on_pointer_move(pt, ms);
                    let cap = was_active || st.engine.active().is_some();
                    (evs, cap)
                }
            };
            if capture {
                cx.stop_propagation();
            }
            dispatch_gpui_events(&state_move, events, window, cx);
        });

        let state_up = Rc::clone(&layout_state.state_rc);
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                return;
            }
            let pt = point_from_gpui(ev.position);
            let vp = window.viewport_size();
            let vp_rect = Rect::new(0.0, 0.0, f32::from(vp.width), f32::from(vp.height));
            let (events, was_active) = {
                let mut st = state_up.borrow_mut();
                let active = st.engine.active().is_some();
                let has_pending = st.engine.has_pending();
                let evs = if (active || has_pending) && !vp_rect.contains_point(pt) {
                    st.engine.cancel(DragCancelReason::PointerLost)
                } else {
                    st.engine.on_pointer_up(pt)
                };
                (evs, active)
            };
            if was_active {
                cx.stop_propagation();
            }
            dispatch_gpui_events(&state_up, events, window, cx);
        });

        let state_exit = Rc::clone(&layout_state.state_rc);
        window.on_mouse_event(move |_ev: &MouseExitEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let (events, was_active) = {
                let mut st = state_exit.borrow_mut();
                let active = st.engine.active().is_some();
                if active || st.engine.has_pending() {
                    (st.engine.cancel(DragCancelReason::PointerLost), active)
                } else {
                    (Vec::new(), false)
                }
            };
            if was_active || !events.is_empty() {
                cx.stop_propagation();
                dispatch_gpui_events(&state_exit, events, window, cx);
            }
        });

        with_context(Rc::clone(&layout_state.state_rc), || {
            layout_state.wrapper.paint(window, cx);
        });
    }
}

/// Marks any GPUI child subtree as draggable inside an enclosing [`DndContext`].
pub struct Draggable {
    id: String,
    disabled: bool,
    handle_only: bool,
    dragging_opacity: f32,
    data: DragData,
    child: Option<AnyElement>,
}

impl Draggable {
    pub fn new(id: impl Into<String>, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            disabled: false,
            handle_only: false,
            dragging_opacity: 0.35,
            data: DragData::default(),
            child: Some(child.into_any_element()),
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
}

pub struct DraggableLayoutState {
    wrapper: AnyElement,
}

impl Element for Draggable {
    type RequestLayoutState = DraggableLayoutState;
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let is_placeholder = current_context()
            .map(|ctx| {
                let st = ctx.borrow();
                st.engine.is_dragging(&self.id) && st.engine.has_overlay()
            })
            .unwrap_or(false);

        let mut box_div = div().flex().flex_col();
        if is_placeholder {
            box_div = box_div.opacity(self.dragging_opacity);
        }
        if let Some(child) = self.child.take() {
            box_div = box_div.child(child);
        }
        let mut wrapper = box_div.into_any_element();
        let layout_id =
            with_draggable_scope(self.id.clone(), || wrapper.request_layout(window, cx));
        (layout_id, DraggableLayoutState { wrapper })
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let transform = if let Some(ctx) = current_context() {
            let mut data = self.data.clone();
            if data.container.is_none() {
                data.container = current_sortable_id();
            }
            let node = DraggableNode::new(self.id.clone(), rect_from_gpui(bounds))
                .disabled(self.disabled)
                .handle_only(self.handle_only)
                .with_data(data);
            let mut st = ctx.borrow_mut();
            st.engine.register_draggable(node);
            st.engine.item_transform(&self.id)
        } else {
            crate::geometry::Transform::IDENTITY
        };

        let hitbox = if !self.disabled && !self.handle_only {
            Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
        } else {
            None
        };

        with_draggable_scope(self.id.clone(), || {
            if transform.is_identity() {
                layout_state.wrapper.prepaint(window, cx);
            } else {
                window.with_element_offset(point(px(transform.x), px(transform.y)), |window| {
                    layout_state.wrapper.prepaint(window, cx);
                });
            }
        });
        hitbox
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(hitbox) = prepaint.as_ref() {
            window.set_cursor_style(CursorStyle::OpenHand, hitbox);
        }
        with_draggable_scope(self.id.clone(), || {
            layout_state.wrapper.paint(window, cx);
        });
    }
}

/// Designates an explicit activator region inside a GPUI [`Draggable`] or [`SortableItem`].
pub struct DragHandle {
    disabled: bool,
    child: Option<AnyElement>,
}

impl DragHandle {
    pub fn new(child: impl IntoElement) -> Self {
        Self {
            disabled: false,
            child: Some(child.into_any_element()),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

pub struct DragHandleLayoutState {
    wrapper: AnyElement,
}

impl Element for DragHandle {
    type RequestLayoutState = DragHandleLayoutState;
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut wrapper = self
            .child
            .take()
            .unwrap_or_else(|| div().into_any_element());
        let layout_id = wrapper.request_layout(window, cx);
        (layout_id, DragHandleLayoutState { wrapper })
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = if !self.disabled {
            if let (Some(ctx), Some(draggable_id)) = (current_context(), current_draggable_id()) {
                ctx.borrow_mut()
                    .engine
                    .register_handle_rect(&draggable_id, rect_from_gpui(bounds));
            }
            Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
        } else {
            None
        };
        layout_state.wrapper.prepaint(window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(hitbox) = prepaint.as_ref() {
            window.set_cursor_style(CursorStyle::OpenHand, hitbox);
        }
        layout_state.wrapper.paint(window, cx);
    }
}

/// Marks any GPUI child subtree as a drop target inside an enclosing [`DndContext`].
pub struct Droppable {
    id: String,
    disabled: bool,
    accepts: Vec<String>,
    data: DragData,
    on_drop: Option<DragEndCallback>,
    child: Option<AnyElement>,
}

impl Droppable {
    pub fn new(id: impl Into<String>, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
            child: Some(child.into_any_element()),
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
        F: Fn(DragEndEvent, &mut Window, &mut App) + 'static,
    {
        self.on_drop = Some(Rc::new(cb));
        self
    }
}

pub struct DroppableLayoutState {
    wrapper: AnyElement,
}

impl Element for Droppable {
    type RequestLayoutState = DroppableLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut wrapper = self
            .child
            .take()
            .unwrap_or_else(|| div().into_any_element());
        let layout_id = wrapper.request_layout(window, cx);
        (layout_id, DroppableLayoutState { wrapper })
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(ctx) = current_context() {
            let mut data = self.data.clone();
            if data.container.is_none() {
                data.container = current_sortable_id();
            }
            let node = DroppableNode::new(self.id.clone(), rect_from_gpui(bounds))
                .disabled(self.disabled)
                .accepts(self.accepts.clone())
                .with_data(data);
            let mut st = ctx.borrow_mut();
            st.engine.register_droppable(node);
            if let Some(cb) = &self.on_drop {
                st.callbacks
                    .drop_handlers
                    .insert(self.id.clone(), Rc::clone(cb));
            }
        }
        layout_state.wrapper.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        layout_state.wrapper.paint(window, cx);
    }
}

/// Declares an ordered sortable container & sorting strategy for descendant GPUI [`SortableItem`]s.
pub struct SortableContext {
    id: String,
    items: Vec<String>,
    strategy: BuiltinSortingStrategy,
    child: Option<AnyElement>,
}

impl SortableContext {
    pub fn new(id: impl Into<String>, items: Vec<String>, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            items,
            strategy: BuiltinSortingStrategy::VerticalList,
            child: Some(child.into_any_element()),
        }
    }

    pub fn strategy(mut self, strategy: BuiltinSortingStrategy) -> Self {
        self.strategy = strategy;
        self
    }
}

pub struct SortableContextLayoutState {
    wrapper: AnyElement,
}

impl Element for SortableContext {
    type RequestLayoutState = SortableContextLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(ctx) = current_context() {
            ctx.borrow_mut()
                .engine
                .register_sortable(SortableContainer::new(
                    self.id.clone(),
                    self.items.clone(),
                    self.strategy,
                ));
        }
        let mut wrapper = self
            .child
            .take()
            .unwrap_or_else(|| div().into_any_element());
        let layout_id = with_sortable_scope(self.id.clone(), || wrapper.request_layout(window, cx));
        (layout_id, SortableContextLayoutState { wrapper })
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(ctx) = current_context() {
            ctx.borrow_mut()
                .engine
                .register_sortable(SortableContainer::new(
                    self.id.clone(),
                    self.items.clone(),
                    self.strategy,
                ));
        }
        with_sortable_scope(self.id.clone(), || {
            layout_state.wrapper.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        with_sortable_scope(self.id.clone(), || {
            layout_state.wrapper.paint(window, cx);
        });
    }
}

/// Composes [`Draggable`] + [`Droppable`] for a GPUI item participating in a [`SortableContext`].
pub struct SortableItem {
    inner: Droppable,
}

impl SortableItem {
    pub fn new(id: impl Into<String>, child: impl IntoElement) -> Self {
        let item_id = id.into();
        let draggable = Draggable::new(item_id.clone(), child);
        Self {
            inner: Droppable::new(item_id, draggable),
        }
    }

    pub fn with_options(
        id: impl Into<String>,
        disabled: bool,
        handle_only: bool,
        dragging_opacity: f32,
        data: DragData,
        child: impl IntoElement,
    ) -> Self {
        let item_id = id.into();
        let draggable = Draggable::new(item_id.clone(), child)
            .disabled(disabled)
            .handle_only(handle_only)
            .dragging_opacity(dragging_opacity)
            .data(data.clone());
        let droppable = Droppable::new(item_id, draggable)
            .disabled(disabled)
            .data(data);
        Self { inner: droppable }
    }
}

impl IntoElement for SortableItem {
    type Element = Droppable;

    fn into_element(self) -> Self::Element {
        self.inner
    }
}

/// Deferred floating overlay rendering a dragged preview above sibling & scrollable containers.
pub struct DragOverlay {
    child: Option<AnyElement>,
}

impl DragOverlay {
    pub fn new(child: impl IntoElement) -> Self {
        Self {
            child: Some(child.into_any_element()),
        }
    }
}

pub struct DragOverlayLayoutState {
    wrapper: Option<AnyElement>,
}

impl Element for DragOverlay {
    type RequestLayoutState = DragOverlayLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let overlay_pos = current_context().and_then(|ctx| {
            let mut st = ctx.borrow_mut();
            st.engine.mark_overlay_present();
            st.engine.overlay_position()
        });

        let mut wrapper = if let (Some(pos), Some(child)) = (overlay_pos, self.child.take()) {
            let floating = div().absolute().left(px(pos.x)).top(px(pos.y)).child(child);
            Some(deferred(floating).with_priority(10).into_any_element())
        } else {
            None
        };

        let mut zero_box = div()
            .w(px(0.0))
            .h(px(0.0))
            .flex_shrink_0()
            .into_any_element();
        let layout_id = zero_box.request_layout(window, cx);
        if let Some(el) = wrapper.as_mut() {
            let _ = el.request_layout(window, cx);
        }
        (layout_id, DragOverlayLayoutState { wrapper })
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(ctx) = current_context() {
            ctx.borrow_mut().engine.mark_overlay_present();
        }
        if let Some(el) = layout_state.wrapper.as_mut() {
            el.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(el) = layout_state.wrapper.as_mut() {
            el.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensor::PointerSensorConfig;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn gpui_dnd_builders_preserve_ids_configs_and_clamp_opacity() {
        let data = DragData::new().with_group("card").with_container("todo");
        let item = SortableItem::with_options("task-1", true, true, 1.8, data.clone(), div());
        assert_eq!(item.inner.id, "task-1");
        assert!(item.inner.disabled);
        assert_eq!(item.inner.data, data);

        let clamped_low = Draggable::new("d1", div()).dragging_opacity(-0.25);
        let clamped_high = Draggable::new("d2", div()).dragging_opacity(4.0);
        assert_eq!(clamped_low.dragging_opacity, 0.0);
        assert_eq!(clamped_high.dragging_opacity, 1.0);

        let root = DndContext::new("dnd_board", "board", div())
            .sensors(vec![SensorConfig::Pointer(
                PointerSensorConfig::with_distance(6.0),
            )])
            .collision(BuiltinCollision::ClosestCorners)
            .modifiers(vec![BuiltinModifier::RestrictToVerticalAxis]);

        assert_eq!(Element::id(&root), Some(ElementId::from("dnd_board")));
        assert_eq!(root.config.id, "board");
        assert_eq!(root.config.collision, BuiltinCollision::ClosestCorners);
        assert_eq!(
            root.config.modifiers,
            vec![BuiltinModifier::RestrictToVerticalAxis]
        );
        assert!(root.config.pointer_sensor().is_some());
    }

    #[test]
    fn gpui_scoped_stacks_nest_and_unwind_cleanly_on_panic() {
        let outer: SharedGpuiContext =
            Rc::new(RefCell::new(GpuiDndState::new(DndConfig::new("outer"))));
        let inner: SharedGpuiContext =
            Rc::new(RefCell::new(GpuiDndState::new(DndConfig::new("inner"))));

        with_context(Rc::clone(&outer), || {
            assert_eq!(
                current_context().unwrap().borrow().engine.config().id,
                "outer"
            );
            with_context(Rc::clone(&inner), || {
                assert_eq!(
                    current_context().unwrap().borrow().engine.config().id,
                    "inner"
                );
            });
            assert_eq!(
                current_context().unwrap().borrow().engine.config().id,
                "outer"
            );
        });
        assert!(current_context().is_none());

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            with_context(Rc::clone(&outer), || {
                with_sortable_scope("s1".into(), || {
                    with_draggable_scope("d1".into(), || panic!("simulated prepaint panic"));
                });
            });
        }));
        assert!(panicked.is_err());
        assert!(current_context().is_none());
        assert!(current_sortable_id().is_none());
        assert!(current_draggable_id().is_none());
    }

    #[test]
    fn gpui_key_and_geometry_conversions_match_spec() {
        assert_eq!(map_gpui_key("space"), Some(KeyboardKey::Space));
        assert_eq!(map_gpui_key(" "), Some(KeyboardKey::Space));
        assert_eq!(map_gpui_key("enter"), Some(KeyboardKey::Enter));
        assert_eq!(map_gpui_key("return"), Some(KeyboardKey::Enter));
        assert_eq!(map_gpui_key("escape"), Some(KeyboardKey::Escape));
        assert_eq!(map_gpui_key("up"), Some(KeyboardKey::ArrowUp));
        assert_eq!(map_gpui_key("down"), Some(KeyboardKey::ArrowDown));
        assert_eq!(map_gpui_key("left"), Some(KeyboardKey::ArrowLeft));
        assert_eq!(map_gpui_key("right"), Some(KeyboardKey::ArrowRight));
        assert_eq!(map_gpui_key("tab"), None);

        let bounds = Bounds {
            origin: point(px(12.0), px(24.0)),
            size: gpui::Size {
                width: px(100.0),
                height: px(40.0),
            },
        };
        assert_eq!(rect_from_gpui(bounds), Rect::new(12.0, 24.0, 100.0, 40.0));
        assert_eq!(
            point_from_gpui(point(px(7.5), px(9.25))),
            Point::new(7.5, 9.25)
        );
    }
}
