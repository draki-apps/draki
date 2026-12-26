//! TUI application runtime, focus/input dispatcher, host lifecycle bridge, and headless `TestBackend` driver.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use draki_runtime::{
    AppCommand, AppHandle, AppLifecycle, BootContext, DEFAULT_COMMAND_CAPACITY, DrakiPlugin,
    EngineKind, HostWindowConfig, PluginError, PluginEvent, SystemEvent, SystemEventListener,
    TargetPlatform, ThemeMode, WindowCommand, WindowHandleRef,
};
use ratatui::Terminal;
use ratatui::backend::{Backend, TestBackend};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::error::TuiError;
use crate::renderer::{
    FocusAction, RenderFrameState, UiRuntimeState, next_option, prev_option, render_tree,
};
use crate::terminal::TerminalGuard;
use crate::widgets::{TuiNode, sanitize_slider_params};

/// Canonical plugin identifier for the external TUI rendering engine.
pub const TUI_ENGINE_NAME: &str = "tui";

/// Default bounded capacity for asynchronous TUI message queues.
pub const DEFAULT_TUI_EVENT_CAPACITY: usize = DEFAULT_COMMAND_CAPACITY;

/// Maximum number of unanswered plugin result callbacks retained before evicting the oldest.
pub const MAX_PENDING_PLUGIN_RESULTS: usize = 256;

/// Maximum number of queued messages or host commands drained per frame pump.
pub const MAX_MESSAGES_PER_PUMP: usize = 256;

/// Maximum number of concurrent background tasks spawned by [`TuiEffect::Spawn`].
pub const MAX_CONCURRENT_SPAWNS: usize = 64;

/// Runtime events emitted by the TUI loop to [`TuiEventListener`] observers.
#[derive(Debug, Clone, PartialEq)]
pub enum TuiEvent {
    Started,
    Key(KeyEvent),
    Mouse(MouseEvent),
    Resize(u16, u16),
    FocusChanged(Option<usize>),
    HostCommand(AppCommand),
    Exited,
}

/// Observer interface for monitoring TUI lifecycle, input, focus, and command events.
pub trait TuiEventListener: Send + Sync {
    fn on_tui_event(&self, event: &TuiEvent);
}

/// Null Object implementation of [`TuiEventListener`] that discards all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyTuiEventListener;

impl TuiEventListener for DummyTuiEventListener {
    fn on_tui_event(&self, _event: &TuiEvent) {}
}

/// Deferred side effects returned by [`TuiApplication::update`].
pub enum TuiEffect<M> {
    None,
    ClipboardWrite(String),
    ClipboardRead(Box<dyn FnOnce(Option<String>) -> M>),
    PluginEffect {
        event: PluginEvent,
        on_result: Option<Box<dyn FnOnce(Option<String>) -> M>>,
    },
    Spawn(Pin<Box<dyn Future<Output = M> + Send + 'static>>),
    Batch(Vec<TuiEffect<M>>),
}

impl<M: 'static> TuiEffect<M> {
    /// Transforms the message produced by this effect using `f`.
    pub fn map<U: 'static>(self, f: fn(M) -> U) -> TuiEffect<U> {
        match self {
            Self::None => TuiEffect::None,
            Self::ClipboardWrite(text) => TuiEffect::ClipboardWrite(text),
            Self::ClipboardRead(cb) => TuiEffect::ClipboardRead(Box::new(move |v| f(cb(v)))),
            Self::PluginEffect { event, on_result } => TuiEffect::PluginEffect {
                event,
                on_result: on_result.map(|cb| -> Box<dyn FnOnce(Option<String>) -> U> {
                    Box::new(move |v| f(cb(v)))
                }),
            },
            Self::Spawn(fut) => TuiEffect::Spawn(Box::pin(async move { f(fut.await) })),
            Self::Batch(items) => {
                TuiEffect::Batch(items.into_iter().map(|item| item.map(f)).collect())
            }
        }
    }
}

/// Trait implemented by Draki-generated and custom TUI applications.
pub trait TuiApplication {
    type Message: Clone + Send + 'static;

    /// Returns the current logical application title.
    fn title(&self) -> String;

    /// Builds the declarative [`TuiNode`] widget tree for the current frame.
    fn view(&self) -> TuiNode<Self::Message>;

    /// Applies an application message and returns any deferred side effects.
    fn update(&mut self, msg: Self::Message) -> TuiEffect<Self::Message>;

    /// Handles a host-level [`AppCommand`] injected via [`AppHandle`] or plugins.
    fn on_host_command(&mut self, cmd: AppCommand) -> TuiEffect<Self::Message> {
        let _ = cmd;
        TuiEffect::None
    }

    /// Optional initial effect run once when the application boots.
    fn on_mount(&mut self) -> TuiEffect<Self::Message> {
        TuiEffect::None
    }

    /// Returns the current theme mode.
    fn theme_mode(&self) -> ThemeMode {
        ThemeMode::Dark
    }

    /// Optional current route pathname used to emit [`SystemEvent::RouteChanged`] on transitions.
    fn pathname(&self) -> Option<&str> {
        None
    }
}

/// Configuration for running a [`TuiApp`] session.
#[derive(Debug, Clone)]
pub struct TuiAppConfig {
    pub app_name: String,
    pub app_id: String,
    pub title: Option<String>,
    pub mouse_capture: bool,
    pub tick_rate: Duration,
    pub quit_on_q: bool,
    pub event_capacity: usize,
}

impl Default for TuiAppConfig {
    fn default() -> Self {
        Self {
            app_name: "Draki TUI App".to_string(),
            app_id: "dev.draki.tui".to_string(),
            title: None,
            mouse_capture: true,
            tick_rate: Duration::from_millis(50),
            quit_on_q: true,
            event_capacity: DEFAULT_TUI_EVENT_CAPACITY,
        }
    }
}

impl TuiAppConfig {
    /// Adapts an engine-agnostic [`HostWindowConfig`] into a [`TuiAppConfig`].
    pub fn from_host_config(host: &HostWindowConfig, fallback_title: impl Into<String>) -> Self {
        Self {
            title: Some(host.title.clone().unwrap_or_else(|| fallback_title.into())),
            ..Self::default()
        }
    }
}

type PendingPluginCb<M> = Box<dyn FnOnce(Option<String>) -> M>;

