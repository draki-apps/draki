//! Thin Iced 0.14 `advanced::Widget` primitives backed by [`crate::DndEngine`].
//!
//! All widgets coordinate through a panic-safe scoped context stack owned by the enclosing
//! [`DndContext`]'s widget tree state, so multiple independent contexts coexist without global
//! leakage and without embedding DnD logic into `draki-iced-core`.

use std::cell::RefCell;
use std::rc::Rc;

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::time::Instant;
use iced::{
    Element, Event, Length, Point as IcedPoint, Rectangle, Size as IcedSize, Transformation, Vector,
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

struct EventDispatchOutcome {
    events: Vec<DndEvent>,
    capture: bool,
    request_redraw: bool,
}

struct IcedDndState {
    engine: DndEngine,
    epoch: Instant,
    last_end: Option<DragEndEvent>,
    focused_draggable: Option<String>,
}

impl IcedDndState {
    fn new(config: DndConfig) -> Self {
        Self {
            engine: DndEngine::new(config),
            epoch: Instant::now(),
            last_end: None,
            focused_draggable: None,
        }
    }

    fn now_ms(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.epoch).as_millis() as u64
    }

    fn handle_event(
        &mut self,
        event: &Event,
        cursor: iced::mouse::Cursor,
        now: Instant,
    ) -> EventDispatchOutcome {
        let was_active = self.engine.active().is_some();
        let mut events = Vec::new();
        let mut capture = false;
        let mut request_redraw = false;

        match event {
            Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    let pt = point_from_iced(pos);
                    let ms = self.now_ms(now);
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
                    events = self.engine.on_pointer_down(pt, ms);
                    request_redraw = self.engine.has_pending_delay();
                    capture = !events.is_empty();
                }
            }
            Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                let pt = point_from_iced(*position);
                let ms = self.now_ms(now);
                events = self.engine.on_pointer_move(pt, ms);
                capture = was_active || self.engine.active().is_some();
            }
            Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                // If released outside the window (`cursor.position()` is `None` or outside
                // `viewport_bounds`), cancel with `PointerLost` instead of teleporting the drop.
                events = match cursor.position() {
                    Some(pos) => {
                        let pt = point_from_iced(pos);
                        let escaped_viewport = self
                            .engine
                            .viewport_bounds()
                            .is_some_and(|vp| !vp.contains_point(pt));
                        if (was_active || self.engine.has_pending()) && escaped_viewport {
                            self.engine.cancel(DragCancelReason::PointerLost)
                        } else {
                            self.engine.on_pointer_up(pt)
                        }
                    }
                    None => self.engine.cancel(DragCancelReason::PointerLost),
                };
                capture = was_active;
            }
            Event::Mouse(iced::mouse::Event::CursorLeft)
            | Event::Window(iced::window::Event::Unfocused | iced::window::Event::Closed) => {
                if was_active || self.engine.has_pending() {
                    events = self.engine.cancel(DragCancelReason::PointerLost);
                    capture = was_active;
                }
            }
            Event::Window(iced::window::Event::RedrawRequested(t)) => {
                let ms = self.now_ms(*t);
                events = self.engine.on_tick(ms);
                request_redraw = self.engine.has_pending_delay();
            }
            Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. }) => {
                if let Some(kb_key) = map_named_key(key) {
                    let focused = self.focused_draggable.clone();
                    events = self.engine.on_key_down(kb_key, focused.as_deref());
                    capture = !events.is_empty();
                }
            }
            _ => {}
        }

        EventDispatchOutcome {
            events,
            capture,
            request_redraw,
        }
    }
}

type SharedContext = Rc<RefCell<IcedDndState>>;

