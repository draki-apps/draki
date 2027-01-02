//! Persistent widget state bridge (`InputHost`, `TextBuffer`, `element_tooltip`) for GPUI generated views.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Axis, Bounds, Context, DispatchPhase, Element,
    ElementId, Entity, FocusHandle, Focusable as _, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollHandle, Subscription, Task, Window, point, px,
};
use gpui_component::IndexPath;
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::select::{SearchableVec, SelectDelegate, SelectEvent, SelectItem, SelectState};
use gpui_component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_component::tooltip::Tooltip;

type ScrollHandleObserver = fn(&str, ScrollHandle);

thread_local! {
    static NEXT_SCROLL_HANDLE_ID: Cell<u64> = const { Cell::new(1) };
    static SCROLL_HANDLES_BY_RAW_ID: RefCell<HashMap<String, (u64, ScrollHandle)>> =
        RefCell::new(HashMap::new());
    static SCROLL_HANDLE_OBSERVER: RefCell<Option<ScrollHandleObserver>> = const { RefCell::new(None) };
    static MASKED_FOCUS_HANDLES: RefCell<Vec<FocusHandle>> = const { RefCell::new(Vec::new()) };
}

/// Registers or unregisters a GPUI [`FocusHandle`] as belonging to a masked (`<Input secure>`) input.
pub fn set_masked_focus_handle(handle: &FocusHandle, masked: bool) {
    MASKED_FOCUS_HANDLES.with(|list| {
        let mut list = list.borrow_mut();
        if masked {
            if !list.contains(handle) {
                list.push(handle.clone());
            }
        } else {
            list.retain(|h| h != handle);
        }
    });
}

/// Returns `true` when the currently focused GPUI element in `window` belongs to a masked
/// (`<Input secure>`) input registered with [`InputHost`] or [`set_masked_focus_handle`].
pub fn is_masked_input_focused(window: &Window, cx: &App) -> bool {
    let Some(focused) = window.focused(cx) else {
        return false;
    };
    MASKED_FOCUS_HANDLES.with(|list| list.borrow().iter().any(|h| h == &focused))
}

struct MaskedFocusGuard {
    handle: Option<FocusHandle>,
}

impl MaskedFocusGuard {
    #[cfg(test)]
    const fn none() -> Self {
        Self { handle: None }
    }

    fn new(handle: Option<FocusHandle>) -> Self {
        if let Some(ref h) = handle {
            set_masked_focus_handle(h, true);
        }
        Self { handle }
    }

    fn set_masked(&mut self, handle: &FocusHandle, masked: bool) {
        if masked {
            if self.handle.as_ref() != Some(handle) {
                if let Some(prev) = self.handle.take() {
                    set_masked_focus_handle(&prev, false);
                }
                set_masked_focus_handle(handle, true);
                self.handle = Some(handle.clone());
            }
        } else if let Some(prev) = self.handle.take() {
            set_masked_focus_handle(&prev, false);
        }
    }
}

impl Drop for MaskedFocusGuard {
    fn drop(&mut self) {
        if let Some(prev) = self.handle.take() {
            set_masked_focus_handle(&prev, false);
        }
    }
}

fn next_scroll_handle_id() -> u64 {
    NEXT_SCROLL_HANDLE_ID.with(|cell| {
        let id = cell.get();
        cell.set(id.wrapping_add(1).max(1));
        id
    })
}

/// Returns the [`ScrollHandle`] most recently created for a raw element id.
pub fn scroll_handle_by_id(id: &str) -> Option<ScrollHandle> {
    SCROLL_HANDLES_BY_RAW_ID.with(|map| map.borrow().get(id).map(|(_, handle)| handle.clone()))
}

/// Observes raw scroll ids as [`InputHost::ensure_scroll_handle`] publishes them.
///
/// The callback runs after the registry lock is released, so it may look the handle
/// up again and replay a pending scroll without patching generated render code.
pub fn set_scroll_handle_observer(observer: ScrollHandleObserver) {
    SCROLL_HANDLE_OBSERVER.with(|slot| {
        *slot.borrow_mut() = Some(observer);
    });
}

fn remember_scroll_handle(raw_id: Option<&str>, handle_id: u64, handle: &ScrollHandle) {
    let Some(id) = raw_id.filter(|id| !id.is_empty()) else {
        return;
    };
    let mut already_mapped = false;
    SCROLL_HANDLES_BY_RAW_ID.with(|map| {
        let mut map = map.borrow_mut();
        if let Some((existing_id, _)) = map.get(id)
            && *existing_id == handle_id
        {
            already_mapped = true;
            return;
        }
        map.insert(id.to_string(), (handle_id, handle.clone()));
    });
    if already_mapped {
        return;
    }
    let observer = SCROLL_HANDLE_OBSERVER.with(|slot| *slot.borrow());
    if let Some(observer) = observer {
        observer(id, handle.clone());
    }
}

#[cfg(test)]
pub(crate) fn reset_scroll_handle_registry_for_test() {
    SCROLL_HANDLES_BY_RAW_ID.with(|map| map.borrow_mut().clear());
    SCROLL_HANDLE_OBSERVER.with(|slot| *slot.borrow_mut() = None);
}

/// Callback invoked when a single-line or multi-line input value changes.
pub type InputChangeCallback<A> = Box<dyn Fn(&mut A, String, &mut Window, &mut Context<A>)>;

/// Callback invoked when Enter is pressed inside a single-line input.
pub type InputSubmitCallback<A> = Box<dyn Fn(&mut A, &mut Window, &mut Context<A>)>;

/// Callback invoked when a single-line input receives keyboard focus.
pub type InputFocusCallback<A> = Box<dyn Fn(&mut A, &mut Window, &mut Context<A>)>;

/// Callback invoked when a single-line input loses keyboard focus.
pub type InputBlurCallback<A> = Box<dyn Fn(&mut A, &mut Window, &mut Context<A>)>;

/// Callback invoked when a native slider value changes.
pub type SliderChangeCallback<A> = Box<dyn Fn(&mut A, f32, &mut Window, &mut Context<A>)>;

/// Callback invoked when a native dropdown select or combobox value is confirmed.
pub type SelectConfirmCallback<A> = Box<dyn Fn(&mut A, String, &mut Window, &mut Context<A>)>;

/// Callback invoked when a searchable combobox's search query text changes.
pub type SelectQueryCallback<A> = Box<dyn Fn(&mut A, String, &mut Window, &mut Context<A>)>;

type SharedQueryFn = Box<dyn Fn(String, &mut Window, &mut App)>;
type SharedQueryCallback = Rc<RefCell<Option<SharedQueryFn>>>;

#[derive(Clone, Default)]
struct QueryObserverSlot {
    callback: SharedQueryCallback,
    last_query: Rc<RefCell<String>>,
}

/// Searchable list delegate wrapping [`SearchableVec<String>`] that also forwards search query
/// updates to `<ComboBox onQueryChange={...} />`.
#[derive(Clone)]
pub struct DrakiSelectDelegate {
    inner: SearchableVec<String>,
    query_slot: QueryObserverSlot,
}

impl DrakiSelectDelegate {
    fn new(items: Vec<String>, query_slot: QueryObserverSlot) -> Self {
        Self {
            inner: SearchableVec::new(items),
            query_slot,
        }
    }
}

impl SelectDelegate for DrakiSelectDelegate {
    type Item = String;

    fn sections_count(&self, cx: &App) -> usize {
        self.inner.sections_count(cx)
    }

    fn items_count(&self, section: usize) -> usize {
        self.inner.items_count(section)
    }

    fn item(&self, ix: IndexPath) -> Option<&Self::Item> {
        self.inner.item(ix)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SelectItem<Value = V>,
        V: PartialEq,
    {
        self.inner.position(value)
    }

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Task<()> {
        let task = self.inner.perform_search(query, window, cx);
        let changed = {
            let mut prev = self.query_slot.last_query.borrow_mut();
            if *prev != query {
                prev.clear();
                prev.push_str(query);
                true
            } else {
                false
            }
        };
        if changed {
            let cb_slot = Rc::clone(&self.query_slot.callback);
            let owned_query = query.to_string();
            window.defer(cx, move |window, cx| {
                let guard = cb_slot.borrow();
                if let Some(cb) = guard.as_ref() {
                    cb(owned_query, window, cx);
                }
            });
        }
        task
    }
}

#[derive(Default)]
struct DrakiSliderDragState {
    dragging: Cell<bool>,
    last_move_pos: Cell<Option<Point<Pixels>>>,
}

/// Thin GPUI element wrapper around `gpui_component::slider::Slider` ensuring pointer drags
/// (including thumb-originating drags and single-step synthetic `MouseMove` sequences) update
/// [`SliderState`] to the exact quantized position.
pub struct DrakiSlider {
    id: ElementId,
    inner: AnyElement,
    state: Entity<SliderState>,
    axis: Axis,
    disabled: bool,
}

impl DrakiSlider {
    pub fn new(slider: impl IntoElement, state: &Entity<SliderState>, disabled: bool) -> Self {
        Self {
            id: ("draki-slider", state.entity_id()).into(),
            inner: slider.into_any_element(),
            state: state.clone(),
            axis: Axis::Horizontal,
            disabled,
        }
    }

    pub fn vertical(mut self) -> Self {
        self.axis = Axis::Vertical;
        self
    }
}

pub struct DrakiSliderLayoutState {
    inner: AnyElement,
    drag_state: Rc<DrakiSliderDragState>,
}

impl Element for DrakiSlider {
    type RequestLayoutState = DrakiSliderLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        let drag_state = if let Some(gid) = global_id {
            window.with_element_state(gid, |prev: Option<Rc<DrakiSliderDragState>>, _win| {
                let rc = prev.unwrap_or_else(|| Rc::new(DrakiSliderDragState::default()));
                (Rc::clone(&rc), rc)
            })
        } else {
            Rc::new(DrakiSliderDragState::default())
        };
        let mut inner = std::mem::replace(&mut self.inner, gpui::Empty.into_any_element());
        let layout_id = inner.request_layout(window, cx);
        (layout_id, DrakiSliderLayoutState { inner, drag_state })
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
        layout_state.inner.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        layout_state.inner.paint(window, cx);
        if self.disabled {
            layout_state.drag_state.dragging.set(false);
            layout_state.drag_state.last_move_pos.set(None);
            return;
        }

        let axis = self.axis;
        let state_down = self.state.clone();
        let drag_down = Rc::clone(&layout_state.drag_state);
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, _window, _cx| {
            if phase != DispatchPhase::Bubble
                || ev.button != MouseButton::Left
                || !bounds.contains(&ev.position)
            {
                return;
            }
            let _ = &state_down;
            drag_down.dragging.set(true);
            drag_down.last_move_pos.set(None);
        });

        let state_move = self.state.clone();
        let drag_move = Rc::clone(&layout_state.drag_state);
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || !drag_move.dragging.get()
                || ev.pressed_button != Some(MouseButton::Left)
            {
                return;
            }
            drag_move.last_move_pos.set(Some(ev.position));
            if !cx.has_active_drag() {
                let pos = ev.position;
                state_move.update(cx, |state, cx| {
                    let sb = state.bounds();
                    if sb.size.width > px(0.0) || sb.size.height > px(0.0) {
                        state.update_value_by_position(axis, pos, false, window, cx);
                    }
                });
            }
        });

        let state_up = self.state.clone();
        let drag_up = Rc::clone(&layout_state.drag_state);
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                return;
            }
            if drag_up.dragging.replace(false) {
                let last_pos = drag_up.last_move_pos.take();
                if last_pos != Some(ev.position) && last_pos.is_some() && !cx.has_active_drag() {
                    let pos = ev.position;
                    state_up.update(cx, |state, cx| {
                        let sb = state.bounds();
                        if sb.size.width > px(0.0) || sb.size.height > px(0.0) {
                            state.update_value_by_position(axis, pos, false, window, cx);
                        }
                        state.handle_release(cx);
                    });
                }
            }
        });
    }
}

/// Wraps a custom GPUI element builder into a reusable tooltip factory compatible with
/// `gpui::StatefulInteractiveElement::tooltip`.
///
/// Internally shares `builder` via `Rc` so non-`Copy` captures (such as `String` or `Entity<A>`)
/// can be moved into a single closure and reused across repeated hovers without manual cloning.
pub fn element_tooltip<E, F>(builder: F) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static
where
    E: IntoElement,
    F: Fn(&mut Window, &mut App) -> E + 'static,
{
    let builder = Rc::new(builder);
    move |window, cx| {
        let builder = Rc::clone(&builder);
        Tooltip::element(move |window, cx| builder(window, cx)).build(window, cx)
    }
}

/// Headless-testable plain text buffer backing `<TextEditor>` state in GPUI apps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextBuffer {
    text: String,
}

impl TextBuffer {
    /// Creates a new [`TextBuffer`] initialized with `text`.
    pub fn with_text(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    /// Returns the buffer's current contents as a string slice.
    #[inline]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the buffer's contents.
    #[inline]
    pub fn set_text(&mut self, next: impl Into<String>) {
        self.text = next.into();
    }
}

impl AsRef<str> for TextBuffer {
    #[inline]
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for TextBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[derive(Debug, Default)]
struct SyncTracker {
    last_synced: String,
}

impl SyncTracker {
    fn new(initial: impl Into<String>) -> Self {
        Self {
            last_synced: initial.into(),
        }
    }

    fn take_programmatic_sync(&mut self, value: &str) -> bool {
        if self.last_synced == value {
            return false;
        }
        self.last_synced.clear();
        self.last_synced.push_str(value);
        true
    }

    fn record_user_change(&mut self, value: String) {
        self.last_synced = value;
    }
}

const SLIDER_SYNC_EPSILON: f32 = 1e-5;

fn slider_f32_eq(a: f32, b: f32) -> bool {
    if a.is_nan() && b.is_nan() {
        return true;
    }
    if a.is_nan() || b.is_nan() {
        return false;
    }
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= SLIDER_SYNC_EPSILON
}

#[derive(Debug, Default)]
struct SliderSyncTracker {
    last_synced: f32,
}

impl SliderSyncTracker {
    fn new(initial: f32) -> Self {
        Self {
            last_synced: initial,
        }
    }

    fn take_programmatic_sync(&mut self, value: f32) -> bool {
        if slider_f32_eq(self.last_synced, value) {
            return false;
        }
        self.last_synced = value;
        true
    }

    fn record_user_change(&mut self, value: f32) {
        self.last_synced = value;
    }
}

#[derive(Debug, Default)]
struct SelectSyncTracker {
    last_synced: Option<String>,
}

impl SelectSyncTracker {
    fn new(initial: Option<&str>) -> Self {
        Self {
            last_synced: initial.map(str::to_string),
        }
    }