/// Shared controller coordinating focus management, input dispatch, effects, and host lifecycle.
struct TuiController<A: TuiApplication> {
    app: A,
    config: TuiAppConfig,
    ui: UiRuntimeState,
    frame_state: RenderFrameState<A::Message>,
    lifecycle: Option<Arc<Mutex<AppLifecycle>>>,
    listeners: Vec<Arc<dyn TuiEventListener>>,
    clipboard: Option<String>,
    pending_plugin_results: VecDeque<(String, PendingPluginCb<A::Message>)>,
    async_tx: flume::Sender<A::Message>,
    async_rx: flume::Receiver<A::Message>,
    active_spawns: Arc<AtomicUsize>,
    shutdown_flag: Arc<AtomicBool>,
    exited: bool,
    mounted: bool,
}

impl<A: TuiApplication> Drop for TuiController<A> {
    fn drop(&mut self) {
        self.shutdown_flag.store(true, Ordering::Release);
    }
}

impl<A: TuiApplication> TuiController<A> {
    fn new(
        app: A,
        config: TuiAppConfig,
        lifecycle: Option<Arc<Mutex<AppLifecycle>>>,
        listeners: Vec<Arc<dyn TuiEventListener>>,
    ) -> Self {
        let cap = config.event_capacity.max(1);
        let (async_tx, async_rx) = flume::bounded(cap);
        let effective_listeners = if listeners.is_empty() {
            vec![Arc::new(DummyTuiEventListener) as Arc<dyn TuiEventListener>]
        } else {
            listeners
        };
        Self {
            app,
            config,
            ui: UiRuntimeState::default(),
            frame_state: RenderFrameState::default(),
            lifecycle,
            listeners: effective_listeners,
            clipboard: None,
            pending_plugin_results: VecDeque::new(),
            async_tx,
            async_rx,
            active_spawns: Arc::new(AtomicUsize::new(0)),
            shutdown_flag: Arc::new(AtomicBool::new(false)),
            exited: false,
            mounted: false,
        }
    }

    fn mark_exited(&mut self) {
        self.exited = true;
        self.shutdown_flag.store(true, Ordering::Release);
    }

    fn ensure_mounted(&mut self) {
        if self.mounted {
            return;
        }
        self.mounted = true;
        let fx = self.app.on_mount();
        self.run_effect(fx);
    }

    fn emit_tui_event(&self, event: &TuiEvent) {
        for listener in &self.listeners {
            listener.on_tui_event(event);
        }
    }

    fn notify_lifecycle(&self, event: &SystemEvent) {
        if let Some(lifecycle) = &self.lifecycle {
            let mut guard = lifecycle.lock().expect("tui app lifecycle mutex poisoned");
            guard.dispatch_event(event);
        }
    }

    fn render_frame<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> Result<(), TuiError> {
        self.ensure_mounted();
        self.pump_channels();
        if self.exited {
            return Ok(());
        }
        self.draw_frame(terminal)
    }

    fn draw_frame<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> Result<(), TuiError> {
        let tree = self.app.view();
        let mut next_state = RenderFrameState::default();
        let ui_snapshot = &self.ui;
        terminal.draw(|frame| {
            next_state = render_tree(&tree, frame, frame.area(), ui_snapshot);
        })?;
        self.frame_state = next_state;
        if let Some(idx) = self.ui.focused_index
            && idx >= self.frame_state.focusables.len()
        {
            let clamped = if self.frame_state.focusables.is_empty() {
                None
            } else {
                Some(self.frame_state.focusables.len() - 1)
            };
            self.set_focus(clamped);
        }
        if self.ui.scroll_offset > self.frame_state.max_scroll {
            self.ui.scroll_offset = self.frame_state.max_scroll;
        }
        Ok(())
    }

    fn pump_channels(&mut self) {
        for _ in 0..MAX_MESSAGES_PER_PUMP {
            if self.exited {
                break;
            }
            let Ok(msg) = self.async_rx.try_recv() else {
                break;
            };
            self.dispatch_message(msg);
        }
        if self.exited {
            return;
        }
        let commands: Vec<AppCommand> = if let Some(lifecycle) = &self.lifecycle {
            let rx = {
                let guard = lifecycle.lock().expect("tui app lifecycle mutex poisoned");
                guard.command_receiver()
            };
            rx.try_iter().take(MAX_MESSAGES_PER_PUMP).collect()
        } else {
            Vec::new()
        };
        for cmd in commands {
            if self.exited {
                break;
            }
            self.handle_host_command(cmd);
        }
    }

    fn run_app_transition<F>(&mut self, step: F)
    where
        F: FnOnce(&mut A) -> TuiEffect<A::Message>,
    {
        let prev_path = self.app.pathname().map(ToOwned::to_owned);
        let prev_theme = self.app.theme_mode();
        let fx = step(&mut self.app);
        let next_path = self.app.pathname().map(ToOwned::to_owned);
        if next_path != prev_path
            && let Some(pathname) = next_path
        {
            self.set_focus(None);
            self.ui.scroll_offset = 0;
            self.ui.list_cursors.clear();
            self.notify_lifecycle(&SystemEvent::RouteChanged { pathname });
        }
        let next_theme = self.app.theme_mode();
        if next_theme != prev_theme {
            self.notify_lifecycle(&SystemEvent::ThemeChanged(next_theme));
        }
        self.run_effect(fx);
    }

    fn dispatch_message(&mut self, msg: A::Message) {
        self.run_app_transition(|app| app.update(msg));
    }

