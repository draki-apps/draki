//! Persistent widget state bridge (`InputHost`, `TextBuffer`) for GPUI generated views.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use gpui::{AppContext as _, Context, Entity, Subscription, Window};
use gpui_component::input::{InputEvent, InputState, TextareaState};

/// Callback invoked when a single-line or multi-line input value changes.
pub type InputChangeCallback<A> = Box<dyn Fn(&mut A, String, &mut Window, &mut Context<A>)>;

/// Callback invoked when Enter is pressed inside a single-line input.
pub type InputSubmitCallback<A> = Box<dyn Fn(&mut A, &mut Window, &mut Context<A>)>;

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
}

impl<A> InputCallbacks<A> {
    fn new(
        on_change: Option<InputChangeCallback<A>>,
        on_submit: Option<InputSubmitCallback<A>>,
    ) -> Self {
        Self {
            on_change: on_change.map(Rc::new),
            on_submit: on_submit.map(Rc::new),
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

struct InputRecord<E, S> {
    entity: E,
    sync: Rc<RefCell<SyncTracker>>,
    last_seen_frame: u64,
    last_placeholder: String,
    last_masked: bool,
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

struct KeyedInputStore<I, T, S> {
    frame_seq: u64,
    inputs: HashMap<String, InputRecord<I, S>>,
    textareas: HashMap<String, TextareaRecord<T, S>>,
    frame_tracking: bool,
    touched_inputs: HashSet<String>,
    touched_textareas: HashSet<String>,
}

impl<I, T, S> Default for KeyedInputStore<I, T, S> {
    fn default() -> Self {
        Self {
            frame_seq: 0,
            inputs: HashMap::new(),
            textareas: HashMap::new(),
            frame_tracking: false,
            touched_inputs: HashSet::new(),
            touched_textareas: HashSet::new(),
        }
    }
}

impl<I, T, S> KeyedInputStore<I, T, S> {
    fn len(&self) -> usize {
        self.inputs.len() + self.textareas.len()
    }

    fn is_empty(&self) -> bool {
        self.inputs.is_empty() && self.textareas.is_empty()
    }

    fn mark_input_touched(&mut self, key: &str) {
        if self.frame_tracking {
            self.touched_inputs.insert(key.to_string());
        }
        if let Some(entry) = self.inputs.get_mut(key) {
            entry.last_seen_frame = self.frame_seq;
        }
    }

    fn mark_textarea_touched(&mut self, key: &str) {
        if self.frame_tracking {
            self.touched_textareas.insert(key.to_string());
        }
        if let Some(entry) = self.textareas.get_mut(key) {
            entry.last_seen_frame = self.frame_seq;
        }
    }

    fn has_focused_entry(
        &self,
        is_input_focused: impl Fn(&I) -> bool,
        is_textarea_focused: impl Fn(&T) -> bool,
    ) -> bool {
        let active_frame = self.frame_seq;
        self.inputs
            .values()
            .any(|entry| entry.last_seen_frame == active_frame && is_input_focused(&entry.entity))
            || self.textareas.values().any(|entry| {
                entry.last_seen_frame == active_frame && is_textarea_focused(&entry.entity)
            })
    }

    fn remove(&mut self, key: &str) -> bool {
        let removed_input = self.inputs.remove(key).is_some();
        let removed_textarea = self.textareas.remove(key).is_some();
        self.touched_inputs.remove(key);
        self.touched_textareas.remove(key);
        removed_input || removed_textarea
    }

    fn retain_keys(&mut self, active: &HashSet<String>) {
        self.inputs.retain(|k, _| active.contains(k));
        self.textareas.retain(|k, _| active.contains(k));
        if self.frame_tracking {
            self.touched_inputs.retain(|k| active.contains(k));
            self.touched_textareas.retain(|k| active.contains(k));
        }
    }

    fn clear_prefix(&mut self, prefix: &str) -> usize {
        let before = self.len();
        self.inputs.retain(|k, _| !k.starts_with(prefix));
        self.textareas.retain(|k, _| !k.starts_with(prefix));
        if self.frame_tracking {
            self.touched_inputs.retain(|k| !k.starts_with(prefix));
            self.touched_textareas.retain(|k| !k.starts_with(prefix));
        }
        before - self.len()
    }

    fn clear(&mut self) {
        self.inputs.clear();
        self.textareas.clear();
        self.touched_inputs.clear();
        self.touched_textareas.clear();
        self.frame_tracking = false;
    }

    fn begin_frame(&mut self) {
        self.frame_seq = self.frame_seq.wrapping_add(1);
        self.frame_tracking = true;
        self.touched_inputs.clear();
        self.touched_textareas.clear();
    }

    fn end_frame(&mut self) -> usize {
        if !self.frame_tracking {
            return 0;
        }
        let before = self.len();
        let touched_inputs = std::mem::take(&mut self.touched_inputs);
        let touched_textareas = std::mem::take(&mut self.touched_textareas);
        self.inputs.retain(|k, _| touched_inputs.contains(k));
        self.textareas.retain(|k, _| touched_textareas.contains(k));
        self.frame_tracking = false;
        before - self.len()
    }
}

/// Manages persistent `gpui-component` [`InputState`] and [`TextareaState`] entities
/// across render frames while synchronizing programmatic Rust state updates cleanly.
#[derive(Default)]
pub struct InputHost {
    store: KeyedInputStore<Entity<InputState>, Entity<TextareaState>, Subscription>,
}

impl fmt::Debug for InputHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputHost")
            .field("inputs", &self.store.inputs.len())
            .field("textareas", &self.store.textareas.len())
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

    /// Returns `true` if any mounted `InputHost` input/textarea or any other GPUI text input
    /// surface (dialogs, sheets, Inspector editors, `NumberInput`, `TimeField`) currently holds focus.
    ///
    /// Uses `window.context_stack()` alongside `self.store` rather than
    /// `gpui_component::WindowExt::has_focused_input`, because `WindowExt` requires `(&mut Window, &mut App)`
    /// and panics if `gpui_component::Root` is not mounted in the window.
    pub fn has_focused_input(&self, window: &Window, cx: &gpui::App) -> bool {
        use gpui::Focusable as _;
        self.store.has_focused_entry(
            |entity| entity.read(cx).focus_handle(cx).is_focused(window),
            |entity| entity.read(cx).focus_handle(cx).is_focused(window),
        ) || has_focused_text_context(window, cx)
    }

    /// Returns the total number of cached input and textarea entities.
    pub fn len(&self) -> usize {
        self.store.len()
    }

    /// Returns `true` if no input or textarea entities are cached.
    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }

    /// Drops any cached input or textarea entry matching `key`, releasing its entity and subscription.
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

    /// Drops all cached inputs and textareas.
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
        self.store.mark_input_touched(key);

        let next_callbacks = InputCallbacks::new(on_change, on_submit);
        let active_frame = self.store.frame_seq;
        if let Some(entry) = self.store.inputs.get_mut(key)
            && let Some(slot) = entry
                .callbacks
                .downcast_ref::<CallbackSlot<InputCallbacks<A>>>()
        {
            entry.last_seen_frame = active_frame;
            slot.replace(next_callbacks);
            let diff = entry.compute_prop_diff(value, placeholder, masked);
            if diff.any() {
                let next_val = diff.value.then(|| value.to_string());
                let next_placeholder = diff.placeholder.then(|| placeholder.to_string());
                entry.entity.update(cx, |state, cx| {
                    if let Some(val) = next_val {
                        state.set_value(val, window, cx);
                    }
                    if let Some(ph) = next_placeholder {
                        state.set_placeholder(ph, window, cx);
                    }
                    if diff.masked {
                        state.set_masked(masked, window, cx);
                    }
                });
            }
            return entry.entity.clone();
        }

        let placeholder_owned = placeholder.to_string();
        let initial_owned = value.to_string();
        let entity = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder_owned)
                .default_value(initial_owned)
                .masked(masked)
        });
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
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        self.store.inputs.insert(
            key.to_string(),
            InputRecord {
                entity: entity.clone(),
                sync,
                last_seen_frame: active_frame,
                last_placeholder: placeholder.to_string(),
                last_masked: masked,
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
            let diff = entry.compute_prop_diff(value, placeholder);
            if diff.any() {
                let next_val = diff.value.then(|| value.to_string());
                let next_placeholder = diff.placeholder.then(|| placeholder.to_string());
                entry.entity.update(cx, |state, cx| {
                    if let Some(val) = next_val {
                        state.set_value(val, window, cx);
                    }
                    if let Some(ph) = next_placeholder {
                        state.set_placeholder(ph, window, cx);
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
        self.store.textareas.insert(
            key.to_string(),
            TextareaRecord {
                entity: entity.clone(),
                sync,
                last_seen_frame: active_frame,
                last_placeholder: placeholder.to_string(),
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
    use std::cell::Cell;

    struct DropCounter(Rc<Cell<usize>>);

    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    fn insert_dummy_input(
        store: &mut KeyedInputStore<DropCounter, DropCounter, ()>,
        key: &str,
        value: &str,
        placeholder: &str,
        masked: bool,
        drops: &Rc<Cell<usize>>,
    ) {
        store.mark_input_touched(key);
        store.inputs.insert(
            key.to_string(),
            InputRecord {
                entity: DropCounter(Rc::clone(drops)),
                sync: Rc::new(RefCell::new(SyncTracker::new(value))),
                last_seen_frame: store.frame_seq,
                last_placeholder: placeholder.to_string(),
                last_masked: masked,
                callbacks: Rc::new(CallbackSlot::new(())),
                _subscription: (),
            },
        );
    }

    fn insert_dummy_textarea(
        store: &mut KeyedInputStore<DropCounter, DropCounter, ()>,
        key: &str,
        value: &str,
        placeholder: &str,
        drops: &Rc<Cell<usize>>,
    ) {
        store.mark_textarea_touched(key);
        store.textareas.insert(
            key.to_string(),
            TextareaRecord {
                entity: DropCounter(Rc::clone(drops)),
                sync: Rc::new(RefCell::new(SyncTracker::new(value))),
                last_seen_frame: store.frame_seq,
                last_placeholder: placeholder.to_string(),
                callbacks: Rc::new(CallbackSlot::new(())),
                _subscription: (),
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
    fn prop_diffs_trigger_only_when_value_placeholder_or_masked_changes() {
        let drops = Rc::new(Cell::new(0));
        let mut store = KeyedInputStore::<DropCounter, DropCounter, ()>::default();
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
        let mut store = KeyedInputStore::<DropCounter, DropCounter, ()>::default();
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

        let drops = Rc::new(Cell::new(0));
        let mut store = KeyedInputStore::<Probe, Probe, ()>::default();

        let search_focused = Rc::new(Cell::new(false));
        let notes_focused = Rc::new(Cell::new(false));
        let dialog_focused = Rc::new(Cell::new(false));

        let insert_input =
            |store: &mut KeyedInputStore<Probe, Probe, ()>, key: &str, focused: &Rc<Cell<bool>>| {
                store.mark_input_touched(key);
                store.inputs.insert(
                    key.to_string(),
                    InputRecord {
                        entity: Probe {
                            focused: Rc::clone(focused),
                            drops: Rc::clone(&drops),
                        },
                        sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                        last_seen_frame: store.frame_seq,
                        last_placeholder: String::new(),
                        last_masked: false,
                        callbacks: Rc::new(CallbackSlot::new(())),
                        _subscription: (),
                    },
                );
            };
        let insert_textarea =
            |store: &mut KeyedInputStore<Probe, Probe, ()>, key: &str, focused: &Rc<Cell<bool>>| {
                store.mark_textarea_touched(key);
                store.textareas.insert(
                    key.to_string(),
                    TextareaRecord {
                        entity: Probe {
                            focused: Rc::clone(focused),
                            drops: Rc::clone(&drops),
                        },
                        sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                        last_seen_frame: store.frame_seq,
                        last_placeholder: String::new(),
                        callbacks: Rc::new(CallbackSlot::new(())),
                        _subscription: (),
                    },
                );
            };

        // Frame 0: both entries belong to active frame_seq == 0.
        assert_eq!(store.frame_seq, 0);
        insert_input(&mut store, "search", &search_focused);
        insert_textarea(&mut store, "notes", &notes_focused);
        assert_eq!(store.inputs["search"].last_seen_frame, 0);
        assert_eq!(store.textareas["notes"].last_seen_frame, 0);

        assert!(!store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));
        search_focused.set(true);
        assert!(store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));
        search_focused.set(false);
        notes_focused.set(true);
        assert!(store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));

        // Frame 1 begins: untouched entries remain cached until end_frame() but are immediately
        // excluded by last_seen_frame != frame_seq.
        store.begin_frame();
        assert_eq!(store.frame_seq, 1);
        assert_eq!(store.len(), 2);
        assert!(!store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));

        // Re-touching "search" advances its last_seen_frame to 1 while "notes" stays stale at 0.
        store.mark_input_touched("search");
        assert_eq!(store.inputs["search"].last_seen_frame, 1);
        assert_eq!(store.textareas["notes"].last_seen_frame, 0);
        assert!(!store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));

        search_focused.set(true);
        assert!(store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));
        search_focused.set(false);

        // Newly inserted entries in frame 1 immediately receive last_seen_frame == 1.
        insert_textarea(&mut store, "dialog/body", &dialog_focused);
        assert_eq!(store.textareas["dialog/body"].last_seen_frame, 1);
        dialog_focused.set(true);
        assert!(store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));

        // Completing frame 1 prunes only unmounted "notes" and preserves active entries.
        assert_eq!(store.end_frame(), 1);
        assert_eq!(drops.get(), 1);
        assert_eq!(store.len(), 2);
        assert!(!store.textareas.contains_key("notes"));
        assert!(store.inputs.contains_key("search"));
        assert!(store.textareas.contains_key("dialog/body"));
        assert!(store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));

        // Verify frame_seq wrapping across u64::MAX -> 0 preserves focus tracking and pruning.
        store.frame_seq = u64::MAX;
        store.begin_frame();
        assert_eq!(store.frame_seq, 0);
        assert!(!store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));
        store.mark_textarea_touched("dialog/body");
        assert_eq!(store.textareas["dialog/body"].last_seen_frame, 0);
        assert!(store.has_focused_entry(|p| p.focused.get(), |p| p.focused.get()));
        assert_eq!(store.end_frame(), 1);
        assert_eq!(drops.get(), 2);
        assert!(!store.inputs.contains_key("search"));
        assert!(store.textareas.contains_key("dialog/body"));
    }

    #[test]
    fn consecutive_begin_frame_without_end_frame_tracks_remounts_and_excludes_unmounted_focus() {
        let mut store = KeyedInputStore::<Rc<Cell<bool>>, Rc<Cell<bool>>, ()>::default();
        let search_focused = Rc::new(Cell::new(true));
        let editor_focused = Rc::new(Cell::new(true));

        let insert_input = |store: &mut KeyedInputStore<Rc<Cell<bool>>, Rc<Cell<bool>>, ()>,
                            key: &str,
                            focused: &Rc<Cell<bool>>| {
            store.mark_input_touched(key);
            store.inputs.insert(
                key.to_string(),
                InputRecord {
                    entity: Rc::clone(focused),
                    sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                    last_seen_frame: store.frame_seq,
                    last_placeholder: String::new(),
                    last_masked: false,
                    callbacks: Rc::new(CallbackSlot::new(())),
                    _subscription: (),
                },
            );
        };
        let insert_textarea = |store: &mut KeyedInputStore<Rc<Cell<bool>>, Rc<Cell<bool>>, ()>,
                               key: &str,
                               focused: &Rc<Cell<bool>>| {
            store.mark_textarea_touched(key);
            store.textareas.insert(
                key.to_string(),
                TextareaRecord {
                    entity: Rc::clone(focused),
                    sync: Rc::new(RefCell::new(SyncTracker::new(""))),
                    last_seen_frame: store.frame_seq,
                    last_placeholder: String::new(),
                    callbacks: Rc::new(CallbackSlot::new(())),
                    _subscription: (),
                },
            );
        };

        // Frame 1: mount both inputs, omit end_frame() (e.g. interrupted render pass).
        store.begin_frame();
        assert_eq!(store.frame_seq, 1);
        insert_input(&mut store, "search", &search_focused);
        insert_textarea(&mut store, "editor", &editor_focused);
        assert!(store.has_focused_entry(|f| f.get(), |f| f.get()));

        // Frame 2 begins without a prior end_frame(): both prior entries remain cached but must
        // not report focus until re-touched in frame 2.
        store.begin_frame();
        assert_eq!(store.frame_seq, 2);
        assert_eq!(store.len(), 2);
        assert!(!store.has_focused_entry(|f| f.get(), |f| f.get()));

        // Re-touch only "editor" (leaving "search" unmounted even though its probe says focused).
        store.mark_textarea_touched("editor");
        assert_eq!(store.inputs["search"].last_seen_frame, 1);
        assert_eq!(store.textareas["editor"].last_seen_frame, 2);
        assert!(store.has_focused_entry(|f| f.get(), |f| f.get()));

        editor_focused.set(false);
        assert!(!store.has_focused_entry(|f| f.get(), |f| f.get()));

        // Frame 3 begins (still without end_frame()): "search" remounts while "editor" unmounts.
        store.begin_frame();
        assert_eq!(store.frame_seq, 3);
        assert!(!store.has_focused_entry(|f| f.get(), |f| f.get()));
        store.mark_input_touched("search");
        assert_eq!(store.inputs["search"].last_seen_frame, 3);
        assert_eq!(store.textareas["editor"].last_seen_frame, 2);
        assert!(store.has_focused_entry(|f| f.get(), |f| f.get()));

        // Now end_frame() sweeps "editor" and keeps only frame-3's remounted "search".
        assert_eq!(store.end_frame(), 1);
        assert_eq!(store.len(), 1);
        assert!(store.inputs.contains_key("search"));
        assert!(!store.textareas.contains_key("editor"));
        assert!(store.has_focused_entry(|f| f.get(), |f| f.get()));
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
}