    fn take_programmatic_sync(&mut self, selected: Option<&str>) -> bool {
        if self.last_synced.as_deref() == selected {
            return false;
        }
        self.last_synced = selected.map(str::to_string);
        true
    }

    fn record_user_change(&mut self, selected: Option<String>) {
        self.last_synced = selected;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InputPropDiff {
    value: bool,
    placeholder: bool,
    masked: bool,
}

impl InputPropDiff {
    fn any(self) -> bool {
        self.value || self.placeholder || self.masked
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextareaPropDiff {
    value: bool,
    placeholder: bool,
}

impl TextareaPropDiff {
    fn any(self) -> bool {
        self.value || self.placeholder
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SliderPropDiff {
    min: bool,
    max: bool,
    step: bool,
    value: bool,
}

impl SliderPropDiff {
    fn any(self) -> bool {
        self.min || self.max || self.step || self.value
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SelectPropDiff {
    options: bool,
    selected: bool,
    searchable: bool,
}

impl SelectPropDiff {
    fn any(self) -> bool {
        self.options || self.selected || self.searchable
    }
}

struct CallbackSlot<C> {
    inner: Rc<RefCell<C>>,
}

impl<C> Clone for CallbackSlot<C> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<C> CallbackSlot<C> {
    fn new(value: C) -> Self {
        Self {
            inner: Rc::new(RefCell::new(value)),
        }
    }

    fn replace(&self, next: C) {
        // Move the previous callback out of the RefMut borrow before dropping it so a Drop impl
        // that inspects the slot cannot trigger a re-entrant RefCell borrow panic.
        let _prev = { std::mem::replace(&mut *self.inner.borrow_mut(), next) };
    }

    fn read_with<R>(&self, f: impl FnOnce(&C) -> R) -> R {
        let borrow = self.inner.borrow();
        f(&borrow)
    }
}

struct InputCallbacks<A> {
    on_change: Option<Rc<InputChangeCallback<A>>>,
    on_submit: Option<Rc<InputSubmitCallback<A>>>,
    on_focus: Option<Rc<InputFocusCallback<A>>>,
    on_blur: Option<Rc<InputBlurCallback<A>>>,
}

impl<A> InputCallbacks<A> {
    fn new(
        on_change: Option<InputChangeCallback<A>>,
        on_submit: Option<InputSubmitCallback<A>>,
        on_focus: Option<InputFocusCallback<A>>,
        on_blur: Option<InputBlurCallback<A>>,
    ) -> Self {
        Self {
            on_change: on_change.map(Rc::new),
            on_submit: on_submit.map(Rc::new),
            on_focus: on_focus.map(Rc::new),
            on_blur: on_blur.map(Rc::new),
        }
    }
}

struct TextareaCallbacks<A> {
    on_change: Option<Rc<InputChangeCallback<A>>>,
}

impl<A> TextareaCallbacks<A> {
    fn new(on_change: Option<InputChangeCallback<A>>) -> Self {
        Self {
            on_change: on_change.map(Rc::new),
        }
    }
}

struct SliderCallbacks<A> {
    on_change: Option<Rc<SliderChangeCallback<A>>>,
}

impl<A> SliderCallbacks<A> {
    fn new(on_change: Option<SliderChangeCallback<A>>) -> Self {
        Self {
            on_change: on_change.map(Rc::new),
        }
    }
}

struct SelectCallbacks<A> {
    on_select: Option<Rc<SelectConfirmCallback<A>>>,
}

impl<A> SelectCallbacks<A> {
    fn new(on_select: Option<SelectConfirmCallback<A>>) -> Self {
        Self {
            on_select: on_select.map(Rc::new),
        }
    }
}

struct InputRecord<E, S> {
    entity: E,
    sync: Rc<RefCell<SyncTracker>>,
    last_seen_frame: u64,
    raw_id: Option<String>,
    pending_snap_to_end: Cell<bool>,
    last_placeholder: String,
    last_masked: bool,
    masked_guard: MaskedFocusGuard,
    callbacks: Rc<dyn Any>,
    _subscription: S,
}

impl<E, S> InputRecord<E, S> {
    fn compute_prop_diff(&mut self, value: &str, placeholder: &str, masked: bool) -> InputPropDiff {
        let value_changed = { self.sync.borrow_mut().take_programmatic_sync(value) };
        let placeholder_changed = if self.last_placeholder != placeholder {
            self.last_placeholder.clear();
            self.last_placeholder.push_str(placeholder);
            true
        } else {
            false
        };
        let masked_changed = if self.last_masked != masked {
            self.last_masked = masked;
            true
        } else {
            false
        };
        InputPropDiff {
            value: value_changed,
            placeholder: placeholder_changed,
            masked: masked_changed,
        }
    }
}

struct TextareaRecord<E, S> {
    entity: E,
    sync: Rc<RefCell<SyncTracker>>,
    last_seen_frame: u64,
    pending_snap_to_end: Cell<bool>,
    last_placeholder: String,
    callbacks: Rc<dyn Any>,
    _subscription: S,
}

impl<E, S> TextareaRecord<E, S> {
    fn compute_prop_diff(&mut self, value: &str, placeholder: &str) -> TextareaPropDiff {
        let value_changed = { self.sync.borrow_mut().take_programmatic_sync(value) };
        let placeholder_changed = if self.last_placeholder != placeholder {
            self.last_placeholder.clear();
            self.last_placeholder.push_str(placeholder);
            true
        } else {
            false
        };
        TextareaPropDiff {
            value: value_changed,
            placeholder: placeholder_changed,
        }
    }
}

struct SliderRecord<E, S> {
    entity: E,
    sync: Rc<RefCell<SliderSyncTracker>>,
    last_seen_frame: u64,
    last_min: f32,
    last_max: f32,
    last_step: f32,
    callbacks: Rc<dyn Any>,
    _subscription: S,
}

impl<E, S> SliderRecord<E, S> {
    fn compute_prop_diff(&mut self, min: f32, max: f32, step: f32, value: f32) -> SliderPropDiff {
        let min_changed = if !slider_f32_eq(self.last_min, min) {
            self.last_min = min;
            true
        } else {
            false
        };
        let max_changed = if !slider_f32_eq(self.last_max, max) {
            self.last_max = max;
            true
        } else {
            false
        };
        let step_changed = if !slider_f32_eq(self.last_step, step) {
            self.last_step = step;
            true
        } else {
            false
        };
        let value_changed = { self.sync.borrow_mut().take_programmatic_sync(value) };
        SliderPropDiff {
            min: min_changed,
            max: max_changed,
            step: step_changed,
            value: value_changed,
        }
    }
}

struct SelectRecord<E, S> {
    entity: E,
    sync: Rc<RefCell<SelectSyncTracker>>,
    last_seen_frame: u64,
    last_options: Vec<String>,
    last_searchable: bool,
    trigger_focus: Option<FocusHandle>,
    query_slot: QueryObserverSlot,
    callbacks: Rc<dyn Any>,
    _subscription: S,
}

impl<E, S> SelectRecord<E, S> {
    fn compute_prop_diff(
        &mut self,
        options: &[String],
        selected: Option<&str>,
        searchable: bool,
    ) -> SelectPropDiff {
        let options_changed = if self.last_options.as_slice() != options {
            self.last_options = options.to_vec();
            true
        } else {
            false
        };
        let selected_changed = { self.sync.borrow_mut().take_programmatic_sync(selected) };
        let searchable_changed = if self.last_searchable != searchable {
            self.last_searchable = searchable;
            true
        } else {
            false
        };
        SelectPropDiff {
            options: options_changed,
            selected: selected_changed,
            searchable: searchable_changed,
        }
    }
}

struct ScrollRecord<H> {
    handle: H,
    handle_id: u64,
    last_seen_frame: u64,
    raw_id: Option<String>,
    last_scroll_to_index: Option<usize>,
}

struct KeyedInputStore<I, T, L, D, H, S> {
    frame_seq: u64,
    inputs: HashMap<String, InputRecord<I, S>>,
    textareas: HashMap<String, TextareaRecord<T, S>>,
    sliders: HashMap<String, SliderRecord<L, S>>,
    selects: HashMap<String, SelectRecord<D, S>>,
    scroll_handles: HashMap<String, ScrollRecord<H>>,
    focus_aliases: HashMap<String, String>,
    scroll_aliases: HashMap<String, String>,
    frame_tracking: bool,
    seen_inputs: usize,
    seen_textareas: usize,
    seen_sliders: usize,
    seen_selects: usize,
    seen_scroll_handles: usize,
    wrapped_epoch: bool,
    dirty_mid_frame: bool,
}

impl<I, T, L, D, H, S> Default for KeyedInputStore<I, T, L, D, H, S> {
    fn default() -> Self {
        Self {
            frame_seq: 0,
            inputs: HashMap::new(),
            textareas: HashMap::new(),
            sliders: HashMap::new(),
            selects: HashMap::new(),
            scroll_handles: HashMap::new(),
            focus_aliases: HashMap::new(),
            scroll_aliases: HashMap::new(),
            frame_tracking: false,
            seen_inputs: 0,
            seen_textareas: 0,
            seen_sliders: 0,
            seen_selects: 0,
            seen_scroll_handles: 0,
            wrapped_epoch: false,
            dirty_mid_frame: false,
        }
    }
}

impl<I, T, L, D, H, S> KeyedInputStore<I, T, L, D, H, S> {
    fn len(&self) -> usize {
        self.inputs.len()
            + self.textareas.len()
            + self.sliders.len()
            + self.selects.len()
            + self.scroll_handles.len()
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn mark_input_touched(&mut self, key: &str) {
        if let Some(entry) = self.inputs.get_mut(key)
            && entry.last_seen_frame != self.frame_seq
        {
            entry.last_seen_frame = self.frame_seq;
            if self.frame_tracking {
                self.seen_inputs += 1;
            }
        }
    }

    fn mark_textarea_touched(&mut self, key: &str) {
        if let Some(entry) = self.textareas.get_mut(key)
            && entry.last_seen_frame != self.frame_seq
        {
            entry.last_seen_frame = self.frame_seq;
            if self.frame_tracking {
                self.seen_textareas += 1;
            }
        }
    }

    fn mark_slider_touched(&mut self, key: &str) {
        if let Some(entry) = self.sliders.get_mut(key)
            && entry.last_seen_frame != self.frame_seq
        {
            entry.last_seen_frame = self.frame_seq;
            if self.frame_tracking {
                self.seen_sliders += 1;
            }
        }
    }

    fn mark_select_touched(&mut self, key: &str) {
        if let Some(entry) = self.selects.get_mut(key)
            && entry.last_seen_frame != self.frame_seq
        {
            entry.last_seen_frame = self.frame_seq;
            if self.frame_tracking {
                self.seen_selects += 1;
            }
        }
    }

    fn mark_scroll_handle_touched(&mut self, key: &str) {
        if let Some(entry) = self.scroll_handles.get_mut(key)
            && entry.last_seen_frame != self.frame_seq
        {
            entry.last_seen_frame = self.frame_seq;
            if self.frame_tracking {
                self.seen_scroll_handles += 1;
            }
        }
    }

    fn insert_input(&mut self, key: String, mut record: InputRecord<I, S>) {
        record.last_seen_frame = self.frame_seq;
        let replaced = self.inputs.insert(key, record);
        if self.frame_tracking {
            let already_counted = replaced
                .as_ref()
                .is_some_and(|prev| prev.last_seen_frame == self.frame_seq);
            if !already_counted {
                self.seen_inputs += 1;
            }
        }
    }

    fn insert_textarea(&mut self, key: String, mut record: TextareaRecord<T, S>) {
        record.last_seen_frame = self.frame_seq;
        let replaced = self.textareas.insert(key, record);
        if self.frame_tracking {
            let already_counted = replaced
                .as_ref()
                .is_some_and(|prev| prev.last_seen_frame == self.frame_seq);
            if !already_counted {
                self.seen_textareas += 1;
            }
        }
    }

    fn insert_slider(&mut self, key: String, mut record: SliderRecord<L, S>) {
        record.last_seen_frame = self.frame_seq;
        let replaced = self.sliders.insert(key, record);
        if self.frame_tracking {
            let already_counted = replaced
                .as_ref()
                .is_some_and(|prev| prev.last_seen_frame == self.frame_seq);
            if !already_counted {
                self.seen_sliders += 1;
            }
        }
    }

    fn insert_select(&mut self, key: String, mut record: SelectRecord<D, S>) {
        record.last_seen_frame = self.frame_seq;
        let replaced = self.selects.insert(key, record);
        if self.frame_tracking {
            let already_counted = replaced
                .as_ref()
                .is_some_and(|prev| prev.last_seen_frame == self.frame_seq);
            if !already_counted {
                self.seen_selects += 1;
            }
        }
    }

    fn insert_scroll_handle(&mut self, key: String, mut record: ScrollRecord<H>) {
        record.last_seen_frame = self.frame_seq;
        let replaced = self.scroll_handles.insert(key, record);
        if self.frame_tracking {
            let already_counted = replaced
                .as_ref()
                .is_some_and(|prev| prev.last_seen_frame == self.frame_seq);
            if !already_counted {
                self.seen_scroll_handles += 1;
            }
        }
    }

    fn register_focus_alias(&mut self, raw_id: &str, key: &str) {
        if !raw_id.is_empty() && raw_id != key {
            if self.focus_aliases.get(raw_id).map(String::as_str) == Some(key) {
                return;
            }
            self.focus_aliases
                .insert(raw_id.to_string(), key.to_string());
        }
    }

    fn register_scroll_alias(&mut self, raw_id: &str, key: &str) {
        if !raw_id.is_empty() && raw_id != key {
            if self.scroll_aliases.get(raw_id).map(String::as_str) == Some(key) {
                return;
            }
            self.scroll_aliases
                .insert(raw_id.to_string(), key.to_string());
        }
    }

    fn resolve_focus_key<'a>(&'a self, id_or_key: &'a str) -> &'a str {
        if self.inputs.contains_key(id_or_key)
            || self.textareas.contains_key(id_or_key)
            || self.selects.contains_key(id_or_key)
        {
            return id_or_key;
        }
        self.focus_aliases
            .get(id_or_key)
            .map(String::as_str)
            .unwrap_or(id_or_key)
    }

    fn resolve_scroll_key<'a>(&'a self, id_or_key: &'a str) -> &'a str {
        if self.scroll_handles.contains_key(id_or_key) {
            return id_or_key;
        }
        self.scroll_aliases
            .get(id_or_key)
            .or_else(|| self.focus_aliases.get(id_or_key))
            .map(String::as_str)
            .unwrap_or(id_or_key)
    }

    fn get_active_scroll_handle(&self, id_or_key: &str) -> Option<&H> {
        let key = self.resolve_scroll_key(id_or_key);
        let entry = self.scroll_handles.get(key)?;
        (entry.last_seen_frame == self.frame_seq).then_some(&entry.handle)
    }

    fn prune_stale_aliases(&mut self) {
        self.focus_aliases.retain(|_, key| {
            self.inputs.contains_key(key)
                || self.textareas.contains_key(key)
                || self.selects.contains_key(key)
                || self.sliders.contains_key(key)
        });
        self.scroll_aliases
            .retain(|_, key| self.scroll_handles.contains_key(key));
    }

    fn has_focused_entry(
        &self,
        is_input_focused: impl Fn(&I) -> bool,
        is_textarea_focused: impl Fn(&T) -> bool,
        is_select_focused: impl Fn(&D, Option<&FocusHandle>) -> bool,
    ) -> bool {
        let active_frame = self.frame_seq;
        self.inputs
            .values()
            .any(|entry| entry.last_seen_frame == active_frame && is_input_focused(&entry.entity))
            || self.textareas.values().any(|entry| {
                entry.last_seen_frame == active_frame && is_textarea_focused(&entry.entity)
            })
            || self.selects.values().any(|entry| {
                entry.last_seen_frame == active_frame
                    && entry.last_searchable
                    && is_select_focused(&entry.entity, entry.trigger_focus.as_ref())
            })
    }

    fn remove(&mut self, key: &str) -> bool {
        if self.frame_tracking {
            self.dirty_mid_frame = true;
        }
        let removed_input = self.inputs.remove(key).is_some();
        let removed_textarea = self.textareas.remove(key).is_some();
        let removed_slider = self.sliders.remove(key).is_some();
        let removed_select = self.selects.remove(key).is_some();
        let removed_scroll = self.scroll_handles.remove(key).is_some();
        self.prune_stale_aliases();
        removed_input || removed_textarea || removed_slider || removed_select || removed_scroll
    }

    fn retain_keys(&mut self, active: &HashSet<String>) {
        if self.frame_tracking {
            self.dirty_mid_frame = true;
        }
        self.inputs.retain(|k, _| active.contains(k));
        self.textareas.retain(|k, _| active.contains(k));
        self.sliders.retain(|k, _| active.contains(k));
        self.selects.retain(|k, _| active.contains(k));
        self.scroll_handles.retain(|k, _| active.contains(k));
        self.prune_stale_aliases();
    }

    fn clear_prefix(&mut self, prefix: &str) -> usize {
        if self.frame_tracking {
            self.dirty_mid_frame = true;
        }
        let before = self.len();
        self.inputs.retain(|k, _| !k.starts_with(prefix));
        self.textareas.retain(|k, _| !k.starts_with(prefix));
        self.sliders.retain(|k, _| !k.starts_with(prefix));
        self.selects.retain(|k, _| !k.starts_with(prefix));
        self.scroll_handles.retain(|k, _| !k.starts_with(prefix));
        self.prune_stale_aliases();
        before - self.len()
    }

    fn clear(&mut self) {
        self.inputs.clear();
        self.textareas.clear();
        self.sliders.clear();
        self.selects.clear();
        self.scroll_handles.clear();
        self.focus_aliases.clear();
        self.scroll_aliases.clear();
        self.frame_tracking = false;
        self.seen_inputs = 0;
        self.seen_textareas = 0;
        self.seen_sliders = 0;
        self.seen_selects = 0;
        self.seen_scroll_handles = 0;
        self.wrapped_epoch = false;
        self.dirty_mid_frame = false;
    }

    fn begin_frame(&mut self) {
        let next_seq = self.frame_seq.wrapping_add(1);
        self.wrapped_epoch = next_seq == 0;
        self.frame_seq = next_seq;
        self.frame_tracking = true;
        self.seen_inputs = 0;
        self.seen_textareas = 0;
        self.seen_sliders = 0;
        self.seen_selects = 0;
        self.seen_scroll_handles = 0;
        self.dirty_mid_frame = false;
    }

    fn end_frame(&mut self) -> usize {
        if !self.frame_tracking {
            return 0;
        }
        self.frame_tracking = false;
        // Steady-state O(1) fast path: when every cached entry was re-touched in this frame and
        // no mid-frame removal or u64 epoch wrap occurred, skip all 7 HashMap::retain scans.
        if !self.wrapped_epoch
            && !self.dirty_mid_frame
            && self.seen_inputs == self.inputs.len()
            && self.seen_textareas == self.textareas.len()
            && self.seen_sliders == self.sliders.len()
            && self.seen_selects == self.selects.len()
            && self.seen_scroll_handles == self.scroll_handles.len()
        {
            return 0;
        }

        let before = self.len();
        let active_frame = self.frame_seq;
        if self.seen_inputs != self.inputs.len() || self.wrapped_epoch || self.dirty_mid_frame {
            self.inputs.retain(|_, r| r.last_seen_frame == active_frame);
        }
        if self.seen_textareas != self.textareas.len() || self.wrapped_epoch || self.dirty_mid_frame
        {
            self.textareas
                .retain(|_, r| r.last_seen_frame == active_frame);
        }
        if self.seen_sliders != self.sliders.len() || self.wrapped_epoch || self.dirty_mid_frame {
            self.sliders
                .retain(|_, r| r.last_seen_frame == active_frame);
        }
        if self.seen_selects != self.selects.len() || self.wrapped_epoch || self.dirty_mid_frame {
            self.selects
                .retain(|_, r| r.last_seen_frame == active_frame);
        }
        if self.seen_scroll_handles != self.scroll_handles.len()
            || self.wrapped_epoch
            || self.dirty_mid_frame
        {
            self.scroll_handles
                .retain(|_, r| r.last_seen_frame == active_frame);
        }
        let pruned = before - self.len();
        if pruned > 0 || self.dirty_mid_frame {
            self.prune_stale_aliases();
        }
        pruned
    }
}

type GpuiWidgetStore = KeyedInputStore<
    Entity<InputState>,
    Entity<TextareaState>,
    Entity<SliderState>,
    Entity<SelectState<DrakiSelectDelegate>>,
    ScrollHandle,
    Subscription,
>;

/// Manages persistent `gpui-component` widget state entities ([`InputState`], [`TextareaState`],
/// [`SliderState`], [`SelectState`]) and GPUI [`ScrollHandle`] instances across render frames
/// while synchronizing programmatic Rust state updates cleanly.
#[derive(Default)]
pub struct InputHost {
    store: GpuiWidgetStore,
}

impl fmt::Debug for InputHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputHost")
            .field("inputs", &self.store.inputs.len())
            .field("textareas", &self.store.textareas.len())
            .field("sliders", &self.store.sliders.len())
            .field("selects", &self.store.selects.len())
            .field("scroll_handles", &self.store.scroll_handles.len())
            .finish()
    }
}

/// Returns `true` if `ctx` belongs to a `gpui-component` / `gpui-base` text-entry surface
/// (`Input`, `Textarea`, `Editor`, `NumberInput`, `TimeField`).
fn is_text_input_context(ctx: &gpui::KeyContext) -> bool {
    ctx.contains("Input") || ctx.contains("NumberInput") || ctx.contains("TimeField")
}

/// Checks whether the currently focused element in `window` sits inside a non-`InputHost`
/// GPUI text input context (such as dialogs, sheets, search panels, or the GPUI Inspector's
/// `Editor` fields) without requiring `&mut App` or panicking when `gpui_component::Root` is absent.
///
/// Checking `focused.is_rendered(window)` before calling `window.context_stack()` also guards
/// against pre-first-draw dispatch trees (where `nodes[0]` does not yet exist) and unmounted
/// focus handles falling back to the root node context.
fn has_focused_text_context(window: &Window, cx: &gpui::App) -> bool {
    let Some(focused) = window.focused(cx) else {
        return false;
    };
    if !focused.is_rendered(window) {
        return false;
    }
    window.context_stack().iter().any(is_text_input_context)
}

impl InputHost {
    /// Creates an empty [`InputHost`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if any mounted `InputHost` input/textarea/searchable-select or any other GPUI
    /// text input surface (dialogs, sheets, Inspector editors, `NumberInput`, `TimeField`) currently
    /// holds focus.
    ///
    /// Uses `window.context_stack()` alongside `self.store` rather than
    /// `gpui_component::WindowExt::has_focused_input`, because `WindowExt` requires `(&mut Window, &mut App)`
    /// and panics if `gpui_component::Root` is not mounted in the window.
    pub fn has_focused_input(&self, window: &Window, cx: &gpui::App) -> bool {
        use gpui::Focusable as _;
        if window.focused(cx).is_none() {
            return false;
        }
        self.store.has_focused_entry(
            |entity| entity.read(cx).focus_handle(cx).is_focused(window),
            |entity| entity.read(cx).focus_handle(cx).is_focused(window),
            |entity, trigger_focus| {
                // Only treat a searchable `<ComboBox>` as a focused text input while its search
                // popup is actually open (`focus_handle` switches from trigger to list/query_input).
                let fh = entity.read(cx).focus_handle(cx);
                trigger_focus.is_some_and(|tf| &fh != tf) && fh.is_focused(window)
            },
        ) || has_focused_text_context(window, cx)
    }

    /// Returns the total number of cached widget entities and scroll handles.
    pub fn len(&self) -> usize {
        self.store.len()
    }

    /// Returns `true` if no widget entities or scroll handles are cached.
    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }

    /// Drops any cached entry matching `key`, releasing its entity/handle and subscription.
    pub fn remove(&mut self, key: &str) -> bool {
        self.store.remove(key)
    }

    /// Retains only entries whose keys appear in `active`, dropping unmounted entries.
    pub fn retain_keys(&mut self, active: &HashSet<String>) {
        self.store.retain_keys(active);
    }

    /// Drops all entries whose keys start with `prefix`, returning the number of removed entries.
    pub fn clear_prefix(&mut self, prefix: &str) -> usize {
        self.store.clear_prefix(prefix)
    }

    /// Drops all cached widget states, scroll handles, and aliases.
    pub fn clear(&mut self) {
        self.store.clear();
    }

    /// Advances the active render frame generation and begins a frame mark-and-sweep pass.
    /// Pair with [`Self::end_frame`] to drop untouched entries.
    pub fn begin_frame(&mut self) {
        self.store.begin_frame();
    }

    /// Completes a frame pass started by [`Self::begin_frame`], dropping entries not touched
    /// during the frame and returning the number of pruned entries.
    pub fn end_frame(&mut self) -> usize {
        self.store.end_frame()
    }

    /// Registers a mapping from an author-supplied raw TSX `id` (e.g. `"email"`) to a scoped
    /// `InputHost` key (e.g. `"page_login_email"`) so [`Self::focus_by_id`] resolves either form.
    ///
    /// Stale aliases are pruned automatically when the target key is removed or swept by
    /// [`Self::end_frame`].
    pub fn register_focus_alias(&mut self, raw_id: &str, key: &str) {
        self.store.register_focus_alias(raw_id, key);
    }

    /// Focuses a hosted [`InputState`], [`TextareaState`], or [`SelectState`] by either its
    /// raw TSX `id` alias or its scoped `InputHost` key.
    ///
    /// Returns `true` if a mounted widget matched `id_or_key` and received focus.
    pub fn focus_by_id(&self, id_or_key: &str, window: &mut Window, cx: &mut App) -> bool {
        use gpui::Focusable as _;
        let key = self.store.resolve_focus_key(id_or_key);
        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.inputs.get(key)
            && entry.last_seen_frame == active_frame
        {
            let handle = entry.entity.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            return true;
        }
        if let Some(entry) = self.store.textareas.get(key)
            && entry.last_seen_frame == active_frame
        {
            let handle = entry.entity.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            return true;
        }
        if let Some(entry) = self.store.selects.get(key)
            && entry.last_seen_frame == active_frame
        {
            let handle = entry.entity.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            return true;
        }
        false
    }

    /// Advances keyboard focus to the next focusable element in `window`.
    pub fn focus_next(window: &mut Window, cx: &mut App) {
        window.focus_next(cx);
    }

    /// Moves keyboard focus to the previous focusable element in `window`.
    pub fn focus_previous(window: &mut Window, cx: &mut App) {
        window.focus_prev(cx);
    }

    /// Returns (or lazily creates) a persistent [`ScrollHandle`] for `key`, optionally binding a
    /// raw TSX `id` alias (`raw_id -> key`) for [`Self::snap_to_end`] and scroll offset queries.
    pub fn ensure_scroll_handle(&mut self, key: &str, raw_id: Option<&str>) -> ScrollHandle {
        self.store.mark_scroll_handle_touched(key);
        let normalized_raw_id = raw_id.filter(|id| !id.is_empty() && *id != key);
        let active_frame = self.store.frame_seq;

        let (handle_id, handle) = if let Some(entry) = self.store.scroll_handles.get_mut(key) {
            entry.last_seen_frame = active_frame;
            let prev_alias = if entry.raw_id.as_deref() != normalized_raw_id {
                std::mem::replace(&mut entry.raw_id, normalized_raw_id.map(str::to_string))
            } else {
                None
            };
            let handle_id = entry.handle_id;
            let handle = entry.handle.clone();
            if let Some(old) = prev_alias
                && self.store.scroll_aliases.get(&old).map(String::as_str) == Some(key)
            {
                self.store.scroll_aliases.remove(&old);
            }
            if let Some(alias) = normalized_raw_id {
                self.store.register_scroll_alias(alias, key);
            }
            (handle_id, handle)
        } else {
            if let Some(alias) = normalized_raw_id {
                self.store.register_scroll_alias(alias, key);
            }
            let handle_id = next_scroll_handle_id();
            let handle = ScrollHandle::new();
            self.store.insert_scroll_handle(
                key.to_string(),
                ScrollRecord {
                    handle: handle.clone(),
                    handle_id,
                    last_seen_frame: active_frame,
                    raw_id: normalized_raw_id.map(str::to_string),
                    last_scroll_to_index: None,
                },
            );
            (handle_id, handle)
        };
        remember_scroll_handle(raw_id, handle_id, &handle);
        handle
    }

    /// Scrolls the active [`ScrollHandle`] matching `id_or_key` to its bottom edge, or queues a
    /// cursor snap-to-end on the active [`InputState`] / [`TextareaState`] matching `id_or_key`
    /// (resolved by either raw TSX `id` alias or scoped `InputHost` key).
    ///
    /// Returns `true` if a matching scroll handle or text input was found.
    pub fn snap_to_end(&self, id_or_key: &str) -> bool {
        if let Some(handle) = self.store.get_active_scroll_handle(id_or_key) {
            handle.scroll_to_bottom();
            return true;
        }
        let key = self.store.resolve_focus_key(id_or_key);
        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.inputs.get(key)
            && entry.last_seen_frame == active_frame
        {
            entry.pending_snap_to_end.set(true);
            return true;
        }
        if let Some(entry) = self.store.textareas.get(key)
            && entry.last_seen_frame == active_frame
        {
            entry.pending_snap_to_end.set(true);
            return true;
        }
        false
    }

    /// Immediately moves the caret to the end of the text in the active [`InputState`] or
    /// [`TextareaState`] matching `id_or_key` (raw `id` alias or scoped key).
    ///
    /// Returns `true` if a matching text input was found and updated.
    pub fn snap_to_end_input(&self, id_or_key: &str, cx: &mut App) -> bool {
        let key = self.store.resolve_focus_key(id_or_key);
        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.inputs.get(key)
            && entry.last_seen_frame == active_frame
        {
            entry.pending_snap_to_end.set(false);
            entry.entity.update(cx, |state, cx| {
                let end = state.value().len();
                state.set_selected_range(end..end, cx);
            });
            return true;
        }
        if let Some(entry) = self.store.textareas.get(key)
            && entry.last_seen_frame == active_frame
        {
            entry.pending_snap_to_end.set(false);
            entry.entity.update(cx, |state, cx| {
                let end = state.value().len();
                state.set_selected_range(end..end, cx);
            });
            return true;
        }
        false
    }

    /// Scrolls the active [`ScrollHandle`] matching `id_or_key` (either a raw TSX `id` or scoped
    /// `InputHost` key) so child `index` is visible. Returns `true` if a matching handle was found.
    pub fn scroll_to_item(&self, id_or_key: &str, index: usize) -> bool {
        let Some(handle) = self.store.get_active_scroll_handle(id_or_key) else {
            return false;
        };
        handle.scroll_to_item(index);
        true
    }

    /// Declaratively synchronizes `<ScrollArea scrollToIndex={...}>` for `key`: invokes
    /// [`ScrollHandle::scroll_to_item`] ONLY when `index` differs from the last synced index so
    /// unrelated re-renders never fight manual wheel scrolling.
    ///
    /// Returns `true` if `scroll_to_item(index)` was triggered.
    pub fn sync_scroll_to_index(&mut self, key: &str, index: usize) -> bool {
        let active_frame = self.store.frame_seq;
        let entry = if self.store.scroll_handles.contains_key(key) {
            self.store.scroll_handles.get_mut(key)
        } else if let Some(resolved) = self
            .store
            .scroll_aliases
            .get(key)
            .or_else(|| self.store.focus_aliases.get(key))
            .map(String::as_str)
        {
            self.store.scroll_handles.get_mut(resolved)
        } else {
            return false;
        };
        let Some(entry) = entry else {
            return false;
        };
        if entry.last_seen_frame != active_frame {
            return false;
        }
        if entry.last_scroll_to_index == Some(index) {
            return false;
        }
        entry.last_scroll_to_index = Some(index);
        entry.handle.scroll_to_item(index);
        true
    }

    /// Returns the vertical scroll offset in logical pixels (non-negative distance scrolled down
    /// from the top: `(-handle.offset().y.as_f32()).max(0.0)`), or `0.0` if no active handle
    /// matches `key` (or its raw `id` alias).
    pub fn scroll_offset_y(&self, key: &str) -> f32 {
        self.store
            .get_active_scroll_handle(key)
            .map(|handle| (-handle.offset().y.as_f32()).max(0.0))
            .unwrap_or(0.0)
    }

    /// Returns the horizontal scroll offset in logical pixels (non-negative distance scrolled right
    /// from the start: `(-handle.offset().x.as_f32()).max(0.0)`), or `0.0` if no active handle
    /// matches `key` (or its raw `id` alias).
    pub fn scroll_offset_x(&self, key: &str) -> f32 {
        self.store
            .get_active_scroll_handle(key)
            .map(|handle| (-handle.offset().x.as_f32()).max(0.0))
            .unwrap_or(0.0)
    }

    /// Programmatically sets the scroll offset `(x, y)` in non-negative logical pixels from the
    /// top-left origin on the active [`ScrollHandle`] matching `id_or_key`.
    pub fn set_scroll_offset(&self, id_or_key: &str, x: f32, y: f32) -> bool {
        let Some(handle) = self.store.get_active_scroll_handle(id_or_key) else {
            return false;
        };
        let clamped_x = if x.is_finite() { x.max(0.0) } else { 0.0 };
        let clamped_y = if y.is_finite() { y.max(0.0) } else { 0.0 };
        handle.set_offset(point(px(-clamped_x), px(-clamped_y)));
        true
    }

    /// Returns (or lazily creates and subscribes to) a single-line [`InputState`] entity.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_input<A: 'static>(
        &mut self,
        key: &str,
        value: &str,
        placeholder: &str,
        masked: bool,
        window: &mut Window,
        cx: &mut Context<A>,
        on_change: Option<InputChangeCallback<A>>,
        on_submit: Option<InputSubmitCallback<A>>,
    ) -> Entity<InputState> {
        self.ensure_input_inner(
            key,
            None,
            false,
            value,
            placeholder,
            masked,
            window,
            cx,
            on_change,
            on_submit,
            None,
            None,
        )
    }

    /// Returns (or lazily creates and subscribes to) a single-line [`InputState`] entity with
    /// optional raw TSX `id` focus/snap alias registration and `on_focus` / `on_blur` callbacks.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_input_with_events<A: 'static>(
        &mut self,
        key: &str,
        raw_id: Option<&str>,
        value: &str,
        placeholder: &str,
        masked: bool,
        window: &mut Window,
        cx: &mut Context<A>,
        on_change: Option<InputChangeCallback<A>>,
        on_submit: Option<InputSubmitCallback<A>>,
        on_focus: Option<InputFocusCallback<A>>,
        on_blur: Option<InputBlurCallback<A>>,
    ) -> Entity<InputState> {
        self.ensure_input_inner(
            key,
            raw_id,
            true,
            value,
            placeholder,
            masked,
            window,
            cx,
            on_change,
            on_submit,
            on_focus,
            on_blur,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_input_inner<A: 'static>(
        &mut self,
        key: &str,
        raw_id: Option<&str>,
        manage_raw_id_alias: bool,
        value: &str,
        placeholder: &str,
        masked: bool,
        window: &mut Window,
        cx: &mut Context<A>,
        on_change: Option<InputChangeCallback<A>>,
        on_submit: Option<InputSubmitCallback<A>>,
        on_focus: Option<InputFocusCallback<A>>,
        on_blur: Option<InputBlurCallback<A>>,
    ) -> Entity<InputState> {
        self.store.mark_input_touched(key);
        let normalized_raw_id = raw_id.filter(|id| !id.is_empty() && *id != key);

        let next_callbacks = InputCallbacks::new(on_change, on_submit, on_focus, on_blur);
        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.inputs.get_mut(key)
            && let Some(slot) = entry
                .callbacks
                .downcast_ref::<CallbackSlot<InputCallbacks<A>>>()
        {
            entry.last_seen_frame = active_frame;
            slot.replace(next_callbacks);
            let prev_alias = if manage_raw_id_alias && entry.raw_id.as_deref() != normalized_raw_id
            {
                std::mem::replace(&mut entry.raw_id, normalized_raw_id.map(str::to_string))
            } else {
                None
            };
            let pending_snap = entry.pending_snap_to_end.replace(false);
            let diff = entry.compute_prop_diff(value, placeholder, masked);
            let entity = entry.entity.clone();
            if diff.masked {
                let fh = entity.read(cx).focus_handle(cx);
                entry.masked_guard.set_masked(&fh, masked);
            }
            if manage_raw_id_alias {
                if let Some(old) = prev_alias
                    && self.store.focus_aliases.get(&old).map(String::as_str) == Some(key)
                {
                    self.store.focus_aliases.remove(&old);
                }
                if let Some(alias) = normalized_raw_id {
                    self.store.register_focus_alias(alias, key);
                }
            }
            if diff.any() || pending_snap {
                let next_val = diff.value.then(|| value.to_string());
                let next_placeholder = diff.placeholder.then(|| placeholder.to_string());
                entity.update(cx, |state, cx| {
                    if let Some(val) = next_val {
                        state.set_value(val, window, cx);
                    }
                    if let Some(ph) = next_placeholder {
                        state.set_placeholder(ph, window, cx);
                    }
                    if diff.masked {
                        state.set_masked(masked, window, cx);
                    }
                    if pending_snap {
                        let end = state.value().len();
                        state.set_selected_range(end..end, cx);
                    }
                });
            }
            return entity;
        }

        if let Some(alias) = normalized_raw_id {
            self.store.register_focus_alias(alias, key);
        }

        let placeholder_owned = placeholder.to_string();
        let initial_owned = value.to_string();
        let entity = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder_owned)
                .default_value(initial_owned)
                .masked(masked)
        });
        let masked_guard = MaskedFocusGuard::new(masked.then(|| entity.read(cx).focus_handle(cx)));
        let sync = Rc::new(RefCell::new(SyncTracker::new(value)));
        let synced_cb = Rc::clone(&sync);
        let callbacks_slot = Rc::new(CallbackSlot::new(next_callbacks));
        let callbacks_cb = Rc::clone(&callbacks_slot);

        let subscription = cx.subscribe_in(
            &entity,
            window,
            move |app, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let current = input.read(cx).value().to_string();
                    {
                        synced_cb.borrow_mut().record_user_change(current.clone());
                    }
                    let cb = callbacks_cb.read_with(|cbs| cbs.on_change.clone());
                    if let Some(cb) = cb {
                        cb(app, current, window, cx);
                    }
                }
                InputEvent::PressEnter { .. } => {
                    let cb = callbacks_cb.read_with(|cbs| cbs.on_submit.clone());
                    if let Some(cb) = cb {
                        cb(app, window, cx);
                    }
                }
                InputEvent::Focus => {
                    let cb = callbacks_cb.read_with(|cbs| cbs.on_focus.clone());
                    if let Some(cb) = cb {
                        cb(app, window, cx);
                    }
                }
                InputEvent::Blur => {
                    let cb = callbacks_cb.read_with(|cbs| cbs.on_blur.clone());
                    if let Some(cb) = cb {
                        cb(app, window, cx);
                    }
                }
            },
        );
        self.store.insert_input(
            key.to_string(),
            InputRecord {
                entity: entity.clone(),
                sync,
                last_seen_frame: active_frame,
                raw_id: normalized_raw_id.map(str::to_string),
                pending_snap_to_end: Cell::new(false),
                last_placeholder: placeholder.to_string(),
                last_masked: masked,
                masked_guard,
                callbacks: callbacks_slot,
                _subscription: subscription,
            },
        );
        entity
    }