    fn run_effect(&mut self, effect: TuiEffect<A::Message>) {
        match effect {
            TuiEffect::None => {}
            TuiEffect::ClipboardWrite(text) => {
                self.clipboard = Some(text);
            }
            TuiEffect::ClipboardRead(cb) => {
                let next = cb(self.clipboard.clone());
                self.dispatch_message(next);
            }
            TuiEffect::PluginEffect { event, on_result } => {
                if let Some(cb) = on_result {
                    while self.pending_plugin_results.len() >= MAX_PENDING_PLUGIN_RESULTS {
                        self.pending_plugin_results.pop_front();
                    }
                    self.pending_plugin_results
                        .push_back((event.plugin.clone(), cb));
                }
                self.notify_lifecycle(&SystemEvent::Plugin(event));
            }
            TuiEffect::Spawn(fut) => {
                if self.shutdown_flag.load(Ordering::Acquire) {
                    return;
                }
                let reserved = self
                    .active_spawns
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                        (cur < MAX_CONCURRENT_SPAWNS).then_some(cur + 1)
                    })
                    .is_ok();
                if !reserved {
                    return;
                }
                let active = Arc::clone(&self.active_spawns);
                let shutdown = Arc::clone(&self.shutdown_flag);
                let tx = self.async_tx.clone();
                let spawn_res = thread::Builder::new()
                    .name("draki-tui-spawn".to_string())
                    .spawn(move || {
                        let _guard = scopeguard::guard(active, |counter| {
                            counter.fetch_sub(1, Ordering::AcqRel);
                        });
                        let Some(result) = block_on_simple(fut, &shutdown) else {
                            return;
                        };
                        let mut pending = Some(result);
                        while let Some(msg) = pending.take() {
                            if shutdown.load(Ordering::Acquire) {
                                break;
                            }
                            match tx.send_timeout(msg, Duration::from_millis(25)) {
                                Ok(()) | Err(flume::SendTimeoutError::Disconnected(_)) => break,
                                Err(flume::SendTimeoutError::Timeout(retry)) => {
                                    pending = Some(retry);
                                }
                            }
                        }
                    });
                if spawn_res.is_err() {
                    self.active_spawns.fetch_sub(1, Ordering::AcqRel);
                }
            }
            TuiEffect::Batch(items) => {
                for item in items {
                    self.run_effect(item);
                }
            }
        }
    }

    fn handle_host_command(&mut self, cmd: AppCommand) {
        self.emit_tui_event(&TuiEvent::HostCommand(cmd.clone()));
        match cmd {
            AppCommand::Exit | AppCommand::Window(WindowCommand::Close) => {
                self.mark_exited();
            }
            AppCommand::Plugin(reply) => {
                if is_plugin_result_kind(&reply.kind) {
                    if let Some(pos) = self
                        .pending_plugin_results
                        .iter()
                        .position(|(plugin, _)| plugin == &reply.plugin)
                        && let Some((_, cb)) = self.pending_plugin_results.remove(pos)
                    {
                        let next_msg = cb(parse_plugin_result_payload(&reply.payload));
                        self.dispatch_message(next_msg);
                        return;
                    }
                } else if is_plugin_error_kind(&reply.kind)
                    && let Some(pos) = self
                        .pending_plugin_results
                        .iter()
                        .position(|(plugin, _)| plugin == &reply.plugin)
                {
                    let _ = self.pending_plugin_results.remove(pos);
                    return;
                }
                self.run_app_transition(|app| app.on_host_command(AppCommand::Plugin(reply)));
            }
            other => {
                self.run_app_transition(|app| app.on_host_command(other));
            }
        }
    }

    fn set_focus(&mut self, next: Option<usize>) {
        if self.ui.focused_index != next {
            self.ui.focused_index = next;
            self.emit_tui_event(&TuiEvent::FocusChanged(next));
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        self.emit_tui_event(&TuiEvent::Key(key));

        // Ctrl+C always exits cleanly regardless of focused input.
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.mark_exited();
            return;
        }

        if key.code == KeyCode::BackTab
            || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT))
        {
            self.focus_previous();
            return;
        }
        if key.code == KeyCode::Tab {
            self.focus_next();
            return;
        }

        let editing_text = self
            .ui
            .focused_index
            .and_then(|idx| self.frame_state.focusables.get(idx))
            .is_some_and(|entry| entry.action.is_text_input());

        if editing_text {
            self.handle_text_input_key(key);
            return;
        }

        if self.config.quit_on_q && key.code == KeyCode::Char('q') && key.modifiers.is_empty() {
            self.mark_exited();
            return;
        }

        match key.code {
            KeyCode::Enter | KeyCode::Char(' ') => self.activate_focused(),
            KeyCode::Left => self.adjust_focused_horizontal(-1),
            KeyCode::Right => self.adjust_focused_horizontal(1),
            KeyCode::Up => self.handle_vertical_nav(-1),
            KeyCode::Down => self.handle_vertical_nav(1),
            KeyCode::Esc => self.set_focus(None),
            _ => {}
        }
    }

    fn handle_text_input_key(&mut self, key: KeyEvent) {
        let Some(idx) = self.ui.focused_index else {
            return;
        };
        let Some(entry) = self.frame_state.focusables.get(idx) else {
            return;
        };

        if key.code == KeyCode::Esc {
            self.set_focus(None);
            return;
        }

        let next_msg: Option<A::Message> = match &entry.action {
            FocusAction::Input {
                value,
                on_change,
                on_submit,
            } => {
                if key.code == KeyCode::Enter {
                    on_submit.clone()
                } else {
                    apply_text_edit(value, key, false)
                        .and_then(|updated| on_change.as_ref().map(|cb| cb(updated)))
                }
            }
            FocusAction::TextEditor { value, on_change } => apply_text_edit(value, key, true)
                .and_then(|updated| on_change.as_ref().map(|cb| cb(updated))),
            _ => None,
        };

        if let Some(msg) = next_msg {
            self.dispatch_message(msg);
        }
    }

    fn focus_next(&mut self) {
        let count = self.frame_state.focusables.len();
        if count == 0 {
            self.set_focus(None);
            return;
        }
        let next = match self.ui.focused_index {
            None => 0,
            Some(i) => (i + 1) % count,
        };
        self.set_focus(Some(next));
    }

    fn focus_previous(&mut self) {
        let count = self.frame_state.focusables.len();
        if count == 0 {
            self.set_focus(None);
            return;
        }
        let prev = match self.ui.focused_index {
            None | Some(0) => count - 1,
            Some(i) => i - 1,
        };
        self.set_focus(Some(prev));
    }

    fn activate_focused(&mut self) {
        let Some(idx) = self.ui.focused_index else {
            return;
        };
        let Some(entry) = self.frame_state.focusables.get(idx) else {
            return;
        };

        let msg = match &entry.action {
            FocusAction::Button(m) => Some(m.clone()),
            FocusAction::Checkbox { checked, on_toggle }
            | FocusAction::Switch { checked, on_toggle } => {
                on_toggle.as_ref().map(|cb| cb(!checked))
            }
            FocusAction::Radio { value, on_select } => {
                on_select.as_ref().map(|cb| cb(value.clone()))
            }
            FocusAction::Select {
                options,
                selected,
                on_select,
            } => next_option(options, selected.as_deref())
                .and_then(|next| on_select.as_ref().map(|cb| cb(next))),
            FocusAction::List {
                items,
                selected_idx,
                on_select,
                on_select_index,
            } => {
                if items.is_empty() {
                    None
                } else {
                    items
                        .get(*selected_idx)
                        .and_then(|val| on_select.as_ref().map(|cb| cb(val.clone())))
                        .or_else(|| on_select_index.as_ref().map(|cb| cb(*selected_idx)))
                }
            }
            FocusAction::Input { on_submit, .. } => on_submit.clone(),
            FocusAction::Slider { .. } | FocusAction::TextEditor { .. } => None,
        };

        if let Some(m) = msg {
            self.dispatch_message(m);
        }
    }

    fn adjust_focused_horizontal(&mut self, dir: i8) {
        let Some(idx) = self.ui.focused_index else {
            return;
        };
        let Some(entry) = self.frame_state.focusables.get(idx) else {
            return;
        };

        let msg = match &entry.action {
            FocusAction::Slider {
                value,
                min,
                max,
                step,
                on_change,
            } => {
                let (safe_value, lo, hi, safe_step) =
                    sanitize_slider_params(*value, *min, *max, *step);
                let delta = if dir < 0 { -safe_step } else { safe_step };
                let candidate = safe_value + delta;
                let next = if candidate.is_finite() {
                    candidate.clamp(lo, hi)
                } else if dir < 0 {
                    lo
                } else {
                    hi
                };
                on_change.as_ref().map(|cb| cb(next))
            }
            FocusAction::Select {
                options,
                selected,
                on_select,
            } => {
                let next = if dir < 0 {
                    prev_option(options, selected.as_deref())
                } else {
                    next_option(options, selected.as_deref())
                };
                next.and_then(|val| on_select.as_ref().map(|cb| cb(val)))
            }
            _ => None,
        };

        if let Some(m) = msg {
            self.dispatch_message(m);
        }
    }

    fn handle_vertical_nav(&mut self, dir: i16) {
        if let Some(idx) = self.ui.focused_index
            && let Some(entry) = self.frame_state.focusables.get(idx)
        {
            match &entry.action {
                FocusAction::List {
                    items,
                    selected_idx,
                    on_select,
                    on_select_index,
                } if !items.is_empty() => {
                    let next_idx = if dir < 0 {
                        selected_idx.saturating_sub(1)
                    } else {
                        (*selected_idx + 1).min(items.len() - 1)
                    };
                    self.ui.list_cursors.insert(idx, next_idx);
                    let msg = on_select
                        .as_ref()
                        .map(|cb| cb(items[next_idx].clone()))
                        .or_else(|| on_select_index.as_ref().map(|cb| cb(next_idx)));
                    if let Some(m) = msg {
                        self.dispatch_message(m);
                    }
                    return;
                }
                FocusAction::Select {
                    options,
                    selected,
                    on_select,
                } => {
                    let next = if dir < 0 {
                        prev_option(options, selected.as_deref())
                    } else {
                        next_option(options, selected.as_deref())
                    };
                    if let Some(m) = next.and_then(|v| on_select.as_ref().map(|cb| cb(v))) {
                        self.dispatch_message(m);
                    }
                    return;
                }
                _ => {}
            }
        }
        self.apply_scroll(dir);
    }

    fn apply_scroll(&mut self, delta: i16) {
        if delta < 0 {
            self.ui.scroll_offset = self.ui.scroll_offset.saturating_sub(delta.unsigned_abs());
        } else {
            self.ui.scroll_offset = self
                .ui
                .scroll_offset
                .saturating_add(delta as u16)
                .min(self.frame_state.max_scroll);
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        self.emit_tui_event(&TuiEvent::Mouse(mouse));
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.handle_click(mouse.column, mouse.row, false);
            }
            MouseEventKind::Down(MouseButton::Right) => {
                self.handle_click(mouse.column, mouse.row, true);
            }
            MouseEventKind::ScrollUp => self.apply_scroll(-3),
            MouseEventKind::ScrollDown => self.apply_scroll(3),
            _ => {}
        }
    }

    fn handle_click(&mut self, x: u16, y: u16, right_button: bool) {
        let mut focus_target: Option<usize> = None;
        let mut dispatched: Option<A::Message> = None;

        for region in self.frame_state.hit_regions.iter().rev() {
            if !RenderFrameState::<A::Message>::contains_point(region.rect, x, y) {
                continue;
            }
            if !right_button && region.focus_index.is_some() {
                focus_target = region.focus_index;
            }
            let maybe_msg = if right_button {
                region.on_right_click.clone()
            } else {
                region.on_click.clone()
            };
            if let Some(msg) = maybe_msg {
                dispatched = Some(msg);
                break;
            }
            if region.opaque || (!right_button && region.focus_index.is_some()) {
                break;
            }
        }

        if let Some(idx) = focus_target {
            self.set_focus(Some(idx));
        }
        if let Some(msg) = dispatched {
            self.dispatch_message(msg);
        }
    }
}

