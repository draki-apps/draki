//! Declarative `draki-web-core` [`WebNode`] primitives backed by [`crate::DndEngine`].
//!
//! Annotates DOM containers with semantic `data-dnd-*` and `aria-*` attributes, mirrors the exact
//! builder API emitted by `@draki/dnd` for Iced and GPUI, persists per-context [`WebDndSession`]
//! state across re-renders in a bounded cache, and dispatches multi-event pointer/keyboard flows
//! through `draki-web-core`'s `on_*_many` handlers without fabricating synthetic drag events.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};

use draki_web_core::{WebKeyEvent, WebNode, WebNodeKind, WebPointerEvent, WebStyle, container};

use crate::collision::BuiltinCollision;
use crate::geometry::{Point, Rect};
use crate::modifier::BuiltinModifier;
use crate::sensor::{KeyboardKey, SensorConfig};
use crate::sortable::{BuiltinSortingStrategy, SortableContainer};
use crate::state::{DndConfig, DndEngine};
use crate::types::{
    AutoScrollConfig, DndEvent, DragCancelEvent, DragData, DragEndEvent, DragMoveEvent,
    DragOverEvent, DragStartEvent, DraggableNode, DroppableNode,
};

const MAX_PERSISTED_SESSIONS: usize = 64;
const MAX_PENDING_DROP_REGISTRATIONS: usize = 1024;
const INTERNAL_DROP_TOKEN_ATTR: &str = "data-dnd-internal-drop-token";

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

/// Geometry snapshot measured from the browser DOM outside of any session lock.
#[derive(Debug, Default)]
pub(crate) struct DomGeometrySnapshot {
    pub(crate) context_bounds: Option<Rect>,
    pub(crate) viewport_bounds: Option<Rect>,
    pub(crate) draggables: Vec<(String, Rect)>,
    pub(crate) handles: Vec<(String, Rect)>,
    pub(crate) droppables: Vec<(String, Rect)>,
    /// `Some(Some(id))` when DOM focus is inside a draggable, `Some(None)` when DOM focus is
    /// elsewhere (e.g. an `<input>`), and `None` when DOM focus information is unavailable.
    pub(crate) focused_draggable: Option<Option<String>>,
    pub(crate) now_ms: Option<u64>,
}

/// Stateful browser/headless session wrapper bridging [`WebPointerEvent`] and [`WebKeyEvent`]
/// inputs into a deterministic [`DndEngine`].
pub struct WebDndSession {
    engine: DndEngine,
    focused_draggable: Option<String>,
    logical_clock_ms: u64,
    tree_managed_draggables: HashSet<String>,
    tree_managed_droppables: HashSet<String>,
    tree_managed_sortables: HashSet<String>,
}

impl WebDndSession {
    pub fn new(config: DndConfig) -> Self {
        Self {
            engine: DndEngine::new(config),
            focused_draggable: None,
            logical_clock_ms: 0,
            tree_managed_draggables: HashSet::new(),
            tree_managed_droppables: HashSet::new(),
            tree_managed_sortables: HashSet::new(),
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
        self.focused_draggable = self
            .engine
            .draggables()
            .iter()
            .rev()
            .find(|d| d.hit_test_activator(pt))
            .map(|d| d.id.clone());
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

    fn has_active_or_pending_drag(&self) -> bool {
        self.engine.active().is_some() || self.engine.has_pending()
    }

    fn next_tick_ms(&mut self, measured_ms: Option<u64>) -> u64 {
        if let Some(ms) = measured_ms {
            self.logical_clock_ms = self.logical_clock_ms.max(ms);
        } else {
            self.logical_clock_ms = self.logical_clock_ms.saturating_add(16);
        }
        self.logical_clock_ms
    }

    fn sync_tree_metadata(&mut self, tree: &CollectedTreeMetadata) {
        self.engine.begin_layout_pass();
        if tree.has_overlay {
            self.engine.mark_overlay_present();
        }
        self.engine.end_layout_pass();

        let existing_draggables = self.engine.draggables().to_vec();
        let existing_droppables = self.engine.droppables().to_vec();
        let existing_sortables = self.engine.sortables().to_vec();

        let prev_drag_geom: HashMap<&str, (Rect, Vec<Rect>)> = existing_draggables
            .iter()
            .map(|d| (d.id.as_str(), (d.rect, d.handle_rects.clone())))
            .collect();
        let prev_drop_rect: HashMap<&str, Rect> = existing_droppables
            .iter()
            .map(|d| (d.id.as_str(), d.rect))
            .collect();

        let new_tree_drags: HashSet<String> =
            tree.draggables.iter().map(|d| d.id.clone()).collect();
        let new_tree_drops: HashSet<String> =
            tree.droppables.iter().map(|d| d.id.clone()).collect();
        let new_tree_sorts: HashSet<String> = tree.sortables.iter().map(|s| s.id.clone()).collect();

        self.engine.begin_measure_frame();

        for node in &existing_draggables {
            if !self.tree_managed_draggables.contains(&node.id)
                && !new_tree_drags.contains(&node.id)
            {
                self.engine.register_draggable(node.clone());
            }
        }
        for node in &existing_droppables {
            if !self.tree_managed_droppables.contains(&node.id)
                && !new_tree_drops.contains(&node.id)
            {
                self.engine.register_droppable(node.clone());
            }
        }
        for container in &existing_sortables {
            if !self.tree_managed_sortables.contains(&container.id)
                && !new_tree_sorts.contains(&container.id)
            {
                self.engine.register_sortable(container.clone());
            }
        }

        for spec in &tree.draggables {
            let (rect, handle_rects) = prev_drag_geom
                .get(spec.id.as_str())
                .cloned()
                .unwrap_or((Rect::ZERO, Vec::new()));
            let mut node = DraggableNode::new(spec.id.clone(), rect)
                .disabled(spec.disabled)
                .handle_only(spec.handle_only)
                .with_data(spec.data.clone());
            node.handle_rects = handle_rects;
            self.engine.register_draggable(node);
        }
        for spec in &tree.droppables {
            let rect = prev_drop_rect
                .get(spec.id.as_str())
                .copied()
                .unwrap_or(Rect::ZERO);
            let node = DroppableNode::new(spec.id.clone(), rect)
                .disabled(spec.disabled)
                .accepts(spec.accepts.clone())
                .with_data(spec.data.clone());
            self.engine.register_droppable(node);
        }
        for container in &tree.sortables {
            self.engine.register_sortable(container.clone());
        }

        self.tree_managed_draggables = new_tree_drags;
        self.tree_managed_droppables = new_tree_drops;
        self.tree_managed_sortables = new_tree_sorts;
    }

    pub(crate) fn apply_dom_geometry(&mut self, geom: DomGeometrySnapshot) {
        if let Some(bounds) = geom.context_bounds {
            self.engine.set_context_bounds(bounds);
        }
        if let Some(bounds) = geom.viewport_bounds {
            self.engine.set_viewport_bounds(bounds);
        }
        if let Some(focused_from_dom) = geom.focused_draggable
            && self.engine.active().is_none()
        {
            self.focused_draggable = focused_from_dom;
        }

        if geom.draggables.is_empty() && geom.droppables.is_empty() && geom.handles.is_empty() {
            return;
        }

        let mut draggables = self.engine.draggables().to_vec();
        let mut droppables = self.engine.droppables().to_vec();
        let sortables = self.engine.sortables().to_vec();

        let mut cleared_handles: HashSet<&str> = HashSet::new();
        for (id, rect) in &geom.draggables {
            cleared_handles.insert(id.as_str());
            if let Some(existing) = draggables.iter_mut().find(|d| d.id == *id) {
                existing.rect = *rect;
                existing.handle_rects.clear();
            } else {
                draggables.push(DraggableNode::new(id.clone(), *rect));
            }
        }

        for (owner_id, rect) in &geom.handles {
            if let Some(existing) = draggables.iter_mut().find(|d| d.id == *owner_id) {
                if cleared_handles.insert(owner_id.as_str()) {
                    existing.handle_rects.clear();
                }
                existing.handle_rects.push(*rect);
            }
        }

        for (id, rect) in &geom.droppables {
            if let Some(existing) = droppables.iter_mut().find(|d| d.id == *id) {
                existing.rect = *rect;
            } else {
                droppables.push(DroppableNode::new(id.clone(), *rect));
            }
        }

        self.engine.begin_measure_frame();
        for node in draggables {
            self.engine.register_draggable(node);
        }
        for node in droppables {
            self.engine.register_droppable(node);
        }
        for container in sortables {
            self.engine.register_sortable(container);
        }
    }
}

struct SessionCacheEntry {
    session: Arc<Mutex<WebDndSession>>,
    last_used: u64,
}

struct WebDndSessionCache {
    capacity: usize,
    access_seq: u64,
    entries: HashMap<String, SessionCacheEntry>,
}

impl WebDndSessionCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            access_seq: 0,
            entries: HashMap::new(),
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.access_seq = self.access_seq.wrapping_add(1);
        self.access_seq
    }

    fn get_or_create(&mut self, config: &DndConfig) -> Arc<Mutex<WebDndSession>> {
        let seq = self.next_seq();
        if let Some(entry) = self.entries.get_mut(&config.id) {
            entry.last_used = seq;
            return Arc::clone(&entry.session);
        }

        while self.entries.len() >= self.capacity {
            let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.entries.remove(&evict_key);
        }

        let session = Arc::new(Mutex::new(WebDndSession::new(config.clone())));
        self.entries.insert(
            config.id.clone(),
            SessionCacheEntry {
                session: Arc::clone(&session),
                last_used: seq,
            },
        );
        session
    }

    fn get(&mut self, context_id: &str) -> Option<Arc<Mutex<WebDndSession>>> {
        let seq = self.next_seq();
        let entry = self.entries.get_mut(context_id)?;
        entry.last_used = seq;
        Some(Arc::clone(&entry.session))
    }