thread_local! {
    static ACTIVE_CONTEXT_STACK: RefCell<Vec<SharedContext>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_DRAGGABLE_STACK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_SORTABLE_STACK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn current_context() -> Option<SharedContext> {
    ACTIVE_CONTEXT_STACK.with(|s| s.borrow().last().cloned())
}

fn current_draggable_id() -> Option<String> {
    ACTIVE_DRAGGABLE_STACK.with(|s| s.borrow().last().cloned())
}

fn current_sortable_id() -> Option<String> {
    ACTIVE_SORTABLE_STACK.with(|s| s.borrow().last().cloned())
}

fn with_context<R>(ctx: SharedContext, f: impl FnOnce() -> R) -> R {
    ACTIVE_CONTEXT_STACK.with(|s| s.borrow_mut().push(ctx));
    scopeguard::defer! {
        ACTIVE_CONTEXT_STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
    f()
}

fn with_draggable_scope<R>(id: String, f: impl FnOnce() -> R) -> R {
    ACTIVE_DRAGGABLE_STACK.with(|s| s.borrow_mut().push(id));
    scopeguard::defer! {
        ACTIVE_DRAGGABLE_STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
    f()
}

fn with_sortable_scope<R>(id: String, f: impl FnOnce() -> R) -> R {
    ACTIVE_SORTABLE_STACK.with(|s| s.borrow_mut().push(id));
    scopeguard::defer! {
        ACTIVE_SORTABLE_STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
    f()
}

fn rect_from_iced(r: Rectangle) -> Rect {
    Rect::new(r.x, r.y, r.width, r.height)
}

fn point_from_iced(p: IcedPoint) -> Point {
    Point::new(p.x, p.y)
}

fn map_named_key(key: &Key) -> Option<KeyboardKey> {
    match key {
        Key::Named(Named::Space) => Some(KeyboardKey::Space),
        Key::Named(Named::Enter) => Some(KeyboardKey::Enter),
        Key::Named(Named::Escape) => Some(KeyboardKey::Escape),
        Key::Named(Named::ArrowUp) => Some(KeyboardKey::ArrowUp),
        Key::Named(Named::ArrowDown) => Some(KeyboardKey::ArrowDown),
        Key::Named(Named::ArrowLeft) => Some(KeyboardKey::ArrowLeft),
        Key::Named(Named::ArrowRight) => Some(KeyboardKey::ArrowRight),
        _ => None,
    }
}

fn wrap_child_node(child_node: Node) -> Node {
    let size = child_node.size();
    Node::with_children(size, vec![child_node])
}

/// Wraps `content` with minimum width and height constraints clamped to the parent's max limits.
pub fn min_size<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    min_width: f32,
    min_height: f32,
) -> Element<'a, Message> {
    Element::new(MinSize {
        min_width: if min_width.is_finite() {
            min_width.max(0.0)
        } else {
            0.0
        },
        min_height: if min_height.is_finite() {
            min_height.max(0.0)
        } else {
            0.0
        },
        content: content.into(),
    })
}

struct MinSize<'a, Message> {
    min_width: f32,
    min_height: f32,
    content: Element<'a, Message>,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for MinSize<'_, Message> {
    fn size(&self) -> IcedSize<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> IcedSize<Length> {
        self.content.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        let cur_min = limits.min();
        let max = limits.max();
        let min = IcedSize::new(
            cur_min.width.max(self.min_width).min(max.width),
            cur_min.height.max(self.min_height).min(max.height),
        );
        let eff_limits = Limits::new(min, max);
        let child_node =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &eff_limits);
        let child_size = child_node.size();
        let resolved = IcedSize::new(
            child_size.width.max(min.width),
            child_size.height.max(min.height),
        );
        Node::with_children(resolved, vec![child_node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            child_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            child_layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            child_layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

type DragStartCb<'a, Message> = Box<dyn Fn(DragStartEvent) -> Message + 'a>;
type DragMoveCb<'a, Message> = Box<dyn Fn(DragMoveEvent) -> Message + 'a>;
type DragOverCb<'a, Message> = Box<dyn Fn(DragOverEvent) -> Message + 'a>;
type DragEndCb<'a, Message> = Box<dyn Fn(DragEndEvent) -> Message + 'a>;
type DragCancelCb<'a, Message> = Box<dyn Fn(DragCancelEvent) -> Message + 'a>;

/// Headless drag-and-drop arena coordinating sensors, collision detection, modifiers, and events.
pub struct DndContext<'a, Message> {
    config: DndConfig,
    child: Element<'a, Message>,
    on_drag_start: Option<DragStartCb<'a, Message>>,
    on_drag_move: Option<DragMoveCb<'a, Message>>,
    on_drag_over: Option<DragOverCb<'a, Message>>,
    on_drag_end: Option<DragEndCb<'a, Message>>,
    on_drag_cancel: Option<DragCancelCb<'a, Message>>,
}

impl<'a, Message> DndContext<'a, Message> {
    pub fn new(id: impl Into<String>, child: impl Into<Element<'a, Message>>) -> Self {
        Self {
            config: DndConfig::new(id),
            child: child.into(),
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
        F: Fn(DragStartEvent) -> Message + 'a,
    {
        self.on_drag_start = Some(Box::new(cb));
        self
    }

    pub fn on_drag_move<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragMoveEvent) -> Message + 'a,
    {
        self.on_drag_move = Some(Box::new(cb));
        self
    }

    pub fn on_drag_over<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragOverEvent) -> Message + 'a,
    {
        self.on_drag_over = Some(Box::new(cb));
        self
    }

    pub fn on_drag_end<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragEndEvent) -> Message + 'a,
    {
        self.on_drag_end = Some(Box::new(cb));
        self
    }

    pub fn on_drag_cancel<F>(mut self, cb: F) -> Self
    where
        F: Fn(DragCancelEvent) -> Message + 'a,
    {
        self.on_drag_cancel = Some(Box::new(cb));
        self
    }

    fn dispatch_events(
        &self,
        events: Vec<DndEvent>,
        state: &SharedContext,
        shell: &mut Shell<'_, Message>,
    ) -> Vec<DragEndEvent> {
        let mut deferred_ends = Vec::new();
        for ev in events {
            match ev {
                DndEvent::Start(e) => {
                    if let Some(cb) = &self.on_drag_start {
                        shell.publish(cb(e));
                    }
                    shell.request_redraw();
                }
                DndEvent::Move(e) => {
                    if let Some(cb) = &self.on_drag_move {
                        shell.publish(cb(e));
                    }
                    shell.request_redraw();
                }
                DndEvent::Over(e) => {
                    if let Some(cb) = &self.on_drag_over {
                        shell.publish(cb(e));
                    }
                    shell.request_redraw();
                }
                DndEvent::End(e) => {
                    state.borrow_mut().last_end = Some(e.clone());
                    deferred_ends.push(e);
                    shell.request_redraw();
                }
                DndEvent::Cancel(e) => {
                    if let Some(cb) = &self.on_drag_cancel {
                        shell.publish(cb(e));
                    }
                    shell.request_redraw();
                }
            }
        }
        deferred_ends
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for DndContext<'_, Message> {
    fn size(&self) -> IcedSize<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> IcedSize<Length> {
        self.child.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SharedContext>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Rc::new(RefCell::new(IcedDndState::new(
            self.config.clone(),
        ))))
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_ref::<SharedContext>();
        state.borrow_mut().engine.set_config(self.config.clone());
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        let state = Rc::clone(tree.state.downcast_ref::<SharedContext>());
        state.borrow_mut().engine.begin_layout_pass();
        let node = with_context(Rc::clone(&state), || {
            let child_node =
                self.child
                    .as_widget_mut()
                    .layout(&mut tree.children[0], renderer, limits);
            wrap_child_node(child_node)
        });
        state.borrow_mut().engine.end_layout_pass();
        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = Rc::clone(tree.state.downcast_ref::<SharedContext>());
        {
            let mut st = state.borrow_mut();
            st.engine
                .set_context_bounds(rect_from_iced(layout.bounds()));
            st.engine.set_viewport_bounds(rect_from_iced(*viewport));
            st.last_end = None;
        }

        let now = match event {
            Event::Window(iced::window::Event::RedrawRequested(t)) => *t,
            _ => Instant::now(),
        };

        let outcome = state.borrow_mut().handle_event(event, cursor, now);
        if outcome.request_redraw {
            shell.request_redraw();
        }
        let deferred_ends = self.dispatch_events(outcome.events, &state, shell);
        if outcome.capture {
            shell.capture_event();
        }

        let child_layout = layout.children().next().unwrap_or(layout);
        with_context(Rc::clone(&state), || {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        });
        state.borrow_mut().last_end = None;
        // Fire onDragEnd after child Droppable::on_drop so event ordering matches GPUI.
        if let Some(cb) = &self.on_drag_end {
            for end_ev in deferred_ends {
                shell.publish(cb(end_ev));
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        let state = Rc::clone(tree.state.downcast_ref::<SharedContext>());
        if state.borrow().engine.active().is_some() {
            return iced::mouse::Interaction::Grabbing;
        }
        let child_layout = layout.children().next().unwrap_or(layout);
        with_context(state, || {
            self.child.as_widget().mouse_interaction(
                &tree.children[0],
                child_layout,
                cursor,
                viewport,
                renderer,
            )
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = Rc::clone(tree.state.downcast_ref::<SharedContext>());
        {
            let mut st = state.borrow_mut();
            st.engine.begin_measure_frame();
            st.engine
                .set_context_bounds(rect_from_iced(layout.bounds()));
            st.engine.set_viewport_bounds(rect_from_iced(*viewport));
        }
        let child_layout = layout.children().next().unwrap_or(layout);
        with_context(state, || {
            self.child.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let state = Rc::clone(tree.state.downcast_ref::<SharedContext>());
        let child_layout = layout.children().next().unwrap_or(layout);
        with_context(state, || {
            self.child.as_widget_mut().overlay(
                &mut tree.children[0],
                child_layout,
                renderer,
                viewport,
                translation,
            )
        })
    }
}

impl<'a, Message: 'a> From<DndContext<'a, Message>> for Element<'a, Message> {
    fn from(widget: DndContext<'a, Message>) -> Self {
        Self::new(widget)
    }
}

/// Marks any child subtree as draggable inside an enclosing [`DndContext`].
pub struct Draggable<'a, Message> {
    id: String,
    disabled: bool,
    handle_only: bool,
    dragging_opacity: f32,
    data: DragData,
    child: Element<'a, Message>,
}

impl<'a, Message> Draggable<'a, Message> {
    pub fn new(id: impl Into<String>, child: impl Into<Element<'a, Message>>) -> Self {
        Self {
            id: id.into(),
            disabled: false,
            handle_only: false,
            dragging_opacity: 0.35,
            data: DragData::default(),
            child: child.into(),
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

    fn register_bounds(&self, bounds: Rectangle) {
        if let Some(ctx) = current_context() {
            let mut data = self.data.clone();
            if data.container.is_none() {
                data.container = current_sortable_id();
            }
            let node = DraggableNode::new(self.id.clone(), rect_from_iced(bounds))
                .disabled(self.disabled)
                .handle_only(self.handle_only)
                .with_data(data);
            ctx.borrow_mut().engine.register_draggable(node);
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Draggable<'_, Message> {
    fn size(&self) -> IcedSize<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> IcedSize<Length> {
        self.child.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        with_draggable_scope(self.id.clone(), || {
            let child_node =
                self.child
                    .as_widget_mut()
                    .layout(&mut tree.children[0], renderer, limits);
            wrap_child_node(child_node)
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.register_bounds(layout.bounds());
        let child_layout = layout.children().next().unwrap_or(layout);
        with_draggable_scope(self.id.clone(), || {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        let child_layout = layout.children().next().unwrap_or(layout);
        let child_interaction = with_draggable_scope(self.id.clone(), || {
            self.child.as_widget().mouse_interaction(
                &tree.children[0],
                child_layout,
                cursor,
                viewport,
                renderer,
            )
        });
        if child_interaction != iced::mouse::Interaction::None {
            return child_interaction;
        }
        if !self.disabled && !self.handle_only && cursor.is_over(layout.bounds()) {
            iced::mouse::Interaction::Grab
        } else {
            iced::mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.register_bounds(layout.bounds());
        let (transform, is_dragging, has_overlay) = current_context()
            .map(|ctx| {
                let st = ctx.borrow();
                (
                    st.engine.item_transform(&self.id),
                    st.engine.is_dragging(&self.id),
                    st.engine.has_overlay(),
                )
            })
            .unwrap_or((crate::geometry::Transform::IDENTITY, false, false));

        let mut effective_style = *style;
        if is_dragging && has_overlay {
            effective_style.text_color.a *= self.dragging_opacity;
        }

        let child_layout = layout.children().next().unwrap_or(layout);
        with_draggable_scope(self.id.clone(), || {
            if transform.is_identity() {
                self.child.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    &effective_style,
                    child_layout,
                    cursor,
                    viewport,
                );
            } else {
                let t = Transformation::translate(transform.x, transform.y);
                let inv = t.inverse();
                let child_vp = *viewport * inv;
                renderer.with_transformation(t, |renderer| {
                    self.child.as_widget().draw(
                        &tree.children[0],
                        renderer,
                        theme,
                        &effective_style,
                        child_layout,
                        cursor * inv,
                        &child_vp,
                    );
                });
            }
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let transform = current_context()
            .map(|ctx| ctx.borrow().engine.item_transform(&self.id))
            .unwrap_or(crate::geometry::Transform::IDENTITY);
        let child_layout = layout.children().next().unwrap_or(layout);
        with_draggable_scope(self.id.clone(), || {
            self.child.as_widget_mut().overlay(
                &mut tree.children[0],
                child_layout,
                renderer,
                viewport,
                translation + Vector::new(transform.x, transform.y),
            )
        })
    }
}

impl<'a, Message: 'a> From<Draggable<'a, Message>> for Element<'a, Message> {
    fn from(widget: Draggable<'a, Message>) -> Self {
        Self::new(widget)
    }
}

/// Designates an explicit activator region inside a [`Draggable`] or [`SortableItem`].
pub struct DragHandle<'a, Message> {
    disabled: bool,
    child: Element<'a, Message>,
}

impl<'a, Message> DragHandle<'a, Message> {
    pub fn new(child: impl Into<Element<'a, Message>>) -> Self {
        Self {
            disabled: false,
            child: child.into(),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn register_handle(&self, bounds: Rectangle) {
        if self.disabled {
            return;
        }
        if let (Some(ctx), Some(draggable_id)) = (current_context(), current_draggable_id()) {
            ctx.borrow_mut()
                .engine
                .register_handle_rect(&draggable_id, rect_from_iced(bounds));
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for DragHandle<'_, Message> {
    fn size(&self) -> IcedSize<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> IcedSize<Length> {
        self.child.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        let child_node = self
            .child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        wrap_child_node(child_node)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.register_handle(layout.bounds());
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().update(
            &mut tree.children[0],
            event,
            child_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        if !self.disabled && cursor.is_over(layout.bounds()) {
            iced::mouse::Interaction::Grab
        } else {
            iced::mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.register_handle(layout.bounds());
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            child_layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<DragHandle<'a, Message>> for Element<'a, Message> {
    fn from(widget: DragHandle<'a, Message>) -> Self {
        Self::new(widget)
    }
}

/// Marks any child subtree as a drop target inside an enclosing [`DndContext`].
pub struct Droppable<'a, Message> {
    id: String,
    disabled: bool,
    accepts: Vec<String>,
    data: DragData,
    on_drop: Option<DragEndCb<'a, Message>>,
    child: Element<'a, Message>,
}

impl<'a, Message> Droppable<'a, Message> {
    pub fn new(id: impl Into<String>, child: impl Into<Element<'a, Message>>) -> Self {
        Self {
            id: id.into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
            child: child.into(),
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
        F: Fn(DragEndEvent) -> Message + 'a,
    {
        self.on_drop = Some(Box::new(cb));
        self
    }

    fn register_bounds(&self, bounds: Rectangle) {
        if let Some(ctx) = current_context() {
            let mut data = self.data.clone();
            if data.container.is_none() {
                data.container = current_sortable_id();
            }
            let node = DroppableNode::new(self.id.clone(), rect_from_iced(bounds))
                .disabled(self.disabled)
                .accepts(self.accepts.clone())
                .with_data(data);
            ctx.borrow_mut().engine.register_droppable(node);
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Droppable<'_, Message> {
    fn size(&self) -> IcedSize<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> IcedSize<Length> {
        self.child.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        let child_node = self
            .child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        wrap_child_node(child_node)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.register_bounds(layout.bounds());
        if let Some(on_drop) = &self.on_drop
            && let Some(ctx) = current_context()
        {
            let matched = ctx
                .borrow()
                .last_end
                .as_ref()
                .filter(|e| e.over_id.as_deref() == Some(self.id.as_str()))
                .cloned();
            if let Some(ev) = matched {
                shell.publish(on_drop(ev));
            }
        }
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().update(
            &mut tree.children[0],
            event,
            child_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget().mouse_interaction(
            &tree.children[0],
            child_layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.register_bounds(layout.bounds());
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            child_layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<Droppable<'a, Message>> for Element<'a, Message> {
    fn from(widget: Droppable<'a, Message>) -> Self {
        Self::new(widget)
    }
}

/// Declares an ordered sortable container & sorting strategy for descendant [`SortableItem`]s.
pub struct SortableContext<'a, Message> {
    id: String,
    items: Vec<String>,
    strategy: BuiltinSortingStrategy,
    child: Element<'a, Message>,
}

impl<'a, Message> SortableContext<'a, Message> {
    pub fn new(
        id: impl Into<String>,
        items: Vec<String>,
        child: impl Into<Element<'a, Message>>,
    ) -> Self {
        Self {
            id: id.into(),
            items,
            strategy: BuiltinSortingStrategy::VerticalList,
            child: child.into(),
        }
    }

    pub fn strategy(mut self, strategy: BuiltinSortingStrategy) -> Self {
        self.strategy = strategy;
        self
    }

    fn register_sortable(&self) {
        if let Some(ctx) = current_context() {
            ctx.borrow_mut()
                .engine
                .register_sortable(SortableContainer::new(
                    self.id.clone(),
                    self.items.clone(),
                    self.strategy,
                ));
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for SortableContext<'_, Message> {
    fn size(&self) -> IcedSize<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> IcedSize<Length> {
        self.child.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        self.register_sortable();
        with_sortable_scope(self.id.clone(), || {
            let child_node =
                self.child
                    .as_widget_mut()
                    .layout(&mut tree.children[0], renderer, limits);
            wrap_child_node(child_node)
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.register_sortable();
        let child_layout = layout.children().next().unwrap_or(layout);
        with_sortable_scope(self.id.clone(), || {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        let child_layout = layout.children().next().unwrap_or(layout);
        with_sortable_scope(self.id.clone(), || {
            self.child.as_widget().mouse_interaction(
                &tree.children[0],
                child_layout,
                cursor,
                viewport,
                renderer,
            )
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.register_sortable();
        let child_layout = layout.children().next().unwrap_or(layout);
        with_sortable_scope(self.id.clone(), || {
            self.child.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let child_layout = layout.children().next().unwrap_or(layout);
        with_sortable_scope(self.id.clone(), || {
            self.child.as_widget_mut().overlay(
                &mut tree.children[0],
                child_layout,
                renderer,
                viewport,
                translation,
            )
        })
    }
}

impl<'a, Message: 'a> From<SortableContext<'a, Message>> for Element<'a, Message> {
    fn from(widget: SortableContext<'a, Message>) -> Self {
        Self::new(widget)
    }
}

/// Composes [`Draggable`] + [`Droppable`] for an item participating in a [`SortableContext`].
pub struct SortableItem<'a, Message> {
    inner: Droppable<'a, Message>,
}

impl<'a, Message: 'a> SortableItem<'a, Message> {
    pub fn new(id: impl Into<String>, child: impl Into<Element<'a, Message>>) -> Self {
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
        child: impl Into<Element<'a, Message>>,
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

impl<'a, Message: 'a> From<SortableItem<'a, Message>> for Element<'a, Message> {
    fn from(item: SortableItem<'a, Message>) -> Self {
        item.inner.into()
    }
}

/// Floating portal overlay rendering a dragged preview above all sibling & scroll layers.
pub struct DragOverlay<'a, Message> {
    child: Element<'a, Message>,
}

impl<'a, Message> DragOverlay<'a, Message> {
    pub fn new(child: impl Into<Element<'a, Message>>) -> Self {
        Self {
            child: child.into(),
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for DragOverlay<'_, Message> {
    fn size(&self) -> IcedSize<Length> {
        IcedSize::new(Length::Shrink, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &iced::Renderer, _limits: &Limits) -> Node {
        if let Some(ctx) = current_context() {
            ctx.borrow_mut().engine.mark_overlay_present();
        }
        // Reserve zero space in normal flow; the preview renders in `overlay()`.
        Node::new(IcedSize::ZERO)
    }

    fn draw(
        &self,
        _tree: &Tree,
        _renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: iced::mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        if let Some(ctx) = current_context() {
            ctx.borrow_mut().engine.mark_overlay_present();
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        _layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        _translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let ctx = current_context()?;
        let position = ctx.borrow().engine.overlay_position()?;
        Some(overlay::Element::new(Box::new(DragOverlayLayer {
            content: &mut self.child,
            tree: &mut tree.children[0],
            position: IcedPoint::new(position.x, position.y),
        })))
    }
}

impl<'a, Message: 'a> From<DragOverlay<'a, Message>> for Element<'a, Message> {
    fn from(widget: DragOverlay<'a, Message>) -> Self {
        Self::new(widget)
    }
}

struct DragOverlayLayer<'a, 'b, Message> {
    content: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    position: IcedPoint,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer>
    for DragOverlayLayer<'_, '_, Message>
{
    fn layout(&mut self, renderer: &iced::Renderer, bounds: IcedSize) -> Node {
        let limits = Limits::new(IcedSize::ZERO, bounds);
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        node.move_to(self.position)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
    ) {
        let vp = layout.bounds();
        self.content
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &vp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensor::PointerSensorConfig;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn iced_dnd_context_persists_and_diffs_config_in_widget_tree() {
        let root: Element<'_, String> = DndContext::new("board", iced::widget::text("Body"))
            .sensors(vec![SensorConfig::Pointer(
                PointerSensorConfig::with_distance(6.0),
            )])
            .collision(BuiltinCollision::ClosestCorners)
            .modifiers(vec![BuiltinModifier::RestrictToVerticalAxis])
            .into();

        let mut tree = Tree::new(&root);
        let shared = Rc::clone(tree.state.downcast_ref::<SharedContext>());
        {
            let st = shared.borrow();
            assert_eq!(st.engine.config().id, "board");
            assert_eq!(
                st.engine.config().collision,
                BuiltinCollision::ClosestCorners
            );
            assert_eq!(
                st.engine.config().modifiers,
                vec![BuiltinModifier::RestrictToVerticalAxis]
            );
        }

        // Start a drag and diff with updated config; active drag state must survive widget diffing.
        {
            let mut st = shared.borrow_mut();
            st.engine
                .register_draggable(DraggableNode::new("c1", Rect::new(0.0, 0.0, 40.0, 40.0)));
            let down = st.engine.on_pointer_down(Point::new(10.0, 10.0), 0);
            assert!(down.is_empty());
            let moved = st.engine.on_pointer_move(Point::new(20.0, 10.0), 16);
            assert!(!moved.is_empty());
            assert_eq!(st.engine.active_id(), Some("c1"));
        }

        let updated: Element<'_, String> = DndContext::new("board", iced::widget::text("Body"))
            .collision(BuiltinCollision::PointerWithin)
            .into();
        updated.as_widget().diff(&mut tree);
        let st = shared.borrow();
        assert_eq!(
            st.engine.config().collision,
            BuiltinCollision::PointerWithin
        );
        assert_eq!(st.engine.active_id(), Some("c1"));
    }

    #[test]
    fn iced_scoped_stacks_register_nodes_and_unwind_cleanly_on_panic() {
        let ctx: SharedContext = Rc::new(RefCell::new(IcedDndState::new(DndConfig::new("arena"))));
        let sortable =
            SortableContext::<String>::new("todo", vec!["t1".into()], iced::widget::text("x"))
                .strategy(BuiltinSortingStrategy::HorizontalList);
        let draggable = Draggable::<String>::new("t1", iced::widget::text("x"))
            .handle_only(true)
            .dragging_opacity(2.5);
        assert_eq!(draggable.dragging_opacity, 1.0);
        assert_eq!(
            Draggable::<String>::new("t2", iced::widget::text("x"))
                .dragging_opacity(-0.5)
                .dragging_opacity,
            0.0
        );

        let active_handle = DragHandle::<String>::new(iced::widget::text("::"));
        let disabled_handle = DragHandle::<String>::new(iced::widget::text("::")).disabled(true);
        let droppable =
            Droppable::<String>::new("zone", iced::widget::text("z")).accepts(vec!["card".into()]);

        with_context(Rc::clone(&ctx), || {
            sortable.register_sortable();
            with_sortable_scope("todo".to_string(), || {
                draggable.register_bounds(Rectangle {
                    x: 10.0,
                    y: 20.0,
                    width: 100.0,
                    height: 40.0,
                });
                with_draggable_scope("t1".to_string(), || {
                    active_handle.register_handle(Rectangle {
                        x: 12.0,
                        y: 22.0,
                        width: 16.0,
                        height: 16.0,
                    });
                    disabled_handle.register_handle(Rectangle {
                        x: 50.0,
                        y: 22.0,
                        width: 16.0,
                        height: 16.0,
                    });
                });
                droppable.register_bounds(Rectangle {
                    x: 200.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                });
            });
        });

        {
            let st = ctx.borrow();
            assert_eq!(st.engine.sortables().len(), 1);
            assert_eq!(st.engine.draggables().len(), 1);
            assert_eq!(
                st.engine.draggables()[0].data.container.as_deref(),
                Some("todo")
            );
            assert_eq!(
                st.engine.draggables()[0].handle_rects,
                vec![Rect::new(12.0, 22.0, 16.0, 16.0)]
            );
            assert_eq!(st.engine.droppables()[0].accepts, vec!["card".to_string()]);
        }

        let res = catch_unwind(AssertUnwindSafe(|| {
            with_context(Rc::clone(&ctx), || {
                with_sortable_scope("todo".into(), || {
                    with_draggable_scope("t1".into(), || panic!("simulated draw panic"));
                });
            });
        }));
        assert!(res.is_err());
        assert!(current_context().is_none());
        assert!(current_sortable_id().is_none());
        assert!(current_draggable_id().is_none());
    }

    #[test]
    fn iced_key_and_geometry_mapping_covers_supported_and_unsupported_inputs() {
        assert_eq!(
            map_named_key(&Key::Named(Named::Space)),
            Some(KeyboardKey::Space)
        );
        assert_eq!(
            map_named_key(&Key::Named(Named::Enter)),
            Some(KeyboardKey::Enter)
        );
        assert_eq!(
            map_named_key(&Key::Named(Named::Escape)),
            Some(KeyboardKey::Escape)
        );
        assert_eq!(
            map_named_key(&Key::Named(Named::ArrowUp)),
            Some(KeyboardKey::ArrowUp)
        );
        assert_eq!(
            map_named_key(&Key::Named(Named::ArrowDown)),
            Some(KeyboardKey::ArrowDown)
        );
        assert_eq!(
            map_named_key(&Key::Named(Named::ArrowLeft)),
            Some(KeyboardKey::ArrowLeft)
        );
        assert_eq!(
            map_named_key(&Key::Named(Named::ArrowRight)),
            Some(KeyboardKey::ArrowRight)
        );
        assert_eq!(map_named_key(&Key::Named(Named::Tab)), None);
        assert_eq!(
            rect_from_iced(Rectangle {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            }),
            Rect::new(1.0, 2.0, 3.0, 4.0)
        );
        assert_eq!(
            point_from_iced(IcedPoint::new(5.5, 6.5)),
            Point::new(5.5, 6.5)
        );
    }

    #[test]
    fn iced_button_released_with_unavailable_cursor_cancels_instead_of_dropping_at_origin() {
        let mut st = IcedDndState::new(DndConfig::new("board"));
        // Place a droppable squarely at the window origin (0, 0) that would catch any teleported drop.
        st.engine.register_droppable(DroppableNode::new(
            "origin-zone",
            Rect::new(0.0, 0.0, 60.0, 60.0),
        ));
        st.engine.register_draggable(DraggableNode::new(
            "card-1",
            Rect::new(120.0, 120.0, 50.0, 50.0),
        ));

        let now = st.epoch;
        let press = Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
        let start = st.handle_event(
            &press,
            iced::mouse::Cursor::Available(IcedPoint::new(130.0, 130.0)),
            now,
        );
        assert!(start.capture);
        assert_eq!(st.engine.active_id(), Some("card-1"));

        // Release outside the window (Cursor::Unavailable): must cancel with PointerLost, NOT drop at (0, 0).
        let release = Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        ));
        let outcome = st.handle_event(&release, iced::mouse::Cursor::Unavailable, now);
        assert!(outcome.capture);
        assert!(st.engine.active().is_none());
        assert_eq!(outcome.events.len(), 1);
        assert!(matches!(
            &outcome.events[0],
            DndEvent::Cancel(ev)
                if ev.active_id == "card-1" && ev.reason == DragCancelReason::PointerLost
        ));

        // Release inside the window over "origin-zone" DOES still drop onto "origin-zone".
        let _ = st.handle_event(
            &press,
            iced::mouse::Cursor::Available(IcedPoint::new(130.0, 130.0)),
            now,
        );
        let drop_outcome = st.handle_event(
            &release,
            iced::mouse::Cursor::Available(IcedPoint::new(20.0, 20.0)),
            now,
        );
        assert!(drop_outcome.capture);
        assert!(drop_outcome.events.iter().any(|ev| matches!(
            ev,
            DndEvent::End(end) if end.active_id == "card-1" && end.over_id.as_deref() == Some("origin-zone")
        )));
    }

    #[test]
    fn iced_on_drop_fires_before_on_drag_end() {
        let ctx: Element<'_, String> = DndContext::new(
            "board",
            Droppable::new("zone-b", iced::widget::text("Zone B"))
                .on_drop(|ev| format!("drop:{}:{}", ev.active_id, ev.over_id.unwrap_or_default())),
        )
        .sensors(vec![SensorConfig::Pointer(
            crate::sensor::PointerSensorConfig::with_distance(0.0),
        )])
        .on_drag_end(|ev| format!("end:{}:{}", ev.active_id, ev.over_id.unwrap_or_default()))
        .into();

        let tree = Tree::new(&ctx);
        let shared = Rc::clone(tree.state.downcast_ref::<SharedContext>());
        {
            let mut st = shared.borrow_mut();
            st.engine.register_draggable(DraggableNode::new(
                "card-1",
                Rect::new(0.0, 0.0, 50.0, 50.0),
            ));
            st.engine.register_droppable(DroppableNode::new(
                "zone-b",
                Rect::new(100.0, 0.0, 80.0, 80.0),
            ));
            let now = st.epoch;
            let press = Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
            let _ = st.handle_event(
                &press,
                iced::mouse::Cursor::Available(IcedPoint::new(10.0, 10.0)),
                now,
            );
            let mv = Event::Mouse(iced::mouse::Event::CursorMoved {
                position: IcedPoint::new(120.0, 20.0),
            });
            let _ = st.handle_event(
                &mv,
                iced::mouse::Cursor::Available(IcedPoint::new(120.0, 20.0)),
                now,
            );
        }

        // Verify dispatch_events defers End while setting last_end so child Droppable::on_drop runs first.
        let mut msgs: Vec<String> = Vec::new();
        let mut shell = Shell::new(&mut msgs);
        let widget = DndContext::new("board", iced::widget::text("Zone B"))
            .on_drag_end(|ev| format!("end:{}", ev.active_id));
        let end_ev = DragEndEvent {
            active_id: "card-1".into(),
            over_id: Some("zone-b".into()),
            active_data: DragData::default(),
            over_data: None,
            active_index: None,
            over_index: None,
            delta: crate::geometry::Delta::new(110.0, 10.0),
        };
        let deferred =
            widget.dispatch_events(vec![DndEvent::End(end_ev.clone())], &shared, &mut shell);
        assert!(
            msgs.is_empty(),
            "on_drag_end must be deferred until after child on_drop"
        );
        assert_eq!(deferred.len(), 1);
        assert_eq!(
            shared
                .borrow()
                .last_end
                .as_ref()
                .and_then(|e| e.over_id.as_deref()),
            Some("zone-b")
        );

        // Simulate child Droppable publishing on_drop before deferred on_drag_end fires.
        msgs.push(format!("drop:{}", end_ev.active_id));
        shared.borrow_mut().last_end = None;
        if let Some(cb) = &widget.on_drag_end {
            for ev in deferred {
                msgs.push(cb(ev));
            }
        }
        assert_eq!(
            msgs,
            vec!["drop:card-1".to_string(), "end:card-1".to_string()]
        );
    }

    #[test]
    fn iced_cursor_left_window_unfocused_and_escaped_viewport_release_cancel_active_and_pending_drags()
     {
        let mut st =
            IcedDndState::new(
                DndConfig::new("board").with_sensors(vec![SensorConfig::Pointer(
                    crate::sensor::PointerSensorConfig::with_delay(200, 8.0),
                )]),
            );
        st.engine
            .set_viewport_bounds(Rect::new(0.0, 0.0, 200.0, 200.0));
        st.engine.register_draggable(DraggableNode::new(
            "card-1",
            Rect::new(20.0, 20.0, 60.0, 40.0),
        ));

        let t0 = st.epoch;
        let press = Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));

        // 1. Pending delay press cancelled when window loses focus; later tick must NOT start ghost drag.
        let _ = st.handle_event(
            &press,
            iced::mouse::Cursor::Available(IcedPoint::new(30.0, 30.0)),
            t0,
        );
        assert!(st.engine.has_pending());
        let blur = Event::Window(iced::window::Event::Unfocused);
        let blur_out = st.handle_event(&blur, iced::mouse::Cursor::Unavailable, t0);
        assert!(blur_out.events.is_empty());
        assert!(!st.engine.has_pending());
        let tick = Event::Window(iced::window::Event::RedrawRequested(
            t0 + std::time::Duration::from_millis(400),
        ));
        let tick_out = st.handle_event(&tick, iced::mouse::Cursor::Unavailable, t0);
        assert!(tick_out.events.is_empty());
        assert!(st.engine.active().is_none());

        // 2. Active drag cancelled on CursorLeft with PointerLost.
        st.engine.set_config(DndConfig::new("board"));
        let _ = st.handle_event(
            &press,
            iced::mouse::Cursor::Available(IcedPoint::new(30.0, 30.0)),
            t0,
        );
        assert_eq!(st.engine.active_id(), Some("card-1"));
        let left = Event::Mouse(iced::mouse::Event::CursorLeft);
        let left_out = st.handle_event(&left, iced::mouse::Cursor::Unavailable, t0);
        assert!(left_out.capture);
        assert!(st.engine.active().is_none());
        assert!(matches!(
            left_out.events.as_slice(),
            [DndEvent::Cancel(c)] if c.active_id == "card-1" && c.reason == DragCancelReason::PointerLost
        ));

        // 3. Active drag released at Available cursor outside viewport_bounds cancels with PointerLost.
        let _ = st.handle_event(
            &press,
            iced::mouse::Cursor::Available(IcedPoint::new(30.0, 30.0)),
            t0,
        );
        assert_eq!(st.engine.active_id(), Some("card-1"));
        let release = Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        ));
        let escaped_out = st.handle_event(
            &release,
            iced::mouse::Cursor::Available(IcedPoint::new(260.0, 50.0)),
            t0,
        );
        assert!(escaped_out.capture);
        assert!(st.engine.active().is_none());
        assert!(matches!(
            escaped_out.events.as_slice(),
            [DndEvent::Cancel(c)] if c.active_id == "card-1" && c.reason == DragCancelReason::PointerLost
        ));
    }
}