/// Headless driver running any [`TuiApplication`] on `ratatui::backend::TestBackend` without a TTY.
pub struct TuiTestDriver<A: TuiApplication> {
    terminal: Terminal<TestBackend>,
    controller: TuiController<A>,
}

impl<A: TuiApplication> TuiTestDriver<A> {
    /// Creates a headless test driver with a default `80x24` virtual terminal.
    pub fn new(app: A) -> Self {
        Self::with_size(app, 80, 24)
    }

    /// Creates a headless test driver with custom virtual terminal dimensions.
    pub fn with_size(app: A, width: u16, height: u16) -> Self {
        Self::with_config_and_lifecycle(
            app,
            TuiAppConfig::default(),
            None,
            Vec::new(),
            width,
            height,
        )
    }

    /// Creates a headless test driver wired to a shared [`AppLifecycle`] and [`TuiEventListener`]s.
    pub fn with_config_and_lifecycle(
        app: A,
        config: TuiAppConfig,
        lifecycle: Option<Arc<Mutex<AppLifecycle>>>,
        listeners: Vec<Arc<dyn TuiEventListener>>,
        width: u16,
        height: u16,
    ) -> Self {
        let backend = TestBackend::new(width.max(1), height.max(1));
        let terminal = Terminal::new(backend).expect("TestBackend terminal creation cannot fail");
        let controller = TuiController::new(app, config, lifecycle, listeners);
        Self {
            terminal,
            controller,
        }
    }

    /// Resizes the virtual terminal if needed and renders a fresh frame.
    pub fn render(&mut self, width: u16, height: u16) -> Result<&mut Self, TuiError> {
        let w = width.max(1);
        let h = height.max(1);
        let current = self.terminal.backend().size()?;
        if current.width != w || current.height != h {
            self.terminal.backend_mut().resize(w, h);
            self.controller.emit_tui_event(&TuiEvent::Resize(w, h));
        }
        self.controller.render_frame(&mut self.terminal)?;
        Ok(self)
    }

    /// Returns the rendered terminal grid as newline-separated trimmed text lines.
    pub fn buffer_text(&self) -> String {
        buffer_to_text(self.terminal.backend().buffer())
    }

    /// Direct access to Ratatui's underlying [`Buffer`] for cell-level style/color assertions.
    pub fn raw_buffer(&self) -> &Buffer {
        self.terminal.backend().buffer()
    }

    /// Sends a keyboard event to the TUI controller and re-renders the frame.
    pub fn send_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> Result<&mut Self, TuiError> {
        let event = KeyEvent::new(code, modifiers);
        self.controller.handle_key(event);
        if !self.controller.exited {
            self.controller.render_frame(&mut self.terminal)?;
        }
        Ok(self)
    }