    fn remove(&mut self, context_id: &str) -> bool {
        self.entries.remove(context_id).is_some()
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

static WEB_DND_SESSIONS: LazyLock<Mutex<WebDndSessionCache>> =
    LazyLock::new(|| Mutex::new(WebDndSessionCache::new(MAX_PERSISTED_SESSIONS)));

fn persisted_session_for(config: &DndConfig) -> Arc<Mutex<WebDndSession>> {
    let mut cache = WEB_DND_SESSIONS
        .lock()
        .expect("web dnd session registry mutex poisoned");
    cache.get_or_create(config)
}

/// Returns the persisted [`WebDndSession`] for `context_id` if one has been created.
pub fn web_dnd_session(context_id: &str) -> Option<Arc<Mutex<WebDndSession>>> {
    let mut cache = WEB_DND_SESSIONS
        .lock()
        .expect("web dnd session registry mutex poisoned");
    cache.get(context_id)
}

/// Removes the persisted [`WebDndSession`] for `context_id` from the registry.
pub fn remove_web_dnd_session(context_id: &str) -> bool {
    let mut cache = WEB_DND_SESSIONS
        .lock()
        .expect("web dnd session registry mutex poisoned");
    cache.remove(context_id)
}

/// Clears every persisted [`WebDndSession`] from the registry.
pub fn clear_web_dnd_sessions() {
    let mut cache = WEB_DND_SESSIONS
        .lock()
        .expect("web dnd session registry mutex poisoned");
    cache.clear();
}

#[derive(Clone)]
enum SessionHandle {
    Registry(Arc<Mutex<WebDndSession>>),
    Explicit(Rc<RefCell<WebDndSession>>),
}

impl SessionHandle {
    fn with_mut<R>(&self, f: impl FnOnce(&mut WebDndSession) -> R) -> R {
        match self {
            Self::Registry(arc) => {
                let mut guard = arc.lock().expect("web dnd session mutex poisoned");
                f(&mut guard)
            }
            Self::Explicit(rc) => {
                let mut guard = rc.borrow_mut();
                f(&mut guard)
            }
        }
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn escape_css_attr_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\0' => out.push_str("\\fffd "),
            c if c.is_control() => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\{:x} ", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
fn rect_from_dom_rect(dom_rect: &web_sys::DomRect) -> Rect {
    Rect::new(
        dom_rect.left() as f32,
        dom_rect.top() as f32,
        dom_rect.width() as f32,
        dom_rect.height() as f32,
    )
}

#[cfg(target_arch = "wasm32")]
fn is_owned_by_context(el: &web_sys::Element, context_el: &web_sys::Element) -> bool {
    el.closest("[data-dnd-context]")
        .ok()
        .flatten()
        .is_some_and(|nearest| nearest == *context_el)
}

#[cfg(target_arch = "wasm32")]
fn is_editable_element(el: &web_sys::Element) -> bool {
    use wasm_bindgen::JsCast as _;

    let tag = el.tag_name();
    tag.eq_ignore_ascii_case("input")
        || tag.eq_ignore_ascii_case("textarea")
        || tag.eq_ignore_ascii_case("select")
        || el
            .dyn_ref::<web_sys::HtmlElement>()
            .is_some_and(|html| html.is_content_editable())
}

#[cfg(target_arch = "wasm32")]
fn measure_dom_geometry(context_id: &str) -> Option<DomGeometrySnapshot> {
    use wasm_bindgen::JsCast as _;

    let window = web_sys::window()?;
    let document = window.document()?;
    let selector = format!(
        "[data-dnd-context=\"{}\"]",
        escape_css_attr_value(context_id)
    );
    let context_el = document.query_selector(&selector).ok().flatten()?;

    let context_bounds = Some(rect_from_dom_rect(&context_el.get_bounding_client_rect()));
    let viewport_bounds = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .zip(window.inner_height().ok().and_then(|v| v.as_f64()))
        .map(|(w, h)| Rect::new(0.0, 0.0, w as f32, h as f32));
    let now_ms = window.performance().map(|perf| perf.now().max(0.0) as u64);

    let mut draggables = Vec::new();
    if let Ok(nodes) = context_el.query_selector_all("[data-dnd-draggable]") {
        for idx in 0..nodes.length() {
            let Some(el) = nodes
                .item(idx)
                .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
            else {
                continue;
            };
            if !is_owned_by_context(&el, &context_el) {
                continue;
            }
            if let Some(id) = el.get_attribute("data-dnd-draggable") {
                draggables.push((id, rect_from_dom_rect(&el.get_bounding_client_rect())));
            }
        }
    }

    let mut handles = Vec::new();
    if let Ok(nodes) = context_el.query_selector_all("[data-dnd-handle]") {
        for idx in 0..nodes.length() {
            let Some(el) = nodes
                .item(idx)
                .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
            else {
                continue;
            };
            if !is_owned_by_context(&el, &context_el) {
                continue;
            }
            if el.get_attribute("aria-disabled").as_deref() == Some("true") {
                continue;
            }
            let Some(owner_el) = el.closest("[data-dnd-draggable]").ok().flatten() else {
                continue;
            };
            if !is_owned_by_context(&owner_el, &context_el) {
                continue;
            }
            if let Some(owner_id) = owner_el.get_attribute("data-dnd-draggable") {
                handles.push((owner_id, rect_from_dom_rect(&el.get_bounding_client_rect())));
            }
        }
    }

    let mut droppables = Vec::new();
    if let Ok(nodes) = context_el.query_selector_all("[data-dnd-droppable]") {
        for idx in 0..nodes.length() {
            let Some(el) = nodes
                .item(idx)
                .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
            else {
                continue;
            };
            if !is_owned_by_context(&el, &context_el) {
                continue;
            }
            if let Some(id) = el.get_attribute("data-dnd-droppable") {
                droppables.push((id, rect_from_dom_rect(&el.get_bounding_client_rect())));
            }
        }
    }

    let focused_draggable = Some(document.active_element().and_then(|active| {
        if !is_owned_by_context(&active, &context_el) || is_editable_element(&active) {
            return None;
        }
        let draggable_el = active.closest("[data-dnd-draggable]").ok().flatten()?;
        if !is_owned_by_context(&draggable_el, &context_el) {
            return None;
        }
        draggable_el.get_attribute("data-dnd-draggable")
    }));

    Some(DomGeometrySnapshot {
        context_bounds,
        viewport_bounds,
        draggables,
        handles,
        droppables,
        focused_draggable,
        now_ms,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn measure_dom_geometry(_context_id: &str) -> Option<DomGeometrySnapshot> {
    None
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

fn parse_sorting_strategy(raw: Option<&str>) -> BuiltinSortingStrategy {
    match raw {
        Some("horizontal_list") => BuiltinSortingStrategy::HorizontalList,
        Some("rect_sorting") => BuiltinSortingStrategy::RectSorting,
        Some("grid_sorting") => BuiltinSortingStrategy::GridSorting,
        _ => BuiltinSortingStrategy::VerticalList,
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

fn parse_drag_data_attrs(attrs: &BTreeMap<String, String>) -> DragData {
    let mut data = DragData::default();
    if let Some(group) = attrs.get("data-dnd-group") {
        data.group = Some(group.clone());
    }
    if let Some(container_id) = attrs.get("data-dnd-container") {
        data.container = Some(container_id.clone());
    }
    if let Some(index) = attrs
        .get("data-dnd-index")
        .and_then(|raw| raw.parse::<usize>().ok())
    {
        data.index = Some(index);
    }
    for (key, value) in attrs {
        if let Some(attr_key) = key.strip_prefix("data-dnd-attr-") {
            data.attrs.insert(attr_key.to_string(), value.clone());
        }
    }
    data
}

fn pointer_drag_style() -> WebStyle {
    WebStyle::new()
        .cursor("grab")
        .custom_prop("touch-action", "none")
        .custom_prop("user-select", "none")
}

type DragStartCb<M> = Rc<dyn Fn(DragStartEvent) -> M>;
type DragMoveCb<M> = Rc<dyn Fn(DragMoveEvent) -> M>;
type DragOverCb<M> = Rc<dyn Fn(DragOverEvent) -> M>;
type DragEndCb<M> = Rc<dyn Fn(DragEndEvent) -> M>;
type DragCancelCb<M> = Rc<dyn Fn(DragCancelEvent) -> M>;

struct PendingDroppableRegistration<M> {
    id: String,
    disabled: bool,
    accepts: Vec<String>,
    data: DragData,
    on_drop: Option<DragEndCb<M>>,
}

struct PendingSlot {
    id: String,
    mounted: bool,
    value: Box<dyn Any>,
}

struct PendingDropStore {
    next_token: u64,
    entries: BTreeMap<u64, PendingSlot>,
}

impl PendingDropStore {
    const fn new() -> Self {
        Self {
            next_token: 0,
            entries: BTreeMap::new(),
        }
    }

    fn insert<M: 'static>(&mut self, reg: PendingDroppableRegistration<M>) -> u64 {
        let id = reg.id.clone();
        for slot in self.entries.values_mut() {
            if slot.id == id {
                slot.mounted = false;
            }
        }
        self.evict_to_fit();
        self.next_token = self.next_token.wrapping_add(1);
        let token = self.next_token;
        self.entries.insert(
            token,
            PendingSlot {
                id,
                mounted: true,
                value: Box::new(reg),
            },
        );
        token
    }

    /// Prefer dropping registrations whose nodes are gone. Mounted droppables stay until the
    /// store has no unmounted entries left to prune.
    fn evict_to_fit(&mut self) {
        while self.entries.len() >= MAX_PENDING_DROP_REGISTRATIONS {
            if let Some(token) = self
                .entries
                .iter()
                .find(|(_, slot)| !slot.mounted)
                .map(|(token, _)| *token)
            {
                self.entries.remove(&token);
                continue;
            }
            let _ = self.entries.pop_first();
        }
    }

    #[cfg(test)]
    fn mark_unmounted(&mut self, token: u64) {
        if let Some(slot) = self.entries.get_mut(&token) {
            slot.mounted = false;
        }
    }

    fn take<M: 'static>(&mut self, token: u64) -> Option<PendingDroppableRegistration<M>> {
        let slot = self.entries.remove(&token)?;
        slot.value
            .downcast::<PendingDroppableRegistration<M>>()
            .ok()
            .map(|boxed| *boxed)
    }
}

thread_local! {
    static PENDING_DROP_STORE: RefCell<PendingDropStore> = const { RefCell::new(PendingDropStore::new()) };
}

struct TreeDraggableSpec {
    id: String,
    disabled: bool,
    handle_only: bool,
    data: DragData,
}

struct TreeDroppableSpec {
    id: String,
    disabled: bool,
    accepts: Vec<String>,
    data: DragData,
}

#[derive(Default)]
struct CollectedTreeMetadata {
    draggables: Vec<TreeDraggableSpec>,
    droppables: Vec<TreeDroppableSpec>,
    sortables: Vec<SortableContainer>,
    has_overlay: bool,
}

struct DropTargetHandler<M> {
    disabled: bool,
    accepts: Vec<String>,
    on_drop: DragEndCb<M>,
}

impl<M> DropTargetHandler<M> {
    fn accepts_draggable(&self, active_data: &DragData) -> bool {
        if self.disabled {
            return false;
        }
        if self.accepts.is_empty() {
            return true;
        }
        active_data
            .group
            .as_ref()
            .is_some_and(|group| self.accepts.iter().any(|allowed| allowed == group))
    }
}

struct WebDndCallbacks<M> {
    on_drag_start: Option<DragStartCb<M>>,
    on_drag_move: Option<DragMoveCb<M>>,
    on_drag_over: Option<DragOverCb<M>>,
    on_drag_end: Option<DragEndCb<M>>,
    on_drag_cancel: Option<DragCancelCb<M>>,
    drop_handlers: HashMap<String, DropTargetHandler<M>>,
}

impl<M> WebDndCallbacks<M> {
    fn dispatch(&self, events: Vec<DndEvent>) -> Vec<M> {
        let mut messages = Vec::new();
        for event in events {
            match event {
                DndEvent::Start(ev) => {
                    if let Some(cb) = &self.on_drag_start {
                        messages.push(cb(ev));
                    }
                }
                DndEvent::Move(ev) => {
                    if let Some(cb) = &self.on_drag_move {
                        messages.push(cb(ev));
                    }
                }
                DndEvent::Over(ev) => {
                    if let Some(cb) = &self.on_drag_over {
                        messages.push(cb(ev));
                    }
                }
                DndEvent::End(ev) => {
                    if let Some(over_id) = ev.over_id.as_deref()
                        && let Some(target) = self.drop_handlers.get(over_id)
                        && target.accepts_draggable(&ev.active_data)
                    {
                        messages.push((target.on_drop)(ev.clone()));
                    }
                    if let Some(cb) = &self.on_drag_end {
                        messages.push(cb(ev));
                    }
                }
                DndEvent::Cancel(ev) => {
                    if let Some(cb) = &self.on_drag_cancel {
                        messages.push(cb(ev));
                    }
                }
            }
        }
        messages
    }
}

fn collect_tree_metadata<M: 'static>(
    node: &mut WebNode<M>,
    current_sortable_id: Option<&str>,
    collected: &mut CollectedTreeMetadata,
    drop_handlers: &mut HashMap<String, DropTargetHandler<M>>,
) {
    // Nested DndContext subtrees own their own sessions and drop handlers.
    if node.attrs.contains_key("data-dnd-context") {
        return;
    }

    if node.attrs.get("data-dnd-overlay").map(String::as_str) == Some("true") {
        collected.has_overlay = true;
    }

    let mut next_sortable: Option<String> = None;
    if let Some(sortable_id) = node.attrs.get("data-dnd-sortable-context").cloned() {
        let items = node
            .attrs
            .get("data-dnd-sortable-items")
            .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
            .unwrap_or_default();
        let strategy = parse_sorting_strategy(
            node.attrs
                .get("data-dnd-sorting-strategy")
                .map(String::as_str),
        );
        collected
            .sortables
            .push(SortableContainer::new(sortable_id.clone(), items, strategy));
        next_sortable = Some(sortable_id);
    }

    let effective_sortable = next_sortable.as_deref().or(current_sortable_id);

    if let Some(draggable_id) = node.attrs.get("data-dnd-draggable").cloned() {
        let disabled = node.attrs.get("aria-disabled").map(String::as_str) == Some("true");
        let handle_only =
            node.attrs.get("data-dnd-handle-only").map(String::as_str) == Some("true");
        let mut data = parse_drag_data_attrs(&node.attrs);
        if data.container.is_none() {
            data.container = effective_sortable.map(ToString::to_string);
        }
        collected.draggables.push(TreeDraggableSpec {
            id: draggable_id,
            disabled,
            handle_only,
            data,
        });
    }

    // Always strip the internal staging token so it never leaks into rendered HTML.
    let staged_drop = node
        .attrs
        .remove(INTERNAL_DROP_TOKEN_ATTR)
        .and_then(|raw| raw.parse::<u64>().ok())
        .and_then(|token| PENDING_DROP_STORE.with(|store| store.borrow_mut().take::<M>(token)));

    if let Some(mut reg) = staged_drop {
        if reg.data.container.is_none() {
            reg.data.container = effective_sortable.map(ToString::to_string);
        }
        if let Some(on_drop) = reg.on_drop {
            drop_handlers.insert(
                reg.id.clone(),
                DropTargetHandler {
                    disabled: reg.disabled,
                    accepts: reg.accepts.clone(),
                    on_drop,
                },
            );
        }
        collected.droppables.push(TreeDroppableSpec {
            id: reg.id,
            disabled: reg.disabled,
            accepts: reg.accepts,
            data: reg.data,
        });
    } else if let Some(droppable_id) = node.attrs.get("data-dnd-droppable").cloned() {
        let disabled = node.attrs.get("aria-disabled").map(String::as_str) == Some("true");
        let accepts = node
            .attrs
            .get("data-dnd-accepts")
            .map(|raw| {
                raw.split(',')
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mut data = parse_drag_data_attrs(&node.attrs);
        if data.container.is_none() {
            data.container = effective_sortable.map(ToString::to_string);
        }
        collected.droppables.push(TreeDroppableSpec {
            id: droppable_id,
            disabled,
            accepts,
            data,
        });
    }

    match &mut node.kind {
        WebNodeKind::Fragment(children)
        | WebNodeKind::Element { children, .. }
        | WebNodeKind::Portal { children, .. } => {
            for child in children {
                collect_tree_metadata(child, effective_sortable, collected, drop_handlers);
            }
        }
        WebNodeKind::Motion { child, .. } => {
            collect_tree_metadata(child, effective_sortable, collected, drop_handlers);
        }
        _ => {}
    }
}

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

    pub fn into_web_node(mut self) -> WebNode<M> {
        let context_id = self.config.id.clone();
        let collision_name = collision_attr_name(self.config.collision);
        let auto_scroll_enabled = self.config.auto_scroll.enabled;

        let mut collected = CollectedTreeMetadata::default();
        let mut drop_handlers = HashMap::new();
        collect_tree_metadata(&mut self.child, None, &mut collected, &mut drop_handlers);

        let session = match self.session {
            Some(explicit) => SessionHandle::Explicit(explicit),
            None => SessionHandle::Registry(persisted_session_for(&self.config)),
        };

        let config = self.config;
        session.with_mut(|st| {
            st.engine_mut().set_config(config);
            st.sync_tree_metadata(&collected);
        });

        let callbacks = Rc::new(WebDndCallbacks {
            on_drag_start: self.on_drag_start,
            on_drag_move: self.on_drag_move,
            on_drag_over: self.on_drag_over,
            on_drag_end: self.on_drag_end,
            on_drag_cancel: self.on_drag_cancel,
            drop_handlers,
        });

        let mut node = container(self.child)
            .data("dnd-context", context_id.clone())
            .data("dnd-collision", collision_name)
            .role("region")
            .aria("roledescription", "drag and drop context");

        if auto_scroll_enabled {
            node = node.data("dnd-auto-scroll", "true");
        }

        let down_session = session.clone();
        let down_callbacks = Rc::clone(&callbacks);
        let down_ctx = context_id.clone();
        node = node.on_pointer_down_many(move |ev: WebPointerEvent| {
            if ev.button != 0 {
                return Vec::new();
            }
            // Measure DOM geometry before locking the session so DOM calls never run under a lock.
            let dom_geom = measure_dom_geometry(&down_ctx);
            let events = down_session.with_mut(|st| {
                let measured_ms = dom_geom.as_ref().and_then(|g| g.now_ms);
                if let Some(geom) = dom_geom {
                    st.apply_dom_geometry(geom);
                }
                let now_ms = st.next_tick_ms(measured_ms);
                st.handle_pointer_down(ev, now_ms)
            });
            down_callbacks.dispatch(events)
        });

        let move_session = session.clone();
        let move_callbacks = Rc::clone(&callbacks);
        let move_ctx = context_id.clone();
        node = node.on_pointer_move_many(move |ev: WebPointerEvent| {
            let needs_tracking = move_session.with_mut(|st| st.has_active_or_pending_drag());
            if !needs_tracking {
                return Vec::new();
            }
            let dom_geom = measure_dom_geometry(&move_ctx);
            let events = move_session.with_mut(|st| {
                let measured_ms = dom_geom.as_ref().and_then(|g| g.now_ms);
                if let Some(geom) = dom_geom {
                    st.apply_dom_geometry(geom);
                }
                let now_ms = st.next_tick_ms(measured_ms);
                st.handle_pointer_move(ev, now_ms)
            });
            move_callbacks.dispatch(events)
        });

        let up_session = session.clone();
        let up_callbacks = Rc::clone(&callbacks);
        let up_ctx = context_id.clone();
        node = node.on_pointer_up_many(move |ev: WebPointerEvent| {
            if ev.button != 0 {
                return Vec::new();
            }
            let needs_tracking = up_session.with_mut(|st| st.has_active_or_pending_drag());
            if !needs_tracking {
                return Vec::new();
            }
            let dom_geom = measure_dom_geometry(&up_ctx);
            let events = up_session.with_mut(|st| {
                if let Some(geom) = dom_geom {
                    st.apply_dom_geometry(geom);
                }
                st.handle_pointer_up(ev)
            });
            up_callbacks.dispatch(events)
        });

        let key_session = session;
        let key_callbacks = callbacks;
        let key_ctx = context_id;
        node = node.on_key_down_many(move |ev: WebKeyEvent| {
            if map_web_key(&ev).is_none() {
                return Vec::new();
            }
            let dom_geom = measure_dom_geometry(&key_ctx);
            let events = key_session.with_mut(|st| {
                if let Some(geom) = dom_geom {
                    st.apply_dom_geometry(geom);
                }
                st.handle_key_down(&ev)
            });
            key_callbacks.dispatch(events)
        });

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
        // Omit HTML5 `draggable="true"` so native drag does not emit `pointercancel` and abort
        // pointer-event dragging.
        let mut node = container(self.child)
            .data("dnd-draggable", self.id)
            .data(
                "dnd-dragging-opacity",
                format!("{:.3}", self.dragging_opacity),
            )
            .aria("roledescription", "draggable")
            .aria("disabled", if self.disabled { "true" } else { "false" });

        if self.handle_only {
            node = node.data("dnd-handle-only", "true");
        }
        if !self.disabled {
            node = node.attr("tabindex", "0");
        }
        if can_drag_self {
            node = node.style(pointer_drag_style());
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
            .aria("roledescription", "drag handle")
            .aria("disabled", if self.disabled { "true" } else { "false" });

        if !self.disabled {
            node = node.attr("tabindex", "0").style(pointer_drag_style());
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

        if self.on_drop.is_some() || self.accepts.iter().any(|g| g.is_empty() || g.contains(',')) {
            let token = PENDING_DROP_STORE.with(|store| {
                store.borrow_mut().insert(PendingDroppableRegistration {
                    id,
                    disabled: self.disabled,
                    accepts: self.accepts,
                    data,
                    on_drop: self.on_drop,
                })
            });
            node = node.attr(INTERNAL_DROP_TOKEN_ATTR, token.to_string());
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
        let encoded_items = serde_json::to_string(&self.items).unwrap_or_else(|_| "[]".to_string());
        container(self.child)
            .data("dnd-sortable-context", self.id)
            .data("dnd-sortable-items", encoded_items)
            .data(
                "dnd-sorting-strategy",
                sorting_strategy_attr_name(self.strategy),
            )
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
            .data(
                "dnd-dragging-opacity",
                format!("{:.3}", self.dragging_opacity),
            )
            .aria("roledescription", "sortable")
            .aria("disabled", if self.disabled { "true" } else { "false" });

        if self.handle_only {
            node = node.data("dnd-handle-only", "true");
        }
        if !self.disabled {
            node = node.attr("tabindex", "0");
        }
        if can_drag_self {
            node = node.style(pointer_drag_style());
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
    use crate::geometry::Delta;
    use crate::plugin::DndPlugin;
    use crate::sensor::{KeyboardSensorConfig, PointerSensorConfig};
    use crate::types::{AutoScrollVelocity, DragCancelReason};
    use draki_runtime::{DrakiPlugin, EngineKind, GUI_ENGINES};
    use draki_web_core::{
        WebApplication, WebEffect, WebTestDriver, column, fragment, render_tree, text,
    };
    use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

    // Coordinates parallel tests touching the global session registry so the exclusive
    // `clear_web_dnd_sessions` test cannot race with concurrent persisted-session tests.
    static REGISTRY_TEST_GATE: RwLock<()> = RwLock::new(());

    fn lock_registry_read() -> RwLockReadGuard<'static, ()> {
        REGISTRY_TEST_GATE.read().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_registry_write() -> RwLockWriteGuard<'static, ()> {
        REGISTRY_TEST_GATE
            .write()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Start(String),
        Move(f32, f32),
        Over(Option<String>),
        End {
            active_id: String,
            over_id: Option<String>,
            delta: Delta,
        },
        FullEnd(Box<DragEndEvent>),
        Cancel(DragCancelReason),
        Drop(Box<DragEndEvent>),
    }

    fn full_end_msg(ev: DragEndEvent) -> TestMsg {
        TestMsg::FullEnd(Box::new(ev))
    }

    fn drop_msg(ev: DragEndEvent) -> TestMsg {
        TestMsg::Drop(Box::new(ev))
    }

    fn key_event(key: &str) -> WebKeyEvent {
        WebKeyEvent {
            key: key.to_string(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }
    }

    fn pointer_event(x: f32, y: f32, button: i16) -> WebPointerEvent {
        WebPointerEvent { x, y, button }
    }

    fn extract_element_open_tag<'a>(html: &'a str, draki_id: &str) -> &'a str {
        let needle = format!("data-draki-id=\"{draki_id}\"");
        let start = html
            .find(&needle)
            .expect("rendered HTML must contain element draki_id");
        let tag_start = html[..start]
            .rfind('<')
            .expect("element open tag start must exist");
        let tag_end = html[start..]
            .find('>')
            .expect("element open tag end must exist")
            + start;
        &html[tag_start..=tag_end]
    }

    #[test]
    fn dnd_plugin_declares_gui_engines_including_web() {
        let plugin = DndPlugin::new();
        assert_eq!(plugin.supported_engines(), GUI_ENGINES);
        assert!(plugin.metadata().supports_engine(EngineKind::Web));
        assert!(plugin.metadata().supports_engine(EngineKind::Iced));
        assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
    }

    #[test]
    fn all_seven_web_dnd_widgets_emit_pointer_safe_attrs_and_touch_action_none() {
        let _gate = lock_registry_read();
        let ctx_id = "test-attrs-board";
        scopeguard::defer! {
            remove_web_dnd_session(ctx_id);
        }

        let item_data = DragData::new()
            .with_group("card")
            .with_container("todo")
            .with_index(0)
            .with_attr("priority", "high");

        let root: WebNode<TestMsg> = DndContext::new(
            ctx_id,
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
                Draggable::new("free-active", text("Active"))
                    .dragging_opacity(-0.5)
                    .data(item_data.clone())
                    .into_web_node(),
                Draggable::new("free-card", text("Free"))
                    .disabled(true)
                    .dragging_opacity(1.5)
                    .data(item_data.clone())
                    .into_web_node(),
                DragHandle::new(text("x")).disabled(true).into_web_node(),
                Droppable::new("done", text("Done"))
                    .accepts(vec!["card".into()])
                    .data(item_data)
                    .on_drop(drop_msg)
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
        .on_drag_end(|ev| TestMsg::End {
            active_id: ev.active_id,
            over_id: ev.over_id,
            delta: ev.delta,
        })
        .on_drag_cancel(|ev| TestMsg::Cancel(ev.reason))
        .into();

        let rendered = render_tree(&root, None);

        // No element may declare HTML5 `draggable="true"`, which aborts pointer drag via pointercancel.
        assert!(!rendered.html.contains("draggable=\"true\""));

        let ctx_els = rendered.find_by_attr("data-dnd-context", ctx_id);
        assert_eq!(ctx_els.len(), 1);
        assert_eq!(
            ctx_els[0]
                .attrs
                .get("data-dnd-collision")
                .map(String::as_str),
            Some("closest_corners")
        );
        assert_eq!(
            ctx_els[0]
                .attrs
                .get("data-dnd-auto-scroll")
                .map(String::as_str),
            Some("true")
        );
        assert_eq!(
            ctx_els[0]
                .attrs
                .get("aria-roledescription")
                .map(String::as_str),
            Some("drag and drop context")
        );

        let ctx_handlers = rendered
            .handlers
            .get(&ctx_els[0].draki_id)
            .expect("DndContext must attach WebHandlers");
        assert!(ctx_handlers.on_pointer_down.is_none());
        assert!(ctx_handlers.on_pointer_move.is_none());
        assert!(ctx_handlers.on_pointer_up.is_none());
        assert!(ctx_handlers.on_key_down.is_none());
        assert!(ctx_handlers.on_pointer_down_many.is_some());
        assert!(ctx_handlers.on_pointer_move_many.is_some());
        assert!(ctx_handlers.on_pointer_up_many.is_some());
        assert!(ctx_handlers.on_key_down_many.is_some());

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
        assert_eq!(item1[0].attrs.get("draggable"), None);
        assert_eq!(
            item1[0].attrs.get("aria-disabled").map(String::as_str),
            Some("false")
        );
        let item1_tag = extract_element_open_tag(&rendered.html, &item1[0].draki_id);
        assert!(item1_tag.contains("touch-action: none"));
        assert!(item1_tag.contains("user-select: none"));
        assert!(item1_tag.contains("cursor: grab"));

        let item2 = rendered.find_by_attr("data-dnd-sortable-item", "card-2");
        assert_eq!(item2.len(), 1);
        assert_eq!(
            item2[0]
                .attrs
                .get("data-dnd-handle-only")
                .map(String::as_str),
            Some("true")
        );
        assert_eq!(item2[0].attrs.get("draggable"), None);
        assert_eq!(
            item2[0]
                .attrs
                .get("data-dnd-attr-priority")
                .map(String::as_str),
            Some("high")
        );
        let item2_tag = extract_element_open_tag(&rendered.html, &item2[0].draki_id);
        assert!(!item2_tag.contains("touch-action: none"));

        let handles = rendered.find_by_attr("data-dnd-handle", "true");
        assert_eq!(handles.len(), 2);
        assert_eq!(handles[0].attrs.get("draggable"), None);
        assert_eq!(
            handles[0]
                .attrs
                .get("aria-roledescription")
                .map(String::as_str),
            Some("drag handle")
        );
        assert_eq!(
            handles[0].attrs.get("tabindex").map(String::as_str),
            Some("0")
        );
        let handle_tag = extract_element_open_tag(&rendered.html, &handles[0].draki_id);
        assert!(handle_tag.contains("touch-action: none"));
        assert!(handle_tag.contains("user-select: none"));
        assert!(handle_tag.contains("cursor: grab"));

        // Disabled DragHandle omits tabindex and touch-action: none.
        assert_eq!(
            handles[1].attrs.get("aria-disabled").map(String::as_str),
            Some("true")
        );
        assert_eq!(handles[1].attrs.get("tabindex"), None);
        let disabled_handle_tag = extract_element_open_tag(&rendered.html, &handles[1].draki_id);
        assert!(!disabled_handle_tag.contains("touch-action: none"));

        let active_free = rendered.find_by_attr("data-dnd-draggable", "free-active");
        assert_eq!(active_free.len(), 1);
        assert_eq!(active_free[0].attrs.get("draggable"), None);
        assert_eq!(
            active_free[0]
                .attrs
                .get("data-dnd-dragging-opacity")
                .map(String::as_str),
            Some("0.000")
        );
        let active_free_tag = extract_element_open_tag(&rendered.html, &active_free[0].draki_id);
        assert!(active_free_tag.contains("touch-action: none"));
        assert!(active_free_tag.contains("user-select: none"));

        let disabled_free = rendered.find_by_attr("data-dnd-draggable", "free-card");
        assert_eq!(disabled_free.len(), 1);
        assert_eq!(
            disabled_free[0]
                .attrs
                .get("aria-disabled")
                .map(String::as_str),
            Some("true")
        );
        assert_eq!(disabled_free[0].attrs.get("draggable"), None);
        assert_eq!(
            disabled_free[0]
                .attrs
                .get("data-dnd-dragging-opacity")
                .map(String::as_str),
            Some("1.000")
        );
        let disabled_free_tag =
            extract_element_open_tag(&rendered.html, &disabled_free[0].draki_id);
        assert!(!disabled_free_tag.contains("touch-action: none"));

        let droppable = rendered.find_by_attr("data-dnd-droppable", "done");
        assert_eq!(droppable.len(), 1);
        assert!(
            !rendered.handlers.contains_key(&droppable[0].draki_id),
            "Droppable must not attach a standalone pointerup handler"
        );
        assert!(
            !droppable[0].attrs.contains_key(INTERNAL_DROP_TOKEN_ATTR),
            "internal drop token must be stripped before rendering"
        );
        assert_eq!(
            droppable[0]
                .attrs
                .get("data-dnd-accepts")
                .map(String::as_str),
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
    fn persisted_session_survives_rerenders_and_completes_real_drag_via_web_driver() {
        let _gate = lock_registry_read();
        let ctx_id = "test-persist-rerender-board";
        scopeguard::defer! {
            remove_web_dnd_session(ctx_id);
        }

        struct KanbanApp {
            ctx_id: &'static str,
            events: Vec<TestMsg>,
            render_count: std::cell::Cell<usize>,
        }

        impl WebApplication for KanbanApp {
            type Message = TestMsg;

            fn title(&self) -> String {
                "Kanban".to_string()
            }

            fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
                self.events.push(msg);
                WebEffect::None
            }

            fn view(&self) -> WebNode<Self::Message> {
                self.render_count.set(self.render_count.get() + 1);
                let card_data = DragData::new()
                    .with_group("card")
                    .with_container("todo")
                    .with_attr("priority", "p0");
                let done_data = DragData::new().with_container("done").with_index(1);

                // Notice: NO `.with_session(...)` — matches code generated by `@draki/dnd` `emit_web.ts`.
                DndContext::new(
                    self.ctx_id,
                    column(vec![
                        Draggable::new("card-1", text("Card 1"))
                            .data(card_data)
                            .into_web_node(),
                        Droppable::new("done", text("Done"))
                            .accepts(vec!["card".into()])
                            .data(done_data)
                            .on_drop(drop_msg)
                            .into_web_node(),
                    ]),
                )
                .sensors(vec![
                    SensorConfig::Pointer(PointerSensorConfig::immediate()),
                    SensorConfig::Keyboard(KeyboardSensorConfig::with_step(16.0)),
                ])
                .on_drag_start(|ev| TestMsg::Start(ev.active_id))
                .on_drag_move(|ev| TestMsg::Move(ev.delta.x, ev.delta.y))
                .on_drag_over(|ev| TestMsg::Over(ev.over_id))
                .on_drag_end(|ev| TestMsg::End {
                    active_id: ev.active_id,
                    over_id: ev.over_id,
                    delta: ev.delta,
                })
                .on_drag_cancel(|ev| TestMsg::Cancel(ev.reason))
                .into_web_node()
            }
        }

        let mut driver = WebTestDriver::mount(KanbanApp {
            ctx_id,
            events: Vec::new(),
            render_count: std::cell::Cell::new(0),
        })
        .expect("mount web driver");

        // Seed layout rects as DOM measurement would provide in a browser.
        let session = web_dnd_session(ctx_id).expect("DndContext must persist session");
        {
            let mut st = session.lock().expect("session mutex poisoned");
            st.apply_dom_geometry(DomGeometrySnapshot {
                draggables: vec![("card-1".into(), Rect::new(0.0, 0.0, 100.0, 40.0))],
                droppables: vec![("done".into(), Rect::new(200.0, 0.0, 120.0, 120.0))],
                ..DomGeometrySnapshot::default()
            });
        }

        let ctx_draki_id = driver.find_by_attr("data-dnd-context", ctx_id)[0]
            .draki_id
            .clone();

        // Render 1 -> pointer_down starts drag and triggers re-render #2.
        let rev1 = driver.app().render_count.get();
        assert!(driver.pointer_down(&ctx_draki_id, pointer_event(20.0, 20.0, 0)));
        assert_eq!(driver.app().render_count.get(), rev1 + 1);
        assert_eq!(driver.app().events, vec![TestMsg::Start("card-1".into())]);

        // Render 2 (brand new DndContext::new without with_session!) -> pointer_move emits BOTH Move and Over.
        let ctx_draki_id_2 = driver.find_by_attr("data-dnd-context", ctx_id)[0]
            .draki_id
            .clone();
        assert!(driver.pointer_move(&ctx_draki_id_2, pointer_event(220.0, 20.0, 0)));
        assert_eq!(driver.app().render_count.get(), rev1 + 2);
        assert_eq!(
            &driver.app().events[1..],
            &[
                TestMsg::Move(200.0, 0.0),
                TestMsg::Over(Some("done".into())),
            ]
        );

        // Render 3 -> pointer_up finishes drag, fires Move, Droppable::on_drop, and DndContext::on_drag_end.
        let ctx_draki_id_3 = driver.find_by_attr("data-dnd-context", ctx_id)[0]
            .draki_id
            .clone();
        assert!(driver.pointer_up(&ctx_draki_id_3, pointer_event(230.0, 25.0, 0)));
        assert_eq!(driver.app().render_count.get(), rev1 + 3);

        let expected_active_data = DragData::new()
            .with_group("card")
            .with_container("todo")
            .with_attr("priority", "p0");
        let expected_over_data = DragData::new().with_container("done").with_index(1);
        let expected_end_event = DragEndEvent {
            active_id: "card-1".into(),
            over_id: Some("done".into()),
            active_data: expected_active_data,
            over_data: Some(expected_over_data),
            active_index: None,
            over_index: None,
            delta: Delta::new(210.0, 5.0),
        };
        assert_eq!(
            &driver.app().events[3..],
            &[
                TestMsg::Move(210.0, 5.0),
                TestMsg::Drop(Box::new(expected_end_event)),
                TestMsg::End {
                    active_id: "card-1".into(),
                    over_id: Some("done".into()),
                    delta: Delta::new(210.0, 5.0),
                },
            ]
        );
        assert!(
            session
                .lock()
                .expect("session mutex poisoned")
                .engine()
                .active()
                .is_none()
        );
    }

    #[test]
    fn non_fabrication_emits_zero_messages_and_zero_rerenders_for_idle_and_invalid_inputs() {
        let _gate = lock_registry_read();
        let ctx_id = "test-non-fabrication-board";
        scopeguard::defer! {
            remove_web_dnd_session(ctx_id);
        }

        struct IdleApp {
            ctx_id: &'static str,
            events: Vec<TestMsg>,
            render_count: std::cell::Cell<usize>,
        }

        impl WebApplication for IdleApp {
            type Message = TestMsg;

            fn title(&self) -> String {
                "Idle".to_string()
            }

            fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
                self.events.push(msg);
                WebEffect::None
            }

            fn view(&self) -> WebNode<Self::Message> {
                self.render_count.set(self.render_count.get() + 1);
                DndContext::new(
                    self.ctx_id,
                    column(vec![
                        Draggable::new("c1", text("Card")).into_web_node(),
                        Draggable::new("c-disabled", text("Locked"))
                            .disabled(true)
                            .into_web_node(),
                        Droppable::new("done", text("Done"))
                            .on_drop(drop_msg)
                            .into_web_node(),
                    ]),
                )
                .sensors(vec![
                    SensorConfig::Pointer(PointerSensorConfig::immediate()),
                    SensorConfig::Keyboard(KeyboardSensorConfig::with_step(16.0)),
                ])
                .on_drag_start(|ev| TestMsg::Start(ev.active_id))
                .on_drag_move(|ev| TestMsg::Move(ev.delta.x, ev.delta.y))
                .on_drag_over(|ev| TestMsg::Over(ev.over_id))
                .on_drag_end(|ev| TestMsg::End {
                    active_id: ev.active_id,
                    over_id: ev.over_id,
                    delta: ev.delta,
                })
                .on_drag_cancel(|ev| TestMsg::Cancel(ev.reason))
                .into_web_node()
            }
        }

        let mut driver = WebTestDriver::mount(IdleApp {
            ctx_id,
            events: Vec::new(),
            render_count: std::cell::Cell::new(0),
        })
        .expect("mount web driver");

        let session = web_dnd_session(ctx_id).expect("session must exist");
        {
            let mut st = session.lock().expect("session mutex poisoned");
            st.apply_dom_geometry(DomGeometrySnapshot {
                draggables: vec![
                    ("c1".into(), Rect::new(0.0, 0.0, 100.0, 40.0)),
                    ("c-disabled".into(), Rect::new(0.0, 60.0, 100.0, 40.0)),
                ],
                droppables: vec![("done".into(), Rect::new(200.0, 0.0, 120.0, 120.0))],
                ..DomGeometrySnapshot::default()
            });
        }

        let ctx_draki_id = driver.find_by_attr("data-dnd-context", ctx_id)[0]
            .draki_id
            .clone();
        let initial_rev = driver.app().render_count.get();

        // Hover without dragging emits 0 messages and triggers 0 re-renders.
        assert!(!driver.pointer_move(&ctx_draki_id, pointer_event(50.0, 20.0, 0)));
        assert!(!driver.pointer_move(&ctx_draki_id, pointer_event(220.0, 20.0, 0)));

        // Right-click (button == 2) on draggable or droppable is ignored.
        assert!(!driver.pointer_down(&ctx_draki_id, pointer_event(20.0, 20.0, 2)));
        assert!(!driver.pointer_up(&ctx_draki_id, pointer_event(220.0, 20.0, 2)));

        // Clicking empty space emits 0 messages and does not start a drag.
        assert!(!driver.pointer_down(&ctx_draki_id, pointer_event(500.0, 500.0, 0)));
        assert!(!driver.pointer_move(&ctx_draki_id, pointer_event(220.0, 20.0, 0)));

        // Plain pointer_up over a droppable without an active drag emits 0 messages (no on_drop!).
        assert!(!driver.pointer_up(&ctx_draki_id, pointer_event(220.0, 20.0, 0)));

        // Clicking a disabled draggable emits 0 messages and triggers 0 re-renders.
        assert!(!driver.pointer_down(&ctx_draki_id, pointer_event(20.0, 80.0, 0)));

        // Typing normal keys or pressing Escape/Arrows/Space when unfocused emits 0 messages.
        assert!(!driver.key_down(&ctx_draki_id, key_event("a")));
        assert!(!driver.key_down(&ctx_draki_id, key_event("Tab")));
        assert!(!driver.key_down(&ctx_draki_id, key_event("Escape")));
        assert!(!driver.key_down(&ctx_draki_id, key_event("ArrowDown")));
        assert!(!driver.key_down(&ctx_draki_id, key_event(" ")));

        assert!(driver.app().events.is_empty());
        assert_eq!(driver.app().render_count.get(), initial_rev);

        // During an active drag, secondary-button pointer_up (button == 2) must be ignored.
        assert!(driver.pointer_down(&ctx_draki_id, pointer_event(20.0, 20.0, 0)));
        let active_ctx_id = driver.find_by_attr("data-dnd-context", ctx_id)[0]
            .draki_id
            .clone();
        let rev_after_start = driver.app().render_count.get();
        assert!(!driver.pointer_up(&active_ctx_id, pointer_event(220.0, 20.0, 2)));
        assert_eq!(driver.app().render_count.get(), rev_after_start);
        assert_eq!(
            session
                .lock()
                .expect("session mutex poisoned")
                .engine()
                .active_id(),
            Some("c1")
        );

        // Cancel drag, then verify clicking empty space clears focused_draggable so Space does not re-start.
        assert!(driver.key_down(&active_ctx_id, key_event("Escape")));
        let idle_ctx_id = driver.find_by_attr("data-dnd-context", ctx_id)[0]
            .draki_id
            .clone();
        assert!(!driver.pointer_down(&idle_ctx_id, pointer_event(500.0, 500.0, 0)));
        assert_eq!(
            session
                .lock()
                .expect("session mutex poisoned")
                .focused_draggable(),
            None
        );
        assert!(!driver.key_down(&idle_ctx_id, key_event(" ")));
    }

    #[test]
    fn simultaneous_move_and_over_dispatches_both_callbacks_in_order() {
        let session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new("multi-ev"))));
        {
            let mut st = session.borrow_mut();
            st.engine_mut()
                .register_draggable(DraggableNode::new("c1", Rect::new(0.0, 0.0, 100.0, 40.0)));
            st.engine_mut().register_droppable(DroppableNode::new(
                "lane-b",
                Rect::new(180.0, 0.0, 120.0, 120.0),
            ));
        }

        let node: WebNode<TestMsg> = DndContext::new("multi-ev", text("Board"))
            .sensors(SensorConfig::Pointer(PointerSensorConfig::with_distance(
                5.0,
            )))
            .with_session(Rc::clone(&session))
            .on_drag_start(|ev| TestMsg::Start(ev.active_id))
            .on_drag_move(|ev| TestMsg::Move(ev.delta.x, ev.delta.y))
            .on_drag_over(|ev| TestMsg::Over(ev.over_id))
            .on_drag_end(|ev| TestMsg::End {
                active_id: ev.active_id,
                over_id: ev.over_id,
                delta: ev.delta,
            })
            .into_web_node();

        let rendered = render_tree(&node, None);
        let ctx_id = rendered.find_by_attr("data-dnd-context", "multi-ev")[0]
            .draki_id
            .clone();
        let handlers = rendered
            .handlers
            .get(&ctx_id)
            .expect("DndContext must attach handlers");

        // Distance sensor: press followed by early sub-threshold release clears pending with 0 messages.
        assert!(
            (handlers.on_pointer_down_many.as_ref().unwrap())(pointer_event(20.0, 20.0, 0))
                .is_empty()
        );
        assert!(session.borrow().engine().has_pending());
        assert!(
            (handlers.on_pointer_up_many.as_ref().unwrap())(pointer_event(22.0, 20.0, 0))
                .is_empty()
        );
        assert!(!session.borrow().engine().has_pending());

        // Press again: pending emits 0 messages, sub-threshold move emits 0 messages.
        let down_msgs =
            (handlers.on_pointer_down_many.as_ref().unwrap())(pointer_event(20.0, 20.0, 0));
        assert!(down_msgs.is_empty());

        // Move below distance threshold emits 0 messages.
        let sub_thresh =
            (handlers.on_pointer_move_many.as_ref().unwrap())(pointer_event(22.0, 20.0, 0));
        assert!(sub_thresh.is_empty());

        // Move crossing distance threshold directly into lane-b emits Start, Move, and Over in order!
        let cross_msgs =
            (handlers.on_pointer_move_many.as_ref().unwrap())(pointer_event(200.0, 20.0, 0));
        assert_eq!(
            cross_msgs,
            vec![
                TestMsg::Start("c1".into()),
                TestMsg::Move(180.0, 0.0),
                TestMsg::Over(Some("lane-b".into())),
            ]
        );

        // Leaving lane-b emits BOTH Move and Over(None) in order.
        let leave_msgs =
            (handlers.on_pointer_move_many.as_ref().unwrap())(pointer_event(400.0, 20.0, 0));
        assert_eq!(
            leave_msgs,
            vec![TestMsg::Move(380.0, 0.0), TestMsg::Over(None)]
        );

        // Re-entering lane-b emits BOTH Move and Over(Some("lane-b")) in order.
        let reenter_msgs =
            (handlers.on_pointer_move_many.as_ref().unwrap())(pointer_event(210.0, 20.0, 0));
        assert_eq!(
            reenter_msgs,
            vec![
                TestMsg::Move(190.0, 0.0),
                TestMsg::Over(Some("lane-b".into())),
            ]
        );
    }

    #[test]
    fn droppable_on_drop_respects_disabled_accepts_and_keyboard_drop() {
        let session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new(
            "drop-rules",
        ))));
        {
            let mut st = session.borrow_mut();
            st.engine_mut().register_draggable(DraggableNode::new(
                "card-1",
                Rect::new(0.0, 0.0, 80.0, 40.0),
            ));
            st.engine_mut().register_draggable(DraggableNode::new(
                "file-1",
                Rect::new(0.0, 60.0, 80.0, 40.0),
            ));
            st.engine_mut().register_droppable(DroppableNode::new(
                "disabled-zone",
                Rect::new(150.0, 0.0, 100.0, 60.0),
            ));
            st.engine_mut().register_droppable(DroppableNode::new(
                "cards-only",
                Rect::new(150.0, 80.0, 100.0, 60.0),
            ));
        }

        let node: WebNode<TestMsg> = DndContext::new(
            "drop-rules",
            column(vec![
                Draggable::new("card-1", text("Card 1"))
                    .data(DragData::new().with_group("card"))
                    .into_web_node(),
                Draggable::new("file-1", text("File 1"))
                    .data(DragData::new().with_group("file"))
                    .into_web_node(),
                Droppable::new("disabled-zone", text("Disabled"))
                    .disabled(true)
                    .on_drop(drop_msg)
                    .into_web_node(),
                Droppable::new("cards-only", text("Cards Only"))
                    .accepts(vec!["card".into()])
                    .data(DragData::new().with_container("archive"))
                    .on_drop(drop_msg)
                    .into_web_node(),
            ]),
        )
        .sensors(vec![
            SensorConfig::Pointer(PointerSensorConfig::immediate()),
            SensorConfig::Keyboard(KeyboardSensorConfig::with_step(20.0)),
        ])
        .with_session(Rc::clone(&session))
        .on_drag_end(|ev| TestMsg::End {
            active_id: ev.active_id,
            over_id: ev.over_id,
            delta: ev.delta,
        })
        .into_web_node();

        let rendered = render_tree(&node, None);
        let ctx_id = rendered.find_by_attr("data-dnd-context", "drop-rules")[0]
            .draki_id
            .clone();
        let handlers = rendered.handlers.get(&ctx_id).expect("handlers");
        let on_down = handlers.on_pointer_down_many.as_ref().unwrap();
        let on_up = handlers.on_pointer_up_many.as_ref().unwrap();
        let on_key = handlers.on_key_down_many.as_ref().unwrap();

        // 1. Dropping "card-1" over disabled-zone: over_id is None, on_drop does NOT fire.
        let _ = on_down(pointer_event(20.0, 20.0, 0));
        let msgs_disabled = on_up(pointer_event(180.0, 20.0, 0));
        assert_eq!(
            msgs_disabled,
            vec![TestMsg::End {
                active_id: "card-1".into(),
                over_id: None,
                delta: Delta::new(160.0, 0.0),
            }]
        );

        // 2. Dropping "file-1" (group="file") over cards-only (accepts=["card"]): on_drop does NOT fire.
        let _ = on_down(pointer_event(20.0, 80.0, 0));
        let msgs_wrong_group = on_up(pointer_event(180.0, 100.0, 0));
        assert_eq!(
            msgs_wrong_group,
            vec![TestMsg::End {
                active_id: "file-1".into(),
                over_id: None,
                delta: Delta::new(160.0, 20.0),
            }]
        );

        // 3. Dropping "card-1" (group="card") over cards-only via pointer: fires on_drop + on_drag_end.
        let _ = on_down(pointer_event(20.0, 20.0, 0));
        let msgs_accepted = on_up(pointer_event(180.0, 100.0, 0));
        assert_eq!(msgs_accepted.len(), 2);
        assert_eq!(
            msgs_accepted[0],
            TestMsg::Drop(Box::new(DragEndEvent {
                active_id: "card-1".into(),
                over_id: Some("cards-only".into()),
                active_data: DragData::new().with_group("card"),
                over_data: Some(DragData::new().with_container("archive")),
                active_index: None,
                over_index: None,
                delta: Delta::new(160.0, 80.0),
            }))
        );
        assert_eq!(
            msgs_accepted[1],
            TestMsg::End {
                active_id: "card-1".into(),
                over_id: Some("cards-only".into()),
                delta: Delta::new(160.0, 80.0),
            }
        );

        // 4. Keyboard drag of "card-1" -> ArrowRight jumps to cards-only -> Enter drops and fires on_drop!
        session
            .borrow_mut()
            .set_focused_draggable(Some("card-1".into()));
        assert_eq!(on_key(key_event(" ")), Vec::new());
        assert_eq!(session.borrow().engine().active_id(), Some("card-1"));
        assert_eq!(on_key(key_event("ArrowRight")), Vec::new());
        assert_eq!(session.borrow().engine().over_id(), Some("cards-only"));
        let kb_drop = on_key(key_event("Enter"));
        assert_eq!(
            kb_drop,
            vec![
                TestMsg::Drop(Box::new(DragEndEvent {
                    active_id: "card-1".into(),
                    over_id: Some("cards-only".into()),
                    active_data: DragData::new().with_group("card"),
                    over_data: Some(DragData::new().with_container("archive")),
                    active_index: None,
                    over_index: None,
                    delta: Delta::new(160.0, 90.0),
                })),
                TestMsg::End {
                    active_id: "card-1".into(),
                    over_id: Some("cards-only".into()),
                    delta: Delta::new(160.0, 90.0),
                },
            ]
        );
    }

    #[test]
    fn keyboard_cancel_and_nested_dnd_contexts_stay_isolated() {
        let outer_session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new("outer"))));
        let inner_session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new("inner"))));
        {
            let mut st = outer_session.borrow_mut();
            st.engine_mut().register_draggable(DraggableNode::new(
                "outer-card",
                Rect::new(0.0, 0.0, 60.0, 40.0),
            ));
            st.engine_mut().register_droppable(DroppableNode::new(
                "shared-zone",
                Rect::new(100.0, 0.0, 80.0, 60.0),
            ));
        }
        {
            let mut st = inner_session.borrow_mut();
            st.engine_mut().register_draggable(DraggableNode::new(
                "inner-card",
                Rect::new(0.0, 0.0, 60.0, 40.0),
            ));
            st.engine_mut().register_droppable(DroppableNode::new(
                "shared-zone",
                Rect::new(100.0, 0.0, 80.0, 60.0),
            ));
        }

        let inner_node: WebNode<TestMsg> = DndContext::new(
            "inner",
            column(vec![
                Draggable::new("inner-card", text("Inner Card")).into_web_node(),
                Droppable::new("shared-zone", text("Inner Drop"))
                    .data(DragData::new().with_container("inner-lane"))
                    .on_drop(drop_msg)
                    .into_web_node(),
                Droppable::new("inner-only-zone", text("Inner Only")).into_web_node(),
                DragOverlay::new(text("Inner Overlay")).into_web_node(),
            ]),
        )
        .sensors(SensorConfig::Pointer(PointerSensorConfig::immediate()))
        .with_session(Rc::clone(&inner_session))
        .into_web_node();

        // Place outer's shared-zone BEFORE inner_node so any isolation leak overwrites outer's registration.
        let outer_node: WebNode<TestMsg> = DndContext::new(
            "outer",
            column(vec![
                Draggable::new("outer-card", text("Outer Card")).into_web_node(),
                Droppable::new("shared-zone", text("Outer Drop"))
                    .data(DragData::new().with_container("outer-lane"))
                    .on_drop(drop_msg)
                    .into_web_node(),
                inner_node,
            ]),
        )
        .sensors(vec![
            SensorConfig::Pointer(PointerSensorConfig::immediate()),
            SensorConfig::Keyboard(KeyboardSensorConfig::with_step(16.0)),
        ])
        .with_session(Rc::clone(&outer_session))
        .on_drag_cancel(|ev| TestMsg::Cancel(ev.reason))
        .into_web_node();

        // Outer must NOT absorb inner's draggable, inner-only droppable, or overlay flag.
        {
            let outer_st = outer_session.borrow();
            let outer_drags: Vec<&str> = outer_st
                .engine()
                .draggables()
                .iter()
                .map(|d| d.id.as_str())
                .collect();
            let outer_drops: Vec<&str> = outer_st
                .engine()
                .droppables()
                .iter()
                .map(|d| d.id.as_str())
                .collect();
            assert_eq!(outer_drags, vec!["outer-card"]);
            assert_eq!(outer_drops, vec!["shared-zone"]);
            assert!(!outer_st.engine().has_overlay());
        }
        assert!(inner_session.borrow().engine().has_overlay());

        let rendered = render_tree(&outer_node, None);
        let outer_el = rendered.find_by_attr("data-dnd-context", "outer")[0];
        let inner_el = rendered.find_by_attr("data-dnd-context", "inner")[0];
        let outer_h = rendered.handlers.get(&outer_el.draki_id).unwrap();
        let inner_h = rendered.handlers.get(&inner_el.draki_id).unwrap();

        // Dropping in outer invokes outer's droppable metadata, not inner's.
        let _ = (outer_h.on_pointer_down_many.as_ref().unwrap())(pointer_event(10.0, 10.0, 0));
        let outer_drop =
            (outer_h.on_pointer_up_many.as_ref().unwrap())(pointer_event(120.0, 10.0, 0));
        assert_eq!(
            outer_drop,
            vec![TestMsg::Drop(Box::new(DragEndEvent {
                active_id: "outer-card".into(),
                over_id: Some("shared-zone".into()),
                active_data: DragData::default(),
                over_data: Some(DragData::new().with_container("outer-lane")),
                active_index: None,
                over_index: None,
                delta: Delta::new(110.0, 0.0),
            }))]
        );

        // Dropping in inner invokes inner's droppable metadata, not outer's.
        let _ = (inner_h.on_pointer_down_many.as_ref().unwrap())(pointer_event(10.0, 10.0, 0));
        let inner_drop =
            (inner_h.on_pointer_up_many.as_ref().unwrap())(pointer_event(120.0, 10.0, 0));
        assert_eq!(
            inner_drop,
            vec![TestMsg::Drop(Box::new(DragEndEvent {
                active_id: "inner-card".into(),
                over_id: Some("shared-zone".into()),
                active_data: DragData::default(),
                over_data: Some(DragData::new().with_container("inner-lane")),
                active_index: None,
                over_index: None,
                delta: Delta::new(110.0, 0.0),
            }))]
        );

        // Escape cancels an active drag with KeyboardEscape and clears active state.
        let _ = (outer_h.on_pointer_down_many.as_ref().unwrap())(pointer_event(10.0, 10.0, 0));
        assert_eq!(
            outer_session.borrow().engine().active_id(),
            Some("outer-card")
        );
        let cancel_msgs = (outer_h.on_key_down_many.as_ref().unwrap())(key_event("Escape"));
        assert_eq!(
            cancel_msgs,
            vec![TestMsg::Cancel(DragCancelReason::KeyboardEscape)]
        );
        assert!(outer_session.borrow().engine().active().is_none());
    }

