//! Persistent widget state bridge (`InputHost`, `TextBuffer`) for GPUI generated views.

use std::cell::RefCell;
use std::collections::HashMap;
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

struct InputEntry {
    entity: Entity<InputState>,
    sync: Rc<RefCell<SyncTracker>>,
    last_seen_frame: u64,
    on_submit_slot: Box<dyn std::any::Any>,
    _subscription: Subscription,
}

struct TextareaEntry {
    entity: Entity<TextareaState>,
    sync: Rc<RefCell<SyncTracker>>,
    last_seen_frame: u64,
    _subscription: Subscription,
}

/// Manages persistent `gpui-component` [`InputState`] and [`TextareaState`] entities
/// across render frames while synchronizing programmatic Rust state updates cleanly.
#[derive(Default)]
pub struct InputHost {
    frame_seq: u64,
    inputs: HashMap<String, InputEntry>,
    textareas: HashMap<String, TextareaEntry>,
}

impl fmt::Debug for InputHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputHost")
            .field("inputs", &self.inputs.len())
            .field("textareas", &self.textareas.len())
            .finish()
    }
}

impl InputHost {
    /// Creates an empty [`InputHost`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Advances the active render frame generation so unmounted inputs no longer count as focused.
    pub fn begin_frame(&mut self) {
        self.frame_seq = self.frame_seq.wrapping_add(1);
    }

    /// Returns `true` if any mounted single-line input or multi-line textarea currently holds focus.
    pub fn has_focused_input(&self, window: &Window, cx: &gpui::App) -> bool {
        use gpui::Focusable as _;
        let active_frame = self.frame_seq;
        self.inputs.values().any(|entry| {
            entry.last_seen_frame == active_frame
                && entry.entity.read(cx).focus_handle(cx).is_focused(window)
        }) || self.textareas.values().any(|entry| {
            entry.last_seen_frame == active_frame
                && entry.entity.read(cx).focus_handle(cx).is_focused(window)
        })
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
        if let Some(entry) = self.inputs.get_mut(key) {
            entry.last_seen_frame = self.frame_seq;
            if let Some(slot) = entry
                .on_submit_slot
                .downcast_ref::<Rc<RefCell<Option<InputSubmitCallback<A>>>>>()
            {
                *slot.borrow_mut() = on_submit;
            }
            let needs_sync = { entry.sync.borrow_mut().take_programmatic_sync(value) };
            if needs_sync {
                let next_val = value.to_string();
                entry
                    .entity
                    .update(cx, |state, cx| state.set_value(next_val, window, cx));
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
        let on_submit_rc: Rc<RefCell<Option<InputSubmitCallback<A>>>> =
            Rc::new(RefCell::new(on_submit));
        let on_submit_cb = Rc::clone(&on_submit_rc);
        let subscription = cx.subscribe_in(
            &entity,
            window,
            move |app, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let current = input.read(cx).value().to_string();
                    {
                        synced_cb.borrow_mut().record_user_change(current.clone());
                    }
                    if let Some(cb) = on_change.as_ref() {
                        cb(app, current, window, cx);
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(cb) = on_submit_cb.borrow().as_ref() {
                        cb(app, window, cx);
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        self.inputs.insert(
            key.to_string(),
            InputEntry {
                entity: entity.clone(),
                sync,
                last_seen_frame: self.frame_seq,
                on_submit_slot: Box::new(on_submit_rc),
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
        if let Some(entry) = self.textareas.get_mut(key) {
            entry.last_seen_frame = self.frame_seq;
            let needs_sync = { entry.sync.borrow_mut().take_programmatic_sync(value) };
            if needs_sync {
                let next_val = value.to_string();
                entry
                    .entity
                    .update(cx, |state, cx| state.set_value(next_val, window, cx));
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
        let subscription = cx.subscribe_in(
            &entity,
            window,
            move |app, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let current = input.read(cx).value().to_string();
                    {
                        synced_cb.borrow_mut().record_user_change(current.clone());
                    }
                    if let Some(cb) = on_change.as_ref() {
                        cb(app, current, window, cx);
                    }
                }
            },
        );
        self.textareas.insert(
            key.to_string(),
            TextareaEntry {
                entity: entity.clone(),
                sync,
                last_seen_frame: self.frame_seq,
                _subscription: subscription,
            },
        );
        entity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