    /// Types a string character by character as key events, re-rendering after each character.
    pub fn send_text(&mut self, text: &str) -> Result<&mut Self, TuiError> {
        for ch in text.chars() {
            self.send_key(KeyCode::Char(ch), KeyModifiers::NONE)?;
        }
        Ok(self)
    }

    /// Simulates a left mouse click at cell coordinates `(x, y)` and re-renders.
    pub fn click(&mut self, x: u16, y: u16) -> Result<&mut Self, TuiError> {
        let event = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        self.controller.handle_mouse(event);
        if !self.controller.exited {
            self.controller.render_frame(&mut self.terminal)?;
        }
        Ok(self)
    }

    /// Simulates vertical scrolling (`delta > 0` scrolls down, `delta < 0` scrolls up) and re-renders.
    pub fn scroll(&mut self, delta: i16) -> Result<&mut Self, TuiError> {
        self.controller.apply_scroll(delta);
        self.controller.render_frame(&mut self.terminal)?;
        Ok(self)
    }

    /// Dispatches a host-level [`AppCommand`] into the running TUI app and re-renders.
    pub fn dispatch_host_command(&mut self, cmd: AppCommand) -> Result<&mut Self, TuiError> {
        self.controller.handle_host_command(cmd);
        if !self.controller.exited {
            self.controller.render_frame(&mut self.terminal)?;
        }
        Ok(self)
    }

    /// Drains up to [`MAX_MESSAGES_PER_PUMP`] queued [`AppLifecycle`] commands and async task
    /// messages and re-renders.
    pub fn pump(&mut self) -> Result<&mut Self, TuiError> {
        self.controller.ensure_mounted();
        self.controller.pump_channels();
        if !self.controller.exited {
            self.controller.draw_frame(&mut self.terminal)?;
        }
        Ok(self)
    }

    /// Registers an additional [`TuiEventListener`] observer.
    pub fn add_listener(&mut self, listener: Arc<dyn TuiEventListener>) {
        self.controller.listeners.push(listener);
    }

    pub fn app(&self) -> &A {
        &self.controller.app
    }

    pub fn app_mut(&mut self) -> &mut A {
        &mut self.controller.app
    }

    pub fn is_exited(&self) -> bool {
        self.controller.exited
    }

    pub fn focused_index(&self) -> Option<usize> {
        self.controller.ui.focused_index
    }

    pub fn focusable_count(&self) -> usize {
        self.controller.frame_state.focusables.len()
    }

    pub fn focusable_rect(&self, index: usize) -> Option<Rect> {
        self.controller
            .frame_state
            .focusables
            .get(index)
            .map(|entry| entry.rect)
    }

    pub fn scroll_offset(&self) -> u16 {
        self.controller.ui.scroll_offset
    }

    pub fn clipboard(&self) -> Option<&str> {
        self.controller.clipboard.as_deref()
    }

    /// Number of currently active background `TuiEffect::Spawn` tasks.
    pub fn active_spawns(&self) -> usize {
        self.controller.active_spawns.load(Ordering::Acquire)
    }

    /// Number of unanswered plugin result callbacks currently queued.
    pub fn pending_plugin_results(&self) -> usize {
        self.controller.pending_plugin_results.len()
    }
}