    #[test]
    fn session_cache_enforces_lru_eviction_cap_and_clear_resets_registry() {
        // Capacity 0 clamps to 1.
        let mut min_cache = WebDndSessionCache::new(0);
        let _ = min_cache.get_or_create(&DndConfig::new("only-1"));
        let _ = min_cache.get_or_create(&DndConfig::new("only-2"));
        assert!(min_cache.get("only-1").is_none());
        assert!(min_cache.get("only-2").is_some());

        // Test LRU cap deterministically on a dedicated cache instance, verifying `get()` refreshes recency.
        let mut cache = WebDndSessionCache::new(2);
        let s1 = cache.get_or_create(&DndConfig::new("ctx-1"));
        let _s2 = cache.get_or_create(&DndConfig::new("ctx-2"));
        let s1_via_get = cache.get("ctx-1").expect("ctx-1 must exist");
        assert!(Arc::ptr_eq(&s1, &s1_via_get));

        // Inserting ctx-3 must evict ctx-2 while retaining ctx-1.
        let _s3 = cache.get_or_create(&DndConfig::new("ctx-3"));
        assert!(cache.get("ctx-1").is_some());
        assert!(cache.get("ctx-2").is_none());
        assert!(cache.get("ctx-3").is_some());
        assert_eq!(cache.entries.len(), 2);
        assert!(cache.remove("ctx-3"));
        assert!(!cache.remove("nonexistent"));

        // Exclusively verify the global registry clear helper without racing peer tests.
        let _exclusive = lock_registry_write();
        scopeguard::defer! {
            remove_web_dnd_session("clear-me");
        }
        let _node: WebNode<TestMsg> = DndContext::new("clear-me", text("Reset")).into_web_node();
        assert!(web_dnd_session("clear-me").is_some());
        clear_web_dnd_sessions();
        assert!(web_dnd_session("clear-me").is_none());
    }