    /// Returns (or lazily creates and subscribes to) a multi-line [`TextareaState`] entity.
    pub fn ensure_textarea<A: 'static>(
        &mut self,
        key: &str,
        value: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<A>,
        on_change: Option<InputChangeCallback<A>>,
    ) -> Entity<TextareaState> {
        self.store.mark_textarea_touched(key);

        let next_callbacks = TextareaCallbacks::new(on_change);
        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.textareas.get_mut(key)
            && let Some(slot) = entry
                .callbacks
                .downcast_ref::<CallbackSlot<TextareaCallbacks<A>>>()
        {
            entry.last_seen_frame = active_frame;
            slot.replace(next_callbacks);
            let pending_snap = entry.pending_snap_to_end.replace(false);
            let diff = entry.compute_prop_diff(value, placeholder);
            if diff.any() || pending_snap {
                let next_val = diff.value.then(|| value.to_string());
                let next_placeholder = diff.placeholder.then(|| placeholder.to_string());
                entry.entity.update(cx, |state, cx| {
                    if let Some(val) = next_val {
                        state.set_value(val, window, cx);
                    }
                    if let Some(ph) = next_placeholder {
                        state.set_placeholder(ph, window, cx);
                    }
                    if pending_snap {
                        let end = state.value().len();
                        state.set_selected_range(end..end, cx);
                    }
                });
            }
            return entry.entity.clone();
        }

        let placeholder_owned = placeholder.to_string();
        let initial_owned = value.to_string();
        let entity = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(placeholder_owned)
                .default_value(initial_owned)
        });
        let sync = Rc::new(RefCell::new(SyncTracker::new(value)));
        let synced_cb = Rc::clone(&sync);
        let callbacks_slot = Rc::new(CallbackSlot::new(next_callbacks));
        let callbacks_cb = Rc::clone(&callbacks_slot);