/// Converts a Ratatui [`Buffer`] into readable newline-separated text lines.
pub fn buffer_to_text(buffer: &Buffer) -> String {
    let area = buffer.area;
    let mut lines = Vec::with_capacity(usize::from(area.height));
    for y in area.y..area.y.saturating_add(area.height) {
        let mut line = String::with_capacity(usize::from(area.width));
        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buffer.cell((x, y)) {
                line.push_str(cell.symbol());
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

/// Live terminal application runner integrating [`TerminalGuard`] and [`AppLifecycle`].
pub struct TuiApp;

impl TuiApp {
    /// Creates a new [`TuiAppBuilder`] for configuring plugins, hooks, and terminal behavior.
    pub fn builder() -> TuiAppBuilder {
        TuiAppBuilder::default()
    }

    /// Runs a [`TuiApplication`] with default terminal configuration.
    pub fn run<A: TuiApplication>(app: A) -> Result<(), TuiError> {
        TuiAppBuilder::default().run(app)
    }

    /// Runs a [`TuiApplication`] with an explicit [`TuiAppConfig`], shared [`AppLifecycle`],
    /// and [`TuiEventListener`] observers.
    pub fn run_with_shared_lifecycle<A: TuiApplication>(
        app: A,
        config: TuiAppConfig,
        lifecycle: Arc<Mutex<AppLifecycle>>,
        listeners: Vec<Arc<dyn TuiEventListener>>,
    ) -> Result<(), TuiError> {
        {
            let mut guard = lifecycle.lock().expect("tui app lifecycle mutex poisoned");
            guard.boot()?;
        }

        let shutdown_lifecycle = Arc::clone(&lifecycle);
        scopeguard::defer! {
            shutdown_lifecycle_safely(&shutdown_lifecycle);
        }

        let tick_rate = config.tick_rate;
        let mouse_capture = config.mouse_capture;
        let mut controller =
            TuiController::new(app, config, Some(Arc::clone(&lifecycle)), listeners);

        let res = {
            let mut terminal_guard = TerminalGuard::enter(mouse_capture)?;
            {
                let mut guard = lifecycle.lock().expect("tui app lifecycle mutex poisoned");
                guard.notify_window_ready(&WindowHandleRef::headless("tui-main"))?;
            }
            controller.emit_tui_event(&TuiEvent::Started);

            (|| -> Result<(), TuiError> {
                while !controller.exited {
                    controller.render_frame(terminal_guard.terminal_mut())?;
                    if controller.exited {
                        break;
                    }
                    if event::poll(tick_rate)? {
                        match event::read()? {
                            Event::Key(key) => controller.handle_key(key),
                            Event::Mouse(mouse) => controller.handle_mouse(mouse),
                            Event::Resize(w, h) => {
                                controller.emit_tui_event(&TuiEvent::Resize(w, h));
                            }
                            _ => {}
                        }
                    }
                }
                Ok(())
            })()
        };

        controller.emit_tui_event(&TuiEvent::Exited);
        res
    }
}

type LifecycleOp = Box<dyn FnOnce(&mut AppLifecycle) + Send>;

struct PendingLifecycle {
    app_name: String,
    app_id: String,
    registered_plugins: Vec<&'static str>,
    ops: Vec<LifecycleOp>,
    materialized: Option<Arc<Mutex<AppLifecycle>>>,
}

impl PendingLifecycle {
    fn new(app_name: String, app_id: String) -> Self {
        Self {
            app_name,
            app_id,
            registered_plugins: Vec::new(),
            ops: Vec::new(),
            materialized: None,
        }
    }

    fn materialize(&mut self) -> Arc<Mutex<AppLifecycle>> {
        if let Some(existing) = &self.materialized {
            return Arc::clone(existing);
        }
        let mut lifecycle =
            AppLifecycle::new(self.app_name.clone(), self.app_id.clone(), EngineKind::Tui);
        for op in self.ops.drain(..) {
            op(&mut lifecycle);
        }
        let shared = Arc::new(Mutex::new(lifecycle));
        self.materialized = Some(Arc::clone(&shared));
        shared
    }
}

/// Fluent builder for configuring TUI apps, [`DrakiPlugin`]s, lifecycle hooks, and listeners.
pub struct TuiAppBuilder {
    config: TuiAppConfig,
    lifecycle: Mutex<PendingLifecycle>,
    tui_listeners: Vec<Arc<dyn TuiEventListener>>,
}

impl Default for TuiAppBuilder {
    fn default() -> Self {
        let config = TuiAppConfig::default();
        let pending = PendingLifecycle::new(config.app_name.clone(), config.app_id.clone());
        Self {
            config,
            lifecycle: Mutex::new(pending),
            tui_listeners: Vec::new(),
        }
    }
}

impl TuiAppBuilder {
    pub fn app_name(mut self, name: impl Into<String>) -> Self {
        let val = name.into();
        self.config.app_name.clone_from(&val);
        {
            let mut pending = self
                .lifecycle
                .lock()
                .expect("tui app builder mutex poisoned");
            assert!(
                pending.materialized.is_none(),
                "TuiAppBuilder::app_name() must be called before handle()"
            );
            pending.app_name = val;
        }
        self
    }

    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        let val = id.into();
        self.config.app_id.clone_from(&val);
        {
            let mut pending = self
                .lifecycle
                .lock()
                .expect("tui app builder mutex poisoned");
            assert!(
                pending.materialized.is_none(),
                "TuiAppBuilder::app_id() must be called before handle()"
            );
            pending.app_id = val;
        }
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.config.title = Some(title.into());
        self
    }

    pub fn mouse_capture(mut self, enabled: bool) -> Self {
        self.config.mouse_capture = enabled;
        self
    }

    pub fn tick_rate(mut self, rate: Duration) -> Self {
        self.config.tick_rate = rate;
        self
    }

    pub fn quit_on_q(mut self, enabled: bool) -> Self {
        self.config.quit_on_q = enabled;
        self
    }

    pub fn config(&self) -> &TuiAppConfig {
        &self.config
    }

    pub fn plugin<P: DrakiPlugin>(self, plugin: P) -> Result<Self, PluginError> {
        let mut plugin = Some(plugin);
        let materialized = {
            let mut pending = self
                .lifecycle
                .lock()
                .expect("tui app builder mutex poisoned");
            if let Some(shared) = &pending.materialized {
                Some(Arc::clone(shared))
            } else {
                let p = plugin.take().expect("plugin option populated");
                let name = p.name();
                if pending.registered_plugins.contains(&name) {
                    return Err(PluginError::DuplicatePlugin { name });
                }
                let target = TargetPlatform::current();
                if !p.supported_targets().contains(&target) {
                    return Err(PluginError::UnsupportedPlatform {
                        plugin: name,
                        target,
                    });
                }
                pending.registered_plugins.push(name);
                pending.ops.push(Box::new(move |lc| {
                    let _ = lc.register_plugin(p);
                }));
                None
            }
        };
        if let Some(shared) = materialized {
            let p = plugin.take().expect("plugin option populated");
            shared
                .lock()
                .expect("tui app lifecycle mutex poisoned")
                .register_plugin(p)?;
        }
        Ok(self)
    }

    pub fn plugin_if_supported<P: DrakiPlugin>(self, plugin: P) -> Result<Self, PluginError> {
        if !plugin
            .supported_targets()
            .contains(&TargetPlatform::current())
        {
            return Ok(self);
        }
        self.plugin(plugin)
    }

    pub fn on_boot<F>(self, hook: F) -> Self
    where
        F: FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static,
    {
        self.push_lifecycle_op(move |lc| {
            lc.on_boot(hook);
        });
        self
    }

    pub fn on_window_ready<F>(self, hook: F) -> Self
    where
        F: FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static,
    {
        self.push_lifecycle_op(move |lc| {
            lc.on_window_ready(hook);
        });
        self
    }

    pub fn on_event<F>(self, hook: F) -> Self
    where
        F: FnMut(&BootContext, &SystemEvent) + Send + 'static,
    {
        self.push_lifecycle_op(move |lc| {
            lc.on_event(hook);
        });
        self
    }

    pub fn on_shutdown<F>(self, hook: F) -> Self
    where
        F: FnMut(&BootContext) + Send + 'static,
    {
        self.push_lifecycle_op(move |lc| {
            lc.on_shutdown(hook);
        });
        self
    }

    pub fn add_listener(self, listener: Arc<dyn SystemEventListener>) -> Self {
        self.push_lifecycle_op(move |lc| {
            lc.add_listener(listener);
        });
        self
    }

    pub fn add_tui_listener(mut self, listener: Arc<dyn TuiEventListener>) -> Self {
        self.tui_listeners.push(listener);
        self
    }

    pub fn handle(&self) -> AppHandle {
        let shared = self.materialize_lifecycle();
        let guard = shared.lock().expect("tui app lifecycle mutex poisoned");
        guard.handle()
    }

    /// Runs `app` on the live terminal with RAII [`TerminalGuard`] and [`AppLifecycle`].
    pub fn run<A: TuiApplication>(self, app: A) -> Result<(), TuiError> {
        let shared = self.materialize_lifecycle();
        TuiApp::run_with_shared_lifecycle(app, self.config, shared, self.tui_listeners)
    }

    /// Constructs a headless [`TuiTestDriver`] wired to this builder's lifecycle and listeners.
    pub fn test_driver<A: TuiApplication>(
        self,
        app: A,
        width: u16,
        height: u16,
    ) -> Result<TuiTestDriver<A>, TuiError> {
        let shared = self.materialize_lifecycle();
        {
            let mut guard = shared.lock().expect("tui app lifecycle mutex poisoned");
            guard.boot()?;
        }
        Ok(TuiTestDriver::with_config_and_lifecycle(
            app,
            self.config,
            Some(shared),
            self.tui_listeners,
            width,
            height,
        ))
    }

    fn materialize_lifecycle(&self) -> Arc<Mutex<AppLifecycle>> {
        let mut pending = self
            .lifecycle
            .lock()
            .expect("tui app builder mutex poisoned");
        pending.materialize()
    }

    fn push_lifecycle_op<F>(&self, op: F)
    where
        F: FnOnce(&mut AppLifecycle) + Send + 'static,
    {
        let mut op = Some(op);
        let materialized = {
            let mut pending = self
                .lifecycle
                .lock()
                .expect("tui app builder mutex poisoned");
            if let Some(shared) = &pending.materialized {
                Some(Arc::clone(shared))
            } else {
                let f = op.take().expect("lifecycle op populated");
                pending.ops.push(Box::new(f));
                None
            }
        };
        if let Some(shared) = materialized {
            let f = op.take().expect("lifecycle op populated");
            let mut guard = shared.lock().expect("tui app lifecycle mutex poisoned");
            f(&mut guard);
        }
    }
}

struct ThreadWaker {
    thread: thread::Thread,
    notified: AtomicBool,
}

impl ThreadWaker {
    fn new(thread: thread::Thread) -> Self {
        Self {
            thread,
            notified: AtomicBool::new(true),
        }
    }
}

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.notified.store(true, Ordering::Release);
        self.thread.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.notified.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

fn shutdown_lifecycle_safely(lifecycle: &Mutex<AppLifecycle>) {
    match lifecycle.lock() {
        Ok(mut guard) => guard.shutdown(),
        Err(_) if thread::panicking() => {}
        Err(err) => panic!("tui app lifecycle mutex poisoned: {err}"),
    }
}

fn block_on_simple<F: Future + ?Sized>(
    mut fut: Pin<Box<F>>,
    shutdown: &AtomicBool,
) -> Option<F::Output> {
    let state = Arc::new(ThreadWaker::new(thread::current()));
    let waker = Waker::from(Arc::clone(&state));
    let mut cx = Context::from_waker(&waker);
    loop {
        if shutdown.load(Ordering::Acquire) {
            return None;
        }
        if state.notified.swap(false, Ordering::AcqRel)
            && let Poll::Ready(output) = fut.as_mut().poll(&mut cx)
        {
            return Some(output);
        }
        if !state.notified.load(Ordering::Acquire) {
            thread::park_timeout(Duration::from_millis(50));
        }
    }
}

fn is_plugin_result_kind(kind: &str) -> bool {
    matches!(kind, "result" | "picked" | "saved" | "captured") || kind.ends_with("_result")
}

fn is_plugin_error_kind(kind: &str) -> bool {
    matches!(kind, "error" | "failed") || kind.ends_with("_error")
}

fn apply_text_edit(value: &str, key: KeyEvent, allow_newline: bool) -> Option<String> {
    match key.code {
        KeyCode::Char(ch)
            if !ch.is_control()
                && !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT)
                && !key.modifiers.contains(KeyModifiers::SUPER) =>
        {
            let mut updated = value.to_string();
            updated.push(ch);
            Some(updated)
        }
        KeyCode::Backspace => {
            let mut updated = value.to_string();
            updated.pop();
            Some(updated)
        }
        KeyCode::Enter if allow_newline => {
            let mut updated = value.to_string();
            updated.push('\n');
            Some(updated)
        }
        _ => None,
    }
}

fn read_hex_u16(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut val: u16 = 0;
    for _ in 0..4 {
        let digit = chars.next()?.to_digit(16)? as u16;
        val = (val << 4) | digit;
    }
    Some(val)
}

fn parse_plugin_result_payload(payload: &str) -> Option<String> {
    if payload.is_empty() || payload == "null" {
        return None;
    }
    if payload.len() >= 2 && payload.starts_with('"') && payload.ends_with('"') {
        let mut out = String::with_capacity(payload.len() - 2);
        let mut chars = payload[1..payload.len() - 1].chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('b') => out.push('\u{0008}'),
                    Some('f') => out.push('\u{000C}'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        if let Some(code) = read_hex_u16(&mut chars) {
                            if (0xD800..=0xDBFF).contains(&code) {
                                // Decode UTF-16 surrogate pair (`\uD83D\uDE80`).
                                let mut look = chars.clone();
                                if look.next() == Some('\\')
                                    && look.next() == Some('u')
                                    && let Some(low) = read_hex_u16(&mut look)
                                    && (0xDC00..=0xDFFF).contains(&low)
                                {
                                    chars = look;
                                    let combined = 0x10000
                                        + ((u32::from(code) - 0xD800) << 10)
                                        + (u32::from(low) - 0xDC00);
                                    if let Some(decoded) = char::from_u32(combined) {
                                        out.push(decoded);
                                    }
                                }
                            } else if let Some(decoded) = char::from_u32(u32::from(code)) {
                                out.push(decoded);
                            }
                        }
                    }
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        return Some(out);
    }
    Some(payload.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::AtomicBool;

    fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
        payload
            .downcast_ref::<&'static str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("<non-string panic>")
    }

    #[test]
    fn shutdown_lifecycle_safely_avoids_double_panic_abort_when_unwinding_with_poisoned_mutex() {
        let lifecycle = Arc::new(Mutex::new(AppLifecycle::new(
            "PoisonTest",
            "dev.draki.poison",
            EngineKind::Tui,
        )));

        let lc = Arc::clone(&lifecycle);
        let result = catch_unwind(AssertUnwindSafe(move || {
            let shutdown_lc = Arc::clone(&lc);
            scopeguard::defer! {
                shutdown_lifecycle_safely(&shutdown_lc);
            }
            let _guard = lc.lock().unwrap();
            panic!("panic while holding lifecycle mutex");
        }));

        let err = result.expect_err("outer panic must unwind cleanly instead of aborting");
        assert_eq!(panic_message(&*err), "panic while holding lifecycle mutex");
        assert!(lifecycle.is_poisoned());

        // Outside a panic unwind, a poisoned mutex must NOT be silently swallowed.
        let non_unwinding = catch_unwind(AssertUnwindSafe(|| {
            shutdown_lifecycle_safely(&lifecycle);
        }));
        let err2 = non_unwinding.expect_err("non-unwinding poisoned lock must panic");
        assert!(
            panic_message(&*err2).contains("tui app lifecycle mutex poisoned"),
            "unexpected panic payload: {}",
            panic_message(&*err2)
        );
    }

    #[test]
    fn shutdown_lifecycle_safely_runs_on_shutdown_normally_and_during_unpoisoned_panic_unwind() {
        let shutdown_ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&shutdown_ran);
        let mut lc = AppLifecycle::new("CleanShutdown", "dev.draki.clean", EngineKind::Tui);
        lc.on_shutdown(move |_| {
            flag.store(true, Ordering::Release);
        });
        lc.boot().unwrap();
        let shared = Arc::new(Mutex::new(lc));
        shutdown_lifecycle_safely(&shared);
        assert!(shutdown_ran.load(Ordering::Acquire));

        // Panic unwind when mutex is NOT poisoned still runs on_shutdown cleanly.
        let unwind_shutdown = Arc::new(AtomicBool::new(false));
        let flag2 = Arc::clone(&unwind_shutdown);
        let mut lc2 = AppLifecycle::new("UnwindShutdown", "dev.draki.unwind", EngineKind::Tui);
        lc2.on_shutdown(move |_| {
            flag2.store(true, Ordering::Release);
        });
        lc2.boot().unwrap();
        let shared2 = Arc::new(Mutex::new(lc2));
        let err = catch_unwind(AssertUnwindSafe(|| {
            let s = Arc::clone(&shared2);
            scopeguard::defer! {
                shutdown_lifecycle_safely(&s);
            }
            panic!("unpoisoned unwind panic");
        }))
        .expect_err("panic must unwind");
        assert_eq!(panic_message(&*err), "unpoisoned unwind panic");
        assert!(unwind_shutdown.load(Ordering::Acquire));
    }

    #[test]
    fn apply_text_edit_rejects_control_characters_and_modifiers_while_preserving_shift_and_utf8() {
        for ctrl in [
            '\0', '\x07', '\x08', '\t', '\n', '\r', '\x1b', '\x7f', '\u{0085}', '\u{009b}',
        ] {
            let key = KeyEvent::new(KeyCode::Char(ctrl), KeyModifiers::NONE);
            assert_eq!(
                apply_text_edit("abc", key, false),
                None,
                "control char {ctrl:?} must be rejected in single-line input"
            );
            assert_eq!(
                apply_text_edit("abc", key, true),
                None,
                "control char {ctrl:?} must be rejected in multiline editor"
            );
        }

        // CONTROL / ALT / SUPER modified printable chars must be rejected, while SHIFT is accepted.
        for blocked_mod in [
            KeyModifiers::CONTROL,
            KeyModifiers::ALT,
            KeyModifiers::SUPER,
        ] {
            assert_eq!(
                apply_text_edit("abc", KeyEvent::new(KeyCode::Char('a'), blocked_mod), false),
                None
            );
        }
        assert_eq!(
            apply_text_edit(
                "abc",
                KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT),
                false
            ),
            Some("abcD".to_string())
        );

        // Backspace on empty string and multi-byte UTF-8 (CJK + emoji).
        assert_eq!(
            apply_text_edit(
                "",
                KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
                false
            ),
            Some(String::new())
        );
        assert_eq!(
            apply_text_edit(
                "a你🚀",
                KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
                false
            ),
            Some("a你".to_string())
        );

        assert_eq!(
            apply_text_edit(
                "abc",
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                true
            ),
            Some("abc\n".to_string())
        );
        assert_eq!(
            apply_text_edit(
                "abc",
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                false
            ),
            None
        );
    }

    #[test]
    fn block_on_simple_avoids_spurious_repolls_wakes_on_waker_and_exits_on_shutdown() {
        use std::sync::mpsc;

        struct WakerGatedFuture {
            polls: Arc<AtomicUsize>,
            ready: Arc<AtomicBool>,
            waker_tx: Option<mpsc::SyncSender<Waker>>,
        }
        impl Future for WakerGatedFuture {
            type Output = u32;
            fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
                self.polls.fetch_add(1, Ordering::AcqRel);
                if self.ready.load(Ordering::Acquire) {
                    return Poll::Ready(42);
                }
                if let Some(tx) = self.waker_tx.take() {
                    let _ = tx.send(cx.waker().clone());
                }
                Poll::Pending
            }
        }

        // 1. Synchronize on poll #1, verify zero spurious re-polls across >= 2 park_timeout cycles,
        //    then wake via ThreadWaker::wake and verify ready delivery.
        let polls = Arc::new(AtomicUsize::new(0));
        let ready = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));
        let (waker_tx, waker_rx) = mpsc::sync_channel(1);

        let fut = WakerGatedFuture {
            polls: Arc::clone(&polls),
            ready: Arc::clone(&ready),
            waker_tx: Some(waker_tx),
        };
        let shutdown_worker = Arc::clone(&shutdown);
        let handle = thread::spawn(move || block_on_simple(Box::pin(fut), &shutdown_worker));

        let waker = waker_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker must execute poll #1 and send waker");
        thread::sleep(Duration::from_millis(120));
        assert_eq!(
            polls.load(Ordering::Acquire),
            1,
            "idle future must not be spuriously re-polled across park_timeout wakeups"
        );

        ready.store(true, Ordering::Release);
        waker.wake();
        assert_eq!(handle.join().unwrap(), Some(42));
        assert_eq!(polls.load(Ordering::Acquire), 2);

        // 2. Shutdown exit on an idle future synchronized on poll #1 exits cleanly without re-polling.
        let idle_polls = Arc::new(AtomicUsize::new(0));
        let idle_ready = Arc::new(AtomicBool::new(false));
        let idle_shutdown = Arc::new(AtomicBool::new(false));
        let (tx2, rx2) = mpsc::sync_channel(1);

        let fut2 = WakerGatedFuture {
            polls: Arc::clone(&idle_polls),
            ready: idle_ready,
            waker_tx: Some(tx2),
        };
        let shutdown_worker2 = Arc::clone(&idle_shutdown);
        let handle2 = thread::spawn(move || block_on_simple(Box::pin(fut2), &shutdown_worker2));

        let _waker2 = rx2
            .recv_timeout(Duration::from_secs(2))
            .expect("worker 2 must execute poll #1");
        idle_shutdown.store(true, Ordering::Release);
        assert_eq!(handle2.join().unwrap(), None);
        assert_eq!(idle_polls.load(Ordering::Acquire), 1);
    }

    #[test]
    fn pump_channels_bounds_async_channel_drain_per_frame() {
        struct CountApp(usize);
        impl TuiApplication for CountApp {
            type Message = ();
            fn title(&self) -> String {
                "Count".to_string()
            }
            fn view(&self) -> TuiNode<()> {
                crate::widgets::empty()
            }
            fn update(&mut self, _msg: ()) -> TuiEffect<()> {
                self.0 += 1;
                TuiEffect::None
            }
        }

        let cfg = TuiAppConfig {
            event_capacity: 512,
            ..TuiAppConfig::default()
        };
        let mut controller = TuiController::new(CountApp(0), cfg, None, Vec::new());
        for _ in 0..300 {
            controller.async_tx.try_send(()).unwrap();
        }
        controller.pump_channels();
        assert_eq!(controller.app.0, MAX_MESSAGES_PER_PUMP);
        controller.pump_channels();
        assert_eq!(controller.app.0, 300);
    }
}