    #[test]
    fn apply_dom_geometry_updates_handle_only_activators_bounds_and_dom_focus() {
        let mut session = WebDndSession::new(
            DndConfig::new("geom")
                .with_sensors(vec![
                    SensorConfig::Pointer(PointerSensorConfig::immediate()),
                ])
                .with_auto_scroll(AutoScrollConfig {
                    enabled: true,
                    threshold_px: 40.0,
                    max_speed_px_per_sec: 400.0,
                }),
        );
        session.sync_tree_metadata(&CollectedTreeMetadata {
            draggables: vec![TreeDraggableSpec {
                id: "card-h".into(),
                disabled: false,
                handle_only: true,
                data: DragData::new().with_group("card"),
            }],
            droppables: vec![TreeDroppableSpec {
                id: "bucket".into(),
                disabled: false,
                accepts: vec!["card".into()],
                data: DragData::default(),
            }],
            sortables: Vec::new(),
            has_overlay: false,
        });

        session.apply_dom_geometry(DomGeometrySnapshot {
            context_bounds: Some(Rect::new(0.0, 0.0, 400.0, 300.0)),
            draggables: vec![("card-h".into(), Rect::new(0.0, 0.0, 120.0, 40.0))],
            handles: vec![("card-h".into(), Rect::new(4.0, 4.0, 20.0, 20.0))],
            droppables: vec![("bucket".into(), Rect::new(200.0, 0.0, 100.0, 100.0))],
            focused_draggable: Some(Some("card-h".into())),
            ..DomGeometrySnapshot::default()
        });
        assert_eq!(session.focused_draggable(), Some("card-h"));

        // Clicking body outside handle must NOT start drag because handle_only=true.
        assert!(
            session
                .handle_pointer_down(pointer_event(80.0, 20.0, 0), 116)
                .is_empty()
        );

        // Clicking inside handle rect MUST start drag with preserved DragData metadata.
        let started = session.handle_pointer_down(pointer_event(10.0, 10.0, 0), 132);
        assert!(matches!(
            started.as_slice(),
            [DndEvent::Start(ev)]
                if ev.active_id == "card-h" && ev.active_data == DragData::new().with_group("card")
        ));

        // Applied context_bounds drives exact edge auto-scroll velocity near (10, 10) inside (0,0,400,300).
        let velocity = session.engine().auto_scroll_velocity();
        assert_eq!(
            velocity,
            AutoScrollVelocity {
                x: -300.0,
                y: -300.0,
            }
        );

        // DOM focus loss while a drag is active must NOT clobber focused_draggable.
        session.apply_dom_geometry(DomGeometrySnapshot {
            focused_draggable: Some(None),
            ..DomGeometrySnapshot::default()
        });
        assert_eq!(session.focused_draggable(), Some("card-h"));

        // Releasing over bucket emits exact Move, Over, and End payloads.
        let ended = session.handle_pointer_up(pointer_event(220.0, 20.0, 0));
        assert_eq!(
            ended,
            vec![
                DndEvent::Move(DragMoveEvent {
                    active_id: "card-h".into(),
                    over_id: Some("bucket".into()),
                    delta: Delta::new(210.0, 10.0),
                    pointer: Point::new(220.0, 20.0),
                    dragging_rect: Rect::new(210.0, 10.0, 120.0, 40.0),
                }),
                DndEvent::Over(DragOverEvent {
                    active_id: "card-h".into(),
                    over_id: Some("bucket".into()),
                    active_data: DragData::new().with_group("card"),
                    over_data: Some(DragData::default()),
                    active_index: None,
                    over_index: None,
                    delta: Delta::new(210.0, 10.0),
                }),
                DndEvent::End(DragEndEvent {
                    active_id: "card-h".into(),
                    over_id: Some("bucket".into()),
                    active_data: DragData::new().with_group("card"),
                    over_data: Some(DragData::default()),
                    active_index: None,
                    over_index: None,
                    delta: Delta::new(210.0, 10.0),
                }),
            ]
        );

        // Re-measuring handles replaces stale handle_rects instead of appending indefinitely.
        session.apply_dom_geometry(DomGeometrySnapshot {
            handles: vec![("card-h".into(), Rect::new(90.0, 4.0, 20.0, 20.0))],
            ..DomGeometrySnapshot::default()
        });
        assert!(
            session
                .handle_pointer_down(pointer_event(10.0, 10.0, 0), 148)
                .is_empty()
        );
        assert!(matches!(
            session.handle_pointer_down(pointer_event(100.0, 10.0, 0), 164).as_slice(),
            [DndEvent::Start(ev)] if ev.active_id == "card-h"
        ));
        let _ = session.handle_pointer_up(pointer_event(100.0, 10.0, 0));

        // When DOM focus shifts outside any draggable while idle, focused_draggable clears.
        session.apply_dom_geometry(DomGeometrySnapshot {
            focused_draggable: Some(None),
            ..DomGeometrySnapshot::default()
        });
        assert_eq!(session.focused_draggable(), None);
    }