        let subscription = cx.subscribe_in(
            &entity,
            window,
            move |app, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let current = input.read(cx).value().to_string();
                    {
                        synced_cb.borrow_mut().record_user_change(current.clone());
                    }
                    let cb = callbacks_cb.read_with(|cbs| cbs.on_change.clone());
                    if let Some(cb) = cb {
                        cb(app, current, window, cx);
                    }
                }
            },
        );
        self.store.insert_textarea(
            key.to_string(),
            TextareaRecord {
                entity: entity.clone(),
                sync,
                last_seen_frame: active_frame,
                pending_snap_to_end: Cell::new(false),
                last_placeholder: placeholder.to_string(),
                callbacks: callbacks_slot,
                _subscription: subscription,
            },
        );
        entity
    }

    /// Returns (or lazily creates and subscribes to) a native draggable [`SliderState`] entity.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_slider<A: 'static>(
        &mut self,
        key: &str,
        min: f32,
        max: f32,
        step: f32,
        value: f32,
        window: &mut Window,
        cx: &mut Context<A>,
        on_change: Option<SliderChangeCallback<A>>,
    ) -> Entity<SliderState> {
        self.store.mark_slider_touched(key);

        let next_callbacks = SliderCallbacks::new(on_change);
        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.sliders.get_mut(key)
            && let Some(slot) = entry
                .callbacks
                .downcast_ref::<CallbackSlot<SliderCallbacks<A>>>()
        {
            entry.last_seen_frame = active_frame;
            slot.replace(next_callbacks);
            let prev_max = entry.last_max;
            let diff = entry.compute_prop_diff(min, max, step, value);
            if diff.any() {
                entry.entity.update(cx, |state, cx| {
                    if diff.min && diff.max && min > prev_max {
                        state.set_max(max, window, cx);
                        state.set_min(min, window, cx);
                    } else {
                        if diff.min {
                            state.set_min(min, window, cx);
                        }
                        if diff.max {
                            state.set_max(max, window, cx);
                        }
                    }
                    if diff.step {
                        state.set_step(step, window, cx);
                    }
                    if diff.value {
                        state.set_value(SliderValue::Single(value), window, cx);
                    }
                });
            }
            return entry.entity.clone();
        }

        let entity = cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .default_value(SliderValue::Single(value))
        });
        let sync = Rc::new(RefCell::new(SliderSyncTracker::new(value)));
        let synced_cb = Rc::clone(&sync);
        let callbacks_slot = Rc::new(CallbackSlot::new(next_callbacks));
        let callbacks_cb = Rc::clone(&callbacks_slot);

        let subscription = cx.subscribe_in(
            &entity,
            window,
            move |app, _slider, event: &SliderEvent, window, cx| {
                if let SliderEvent::Change(val) = event {
                    let current = val.end();
                    {
                        synced_cb.borrow_mut().record_user_change(current);
                    }
                    let cb = callbacks_cb.read_with(|cbs| cbs.on_change.clone());
                    if let Some(cb) = cb {
                        cb(app, current, window, cx);
                    }
                }
            },
        );
        self.store.insert_slider(
            key.to_string(),
            SliderRecord {
                entity: entity.clone(),
                sync,
                last_seen_frame: active_frame,
                last_min: min,
                last_max: max,
                last_step: step,
                callbacks: callbacks_slot,
                _subscription: subscription,
            },
        );
        entity
    }

    /// Returns (or lazily creates and subscribes to) a native dropdown [`SelectState`] entity.
    ///
    /// Pass `searchable: false` for `<Select>` and `searchable: true` for `<ComboBox>`.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_select<A: 'static>(
        &mut self,
        key: &str,
        options: &[String],
        selected: Option<&str>,
        searchable: bool,
        window: &mut Window,
        cx: &mut Context<A>,
        on_select: Option<SelectConfirmCallback<A>>,
    ) -> Entity<SelectState<DrakiSelectDelegate>> {
        self.ensure_select_with_query(
            key, options, selected, searchable, window, cx, on_select, None,
        )
    }

    /// Returns (or lazily creates and subscribes to) a native dropdown [`SelectState`] entity
    /// with optional `on_query_change` observer for `<ComboBox>`.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_select_with_query<A: 'static>(
        &mut self,
        key: &str,
        options: &[String],
        selected: Option<&str>,
        searchable: bool,
        window: &mut Window,
        cx: &mut Context<A>,
        on_select: Option<SelectConfirmCallback<A>>,
        on_query_change: Option<SelectQueryCallback<A>>,
    ) -> Entity<SelectState<DrakiSelectDelegate>> {
        self.store.mark_select_touched(key);

        let next_callbacks = SelectCallbacks::new(on_select);
        let app_weak = cx.entity().downgrade();
        let next_query_cb: Option<SharedQueryFn> = on_query_change.map(|cb| {
            let cb = Rc::new(cb);
            Box::new(move |query: String, window: &mut Window, cx: &mut App| {
                let cb = Rc::clone(&cb);
                let _ = app_weak.update(cx, |app, cx| cb(app, query, window, cx));
            }) as SharedQueryFn
        });

        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.selects.get_mut(key)
            && entry.last_searchable == searchable
            && let Some(slot) = entry
                .callbacks
                .downcast_ref::<CallbackSlot<SelectCallbacks<A>>>()
        {
            entry.last_seen_frame = active_frame;
            slot.replace(next_callbacks);
            *entry.query_slot.callback.borrow_mut() = next_query_cb;
            let diff = entry.compute_prop_diff(options, selected, searchable);
            if diff.any() {
                let query_slot = entry.query_slot.clone();
                let next_items = diff
                    .options
                    .then(|| DrakiSelectDelegate::new(options.to_vec(), query_slot));
                let next_selected = selected.map(str::to_string);
                entry.entity.update(cx, |state, cx| {
                    if let Some(items) = next_items {
                        state.set_items(items, window, cx);
                    }
                    // Re-apply selection whenever either `selected` or `options` changed so
                    // async-loaded option lists immediately resolve a pending selected value.
                    match next_selected.as_ref() {
                        Some(val) => state.set_selected_value(val, window, cx),
                        None => state.set_selected_index(None, window, cx),
                    }
                });
            }
            return entry.entity.clone();
        }

        let initial_index = selected.and_then(|sel| {
            options
                .iter()
                .position(|opt| opt == sel)
                .map(|row| IndexPath::default().row(row))
        });
        let query_slot = QueryObserverSlot::default();
        *query_slot.callback.borrow_mut() = next_query_cb;
        let items = DrakiSelectDelegate::new(options.to_vec(), query_slot.clone());
        let entity =
            cx.new(|cx| SelectState::new(items, initial_index, window, cx).searchable(searchable));
        let trigger_focus = Some(entity.read(cx).focus_handle(cx));
        let sync = Rc::new(RefCell::new(SelectSyncTracker::new(selected)));
        let synced_cb = Rc::clone(&sync);
        let callbacks_slot = Rc::new(CallbackSlot::new(next_callbacks));
        let callbacks_cb = Rc::clone(&callbacks_slot);

        let subscription = cx.subscribe_in(
            &entity,
            window,
            move |app, _select, event: &SelectEvent<DrakiSelectDelegate>, window, cx| {
                let SelectEvent::Confirm(confirmed) = event;
                {
                    synced_cb.borrow_mut().record_user_change(confirmed.clone());
                }
                let value = confirmed.clone().unwrap_or_default();
                let cb = callbacks_cb.read_with(|cbs| cbs.on_select.clone());
                if let Some(cb) = cb {
                    cb(app, value, window, cx);
                }
            },
        );
        self.store.insert_select(
            key.to_string(),
            SelectRecord {
                entity: entity.clone(),
                sync,
                last_seen_frame: active_frame,
                last_options: options.to_vec(),
                last_searchable: searchable,
                trigger_focus,
                query_slot,
                callbacks: callbacks_slot,
                _subscription: subscription,
            },
        );
        entity
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    thread_local! {
        static SCROLL_OBSERVER_LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    struct DropCounter(Rc<Cell<usize>>);

    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    type DummyStore =
        KeyedInputStore<DropCounter, DropCounter, DropCounter, DropCounter, DropCounter, ()>;

    fn insert_dummy_input(
        store: &mut DummyStore,
        key: &str,
        value: &str,
        placeholder: &str,
        masked: bool,
        drops: &Rc<Cell<usize>>,
    ) {
        store.insert_input(
            key.to_string(),
            InputRecord {
                entity: DropCounter(Rc::clone(drops)),
                sync: Rc::new(RefCell::new(SyncTracker::new(value))),
                last_seen_frame: store.frame_seq,
                raw_id: None,
                pending_snap_to_end: Cell::new(false),
                last_placeholder: placeholder.to_string(),
                last_masked: masked,
                masked_guard: MaskedFocusGuard::none(),
                callbacks: Rc::new(CallbackSlot::new(())),
                _subscription: (),
            },
        );
    }

    fn insert_dummy_textarea(
        store: &mut DummyStore,
        key: &str,
        value: &str,
        placeholder: &str,
        drops: &Rc<Cell<usize>>,
    ) {
        store.insert_textarea(
            key.to_string(),
            TextareaRecord {
                entity: DropCounter(Rc::clone(drops)),
                sync: Rc::new(RefCell::new(SyncTracker::new(value))),
                last_seen_frame: store.frame_seq,
                pending_snap_to_end: Cell::new(false),
                last_placeholder: placeholder.to_string(),
                callbacks: Rc::new(CallbackSlot::new(())),
                _subscription: (),
            },
        );
    }

    fn insert_dummy_slider(
        store: &mut DummyStore,
        key: &str,
        min: f32,
        max: f32,
        step: f32,
        value: f32,
        drops: &Rc<Cell<usize>>,
    ) {
        store.insert_slider(
            key.to_string(),
            SliderRecord {
                entity: DropCounter(Rc::clone(drops)),
                sync: Rc::new(RefCell::new(SliderSyncTracker::new(value))),
                last_seen_frame: store.frame_seq,
                last_min: min,
                last_max: max,
                last_step: step,
                callbacks: Rc::new(CallbackSlot::new(())),
                _subscription: (),
            },
        );
    }

    fn insert_dummy_select(
        store: &mut DummyStore,
        key: &str,
        options: &[&str],
        selected: Option<&str>,
        searchable: bool,
        drops: &Rc<Cell<usize>>,
    ) {
        store.insert_select(
            key.to_string(),
            SelectRecord {
                entity: DropCounter(Rc::clone(drops)),
                sync: Rc::new(RefCell::new(SelectSyncTracker::new(selected))),
                last_seen_frame: store.frame_seq,
                last_options: options.iter().map(|s| (*s).to_string()).collect(),
                last_searchable: searchable,
                trigger_focus: None,
                query_slot: QueryObserverSlot::default(),
                callbacks: Rc::new(CallbackSlot::new(())),
                _subscription: (),
            },
        );
    }

    fn insert_dummy_scroll(
        store: &mut DummyStore,
        key: &str,
        raw_id: Option<&str>,
        drops: &Rc<Cell<usize>>,
    ) {
        if let Some(alias) = raw_id {
            store.register_scroll_alias(alias, key);
        }
        store.insert_scroll_handle(
            key.to_string(),
            ScrollRecord {
                handle: DropCounter(Rc::clone(drops)),
                handle_id: next_scroll_handle_id(),
                last_seen_frame: store.frame_seq,
                raw_id: raw_id.map(str::to_string),
                last_scroll_to_index: None,
            },
        );
    }

    #[test]
    fn text_buffer_supports_default_as_ref_display_and_updates() {
        let empty = TextBuffer::default();
        assert_eq!(empty.text(), "");

        let mut buf = TextBuffer::with_text("# Draft");
        assert_eq!(buf.text(), "# Draft");
        assert_eq!(buf.as_ref(), "# Draft");
        assert_eq!(format!("{buf}"), "# Draft");

        buf.set_text("# Final");
        assert_eq!(buf.text(), "# Final");
    }

    #[test]
    fn sync_tracker_suppresses_echo_loops_and_propagates_programmatic_changes() {
        let mut tracker = SyncTracker::new("initial");

        assert!(!tracker.take_programmatic_sync("initial"));

        tracker.record_user_change("user typed".to_string());
        assert!(!tracker.take_programmatic_sync("user typed"));

        assert!(tracker.take_programmatic_sync("loaded file"));
        assert!(!tracker.take_programmatic_sync("loaded file"));
    }

    #[test]
    fn slider_sync_tracker_and_prop_diff_suppress_echo_within_tolerance() {
        let mut tracker = SliderSyncTracker::new(50.0);
        assert!(!tracker.take_programmatic_sync(50.0));
        assert!(!tracker.take_programmatic_sync(50.0 + 5e-6));

        tracker.record_user_change(72.5);
        assert!(!tracker.take_programmatic_sync(72.5));
        assert!(!tracker.take_programmatic_sync(72.5 - 1e-6));
        assert!(tracker.take_programmatic_sync(72.51));
        assert!(!tracker.take_programmatic_sync(72.51));

        let drops = Rc::new(Cell::new(0));
        let mut store = DummyStore::default();
        insert_dummy_slider(&mut store, "vol", 0.0, 100.0, 1.0, 40.0, &drops);
        let slider = store.sliders.get_mut("vol").unwrap();

        let unchanged = slider.compute_prop_diff(0.0, 100.0, 1.0, 40.0 + 1e-6);
        assert!(!unchanged.any());

        let range_change = slider.compute_prop_diff(10.0, 200.0, 5.0, 40.0);
        assert!(range_change.any());
        assert_eq!(
            range_change,
            SliderPropDiff {
                min: true,
                max: true,
                step: true,
                value: false,
            }
        );

        let value_change = slider.compute_prop_diff(10.0, 200.0, 5.0, 85.0);
        assert_eq!(
            value_change,
            SliderPropDiff {
                min: false,
                max: false,
                step: false,
                value: true,
            }
        );
        assert!(!slider.compute_prop_diff(10.0, 200.0, 5.0, 85.0).any());
    }

    #[test]
    fn select_sync_tracker_and_prop_diff_handle_options_selected_and_echo() {
        let mut tracker = SelectSyncTracker::new(Some("Rust"));
        assert!(!tracker.take_programmatic_sync(Some("Rust")));

        tracker.record_user_change(Some("Go".to_string()));
        assert!(!tracker.take_programmatic_sync(Some("Go")));

        assert!(tracker.take_programmatic_sync(Some("TypeScript")));
        assert!(!tracker.take_programmatic_sync(Some("TypeScript")));

        assert!(tracker.take_programmatic_sync(None));
        assert!(!tracker.take_programmatic_sync(None));

        let drops = Rc::new(Cell::new(0));
        let mut store = DummyStore::default();
        insert_dummy_select(
            &mut store,
            "lang",
            &["Rust", "Go"],
            Some("Rust"),
            false,
            &drops,
        );
        let select = store.selects.get_mut("lang").unwrap();

        let opts_initial = vec!["Rust".to_string(), "Go".to_string()];
        assert!(
            !select
                .compute_prop_diff(&opts_initial, Some("Rust"), false)
                .any()
        );

        let opts_next = vec!["Rust".to_string(), "Go".to_string(), "Zig".to_string()];
        let diff_opts = select.compute_prop_diff(&opts_next, Some("Rust"), false);
        assert_eq!(
            diff_opts,
            SelectPropDiff {
                options: true,
                selected: false,
                searchable: false,
            }
        );

        let diff_sel_and_mode = select.compute_prop_diff(&opts_next, Some("Zig"), true);
        assert_eq!(
            diff_sel_and_mode,
            SelectPropDiff {
                options: false,
                selected: true,
                searchable: true,
            }
        );
        assert!(
            !select
                .compute_prop_diff(&opts_next, Some("Zig"), true)
                .any()
        );
    }

    #[test]
    fn prop_diffs_trigger_only_when_value_placeholder_or_masked_changes() {
        let drops = Rc::new(Cell::new(0));
        let mut store = DummyStore::default();
        insert_dummy_input(&mut store, "pw", "secret", "Enter password", true, &drops);
        insert_dummy_textarea(&mut store, "notes", "hello", "Write notes", &drops);

        let input = store.inputs.get_mut("pw").unwrap();
        let unchanged_input = input.compute_prop_diff("secret", "Enter password", true);
        assert!(!unchanged_input.any());
        assert_eq!(
            unchanged_input,
            InputPropDiff {
                value: false,
                placeholder: false,
                masked: false,
            }
        );

        let ph_and_mask = input.compute_prop_diff("secret", "New placeholder", false);
        assert!(ph_and_mask.any());
        assert_eq!(
            ph_and_mask,
            InputPropDiff {
                value: false,
                placeholder: true,
                masked: true,
            }
        );
        assert!(
            !input
                .compute_prop_diff("secret", "New placeholder", false)
                .any()
        );

        let val_only = input.compute_prop_diff("updated", "New placeholder", false);
        assert!(val_only.any());
        assert_eq!(
            val_only,
            InputPropDiff {
                value: true,
                placeholder: false,
                masked: false,
            }
        );

        let textarea = store.textareas.get_mut("notes").unwrap();
        let unchanged_ta = textarea.compute_prop_diff("hello", "Write notes");
        assert!(!unchanged_ta.any());
        let ph_ta = textarea.compute_prop_diff("hello", "Localized placeholder");
        assert!(ph_ta.any());
        assert_eq!(
            ph_ta,
            TextareaPropDiff {
                value: false,
                placeholder: true,
            }
        );
        let val_ta = textarea.compute_prop_diff("next body", "Localized placeholder");
        assert!(val_ta.any());
        assert_eq!(
            val_ta,
            TextareaPropDiff {
                value: true,
                placeholder: false,
            }
        );
    }

    #[test]
    fn callback_slot_replaces_closures_drops_old_outside_borrow_and_allows_reentrant_updates() {
        type Handler = Rc<dyn Fn(&mut Vec<String>, String)>;
        let slot: CallbackSlot<Option<Handler>> = CallbackSlot::new(Some(Rc::new(|log, v| {
            log.push(format!("v1:{v}"));
        })));

        let mut log = Vec::new();
        let cb1 = slot.read_with(Clone::clone).unwrap();
        cb1(&mut log, "a".to_string());
        assert_eq!(log, vec!["v1:a"]);

        // Drop probe proves CallbackSlot::replace releases RefMut before dropping the previous callback.
        struct DropReader(CallbackSlot<Option<Handler>>, Rc<Cell<bool>>);
        impl Drop for DropReader {
            fn drop(&mut self) {
                let is_some = self.0.read_with(Option::is_some);
                self.1.set(is_some);
            }
        }
        let saw_next_on_drop = Rc::new(Cell::new(false));
        let drop_probe = DropReader(slot.clone(), Rc::clone(&saw_next_on_drop));

        let slot_for_cb = slot.clone();
        slot.replace(Some(Rc::new(move |log, v| {
            let _ = &drop_probe;
            log.push(format!("v2:{v}"));
            slot_for_cb.replace(Some(Rc::new(|log, next| {
                log.push(format!("v3:{next}"));
            })));
        })));

        let cb2 = slot.read_with(Clone::clone).unwrap();
        cb2(&mut log, "b".to_string());
        drop(cb2);
        assert!(saw_next_on_drop.get());

        let cb3 = slot.read_with(Clone::clone).unwrap();
        cb3(&mut log, "c".to_string());

        slot.replace(None);
        assert!(slot.read_with(Clone::clone).is_none());
        assert_eq!(log, vec!["v1:a", "v2:b", "v3:c"]);
    }

    #[test]
    fn keyed_store_prunes_via_remove_retain_prefix_and_frame_sweep_dropping_entities() {
        let drops = Rc::new(Cell::new(0));
        let mut store = DummyStore::default();
        assert!(store.is_empty());
        assert_eq!(store.end_frame(), 0);

        insert_dummy_input(&mut store, "modal/name", "", "", false, &drops);
        insert_dummy_input(&mut store, "modal/email", "", "", false, &drops);
        insert_dummy_input(&mut store, "search", "", "", false, &drops);
        insert_dummy_textarea(&mut store, "modal/bio", "", "", &drops);
        insert_dummy_textarea(&mut store, "editor/main", "", "", &drops);
        assert_eq!(store.len(), 5);
        assert_eq!(drops.get(), 0);

        assert_eq!(store.clear_prefix("modal/"), 3);
        assert_eq!(store.len(), 2);
        assert_eq!(drops.get(), 3);

        assert!(store.remove("search"));
        assert!(!store.remove("search"));
        assert_eq!(store.len(), 1);
        assert_eq!(drops.get(), 4);

        insert_dummy_input(&mut store, "row/1", "", "", false, &drops);
        insert_dummy_input(&mut store, "row/2", "", "", false, &drops);
        let active = HashSet::from(["editor/main".to_string(), "row/2".to_string()]);
        store.retain_keys(&active);
        assert_eq!(store.len(), 2);
        assert_eq!(drops.get(), 5);

        // Frame mark-and-sweep preserves touched inputs AND touched textareas while dropping untouched ones.
        insert_dummy_textarea(&mut store, "editor/stale", "", "", &drops);
        store.begin_frame();
        store.mark_input_touched("row/2");
        store.mark_textarea_touched("editor/main");
        assert_eq!(store.end_frame(), 1);
        assert_eq!(store.len(), 2);
        assert_eq!(drops.get(), 6);
        assert!(store.inputs.contains_key("row/2"));
        assert!(store.textareas.contains_key("editor/main"));
        assert!(!store.textareas.contains_key("editor/stale"));

        // Mid-frame clear_prefix removes matching touched entries cleanly.
        insert_dummy_input(&mut store, "panel/a", "", "", false, &drops);
        store.begin_frame();
        store.mark_input_touched("panel/a");
        store.mark_input_touched("row/2");
        assert_eq!(store.clear_prefix("panel/"), 1);
        assert_eq!(store.end_frame(), 1);
        assert_eq!(store.len(), 1);
        assert!(store.inputs.contains_key("row/2"));
        assert_eq!(drops.get(), 8);

        // Mid-frame clear resets frame_tracking so a subsequent end_frame is a no-op.
        store.begin_frame();
        store.mark_input_touched("row/2");
        store.clear();
        assert!(store.is_empty());
        assert_eq!(drops.get(), 9);
        assert_eq!(store.end_frame(), 0);
    }

    #[test]
    fn keyed_store_sweeps_sliders_selects_scroll_handles_and_stale_aliases() {
        let drops = Rc::new(Cell::new(0));
        let mut store = DummyStore::default();

        store.begin_frame();
        insert_dummy_slider(&mut store, "page_home_vol", 0.0, 100.0, 1.0, 50.0, &drops);
        insert_dummy_slider(&mut store, "page_home_gain", 0.0, 10.0, 0.5, 2.0, &drops);
        insert_dummy_select(
            &mut store,
            "page_home_country",
            &["US", "JP"],
            Some("US"),
            true,
            &drops,
        );
        insert_dummy_select(
            &mut store,
            "page_home_theme",
            &["Light", "Dark"],
            Some("Dark"),
            false,
            &drops,
        );
        insert_dummy_scroll(&mut store, "page_home_feed", Some("feed"), &drops);
        insert_dummy_scroll(&mut store, "page_home_sidebar", Some("sidebar"), &drops);
        store.register_focus_alias("country", "page_home_country");
        store.register_focus_alias("theme", "page_home_theme");
        assert_eq!(store.end_frame(), 0);
        assert_eq!(store.len(), 6);
        assert_eq!(store.resolve_focus_key("country"), "page_home_country");
        assert_eq!(
            store.resolve_focus_key("page_home_country"),
            "page_home_country"
        );
        assert_eq!(store.resolve_scroll_key("feed"), "page_home_feed");
        assert!(store.get_active_scroll_handle("feed").is_some());
        assert!(store.get_active_scroll_handle("page_home_feed").is_some());

        // Frame 2: keep only vol, country, and feed; sweep gain, theme, and sidebar + their aliases.
        store.begin_frame();
        store.mark_slider_touched("page_home_vol");
        store.mark_select_touched("page_home_country");
        store.mark_scroll_handle_touched("page_home_feed");
        assert!(store.get_active_scroll_handle("feed").is_some());
        assert!(store.get_active_scroll_handle("sidebar").is_none());

        assert_eq!(store.end_frame(), 3);
        assert_eq!(drops.get(), 3);
        assert_eq!(store.len(), 3);
        assert!(store.sliders.contains_key("page_home_vol"));
        assert!(!store.sliders.contains_key("page_home_gain"));
        assert!(store.selects.contains_key("page_home_country"));
        assert!(!store.selects.contains_key("page_home_theme"));
        assert!(store.scroll_handles.contains_key("page_home_feed"));
        assert!(!store.scroll_handles.contains_key("page_home_sidebar"));
        assert_eq!(
            store.focus_aliases.get("country").map(String::as_str),
            Some("page_home_country")
        );
        assert!(!store.focus_aliases.contains_key("theme"));
        assert_eq!(
            store.scroll_aliases.get("feed").map(String::as_str),
            Some("page_home_feed")
        );
        assert!(!store.scroll_aliases.contains_key("sidebar"));
    }

    #[test]
    fn input_host_scroll_handles_support_raw_id_aliases_offsets_snap_and_frame_pruning() {
        let mut host = InputHost::new();
        host.begin_frame();
        let feed = host.ensure_scroll_handle("page_chat_feed", Some("feed"));
        assert_eq!(host.len(), 1);
        assert_eq!(host.end_frame(), 0);

        // Initial offset is (0, 0).
        assert_eq!(host.scroll_offset_x("feed"), 0.0);
        assert_eq!(host.scroll_offset_y("feed"), 0.0);
        assert_eq!(host.scroll_offset_y("page_chat_feed"), 0.0);
        assert_eq!(host.scroll_offset_y("missing"), 0.0);

        // Programmatic scroll updates both raw_id and scoped key lookups.
        assert!(host.set_scroll_offset("feed", 24.5, 320.0));
        assert!(!host.set_scroll_offset("missing", 10.0, 10.0));
        assert_eq!(host.scroll_offset_x("feed"), 24.5);
        assert_eq!(host.scroll_offset_y("feed"), 320.0);
        assert_eq!(host.scroll_offset_y("page_chat_feed"), 320.0);
        assert_eq!(feed.offset(), point(px(-24.5), px(-320.0)));

        // snap_to_end works via both raw_id and scoped key.
        assert!(host.snap_to_end("feed"));
        assert!(host.snap_to_end("page_chat_feed"));
        assert!(!host.snap_to_end("unknown"));

        // Re-ensuring with a new alias cleans up the old alias cleanly.
        host.begin_frame();
        let feed_same = host.ensure_scroll_handle("page_chat_feed", Some("messages"));
        assert_eq!(host.end_frame(), 0);
        assert_eq!(feed_same.offset(), point(px(-24.5), px(-320.0)));
        assert!(host.snap_to_end("messages"));
        assert!(!host.snap_to_end("feed"));

        // Untouched scroll handle and alias are swept on next end_frame.
        host.begin_frame();
        assert_eq!(host.end_frame(), 1);
        assert!(host.is_empty());
        assert!(!host.snap_to_end("messages"));
        assert_eq!(host.scroll_offset_y("messages"), 0.0);
    }

    #[test]
    fn frame_seq_filters_stale_entries_before_end_frame_and_prunes_unmounted_entries() {
        struct Probe {
            focused: Rc<Cell<bool>>,
            drops: Rc<Cell<usize>>,
        }

        impl Drop for Probe {
            fn drop(&mut self) {
                self.drops.set(self.drops.get() + 1);
            }
        }

        type ProbeStore = KeyedInputStore<Probe, Probe, (), Probe, (), ()>;

        let drops = Rc::new(Cell::new(0));
        let mut store = ProbeStore::default();

        let search_focused = Rc::new(Cell::new(false));
        let notes_focused = Rc::new(Cell::new(false));
        let dialog_focused = Rc::new(Cell::new(false));
        let combo_focused = Rc::new(Cell::new(false));
        let plain_select_focused = Rc::new(Cell::new(true));

        let insert_input = |store: &mut ProbeStore, key: &str, focused: &Rc<Cell<bool>>| {
            store.insert_input(
                key.to_string(),
                InputRecord {
                    entity: Probe {
                        focused: Rc::clone(focused),
                        drops: Rc::clone(&drops),
                    },
                    sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                    last_seen_frame: store.frame_seq,
                    raw_id: None,
                    pending_snap_to_end: Cell::new(false),
                    last_placeholder: String::new(),
                    last_masked: false,
                    masked_guard: MaskedFocusGuard::none(),
                    callbacks: Rc::new(CallbackSlot::new(())),
                    _subscription: (),
                },
            );
        };
        let insert_textarea = |store: &mut ProbeStore, key: &str, focused: &Rc<Cell<bool>>| {
            store.insert_textarea(
                key.to_string(),
                TextareaRecord {
                    entity: Probe {
                        focused: Rc::clone(focused),
                        drops: Rc::clone(&drops),
                    },
                    sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                    last_seen_frame: store.frame_seq,
                    pending_snap_to_end: Cell::new(false),
                    last_placeholder: String::new(),
                    callbacks: Rc::new(CallbackSlot::new(())),
                    _subscription: (),
                },
            );
        };
        let insert_select =
            |store: &mut ProbeStore, key: &str, searchable: bool, focused: &Rc<Cell<bool>>| {
                store.insert_select(
                    key.to_string(),
                    SelectRecord {
                        entity: Probe {
                            focused: Rc::clone(focused),
                            drops: Rc::clone(&drops),
                        },
                        sync: Rc::new(RefCell::new(SelectSyncTracker::new(None))),
                        last_seen_frame: store.frame_seq,
                        last_options: Vec::new(),
                        last_searchable: searchable,
                        trigger_focus: None,
                        query_slot: QueryObserverSlot::default(),
                        callbacks: Rc::new(CallbackSlot::new(())),
                        _subscription: (),
                    },
                );
            };

        let check_focused = |store: &ProbeStore| {
            store.has_focused_entry(
                |p| p.focused.get(),
                |p| p.focused.get(),
                |p, _| p.focused.get(),
            )
        };

        // Frame 0: entries belong to active frame_seq == 0.
        assert_eq!(store.frame_seq, 0);
        insert_input(&mut store, "search", &search_focused);
        insert_textarea(&mut store, "notes", &notes_focused);
        insert_select(&mut store, "combo", true, &combo_focused);
        insert_select(&mut store, "plain_select", false, &plain_select_focused);
        assert_eq!(store.inputs["search"].last_seen_frame, 0);
        assert_eq!(store.textareas["notes"].last_seen_frame, 0);

        // Non-searchable select does not report text input focus even when focused.
        assert!(!check_focused(&store));
        combo_focused.set(true);
        assert!(check_focused(&store));
        combo_focused.set(false);
        assert!(!check_focused(&store));

        search_focused.set(true);
        assert!(check_focused(&store));
        search_focused.set(false);
        notes_focused.set(true);
        assert!(check_focused(&store));

        // Frame 1 begins: untouched entries remain cached until end_frame() but are immediately
        // excluded by last_seen_frame != frame_seq.
        store.begin_frame();
        assert_eq!(store.frame_seq, 1);
        assert_eq!(store.len(), 4);
        assert!(!check_focused(&store));

        // Re-touching "search" advances its last_seen_frame to 1 while "notes" stays stale at 0.
        store.mark_input_touched("search");
        assert_eq!(store.inputs["search"].last_seen_frame, 1);
        assert_eq!(store.textareas["notes"].last_seen_frame, 0);
        assert!(!check_focused(&store));

        search_focused.set(true);
        assert!(check_focused(&store));
        search_focused.set(false);

        // Newly inserted entries in frame 1 immediately receive last_seen_frame == 1.
        insert_textarea(&mut store, "dialog/body", &dialog_focused);
        assert_eq!(store.textareas["dialog/body"].last_seen_frame, 1);
        dialog_focused.set(true);
        assert!(check_focused(&store));

        // Completing frame 1 prunes unmounted "notes", "combo", and "plain_select".
        assert_eq!(store.end_frame(), 3);
        assert_eq!(drops.get(), 3);
        assert_eq!(store.len(), 2);
        assert!(!store.textareas.contains_key("notes"));
        assert!(store.inputs.contains_key("search"));
        assert!(store.textareas.contains_key("dialog/body"));
        assert!(check_focused(&store));

        // Verify frame_seq wrapping across u64::MAX -> 0 preserves focus tracking and pruning.
        store.frame_seq = u64::MAX;
        store.begin_frame();
        assert_eq!(store.frame_seq, 0);
        assert!(!check_focused(&store));
        store.mark_textarea_touched("dialog/body");
        assert_eq!(store.textareas["dialog/body"].last_seen_frame, 0);
        assert!(check_focused(&store));
        assert_eq!(store.end_frame(), 1);
        assert_eq!(drops.get(), 4);
        assert!(!store.inputs.contains_key("search"));
        assert!(store.textareas.contains_key("dialog/body"));
    }

    #[test]
    fn consecutive_begin_frame_without_end_frame_tracks_remounts_and_excludes_unmounted_focus() {
        type BoolStore = KeyedInputStore<Rc<Cell<bool>>, Rc<Cell<bool>>, (), (), (), ()>;
        let mut store = BoolStore::default();
        let search_focused = Rc::new(Cell::new(true));
        let editor_focused = Rc::new(Cell::new(true));

        let insert_input = |store: &mut BoolStore, key: &str, focused: &Rc<Cell<bool>>| {
            store.insert_input(
                key.to_string(),
                InputRecord {
                    entity: Rc::clone(focused),
                    sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                    last_seen_frame: store.frame_seq,
                    raw_id: None,
                    pending_snap_to_end: Cell::new(false),
                    last_placeholder: String::new(),
                    last_masked: false,
                    masked_guard: MaskedFocusGuard::none(),
                    callbacks: Rc::new(CallbackSlot::new(())),
                    _subscription: (),
                },
            );
        };
        let insert_textarea = |store: &mut BoolStore, key: &str, focused: &Rc<Cell<bool>>| {
            store.insert_textarea(
                key.to_string(),
                TextareaRecord {
                    entity: Rc::clone(focused),
                    sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                    last_seen_frame: store.frame_seq,
                    pending_snap_to_end: Cell::new(false),
                    last_placeholder: String::new(),
                    callbacks: Rc::new(CallbackSlot::new(())),
                    _subscription: (),
                },
            );
        };

        let check_focused =
            |store: &BoolStore| store.has_focused_entry(|f| f.get(), |f| f.get(), |_, _| false);

        // Frame 1: mount both inputs, omit end_frame() (e.g. interrupted render pass).
        store.begin_frame();
        assert_eq!(store.frame_seq, 1);
        insert_input(&mut store, "search", &search_focused);
        insert_textarea(&mut store, "editor", &editor_focused);
        assert!(check_focused(&store));

        // Frame 2 begins without a prior end_frame(): both prior entries remain cached but must
        // not report focus until re-touched in frame 2.
        store.begin_frame();
        assert_eq!(store.frame_seq, 2);
        assert_eq!(store.len(), 2);
        assert!(!check_focused(&store));

        // Re-touch only "editor" (leaving "search" unmounted even though its probe says focused).
        store.mark_textarea_touched("editor");
        assert_eq!(store.inputs["search"].last_seen_frame, 1);
        assert_eq!(store.textareas["editor"].last_seen_frame, 2);
        assert!(check_focused(&store));

        editor_focused.set(false);
        assert!(!check_focused(&store));

        // Frame 3 begins (still without end_frame()): "search" remounts while "editor" unmounts.
        store.begin_frame();
        assert_eq!(store.frame_seq, 3);
        assert!(!check_focused(&store));
        store.mark_input_touched("search");
        assert_eq!(store.inputs["search"].last_seen_frame, 3);
        assert_eq!(store.textareas["editor"].last_seen_frame, 2);
        assert!(check_focused(&store));

        // Now end_frame() sweeps "editor" and keeps only frame-3's remounted "search".
        assert_eq!(store.end_frame(), 1);
        assert_eq!(store.len(), 1);
        assert!(store.inputs.contains_key("search"));
        assert!(!store.textareas.contains_key("editor"));
        assert!(check_focused(&store));
    }

    #[test]
    fn text_input_context_detection_matches_input_surfaces_and_ignores_containers() {
        for raw in [
            "Input",
            "Input mode=editor",
            "NumberInput",
            "TimeField",
            "Dialog Input",
            "Form NumberInput",
            "Popover TimeField",
        ] {
            let ctx = gpui::KeyContext::parse(raw).expect("valid key context");
            assert!(
                is_text_input_context(&ctx),
                "expected `{raw}` to be recognized as a text input context"
            );
        }
        for raw in [
            "Root",
            "Dialog",
            "List",
            "Combobox",
            "DataTable",
            "InputGroup",
            "TextInput",
            "input",
            "INPUT",
            "",
        ] {
            let ctx = gpui::KeyContext::parse(raw).expect("valid key context");
            assert!(
                !is_text_input_context(&ctx),
                "expected `{raw}` NOT to be treated as a text input context"
            );
        }
    }

    #[test]
    fn gpui_headless_hosts_slider_select_focus_and_element_tooltip() {
        use gpui::{
            Focusable as _, InteractiveElement as _, ParentElement as _, Render,
            StatefulInteractiveElement as _, TestAppContext, div,
        };
        use gpui_component::select::Select;
        use gpui_component::slider::Slider;

        struct TestApp {
            host: InputHost,
            slider_val: f32,
            slider_events: Vec<f32>,
            options: Vec<String>,
            selected: Option<String>,
            select_events: Vec<String>,
            searchable: bool,
        }

        impl Render for TestApp {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.host.begin_frame();
                let input_state = self.host.ensure_input(
                    "page_test_name",
                    "Ada",
                    "Name",
                    false,
                    window,
                    cx,
                    None,
                    None,
                );
                self.host.register_focus_alias("name", "page_test_name");

                let slider_state = self.host.ensure_slider(
                    "page_test_volume",
                    0.0,
                    100.0,
                    5.0,
                    self.slider_val,
                    window,
                    cx,
                    Some(Box::new(|app, v, _, _| {
                        app.slider_val = v;
                        app.slider_events.push(v);
                    })),
                );
                let select_state = self.host.ensure_select(
                    "page_test_lang",
                    &self.options,
                    self.selected.as_deref(),
                    self.searchable,
                    window,
                    cx,
                    Some(Box::new(|app, v, _, _| {
                        app.selected = Some(v.clone());
                        app.select_events.push(v);
                    })),
                );
                self.host.register_focus_alias("lang", "page_test_lang");
                let scroll_handle = self
                    .host
                    .ensure_scroll_handle("page_test_list", Some("list"));
                self.host.end_frame();

                let tip_label = String::from("Custom rich tooltip");
                div()
                    .id("root-box")
                    .track_scroll(&scroll_handle)
                    .tooltip(element_tooltip(move |_w, _cx| {
                        div().child(tip_label.clone())
                    }))
                    .child(gpui_component::input::Input::new(&input_state))
                    .child(Slider::new(&slider_state))
                    .child(Select::new(&select_state))
                    .child(crate::DrakiQrCode::new("https://draki.dev", true).total_size(140.0))
            }
        }

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let (view, visual_cx) = cx.add_window_view(|_, _| TestApp {
            host: InputHost::new(),
            slider_val: 25.0,
            slider_events: Vec::new(),
            options: vec!["Rust".into(), "TypeScript".into()],
            selected: Some("Rust".into()),
            select_events: Vec::new(),
            searchable: false,
        });

        visual_cx.run_until_parked();

        visual_cx.update(|window, app| {
            // Focus by raw alias & scoped key, plus focus_next / focus_previous.
            view.update(app, |this, cx| {
                assert_eq!(this.host.len(), 4);
                assert!(this.host.focus_by_id("name", window, cx));
                assert!(this.host.has_focused_input(window, cx));
                assert!(this.host.focus_by_id("lang", window, cx));
                let select_entity = this.host.store.selects["page_test_lang"].entity.clone();
                assert!(select_entity.read(cx).focus_handle(cx).is_focused(window));
                assert!(!this.host.focus_by_id("nonexistent", window, cx));

                InputHost::focus_next(window, cx);
                InputHost::focus_previous(window, cx);

                // Programmatic slider prop sync updates SliderState without echoing callback.
                this.slider_val = 60.0;
                this.options.push("Zig".into());
                this.selected = Some("Zig".into());
                cx.notify();
            });
        });
        visual_cx.run_until_parked();

        visual_cx.update(|_window, app| {
            view.update(app, |this, cx| {
                let slider_entity = this.host.store.sliders["page_test_volume"].entity.clone();
                assert_eq!(slider_entity.read(cx).value(), SliderValue::Single(60.0));
                assert!(this.slider_events.is_empty());

                let select_entity = this.host.store.selects["page_test_lang"].entity.clone();
                assert_eq!(
                    select_entity.read(cx).selected_value().map(String::as_str),
                    Some("Zig")
                );
                assert!(this.select_events.is_empty());

                // Toggling searchable=true recreates the select state in combobox mode.
                // Focusing the closed trigger must NOT report text-input focus (B-29).
                this.searchable = true;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();

        visual_cx.update(|window, app| {
            view.update(app, |this, cx| {
                assert!(this.host.focus_by_id("lang", window, cx));
                assert!(
                    !this.host.has_focused_input(window, cx),
                    "closed ComboBox trigger must not block allowInInput=false shortcuts"
                );
            });
        });
        // Opening the ComboBox via Space focuses the search input and DOES report text-input focus.
        visual_cx.simulate_keystrokes("space");
        visual_cx.run_until_parked();
        visual_cx.update(|window, app| {
            assert!(
                view.read(app).host.has_focused_input(window, app),
                "open ComboBox search input must report text-input focus"
            );
        });
    }

    fn record_scroll_id(id: &str, _handle: gpui::ScrollHandle) {
        SCROLL_OBSERVER_LOG.with(|log| log.borrow_mut().push(id.to_string()));
    }

    #[test]
    fn scroll_handle_by_id_tracks_raw_ids_and_notifies_observer() {
        reset_scroll_handle_registry_for_test();
        SCROLL_OBSERVER_LOG.with(|log| log.borrow_mut().clear());
        set_scroll_handle_observer(record_scroll_id);

        let mut host = InputHost::new();
        host.begin_frame();
        let feed = host.ensure_scroll_handle("page_chat_feed", Some("feed"));
        let same_key = host.ensure_scroll_handle("page_same", Some("page_same"));
        let _ = host.ensure_scroll_handle("page_hidden", None);
        let _ = host.ensure_scroll_handle("page_blank", Some(""));
        assert_eq!(host.end_frame(), 0);

        let looked_up = scroll_handle_by_id("feed").expect("feed handle");
        assert_eq!(looked_up.offset(), feed.offset());
        assert_eq!(
            scroll_handle_by_id("page_same")
                .expect("key-sized raw id")
                .offset(),
            same_key.offset()
        );
        assert!(scroll_handle_by_id("page_hidden").is_none());
        assert!(scroll_handle_by_id("missing").is_none());
        assert_eq!(
            SCROLL_OBSERVER_LOG.with(|log| log.borrow().clone()),
            vec!["feed".to_string(), "page_same".to_string()]
        );

        reset_scroll_handle_registry_for_test();
        assert!(scroll_handle_by_id("feed").is_none());
    }

    #[test]
    fn blur_focuses_shortcut_handle_and_clears_focused_input() {
        use gpui::{InteractiveElement as _, ParentElement as _, Render, TestAppContext, div};

        struct TestApp {
            host: InputHost,
            shortcut_focus: gpui::FocusHandle,
        }

        impl Render for TestApp {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.host.begin_frame();
                let input_state = self.host.ensure_input(
                    "page_vim_query",
                    "",
                    "Query",
                    false,
                    window,
                    cx,
                    None,
                    None,
                );
                self.host.register_focus_alias("query", "page_vim_query");
                self.host.end_frame();
                div()
                    .id("shortcut-root")
                    .track_focus(&self.shortcut_focus)
                    .child(gpui_component::input::Input::new(&input_state))
            }
        }

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let (view, visual_cx) = cx.add_window_view(|_window, cx| TestApp {
            host: InputHost::new(),
            shortcut_focus: cx.focus_handle().tab_stop(false),
        });
        visual_cx.run_until_parked();

        visual_cx.update(|window, app| {
            view.update(app, |this, cx| {
                assert!(this.host.focus_by_id("query", window, cx));
                assert!(this.host.has_focused_input(window, cx));
                window.focus(&this.shortcut_focus, cx);
                assert!(this.shortcut_focus.is_focused(window));
                assert!(!this.host.has_focused_input(window, cx));
            });
        });
    }

    #[test]
    fn snap_to_end_moves_input_cursor_to_end_and_focus_blur_callbacks_fire() {
        use gpui::{InteractiveElement as _, ParentElement as _, Render, TestAppContext, div};

        struct InputEventsApp {
            host: InputHost,
            value: String,
            other_focus: gpui::FocusHandle,
            events: Vec<&'static str>,
        }

        impl Render for InputEventsApp {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.host.begin_frame();
                let input_state = self.host.ensure_input_with_events(
                    "page_home_query",
                    Some("query"),
                    &self.value,
                    "Search...",
                    false,
                    window,
                    cx,
                    None,
                    None,
                    Some(Box::new(|app, _, _| app.events.push("focus"))),
                    Some(Box::new(|app, _, _| app.events.push("blur"))),
                );
                let textarea_state = self.host.ensure_textarea(
                    "page_home_notes",
                    "hello\nworld",
                    "Notes",
                    window,
                    cx,
                    None,
                );
                self.host.register_focus_alias("notes", "page_home_notes");
                self.host.end_frame();
                div()
                    .id("events-root")
                    .track_focus(&self.other_focus)
                    .child(gpui_component::input::Input::new(&input_state))
                    .child(gpui_component::input::Textarea::new(&textarea_state))
            }
        }

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let (view, visual_cx) = cx.add_window_view(|_window, cx| InputEventsApp {
            host: InputHost::new(),
            value: "draki spark".to_string(),
            other_focus: cx.focus_handle().tab_stop(false),
            events: Vec::new(),
        });
        visual_cx.run_until_parked();

        // 1. Focus & Blur fire registered callbacks via ensure_input_with_events + raw_id alias.
        visual_cx.update(|window, app| {
            window.activate_window();
            view.update(app, |this, cx| {
                assert!(this.host.focus_by_id("query", window, cx));
            });
        });
        visual_cx.run_until_parked();
        visual_cx.update(|window, app| {
            view.update(app, |this, cx| {
                assert_eq!(this.events, vec!["focus"]);
                window.focus(&this.other_focus, cx);
            });
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_window, app| {
            view.update(app, |this, _cx| {
                assert_eq!(this.events, vec!["focus", "blur"]);
            });
        });

        // 2. snap_to_end on InputState moves cursor to end (via raw_id alias + re-render).
        visual_cx.update(|_window, app| {
            view.update(app, |this, cx| {
                let input_entity = this.host.store.inputs["page_home_query"].entity.clone();
                input_entity.update(cx, |state, cx| {
                    state.set_selected_range(0..0, cx);
                });
                assert_eq!(input_entity.read(cx).cursor(), 0);
                assert!(this.host.snap_to_end("query"));
                assert!(!this.host.snap_to_end("missing-id"));
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_window, app| {
            view.update(app, |this, cx| {
                let input_entity = this.host.store.inputs["page_home_query"].entity.clone();
                assert_eq!(input_entity.read(cx).cursor(), "draki spark".len());

                // Also works via direct snap_to_end_input on scoped key and TextareaState alias.
                input_entity.update(cx, |state, cx| {
                    state.set_selected_range(2..2, cx);
                });
                assert_eq!(input_entity.read(cx).cursor(), 2);
                assert!(this.host.snap_to_end_input("page_home_query", cx));
                assert_eq!(input_entity.read(cx).cursor(), "draki spark".len());

                let ta_entity = this.host.store.textareas["page_home_notes"].entity.clone();
                ta_entity.update(cx, |state, cx| {
                    state.set_selected_range(0..0, cx);
                });
                assert!(this.host.snap_to_end("notes"));
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_window, app| {
            view.update(app, |this, cx| {
                let ta_entity = this.host.store.textareas["page_home_notes"].entity.clone();
                assert_eq!(ta_entity.read(cx).cursor(), "hello\nworld".len());
            });
        });
    }

    #[test]
    fn sync_scroll_to_index_triggers_only_on_change_and_scroll_to_item_resolves_aliases() {
        let mut host = InputHost::new();
        host.begin_frame();
        let _handle = host.ensure_scroll_handle("page_home_results", Some("results"));
        assert_eq!(host.end_frame(), 0);

        // First sync triggers scroll_to_item and records last_scroll_to_index.
        assert!(host.sync_scroll_to_index("page_home_results", 0));
        // Unchanged index on subsequent re-renders is a no-op (does not fight manual wheel scroll).
        assert!(!host.sync_scroll_to_index("page_home_results", 0));
        assert!(!host.sync_scroll_to_index("results", 0));
        // Changing index triggers scroll_to_item once, then stabilizes again.
        assert!(host.sync_scroll_to_index("results", 4));
        assert!(!host.sync_scroll_to_index("page_home_results", 4));
        assert!(host.sync_scroll_to_index("page_home_results", 2));
        assert!(!host.sync_scroll_to_index("missing", 1));

        // Imperative scroll_to_item resolves both raw_id alias and scoped key.
        assert!(host.scroll_to_item("results", 3));
        assert!(host.scroll_to_item("page_home_results", 1));
        assert!(!host.scroll_to_item("unknown", 0));

        // Sweeping and remounting resets last_scroll_to_index so initial sync triggers again.
        host.begin_frame();
        assert_eq!(host.end_frame(), 1);
        assert!(!host.sync_scroll_to_index("results", 2));

        host.begin_frame();
        let _ = host.ensure_scroll_handle("page_home_results", Some("results"));
        assert!(host.sync_scroll_to_index("page_home_results", 2));
        assert_eq!(host.end_frame(), 0);
    }

    #[test]
    fn disabled_scroll_area_locks_wheel_events_while_preserving_offset() {
        use gpui::{
            InputEvent as _, InteractiveElement as _, ParentElement as _, Render, ScrollDelta,
            ScrollEvent, StatefulInteractiveElement as _, Styled as _, TestAppContext, div,
            prelude::FluentBuilder as _,
        };

        struct ScrollLockApp {
            host: InputHost,
            disabled: bool,
        }

        impl Render for ScrollLockApp {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                self.host.begin_frame();
                let handle = self
                    .host
                    .ensure_scroll_handle("page_test_list", Some("list"));
                self.host.end_frame();
                let locked = self.disabled;
                div()
                    .id("scroll-lock-list")
                    .track_scroll(&handle)
                    .when(!locked, |d| d.overflow_y_scroll())
                    .when(locked, |d| d.overflow_hidden())
                    .flex()
                    .flex_col()
                    .w(px(200.0))
                    .h(px(100.0))
                    .children((0..20).map(|i| div().h(px(40.0)).child(format!("Row {i}"))))
                    .when(locked, |d| {
                        d.on_scroll(|_ev, _window, cx| cx.stop_propagation())
                    })
            }
        }

        let mut cx = TestAppContext::single();
        let (view, visual_cx) = cx.add_window_view(|_, _| ScrollLockApp {
            host: InputHost::new(),
            disabled: false,
        });
        visual_cx.run_until_parked();

        // While enabled, scroll wheel moves offset down.
        visual_cx.update(|window, app| {
            window.dispatch_event(
                ScrollEvent {
                    position: point(px(50.0), px(50.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(-80.0))),
                    ..Default::default()
                }
                .to_platform_input(),
                app,
            );
        });
        visual_cx.run_until_parked();

        let offset_before_lock = visual_cx.update(|_window, app| {
            view.update(app, |this, cx| {
                let y = this.host.scroll_offset_y("list");
                assert!(y >= 79.0, "expected enabled scroll area to scroll, got {y}");
                this.disabled = true;
                cx.notify();
                y
            })
        });
        visual_cx.run_until_parked();

        // While disabled, wheel events do NOT change scroll offset AND existing offset is preserved.
        visual_cx.update(|window, app| {
            window.dispatch_event(
                ScrollEvent {
                    position: point(px(50.0), px(50.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
                    ..Default::default()
                }
                .to_platform_input(),
                app,
            );
        });
        visual_cx.run_until_parked();

        visual_cx.update(|_window, app| {
            view.update(app, |this, _cx| {
                let y = this.host.scroll_offset_y("list");
                assert!(
                    (y - offset_before_lock).abs() < 0.5,
                    "expected disabled scroll area to preserve offset {offset_before_lock}, got {y}"
                );
            });
        });
    }

    #[test]
    fn gpui_slider_drag_updates_exact_quantized_value() {
        use gpui::{
            Modifiers, ParentElement as _, Render, Styled as _, TestAppContext, div, point, px,
        };
        use gpui_component::slider::Slider;

        struct SliderApp {
            host: InputHost,
            volume: f32,
            events: Vec<f32>,
        }

        impl Render for SliderApp {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.host.begin_frame();
                let slider_state = self.host.ensure_slider(
                    "page_forms_vol",
                    0.0,
                    100.0,
                    5.0,
                    self.volume,
                    window,
                    cx,
                    Some(Box::new(|app, v, _, _| {
                        app.volume = v;
                        app.events.push(v);
                    })),
                );
                self.host.end_frame();
                div()
                    .w(px(200.0))
                    .h(px(60.0))
                    .flex()
                    .flex_col()
                    .child(DrakiSlider::new(
                        Slider::new(&slider_state).w_full(),
                        &slider_state,
                        false,
                    ))
            }
        }

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let (view, visual_cx) = cx.add_window_view(|_, _| SliderApp {
            host: InputHost::new(),
            volume: 40.0,
            events: Vec::new(),
        });
        visual_cx.run_until_parked();

        // Check bounds and drag from 15% (x=30) to 75% (x=150) at y=12 (center of 24px slider track).
        let slider_bounds = visual_cx.update(|_window, app| {
            view.read(app).host.store.sliders["page_forms_vol"]
                .entity
                .read(app)
                .bounds()
        });
        eprintln!("slider_bounds = {slider_bounds:?}");

        let cy = slider_bounds.center().y;
        let start_x = slider_bounds.left() + slider_bounds.size.width * 0.15;
        let end_x = slider_bounds.left() + slider_bounds.size.width * 0.75;
        visual_cx.simulate_mouse_move(point(start_x, cy), None, Modifiers::none());
        visual_cx.simulate_mouse_down(
            point(start_x, cy),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.run_until_parked();
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            let x = start_x + (end_x - start_x) * t;
            visual_cx.simulate_mouse_move(point(x, cy), gpui::MouseButton::Left, Modifiers::none());
            visual_cx.run_until_parked();
        }
        visual_cx.simulate_mouse_up(point(end_x, cy), gpui::MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();

        visual_cx.update(|_, app| {
            let app_ref = view.read(app);
            eprintln!(
                "volume after drag = {}, events = {:?}",
                app_ref.volume, app_ref.events
            );
            assert_eq!(app_ref.volume, 75.0);
        });
    }

    #[test]
    fn gpui_slider_single_step_thumb_drag_and_disabled_behavior() {
        use gpui::{
            Modifiers, ParentElement as _, Render, Styled as _, TestAppContext, div, point, px,
        };
        use gpui_component::slider::Slider;

        struct SliderEdgeApp {
            host: InputHost,
            volume: f32,
            disabled: bool,
            events: Vec<f32>,
        }

        impl Render for SliderEdgeApp {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.host.begin_frame();
                let slider_state = self.host.ensure_slider(
                    "edge_vol",
                    0.0,
                    100.0,
                    5.0,
                    self.volume,
                    window,
                    cx,
                    Some(Box::new(|app, v, _, _| {
                        app.volume = v;
                        app.events.push(v);
                    })),
                );
                self.host.end_frame();
                div()
                    .w(px(200.0))
                    .h(px(60.0))
                    .flex()
                    .flex_col()
                    .child(DrakiSlider::new(
                        Slider::new(&slider_state).w_full().disabled(self.disabled),
                        &slider_state,
                        self.disabled,
                    ))
            }
        }

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let (view, visual_cx) = cx.add_window_view(|_, _| SliderEdgeApp {
            host: InputHost::new(),
            volume: 40.0,
            disabled: false,
            events: Vec::new(),
        });
        visual_cx.run_until_parked();

        let slider_bounds = visual_cx.update(|_window, app| {
            view.read(app).host.store.sliders["edge_vol"]
                .entity
                .read(app)
                .bounds()
        });
        let cy = slider_bounds.center().y;
        let thumb_x = slider_bounds.left() + slider_bounds.size.width * 0.40;
        let end_x = slider_bounds.left() + slider_bounds.size.width * 0.75;

        // Single-step synthetic drag starting directly on the thumb (40% -> 75%).
        visual_cx.simulate_mouse_move(point(thumb_x, cy), None, Modifiers::none());
        visual_cx.simulate_mouse_down(
            point(thumb_x, cy),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.run_until_parked();
        visual_cx.simulate_mouse_move(point(end_x, cy), gpui::MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();
        visual_cx.simulate_mouse_up(point(end_x, cy), gpui::MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();

        visual_cx.update(|_, app| {
            let app_ref = view.read(app);
            assert_eq!(app_ref.volume, 75.0);
        });

        // Disabled slider ignores mouse presses and drags cleanly.
        visual_cx.update(|_, app| {
            view.update(app, |this, cx| {
                this.disabled = true;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();

        let start_x = slider_bounds.left() + slider_bounds.size.width * 0.15;
        visual_cx.simulate_mouse_down(
            point(start_x, cy),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.simulate_mouse_move(
            point(start_x, cy),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.simulate_mouse_up(
            point(start_x, cy),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.run_until_parked();

        visual_cx.update(|_, app| {
            assert_eq!(view.read(app).volume, 75.0);
        });
    }

    #[test]
    fn gpui_combobox_on_query_change_fires_only_when_query_changes() {
        use gpui::{
            Modifiers, ParentElement as _, Render, Styled as _, TestAppContext, div, point, px,
        };
        use gpui_component::select::Select;

        struct ComboQueryApp {
            host: InputHost,
            selected: Option<String>,
            queries: Vec<String>,
        }

        impl Render for ComboQueryApp {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.host.begin_frame();
                let state = self.host.ensure_select_with_query(
                    "combo_country",
                    &[
                        "Japan".to_string(),
                        "Canada".to_string(),
                        "Brazil".to_string(),
                    ],
                    self.selected.as_deref(),
                    true,
                    window,
                    cx,
                    None,
                    Some(Box::new(|app: &mut ComboQueryApp, q, _, _| {
                        app.queries.push(q);
                    })),
                );
                self.host.end_frame();
                div().w(px(240.0)).h(px(40.0)).child(Select::new(&state))
            }
        }

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let (view, visual_cx) = cx.add_window_view(|_, _| ComboQueryApp {
            host: InputHost::new(),
            selected: None,
            queries: Vec::new(),
        });
        visual_cx.run_until_parked();

        // Click the ComboBox trigger to open the searchable popup and focus its search input.
        visual_cx.update(|window, _| {
            window.activate_window();
        });
        visual_cx.simulate_mouse_move(point(px(40.0), px(18.0)), None, Modifiers::none());
        visual_cx.simulate_mouse_down(
            point(px(40.0), px(18.0)),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.simulate_mouse_up(
            point(px(40.0), px(18.0)),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.run_until_parked();

        // Typing into the opened ComboBox search input invokes `on_query_change` per keystroke.
        visual_cx.simulate_input("ja");
        visual_cx.run_until_parked();

        visual_cx.update(|_, app| {
            assert_eq!(
                view.read(app).queries,
                vec!["j".to_string(), "ja".to_string()]
            );
        });
    }
}