    #[test]
    fn droppable_without_on_drop_comma_accepts_sortable_inheritance_and_tree_pruning() {
        let session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new(
            "tree-sync",
        ))));
        // Register a manual node outside the tree to verify sync_tree_metadata preserves it.
        session
            .borrow_mut()
            .engine_mut()
            .register_draggable(DraggableNode::new(
                "manual-drag",
                Rect::new(500.0, 500.0, 40.0, 40.0),
            ));

        let v1: WebNode<TestMsg> = DndContext::new(
            "tree-sync",
            column(vec![
                SortableContext::new(
                    "lane-1",
                    vec!["s1".into(), "s2".into()],
                    column(vec![
                        SortableItem::new("s1", text("S1")).into_web_node(),
                        SortableItem::new("s2", text("S2")).into_web_node(),
                    ]),
                )
                .into_web_node(),
                Droppable::new("plain-zone", text("Plain"))
                    .accepts(vec!["card".into(), "task".into()])
                    .into_web_node(),
                Droppable::new("comma-zone", text("Comma"))
                    .accepts(vec!["a,b".into()])
                    .into_web_node(),
                Droppable::new("empty-accept", text("Empty Accept"))
                    .accepts(vec!["".into()])
                    .into_web_node(),
            ]),
        )
        .sensors(SensorConfig::Pointer(PointerSensorConfig::immediate()))
        .with_session(Rc::clone(&session))
        .on_drag_end(full_end_msg)
        .into_web_node();

        {
            let mut st = session.borrow_mut();
            let plain = st
                .engine()
                .droppables()
                .iter()
                .find(|d| d.id == "plain-zone")
                .expect("plain-zone registered without on_drop");
            assert_eq!(plain.accepts, vec!["card", "task"]);

            let comma = st
                .engine()
                .droppables()
                .iter()
                .find(|d| d.id == "comma-zone")
                .expect("comma-zone preserves comma group via staging store");
            assert_eq!(comma.accepts, vec!["a,b"]);
            assert!(comma.accepts_draggable(&DragData::new().with_group("a,b")));
            assert!(!comma.accepts_draggable(&DragData::new().with_group("a")));

            let empty_accept = st
                .engine()
                .droppables()
                .iter()
                .find(|d| d.id == "empty-accept")
                .expect("empty-accept preserves single empty group instead of wildcard");
            assert_eq!(empty_accept.accepts, vec![""]);
            assert!(empty_accept.accepts_draggable(&DragData::new().with_group("")));
            assert!(!empty_accept.accepts_draggable(&DragData::new().with_group("card")));
            assert!(!empty_accept.accepts_draggable(&DragData::default()));

            // Seed rects for sortable items and verify inherited container & sortable indices.
            st.apply_dom_geometry(DomGeometrySnapshot {
                draggables: vec![
                    ("s1".into(), Rect::new(0.0, 0.0, 100.0, 40.0)),
                    ("s2".into(), Rect::new(0.0, 50.0, 100.0, 40.0)),
                ],
                droppables: vec![
                    ("s1".into(), Rect::new(0.0, 0.0, 100.0, 40.0)),
                    ("s2".into(), Rect::new(0.0, 50.0, 100.0, 40.0)),
                ],
                ..DomGeometrySnapshot::default()
            });
            let s1_node = st
                .engine()
                .draggables()
                .iter()
                .find(|d| d.id == "s1")
                .unwrap();
            assert_eq!(s1_node.data.container.as_deref(), Some("lane-1"));
        }

        let rendered = render_tree(&v1, None);
        let comma_el = rendered.find_by_attr("data-dnd-droppable", "comma-zone")[0];
        assert!(!comma_el.attrs.contains_key(INTERNAL_DROP_TOKEN_ATTR));
        let empty_el = rendered.find_by_attr("data-dnd-droppable", "empty-accept")[0];
        assert!(!empty_el.attrs.contains_key(INTERNAL_DROP_TOKEN_ATTR));

        let ctx_id = rendered.find_by_attr("data-dnd-context", "tree-sync")[0]
            .draki_id
            .clone();
        let handlers = rendered.handlers.get(&ctx_id).unwrap();
        assert_eq!(
            (handlers.on_pointer_down_many.as_ref().unwrap())(pointer_event(20.0, 20.0, 0)),
            Vec::new()
        );
        let up_msgs = (handlers.on_pointer_up_many.as_ref().unwrap())(pointer_event(20.0, 70.0, 0));
        assert_eq!(
            up_msgs,
            vec![TestMsg::FullEnd(Box::new(DragEndEvent {
                active_id: "s1".into(),
                over_id: Some("s2".into()),
                active_data: DragData::new().with_container("lane-1").with_index(0),
                over_data: Some(DragData::new().with_container("lane-1").with_index(1)),
                active_index: Some(0),
                over_index: Some(1),
                delta: Delta::new(0.0, 50.0),
            }))]
        );

        // Re-render without comma-zone and s2: removed tree nodes are pruned while s1's rect and manual-drag survive.
        let _v2: WebNode<TestMsg> = DndContext::new(
            "tree-sync",
            column(vec![
                SortableContext::new(
                    "lane-1",
                    vec!["s1".into()],
                    SortableItem::new("s1", text("S1")).into_web_node(),
                )
                .into_web_node(),
                Droppable::new("plain-zone", text("Plain")).into_web_node(),
            ]),
        )
        .with_session(Rc::clone(&session))
        .into_web_node();

        let st = session.borrow();
        assert!(
            st.engine()
                .droppables()
                .iter()
                .all(|d| d.id != "comma-zone")
        );
        assert!(st.engine().draggables().iter().all(|d| d.id != "s2"));
        assert!(
            st.engine()
                .draggables()
                .iter()
                .any(|d| d.id == "manual-drag")
        );
        let s1_after = st
            .engine()
            .draggables()
            .iter()
            .find(|d| d.id == "s1")
            .unwrap();
        assert_eq!(s1_after.rect, Rect::new(0.0, 0.0, 100.0, 40.0));
    }

    #[test]
    fn map_web_key_covers_known_legacy_and_unknown_keys() {
        assert_eq!(map_web_key(&key_event(" ")), Some(KeyboardKey::Space));
        assert_eq!(map_web_key(&key_event("Space")), Some(KeyboardKey::Space));
        assert_eq!(
            map_web_key(&key_event("Spacebar")),
            Some(KeyboardKey::Space)
        );
        assert_eq!(map_web_key(&key_event("Enter")), Some(KeyboardKey::Enter));
        assert_eq!(map_web_key(&key_event("Escape")), Some(KeyboardKey::Escape));
        assert_eq!(map_web_key(&key_event("Esc")), Some(KeyboardKey::Escape));
        assert_eq!(
            map_web_key(&key_event("ArrowUp")),
            Some(KeyboardKey::ArrowUp)
        );
        assert_eq!(map_web_key(&key_event("Up")), Some(KeyboardKey::ArrowUp));
        assert_eq!(
            map_web_key(&key_event("ArrowDown")),
            Some(KeyboardKey::ArrowDown)
        );
        assert_eq!(
            map_web_key(&key_event("Down")),
            Some(KeyboardKey::ArrowDown)
        );
        assert_eq!(
            map_web_key(&key_event("ArrowLeft")),
            Some(KeyboardKey::ArrowLeft)
        );
        assert_eq!(
            map_web_key(&key_event("Left")),
            Some(KeyboardKey::ArrowLeft)
        );
        assert_eq!(
            map_web_key(&key_event("ArrowRight")),
            Some(KeyboardKey::ArrowRight)
        );
        assert_eq!(
            map_web_key(&key_event("Right")),
            Some(KeyboardKey::ArrowRight)
        );
        assert_eq!(map_web_key(&key_event("Tab")), None);
        assert_eq!(map_web_key(&key_event("a")), None);
        assert_eq!(map_web_key(&key_event("")), None);
        assert_eq!(map_web_key(&key_event("enter")), None);
    }

    #[test]
    fn delay_sensor_and_monotonic_clock_drive_pending_activation_and_abort() {
        let mut session =
            WebDndSession::new(
                DndConfig::new("delay").with_sensors(vec![SensorConfig::Pointer(
                    PointerSensorConfig::with_delay(100, 5.0),
                )]),
            );
        session.engine_mut().register_draggable(DraggableNode::new(
            "card-d",
            Rect::new(0.0, 0.0, 80.0, 40.0),
        ));

        // Monotonic clock clamps backwards measured timestamps and increments by 16ms when None.
        assert_eq!(session.next_tick_ms(Some(500)), 500);
        assert_eq!(session.next_tick_ms(Some(420)), 500);
        assert_eq!(session.next_tick_ms(None), 516);

        // Moving beyond tolerance (5px) before delay elapses aborts the pending drag.
        assert!(
            session
                .handle_pointer_down(pointer_event(10.0, 10.0, 0), 600)
                .is_empty()
        );
        assert!(session.engine().has_pending());
        assert!(
            session
                .handle_pointer_move(pointer_event(25.0, 10.0, 0), 650)
                .is_empty()
        );
        assert!(!session.engine().has_pending());
        assert!(session.engine().active().is_none());

        // Holding within tolerance until delay elapses activates drag and emits Start + Move.
        assert!(
            session
                .handle_pointer_down(pointer_event(10.0, 10.0, 0), 700)
                .is_empty()
        );
        assert!(
            session
                .handle_pointer_move(pointer_event(12.0, 10.0, 0), 750)
                .is_empty()
        );
        assert!(session.engine().has_pending());
        let activated = session.handle_pointer_move(pointer_event(13.0, 10.0, 0), 800);
        assert_eq!(
            activated,
            vec![
                DndEvent::Start(DragStartEvent {
                    active_id: "card-d".into(),
                    active_data: DragData::default(),
                    active_index: None,
                    origin: Point::new(10.0, 10.0),
                }),
                DndEvent::Move(DragMoveEvent {
                    active_id: "card-d".into(),
                    over_id: None,
                    delta: Delta::new(3.0, 0.0),
                    pointer: Point::new(13.0, 10.0),
                    dragging_rect: Rect::new(3.0, 0.0, 80.0, 40.0),
                }),
            ]
        );
    }

    #[test]
    fn pending_drop_store_enforces_cap_and_rejects_mismatched_message_type() {
        let mut store = PendingDropStore::new();
        let first_token = store.insert(PendingDroppableRegistration::<TestMsg> {
            id: "drop-0".into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
        });
        let mut last_token = first_token;
        for idx in 1..=MAX_PENDING_DROP_REGISTRATIONS {
            last_token = store.insert(PendingDroppableRegistration::<TestMsg> {
                id: format!("drop-{idx}"),
                disabled: false,
                accepts: Vec::new(),
                data: DragData::default(),
                on_drop: None,
            });
        }

        // Oldest entry evicted at cap while newest survives.
        assert_eq!(store.entries.len(), MAX_PENDING_DROP_REGISTRATIONS);
        assert!(store.take::<TestMsg>(first_token).is_none());

        // Mismatched downcast type returns None and removes the entry cleanly without leaking.
        let type_token = store.insert(PendingDroppableRegistration::<TestMsg> {
            id: "typed-drop".into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
        });
        assert!(store.take::<u32>(type_token).is_none());
        assert!(store.take::<TestMsg>(type_token).is_none());

        let newest = store
            .take::<TestMsg>(last_token)
            .expect("newest registration must survive cap eviction");
        assert_eq!(newest.id, format!("drop-{MAX_PENDING_DROP_REGISTRATIONS}"));
    }

    #[test]
    fn pending_drop_store_prunes_unmounted_before_mounted_droppables() {
        let mut store = PendingDropStore::new();
        let mounted = store.insert(PendingDroppableRegistration::<TestMsg> {
            id: "mounted".into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
        });
        let stale = store.insert(PendingDroppableRegistration::<TestMsg> {
            id: "stale".into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
        });
        store.mark_unmounted(stale);
        for idx in 0..(MAX_PENDING_DROP_REGISTRATIONS - 2) {
            store.insert(PendingDroppableRegistration::<TestMsg> {
                id: format!("live-{idx}"),
                disabled: false,
                accepts: Vec::new(),
                data: DragData::default(),
                on_drop: None,
            });
        }
        assert_eq!(store.entries.len(), MAX_PENDING_DROP_REGISTRATIONS);
        let _extra = store.insert(PendingDroppableRegistration::<TestMsg> {
            id: "extra".into(),
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
            on_drop: None,
        });
        assert!(
            store.take::<TestMsg>(stale).is_none(),
            "unmounted registration must be evicted first"
        );
        let kept = store
            .take::<TestMsg>(mounted)
            .expect("mounted droppable must survive eviction");
        assert_eq!(kept.id, "mounted");
    }

    #[test]
    fn collect_tree_metadata_traverses_fragment_preserves_handles_and_applies_multi_handle_and_viewport_bounds()
     {
        let session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new("frag-ctx"))));
        let build_tree = |disabled: bool| -> WebNode<TestMsg> {
            DndContext::new(
                "frag-ctx",
                fragment(vec![
                    Draggable::new("multi-h", text("Multi Handle"))
                        .disabled(disabled)
                        .handle_only(true)
                        .into_web_node(),
                    Droppable::new("zone-a", text("Zone A"))
                        .disabled(disabled)
                        .on_drop(drop_msg)
                        .into_web_node(),
                ]),
            )
            .sensors(SensorConfig::Pointer(PointerSensorConfig::immediate()))
            .modifiers(vec![BuiltinModifier::RestrictToWindowEdges])
            .with_session(Rc::clone(&session))
            .on_drag_move(|ev| TestMsg::Move(ev.delta.x, ev.delta.y))
            .into_web_node()
        };

        let _v1 = build_tree(false);
        {
            let mut st = session.borrow_mut();
            st.apply_dom_geometry(DomGeometrySnapshot {
                viewport_bounds: Some(Rect::new(0.0, 0.0, 200.0, 150.0)),
                draggables: vec![("multi-h".into(), Rect::new(10.0, 10.0, 100.0, 40.0))],
                handles: vec![
                    ("multi-h".into(), Rect::new(12.0, 12.0, 16.0, 16.0)),
                    ("multi-h".into(), Rect::new(90.0, 12.0, 16.0, 16.0)),
                ],
                droppables: vec![("zone-a".into(), Rect::new(100.0, 0.0, 80.0, 80.0))],
                ..DomGeometrySnapshot::default()
            });
        }

        // Re-render preserves both measured handle_rects across sync_tree_metadata.
        let v2 = build_tree(false);
        assert_eq!(
            session.borrow().engine().draggables()[0].handle_rects,
            vec![
                Rect::new(12.0, 12.0, 16.0, 16.0),
                Rect::new(90.0, 12.0, 16.0, 16.0),
            ]
        );

        // Both handle rects activate drag; viewport_bounds clamps movement to [0..200, 0..150].
        let rendered = render_tree(&v2, None);
        let ctx_id = rendered.find_by_attr("data-dnd-context", "frag-ctx")[0]
            .draki_id
            .clone();
        let handlers = rendered.handlers.get(&ctx_id).unwrap();
        let _ = (handlers.on_pointer_down_many.as_ref().unwrap())(pointer_event(95.0, 20.0, 0));
        assert_eq!(session.borrow().engine().active_id(), Some("multi-h"));
        let clamped_move =
            (handlers.on_pointer_move_many.as_ref().unwrap())(pointer_event(500.0, 500.0, 0));
        // Rect(10, 10, 100, 40) inside viewport(0, 0, 200, 150) clamps max delta to (90, 100).
        assert_eq!(clamped_move, vec![TestMsg::Move(90.0, 100.0)]);
        let _ = (handlers.on_pointer_up_many.as_ref().unwrap())(pointer_event(500.0, 500.0, 0));

        // Measuring draggables with 0 handles clears stale handle_rects.
        session
            .borrow_mut()
            .apply_dom_geometry(DomGeometrySnapshot {
                draggables: vec![("multi-h".into(), Rect::new(10.0, 10.0, 100.0, 40.0))],
                ..DomGeometrySnapshot::default()
            });
        assert!(
            session.borrow().engine().draggables()[0]
                .handle_rects
                .is_empty()
        );

        // Re-rendering with disabled=true updates both draggable and droppable disabled state.
        let _v3 = build_tree(true);
        let st = session.borrow();
        assert!(st.engine().draggables()[0].disabled);
        assert!(st.engine().droppables()[0].disabled);
    }

    #[test]
    fn escape_css_attr_value_escapes_quotes_backslashes_nul_and_controls() {
        assert_eq!(escape_css_attr_value("simple-id_1"), "simple-id_1");
        assert_eq!(
            escape_css_attr_value("a\"b\\c\0\n\r\t\x1f"),
            "a\\\"b\\\\c\\fffd \\a \\d \\9 \\1f "
        );
    }
}
