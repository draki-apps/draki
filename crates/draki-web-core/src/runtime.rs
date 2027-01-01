//! Web application runtime, effect dispatcher, lifecycle host, and headless test driver.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use draki_runtime::{
    AppCommand, AppHandle, AppLifecycle, BootContext, DEFAULT_COMMAND_CAPACITY, DrakiPlugin,
    EngineKind, HostWindowConfig, PRIMARY_WINDOW_LABEL, PluginError, PluginEvent, PluginMetadata,
    Router, RouterMessage, SystemEvent, SystemEventListener, TargetPlatform, ThemeMode,
    ThemePreference, WindowCommand, WindowHandleRef, WindowOpenOptions,
};
use draki_runtime::shortcut::ShortcutKeyEvent;

use crate::error::WebError;
use crate::lottie::WebLottieManager;
use crate::node::{WebKeyEvent, WebNode, WebPointerEvent};
use crate::render::{
    ComboboxBinding, ComboboxElementRole, RenderedElement, RenderedTree, render_document_html,
    render_tree_for_controller,
};

/// Canonical engine identifier for the Draki Web rendering engine.
pub const WEB_ENGINE_NAME: &str = "web";

/// Default bounded capacity for asynchronous Web message queues.
pub const DEFAULT_WEB_EVENT_CAPACITY: usize = DEFAULT_COMMAND_CAPACITY;

/// Runtime events emitted by the Web controller to [`WebEventListener`] observers.
#[derive(Debug, Clone, PartialEq)]
pub enum WebEvent {
    Mounted { selector: String },
    Rendered { element_count: usize },
    TitleChanged(String),
    Navigated(String),
    HostCommand(AppCommand),
    SecondaryWindowOpened(String),
    SecondaryWindowClosed(String),
    Unmounted,
}

/// Observer interface for monitoring Web runtime lifecycle and DOM events.
pub trait WebEventListener: Send + Sync {
    fn on_web_event(&self, event: &WebEvent);
}

/// Null Object implementation of [`WebEventListener`] that discards all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyWebEventListener;

impl WebEventListener for DummyWebEventListener {
    fn on_web_event(&self, _event: &WebEvent) {}
}

/// Deferred side effects returned by [`WebApplication::update`].
pub enum WebEffect<M> {
    None,
    Message(M),
    ClipboardWrite(String),
    ClipboardRead(Box<dyn FnOnce(Option<String>) -> M>),
    Navigate(String),
    SetTitle(String),
    Focus(String),
    FocusNext,
    FocusPrevious,
    SnapToEnd(String),
    PluginEffect {
        event: PluginEvent,
        on_result: Option<Box<dyn FnOnce(Option<String>) -> M>>,
    },
    Spawn(Pin<Box<dyn Future<Output = M> + Send + 'static>>),
    Batch(Vec<WebEffect<M>>),
}

impl<M: 'static> WebEffect<M> {
    /// Transforms the message produced by this effect using `f`.
    pub fn map<U: 'static>(self, f: fn(M) -> U) -> WebEffect<U> {
        match self {
            Self::None => WebEffect::None,
            Self::Message(msg) => WebEffect::Message(f(msg)),
            Self::ClipboardWrite(text) => WebEffect::ClipboardWrite(text),
            Self::ClipboardRead(cb) => WebEffect::ClipboardRead(Box::new(move |v| f(cb(v)))),
            Self::Navigate(url) => WebEffect::Navigate(url),
            Self::SetTitle(title) => WebEffect::SetTitle(title),
            Self::Focus(id) => WebEffect::Focus(id),
            Self::FocusNext => WebEffect::FocusNext,
            Self::FocusPrevious => WebEffect::FocusPrevious,
            Self::SnapToEnd(id) => WebEffect::SnapToEnd(id),
            Self::PluginEffect { event, on_result } => WebEffect::PluginEffect {
                event,
                on_result: on_result.map(|cb| -> Box<dyn FnOnce(Option<String>) -> U> {
                    Box::new(move |v| f(cb(v)))
                }),
            },
            Self::Spawn(fut) => WebEffect::Spawn(Box::pin(async move { f(fut.await) })),
            Self::Batch(items) => {
                WebEffect::Batch(items.into_iter().map(|item| item.map(f)).collect())
            }
        }
    }
}

/// Queued headless focus operation replayed right after `render()` refreshes the element tree.
#[derive(Debug, Clone, PartialEq, Eq)]
enum HeadlessFocusOp {
    Focus(String),
    FocusNext,
    FocusPrevious,
}

/// Queued post-patch browser DOM command executed by `dom.rs` on `wasm32`.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PendingDomEffect {
    Focus(String),
    FocusNext,
    FocusPrevious,
    SnapToEnd(String),
}

/// Trait implemented by Draki-generated and custom Web applications.
pub trait WebApplication {
    type Message: Clone + Send + 'static;

    /// Returns the current document title.
    fn title(&self) -> String;

    /// Builds the declarative [`WebNode`] tree for the current state.
    fn view(&self) -> WebNode<Self::Message>;

    /// Applies an application message and returns any deferred side effects.
    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message>;

    /// Handles a host-level [`AppCommand`] injected via [`AppHandle`] or plugins.
    fn on_host_command(&mut self, cmd: AppCommand) -> WebEffect<Self::Message> {
        let _ = cmd;
        WebEffect::None
    }

    /// Optional initial effect run once when the application mounts.
    fn on_mount(&mut self) -> WebEffect<Self::Message> {
        WebEffect::None
    }

    /// Returns the current theme mode.
    fn theme_mode(&self) -> ThemeMode {
        ThemeMode::Dark
    }

    /// Returns the user theme preference (defaults to matching [`Self::theme_mode`]).
    fn theme_preference(&self) -> ThemePreference {
        if self.theme_mode().is_dark() {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        }
    }

    /// Optional embedded DevTools manifest JSON generated at compile time.
    fn devtools_manifest_json(&self) -> Option<&'static str> {
        None
    }

    /// Optional router reference exposed to DevTools snapshots.
    fn devtools_router(&self) -> Option<&Router> {
        None
    }

    /// Optional `(matched_route, active_layouts, active_slots)` metadata for DevTools.
    fn devtools_route_meta(&self) -> (Option<String>, Vec<String>, Vec<String>) {
        (None, Vec::new(), Vec::new())
    }

    /// Optional `(page_state_debug, layouts_state_debug, slots_state_debug)` strings for DevTools.
    fn devtools_state_debug(&self) -> (String, String, String) {
        (String::new(), String::new(), String::new())
    }

    /// Optional router command handler invoked by DevTools (`RouterPush`/`Replace`/`Back`/`Forward`/`Jump`).
    fn on_devtools_router(&mut self, msg: RouterMessage) -> WebEffect<Self::Message> {
        match msg {
            RouterMessage::Push(loc) => self.on_host_command(AppCommand::Navigate(loc)),
            RouterMessage::Replace(loc) => self.on_host_command(AppCommand::Replace(loc)),
            RouterMessage::Back => self.on_host_command(AppCommand::Back),
            RouterMessage::Forward => self.on_host_command(AppCommand::Forward),
            RouterMessage::Jump(_)
            | RouterMessage::SetLoading(_)
            | RouterMessage::SetError(_)
            | RouterMessage::ClearError => WebEffect::None,
        }
    }

    /// Optional current route pathname used for browser URL synchronization.
    fn pathname(&self) -> Option<&str> {
        None
    }

    /// Optional current full URL (pathname + query + hash) used for browser URL synchronization.
    fn current_url(&self) -> Option<String> {
        self.pathname().map(str::to_string)
    }

    /// Synchronizes the operating system's preferred color scheme when following
    /// `ThemePreference::System`, without overriding explicit Light/Dark user choices.
    fn sync_system_theme(&mut self, _mode: ThemeMode) -> WebEffect<Self::Message> {
        WebEffect::None
    }

    /// Handles an application-level keyboard shortcut event.
    ///
    /// Return `Some(effect)` when handled (including `Some(WebEffect::None)` for direct
    /// state mutations), or `None` when unhandled.
    fn on_shortcut_key(
        &mut self,
        _event: ShortcutKeyEvent,
        _focused_in_input: bool,
    ) -> Option<WebEffect<Self::Message>> {
        None
    }
}

/// Configuration for running or mounting a [`WebApp`].
#[derive(Debug, Clone)]
pub struct WebAppConfig {
    pub app_name: String,
    pub app_id: String,
    pub title: Option<String>,
    pub mount_selector: String,
    pub sync_browser_history: bool,
    pub use_hash_routing: bool,
    pub sync_system_theme: bool,
    pub hydrate: bool,
    pub devtools: bool,
    pub event_capacity: usize,
}

impl Default for WebAppConfig {
    fn default() -> Self {
        Self {
            app_name: "Draki Web App".to_string(),
            app_id: "dev.draki.web".to_string(),
            title: None,
            mount_selector: "#draki-app".to_string(),
            sync_browser_history: true,
            use_hash_routing: false,
            sync_system_theme: true,
            hydrate: true,
            devtools: false,
            event_capacity: DEFAULT_WEB_EVENT_CAPACITY,
        }
    }
}

impl WebAppConfig {
    /// Adapts an engine-agnostic [`HostWindowConfig`] into a [`WebAppConfig`].
    pub fn from_host_config(host: &HostWindowConfig, fallback_title: impl Into<String>) -> Self {
        Self {
            title: Some(host.title.clone().unwrap_or_else(|| fallback_title.into())),
            ..Self::default()
        }
    }

    pub fn mount_id(&self) -> &str {
        self.mount_selector
            .trim()
            .strip_prefix('#')
            .filter(|s| !s.is_empty())
            .unwrap_or("draki-app")
    }
}

type PendingPluginCb<M> = Box<dyn FnOnce(Option<String>) -> M>;

const MAX_SNAPPED_TO_END: usize = 64;
const MAX_COMBOBOX_QUERIES: usize = 128;
#[cfg(not(target_arch = "wasm32"))]
const MAX_NATIVE_SPAWN_THREADS: usize = 64;

struct PendingPluginResult<M> {
    plugin: String,
    correlation_id: Option<String>,
    callback: PendingPluginCb<M>,
}

/// Core controller coordinating virtual DOM rendering, events, effects, plugins, and motion.
pub struct WebController<A: WebApplication> {
    app: A,
    config: WebAppConfig,
    lifecycle: Option<Arc<Mutex<AppLifecycle>>>,
    listeners: Vec<Arc<dyn WebEventListener>>,
    rendered: RenderedTree<A::Message>,
    combobox_queries: BTreeMap<String, String>,
    combobox_bindings: BTreeMap<String, ComboboxBinding>,
    #[cfg(feature = "motion")]
    motion: crate::motion::WebMotionManager,
    #[cfg(feature = "devtools")]
    devtools: Option<crate::devtools::WebDevTools>,
    lottie: WebLottieManager,
    clipboard: Option<String>,
    focused_id: Option<String>,
    snapped_to_end: Vec<String>,
    pending_headless_focus: VecDeque<HeadlessFocusOp>,
    #[cfg(target_arch = "wasm32")]
    pending_dom_effects: VecDeque<PendingDomEffect>,
    current_title: String,
    last_app_title: String,
    title_overridden_in_turn: bool,
    last_url: Option<String>,
    secondary_windows: BTreeMap<String, WindowOpenOptions>,
    pending_plugin_results: VecDeque<PendingPluginResult<A::Message>>,
    effect_queue: VecDeque<WebEffect<A::Message>>,
    draining_effects: bool,
    lifecycle_deferred: Mutex<Vec<SystemEvent>>,
    async_tx: flume::Sender<A::Message>,
    async_rx: flume::Receiver<A::Message>,
    #[cfg(not(target_arch = "wasm32"))]
    unobserved_async_completions: usize,
    #[cfg(target_arch = "wasm32")]
    async_wake: Option<std::rc::Rc<dyn Fn()>>,
    has_rendered: bool,
    render_revision: u64,
    mounted: bool,
    exited: bool,
}

impl<A: WebApplication> WebController<A> {
    pub(crate) fn new(
        app: A,
        config: WebAppConfig,
        lifecycle: Option<Arc<Mutex<AppLifecycle>>>,
        listeners: Vec<Arc<dyn WebEventListener>>,
    ) -> Self {
        let cap = config.event_capacity.max(1);
        let (async_tx, async_rx) = flume::bounded(cap);
        let effective_listeners = if listeners.is_empty() {
            vec![Arc::new(DummyWebEventListener) as Arc<dyn WebEventListener>]
        } else {
            listeners
        };
        let app_title = app.title();
        let initial_title = config.title.clone().unwrap_or_else(|| app_title.clone());
        #[cfg(feature = "devtools")]
        let devtools = match (config.devtools, app.devtools_manifest_json()) {
            (_, Some(manifest_json)) => {
                Some(crate::devtools::WebDevTools::new(&initial_title, manifest_json))
            }
            (true, None) => Some(crate::devtools::WebDevTools::new(&initial_title, "{}")),
            (false, None) => None,
        };
        Self {
            app,
            config,
            lifecycle,
            listeners: effective_listeners,
            rendered: RenderedTree::default(),
            combobox_queries: BTreeMap::new(),
            combobox_bindings: BTreeMap::new(),
            #[cfg(feature = "motion")]
            motion: crate::motion::WebMotionManager::new(),
            #[cfg(feature = "devtools")]
            devtools,
            lottie: WebLottieManager::new(),
            clipboard: None,
            focused_id: None,
            snapped_to_end: Vec::new(),
            pending_headless_focus: VecDeque::new(),
            #[cfg(target_arch = "wasm32")]
            pending_dom_effects: VecDeque::new(),
            current_title: initial_title,
            last_app_title: app_title,
            title_overridden_in_turn: false,
            last_url: None,
            secondary_windows: BTreeMap::new(),
            pending_plugin_results: VecDeque::new(),
            effect_queue: VecDeque::new(),
            draining_effects: false,
            lifecycle_deferred: Mutex::new(Vec::new()),
            async_tx,
            async_rx,
            #[cfg(not(target_arch = "wasm32"))]
            unobserved_async_completions: 0,
            #[cfg(target_arch = "wasm32")]
            async_wake: None,
            has_rendered: false,
            render_revision: 0,
            mounted: false,
            exited: false,
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_async_wake(&mut self, wake: std::rc::Rc<dyn Fn()>) {
        self.async_wake = Some(wake);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn is_rendered(&self) -> bool {
        self.has_rendered
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn render_revision(&self) -> u64 {
        self.render_revision
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn take_pending_dom_effects(&mut self) -> Vec<PendingDomEffect> {
        self.pending_dom_effects.drain(..).collect()
    }

    pub fn focused_id(&self) -> Option<&str> {
        self.focused_id.as_deref()
    }

    pub fn last_snapped_to_end(&self) -> Option<&str> {
        self.snapped_to_end.last().map(String::as_str)
    }

    pub fn snapped_to_end(&self) -> &[String] {
        &self.snapped_to_end
    }

    pub fn current_url(&self) -> Option<String> {
        self.app.current_url()
    }

    pub fn app(&self) -> &A {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    pub fn config(&self) -> &WebAppConfig {
        &self.config
    }

    pub fn title(&self) -> &str {
        &self.current_title
    }

    pub fn rendered(&self) -> &RenderedTree<A::Message> {
        &self.rendered
    }

    pub fn is_exited(&self) -> bool {
        self.exited
    }

    pub fn secondary_windows(&self) -> &BTreeMap<String, WindowOpenOptions> {
        &self.secondary_windows
    }

    pub fn handle(&self) -> Option<AppHandle> {
        self.lifecycle
            .as_ref()
            .map(|lc| lc.lock().expect("web lifecycle mutex poisoned").handle())
    }

    pub fn lifecycle_metadata(&self) -> Vec<PluginMetadata> {
        self.lifecycle
            .as_ref()
            .map(|lc| {
                lc.lock()
                    .expect("web lifecycle mutex poisoned")
                    .plugin_metadata()
            })
            .unwrap_or_default()
    }

    #[cfg(feature = "motion")]
    pub fn has_active_animations(&self) -> bool {
        self.motion.has_active_animations() || self.lottie.has_active_animations()
    }

    #[cfg(not(feature = "motion"))]
    pub fn has_active_animations(&self) -> bool {
        self.lottie.has_active_animations()
    }

    /// Boots lifecycle plugins, triggers `on_mount`, and performs the initial render.
    pub fn mount(&mut self) -> Result<(), WebError> {
        if self.mounted {
            return Ok(());
        }
        if let Some(lifecycle) = &self.lifecycle {
            let boot_result = {
                let mut guard = lifecycle.lock().expect("web lifecycle mutex poisoned");
                guard.boot()
            };
            boot_result?;
            let ready_result = {
                let mut guard = lifecycle.lock().expect("web lifecycle mutex poisoned");
                guard.notify_window_ready(&WindowHandleRef::headless("main"))
            };
            if let Err(err) = ready_result {
                if let Ok(mut guard) = lifecycle.lock() {
                    guard.shutdown();
                }
                return Err(err.into());
            }
        }
        self.mounted = true;
        self.emit_web_event(&WebEvent::Mounted {
            selector: self.config.mount_selector.clone(),
        });
        let fx = self.app.on_mount();
        self.enqueue_effect(fx);
        self.render();
        Ok(())
    }

    /// Re-evaluates `app.view()`, updates the rendered tree, and notifies listeners.
    pub fn render(&mut self) {
        self.pump_channels();
        let node = self.app.view();
        let theme = self.app.theme_mode();
        #[cfg(feature = "motion")]
        {
            let (tree, bindings) = render_tree_for_controller(
                &node,
                theme,
                Some(&mut self.motion),
                Some(&mut self.lottie),
                Some(&self.combobox_queries),
            );
            self.rendered = tree;
            self.combobox_bindings = bindings;
        }
        #[cfg(not(feature = "motion"))]
        {
            let (tree, bindings) = render_tree_for_controller(
                &node,
                theme,
                Some(&mut self.lottie),
                Some(&self.combobox_queries),
            );
            self.rendered = tree;
            self.combobox_bindings = bindings;
        }

        #[cfg(feature = "devtools")]
        if let Some(ref dt) = self.devtools {
            let dt_css = crate::devtools::build_devtools_css(dt.hub());
            if !dt_css.is_empty() {
                if !self.rendered.scoped_css.is_empty() {
                    self.rendered.scoped_css.push('\n');
                }
                self.rendered.scoped_css.push_str(&dt_css);
            }
        }

        self.apply_pending_headless_focus();

        self.has_rendered = true;
        self.render_revision = self.render_revision.wrapping_add(1);

        let next_title = self.app.title();
        if self.title_overridden_in_turn {
            self.title_overridden_in_turn = false;
            self.last_app_title = next_title;
        } else if !next_title.is_empty() && next_title != self.last_app_title {
            self.last_app_title = next_title.clone();
            if next_title != self.current_title {
                self.current_title = next_title.clone();
                self.emit_web_event(&WebEvent::TitleChanged(next_title));
            }
        }

        if let Some(url) = self.app.current_url()
            && self.last_url.as_deref() != Some(url.as_str())
        {
            self.last_url = Some(url.clone());
            let pathname = self
                .app
                .pathname()
                .map(ToString::to_string)
                .unwrap_or_else(|| draki_runtime::Location::parse(&url).pathname);
            self.notify_lifecycle(&SystemEvent::RouteChanged { pathname });
            self.emit_web_event(&WebEvent::Navigated(url));
        }

        #[cfg(feature = "devtools")]
        self.sync_devtools_hub();

        self.emit_web_event(&WebEvent::Rendered {
            element_count: self.rendered.elements.len(),
        });
    }

    #[cfg(feature = "devtools")]
    pub fn devtools_hub(&self) -> Option<&Arc<draki_devtools::DevToolsHub>> {
        self.devtools.as_ref().map(crate::devtools::WebDevTools::hub)
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn sync_devtools_hub(&self) {
        let Some(ref dt) = self.devtools else {
            return;
        };
        let hub = dt.hub();
        if let Some(router) = self.app.devtools_router() {
            let (matched, layouts, slots) = self.app.devtools_route_meta();
            hub.update_router(router, matched, layouts, slots);
        }
        hub.update_theme(self.app.theme_mode(), self.app.theme_preference());
        let (page_dbg, layouts_dbg, slots_dbg) = self.app.devtools_state_debug();
        let focused_label = hub.focused_window_label();
        hub.upsert_window_info(draki_devtools::LiveWindowInfo {
            label: PRIMARY_WINDOW_LABEL.to_string(),
            title: self.current_title.clone(),
            route: self
                .app
                .current_url()
                .unwrap_or_else(|| "/".to_string()),
            visible: true,
            focused: focused_label.as_deref() == Some(PRIMARY_WINDOW_LABEL)
                || focused_label.is_none(),
            viewport_width: 0.0,
            viewport_height: 0.0,
            frame_seq: 0,
            page_state_debug: page_dbg.clone(),
        });
        for (label, opts) in &self.secondary_windows {
            hub.upsert_window_info(draki_devtools::LiveWindowInfo {
                label: label.clone(),
                title: opts.title.clone().unwrap_or_else(|| label.clone()),
                route: opts.route.clone(),
                visible: true,
                focused: focused_label.as_deref() == Some(label.as_str()),
                viewport_width: opts.width,
                viewport_height: opts.height,
                frame_seq: 0,
                page_state_debug: String::new(),
            });
        }
        hub.update_state(page_dbg, layouts_dbg, slots_dbg);
        #[cfg(not(target_arch = "wasm32"))]
        crate::devtools::collect_headless_live_nodes(&self.rendered, hub);
    }

    #[cfg(feature = "devtools")]
    pub fn apply_devtools_command(
        &mut self,
        cmd: draki_devtools::DevToolsCommand,
    ) -> Option<draki_devtools::DevToolsSnapshot> {
        let hub = Arc::clone(self.devtools.as_ref()?.hub());
        let _ = hub.apply_command(cmd);
        let drained = hub.drain_commands();
        for pending in drained {
            match crate::devtools::map_command(pending) {
                crate::devtools::WebDevToolsAction::Router(rm) => {
                    let fx = self.app.on_devtools_router(rm);
                    self.enqueue_effect(fx);
                }
                crate::devtools::WebDevToolsAction::Theme(tm) => {
                    self.handle_host_command(AppCommand::Theme(tm));
                }
                crate::devtools::WebDevToolsAction::FocusWindow { label } => {
                    hub.set_focused_window_label(&label);
                }
                crate::devtools::WebDevToolsAction::CloseWindow { label } => {
                    if label != PRIMARY_WINDOW_LABEL {
                        self.secondary_windows.remove(&label);
                        hub.clear_window_nodes(&label);
                    }
                }
                crate::devtools::WebDevToolsAction::FocusInput { id, .. } => {
                    self.enqueue_effect(WebEffect::Focus(id));
                }
                crate::devtools::WebDevToolsAction::ClickNode { test_id, .. } => {
                    let _ = self.click(&test_id);
                }
                crate::devtools::WebDevToolsAction::TypeInto {
                    test_id,
                    text,
                    clear,
                    ..
                } => {
                    self.enqueue_effect(WebEffect::Focus(test_id.clone()));
                    let next_value = if clear {
                        text
                    } else {
                        let prev = self
                            .rendered
                            .find_by_test_id(&test_id)
                            .or_else(|| self.rendered.find_by_id(&test_id))
                            .and_then(|el| {
                                el.attrs
                                    .get("value")
                                    .cloned()
                                    .or_else(|| Some(el.text_content.clone()))
                            })
                            .unwrap_or_default();
                        format!("{prev}{text}")
                    };
                    let _ = self.input(&test_id, next_value);
                }
                crate::devtools::WebDevToolsAction::Input { event, test_id, .. } => {
                    self.apply_devtools_input_event(&hub, event, test_id.as_deref());
                }
                crate::devtools::WebDevToolsAction::Refresh => {}
            }
        }
        self.render();
        Some(hub.snapshot())
    }

    #[cfg(feature = "devtools")]
    fn apply_devtools_input_event(
        &mut self,
        hub: &draki_devtools::DevToolsHub,
        event: draki_devtools::DevToolsInputEvent,
        test_id: Option<&str>,
    ) {
        match event {
            draki_devtools::DevToolsInputEvent::MouseMove { x, y } => {
                hub.record_pointer_move(x, y);
                if let Some(tid) = test_id {
                    let _ = self.mouse_enter(tid);
                }
            }
            draki_devtools::DevToolsInputEvent::MouseDown { x, y, button } => {
                hub.record_pointer_down(x, y, button, test_id.map(str::to_string));
                if let Some(tid) = test_id {
                    let _ = self.pointer_down(
                        tid,
                        WebPointerEvent {
                            x,
                            y,
                            button: match button {
                                draki_devtools::PointerButton::Middle => 1,
                                draki_devtools::PointerButton::Right => 2,
                                _ => 0,
                            },
                        },
                    );
                }
            }
            draki_devtools::DevToolsInputEvent::MouseUp { x, y, button } => {
                hub.record_pointer_up(x, y, button);
                if let Some(tid) = test_id {
                    let _ = self.pointer_up(
                        tid,
                        WebPointerEvent {
                            x,
                            y,
                            button: match button {
                                draki_devtools::PointerButton::Middle => 1,
                                draki_devtools::PointerButton::Right => 2,
                                _ => 0,
                            },
                        },
                    );
                    if matches!(button, draki_devtools::PointerButton::Left) {
                        let _ = self.click(tid);
                    }
                }
            }
            draki_devtools::DevToolsInputEvent::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } => {
                hub.record_pointer_scroll(x, y, delta_x, delta_y);
                if let Some(tid) = test_id {
                    let _ = self.scroll(tid, (-delta_y).max(0.0));
                }
            }
            draki_devtools::DevToolsInputEvent::KeyDown {
                key,
                modifiers,
                text,
            } => {
                hub.record_key_down(key.clone(), modifiers.clone());
                let target = test_id.map(str::to_string).or_else(|| self.focused_id.clone());
                if let Some(tid) = target {
                    let lower_mods: Vec<String> =
                        modifiers.iter().map(|m| m.to_ascii_lowercase()).collect();
                    let _ = self.key_down(
                        &tid,
                        WebKeyEvent {
                            key: text.unwrap_or(key),
                            ctrl: lower_mods.iter().any(|m| m == "ctrl" || m == "control"),
                            shift: lower_mods.iter().any(|m| m == "shift"),
                            alt: lower_mods.iter().any(|m| m == "alt" || m == "opt"),
                            meta: lower_mods
                                .iter()
                                .any(|m| m == "cmd" || m == "meta" || m == "super"),
                        },
                    );
                }
            }
            draki_devtools::DevToolsInputEvent::KeyUp { key, .. } => {
                hub.record_key_up(key);
            }
            draki_devtools::DevToolsInputEvent::InsertText { text } => {
                let target = test_id.map(str::to_string).or_else(|| self.focused_id.clone());
                if let Some(tid) = target {
                    let prev = self
                        .rendered
                        .find_by_test_id(&tid)
                        .or_else(|| self.rendered.find_by_id(&tid))
                        .and_then(|el| el.attrs.get("value").cloned())
                        .unwrap_or_default();
                    let _ = self.input(&tid, format!("{prev}{text}"));
                }
            }
        }
    }

    /// Dispatches a message to `app.update`, executes returned effects, and re-renders.
    pub fn dispatch(&mut self, msg: A::Message) {
        let fx = self.app.update(msg);
        self.enqueue_effect(fx);
        self.render();
    }

    /// Notifies the application of the host/OS preferred color scheme and re-renders if needed.
    pub fn sync_system_theme(&mut self, mode: ThemeMode) {
        let prev_theme = self.app.theme_mode();
        let fx = self.app.sync_system_theme(mode);
        let had_effect = !matches!(fx, WebEffect::None);
        self.enqueue_effect(fx);
        if had_effect || self.app.theme_mode() != prev_theme || !self.has_rendered {
            self.render();
        }
    }

    /// Dispatches an application-level keyboard shortcut and returns `true` if handled.
    pub fn shortcut_key(&mut self, event: ShortcutKeyEvent, focused_in_input: bool) -> bool {
        let Some(fx) = self.app.on_shortcut_key(event, focused_in_input) else {
            return false;
        };
        self.enqueue_effect(fx);
        self.render();
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn dispatch_input_event(
        &mut self,
        target: &str,
        value: String,
        slide: Option<f32>,
    ) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        if let Some(binding) = self.combobox_bindings.get(&draki_id).cloned()
            && matches!(
                binding.role,
                ComboboxElementRole::Root | ComboboxElementRole::Input
            )
        {
            if binding.disabled {
                return false;
            }
            self.remember_combobox_query(binding.logical_key.clone(), value.clone());
            let on_input = self
                .rendered
                .handlers
                .get(&binding.root_draki_id)
                .and_then(|h| h.on_input.clone());
            if let Some(cb) = on_input {
                let msg = cb(value);
                self.dispatch(msg);
            } else {
                self.render();
            }
            return true;
        }
        let (on_input, on_slide) = self
            .rendered
            .handlers
            .get(&draki_id)
            .map(|h| (h.on_input.clone(), h.on_slide.clone()))
            .unwrap_or((None, None));
        let mut messages = Vec::new();
        if let Some(cb) = on_input {
            messages.push(cb(value));
        }
        if let (Some(cb), Some(num)) = (on_slide, slide) {
            messages.push(cb(num));
        }
        self.dispatch_batch(messages)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn dispatch_keydown_event(
        &mut self,
        target: &str,
        submit: bool,
        event: WebKeyEvent,
    ) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let handler_id = if let Some(binding) = self.combobox_bindings.get(&draki_id) {
            if binding.disabled {
                return false;
            }
            binding.root_draki_id.clone()
        } else {
            draki_id
        };
        let (on_submit, on_key_down, on_key_down_many) = self
            .rendered
            .handlers
            .get(&handler_id)
            .map(|h| {
                (
                    h.on_submit.clone(),
                    h.on_key_down.clone(),
                    h.on_key_down_many.clone(),
                )
            })
            .unwrap_or((None, None, None));
        let mut messages = Vec::new();
        if submit && let Some(msg) = on_submit {
            messages.push(msg);
        }
        if let Some(cb) = on_key_down {
            messages.push(cb(event.clone()));
        }
        if let Some(cb) = on_key_down_many {
            messages.extend(cb(event));
        }
        self.dispatch_batch(messages)
    }

    fn dispatch_batch(&mut self, messages: Vec<A::Message>) -> bool {
        if messages.is_empty() {
            return false;
        }
        for msg in messages {
            let fx = self.app.update(msg);
            self.enqueue_effect(fx);
        }
        self.render();
        true
    }

    /// Advances active motion and Lottie animations by `dt_secs` and re-renders if any animation
    /// updated visual state or any queued async/host command was processed.
    pub fn tick(&mut self, dt_secs: f32) -> bool {
        let pumped = self.pump_channels_changed();
        let (lottie_active, lottie_changed) = self.lottie.tick(dt_secs);
        #[cfg(feature = "motion")]
        {
            let had_active = self.motion.has_active_animations();
            let motion_active = self.motion.tick(dt_secs);
            if had_active || motion_active || lottie_changed || pumped {
                self.render();
            }
            motion_active || lottie_active
        }
        #[cfg(not(feature = "motion"))]
        {
            if lottie_changed || pumped {
                self.render();
            }
            lottie_active
        }
    }

    /// Drains queued async messages and host [`AppCommand`]s without blocking.
    pub fn pump_channels(&mut self) {
        let _ = self.pump_channels_changed();
    }

    fn pump_channels_changed(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.async_rx.try_recv() {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.unobserved_async_completions =
                    self.unobserved_async_completions.saturating_add(1);
            }
            changed = true;
            let fx = self.app.update(msg);
            self.enqueue_effect(fx);
        }

        let commands: Vec<AppCommand> = if let Some(lifecycle) = &self.lifecycle {
            let guard = lifecycle.lock().expect("web lifecycle mutex poisoned");
            guard.command_receiver().try_iter().collect()
        } else {
            Vec::new()
        };

        for cmd in commands {
            changed = true;
            self.handle_host_command(cmd);
        }
        changed
    }

    /// Blocks up to `timeout` for the next completed [`WebEffect::Spawn`] message, dispatches it,
    /// drains any remaining queued messages/commands, and re-renders. Returns `true` if received.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_for_async(&mut self, timeout: std::time::Duration) -> bool {
        if self.unobserved_async_completions > 0 {
            self.unobserved_async_completions -= 1;
            self.render();
            return true;
        }
        if let Ok(msg) = self.async_rx.recv_timeout(timeout) {
            let fx = self.app.update(msg);
            self.enqueue_effect(fx);
            self.render();
            return true;
        }
        false
    }

    /// Renders a complete standalone HTML5 document for SSR or preview hosting.
    pub fn document_html(&self) -> String {
        render_document_html(
            &self.rendered,
            &self.current_title,
            self.app.theme_mode(),
            self.config.mount_id(),
        )
    }

    /// Dispatches a click event to the rendered element matching `draki_id`, `id`, or `test_id`.
    pub fn click(&mut self, target: &str) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        if let Some(binding) = self.combobox_bindings.get(&draki_id).cloned() {
            if binding.disabled {
                return false;
            }
            if let ComboboxElementRole::Option(option_value) = binding.role {
                self.combobox_queries.remove(&binding.logical_key);
                let on_select = self
                    .rendered
                    .handlers
                    .get(&binding.root_draki_id)
                    .and_then(|h| h.on_select.clone());
                if let Some(cb) = on_select {
                    let msg = cb(option_value);
                    self.dispatch(msg);
                } else {
                    self.render();
                }
                return true;
            }
        }
        let msg = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_click.clone());
        if let Some(msg) = msg {
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches an input change event to the matching element.
    pub fn input(&mut self, target: &str, value: impl Into<String>) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        if let Some(binding) = self.combobox_bindings.get(&draki_id).cloned()
            && matches!(
                binding.role,
                ComboboxElementRole::Root | ComboboxElementRole::Input
            )
        {
            if binding.disabled {
                return false;
            }
            let query = value.into();
            self.remember_combobox_query(binding.logical_key.clone(), query.clone());
            let on_input = self
                .rendered
                .handlers
                .get(&binding.root_draki_id)
                .and_then(|h| h.on_input.clone());
            if let Some(cb) = on_input {
                let msg = cb(query);
                self.dispatch(msg);
            } else {
                self.render();
            }
            return true;
        }
        let cb = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_input.clone());
        if let Some(cb) = cb {
            let msg = cb(value.into());
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a form submit event to the matching element.
    pub fn submit(&mut self, target: &str) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let handler_id = if let Some(binding) = self.combobox_bindings.get(&draki_id) {
            if binding.disabled {
                return false;
            }
            binding.root_draki_id.clone()
        } else {
            draki_id
        };
        let msg = self
            .rendered
            .handlers
            .get(&handler_id)
            .and_then(|h| h.on_submit.clone());
        if let Some(msg) = msg {
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a mouse-enter event to the matching element.
    pub fn mouse_enter(&mut self, target: &str) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let msg = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_mouse_enter.clone());
        if let Some(msg) = msg {
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a mouse-leave event to the matching element.
    pub fn mouse_leave(&mut self, target: &str) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let msg = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_mouse_leave.clone());
        if let Some(msg) = msg {
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a boolean toggle event (checkbox / switch) to the matching element.
    pub fn toggle(&mut self, target: &str, checked: bool) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let cb = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_toggle.clone());
        if let Some(cb) = cb {
            let msg = cb(checked);
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a slider value change event to the matching element.
    pub fn slide(&mut self, target: &str, value: f32) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let cb = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_slide.clone());
        if let Some(cb) = cb {
            let msg = cb(value);
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a select/combobox option change to the matching element.
    pub fn select(&mut self, target: &str, value: impl Into<String>) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        if let Some(binding) = self.combobox_bindings.get(&draki_id).cloned() {
            if binding.disabled {
                return false;
            }
            let cb = self
                .rendered
                .handlers
                .get(&binding.root_draki_id)
                .and_then(|h| h.on_select.clone());
            if let Some(cb) = cb {
                self.combobox_queries.remove(&binding.logical_key);
                let msg = cb(value.into());
                self.dispatch(msg);
                return true;
            }
            return false;
        }
        let cb = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_select.clone());
        if let Some(cb) = cb {
            let msg = cb(value.into());
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a keydown event to the matching element.
    pub fn key_down(&mut self, target: &str, event: WebKeyEvent) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let handler_id = if let Some(binding) = self.combobox_bindings.get(&draki_id) {
            if binding.disabled {
                return false;
            }
            binding.root_draki_id.clone()
        } else {
            draki_id
        };
        let (single, many) = self
            .rendered
            .handlers
            .get(&handler_id)
            .map(|h| (h.on_key_down.clone(), h.on_key_down_many.clone()))
            .unwrap_or((None, None));
        let mut messages = Vec::new();
        if let Some(cb) = single {
            messages.push(cb(event.clone()));
        }
        if let Some(cb) = many {
            messages.extend(cb(event));
        }
        self.dispatch_batch(messages)
    }

    /// Dispatches a pointer-down event to the matching element.
    pub fn pointer_down(&mut self, target: &str, event: WebPointerEvent) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let (single, many) = self
            .rendered
            .handlers
            .get(&draki_id)
            .map(|h| (h.on_pointer_down.clone(), h.on_pointer_down_many.clone()))
            .unwrap_or((None, None));
        let mut messages = Vec::new();
        if let Some(cb) = single {
            messages.push(cb(event));
        }
        if let Some(cb) = many {
            messages.extend(cb(event));
        }
        self.dispatch_batch(messages)
    }

    /// Dispatches a pointer-move event to the matching element.
    pub fn pointer_move(&mut self, target: &str, event: WebPointerEvent) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let (single, many) = self
            .rendered
            .handlers
            .get(&draki_id)
            .map(|h| (h.on_pointer_move.clone(), h.on_pointer_move_many.clone()))
            .unwrap_or((None, None));
        let mut messages = Vec::new();
        if let Some(cb) = single {
            messages.push(cb(event));
        }
        if let Some(cb) = many {
            messages.extend(cb(event));
        }
        self.dispatch_batch(messages)
    }

    /// Dispatches a pointer-up event to the matching element.
    pub fn pointer_up(&mut self, target: &str, event: WebPointerEvent) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let (single, many) = self
            .rendered
            .handlers
            .get(&draki_id)
            .map(|h| (h.on_pointer_up.clone(), h.on_pointer_up_many.clone()))
            .unwrap_or((None, None));
        let mut messages = Vec::new();
        if let Some(cb) = single {
            messages.push(cb(event));
        }
        if let Some(cb) = many {
            messages.extend(cb(event));
        }
        self.dispatch_batch(messages)
    }

    /// Dispatches a scroll offset update to the matching element.
    pub fn scroll(&mut self, target: &str, offset: f32) -> bool {
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let cb = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_scroll.clone());
        if let Some(cb) = cb {
            let msg = cb(offset);
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches a link click event (`on_link_click`) on a markdown or container element.
    pub fn click_markdown_link(&mut self, target: &str, href: impl Into<String>) -> bool {
        let Some(draki_id) = self
            .resolve_draki_id(target)
            .or_else(|| target.strip_prefix('#').and_then(|s| self.resolve_draki_id(s)))
        else {
            return false;
        };
        let cb = self
            .rendered
            .handlers
            .get(&draki_id)
            .and_then(|h| h.on_link_click.clone());
        if let Some(cb) = cb {
            let msg = cb(href.into());
            self.dispatch(msg);
            return true;
        }
        false
    }

    /// Dispatches an element resize observation `(width, height)` to the matching element.
    pub fn resize(&mut self, target: &str, width: f32, height: f32) -> bool {
        if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
            return false;
        }
        let Some(draki_id) = self.resolve_draki_id(target) else {
            return false;
        };
        let (single, many) = self
            .rendered
            .handlers
            .get(&draki_id)
            .map(|h| (h.on_resize.clone(), h.on_resize_many.clone()))
            .unwrap_or((None, None));
        let mut messages = Vec::new();
        if let Some(cb) = single {
            messages.push(cb((width, height)));
        }
        if let Some(cb) = many {
            messages.extend(cb((width, height)));
        }
        self.dispatch_batch(messages)
    }

    /// Dispatches a route navigation command into the application.
    pub fn navigate(&mut self, url: &str) {
        self.handle_host_command(AppCommand::Navigate(draki_runtime::Location::parse(url)));
        self.render();
    }

    /// Shuts down lifecycle plugins cleanly (idempotent and safe during stack unwinding).
    pub fn shutdown(&mut self) {
        if !self.mounted {
            return;
        }
        self.mounted = false;
        if let Some(lifecycle) = &self.lifecycle {
            match lifecycle.lock() {
                Ok(mut guard) => guard.shutdown(),
                Err(_) if std::thread::panicking() => {
                    // Unwinding after a panic poisoned the lifecycle mutex; abort teardown
                    // without running hooks or emitting Unmounted against corrupted state.
                    return;
                }
                Err(_) => panic!("web lifecycle mutex poisoned"),
            }
        }
        self.emit_web_event(&WebEvent::Unmounted);
    }

    fn resolve_draki_id(&self, target: &str) -> Option<String> {
        if self.rendered.handlers.contains_key(target)
            || self.combobox_bindings.contains_key(target)
        {
            return Some(target.to_string());
        }
        self.rendered
            .find_by_id(target)
            .or_else(|| self.rendered.find_by_test_id(target))
            .map(|el| el.draki_id.clone())
    }

    fn apply_pending_headless_focus(&mut self) {
        while let Some(op) = self.pending_headless_focus.pop_front() {
            match op {
                HeadlessFocusOp::Focus(id) => {
                    self.focused_id = Some(id);
                }
                HeadlessFocusOp::FocusNext => {
                    self.cycle_headless_focus(true);
                }
                HeadlessFocusOp::FocusPrevious => {
                    self.cycle_headless_focus(false);
                }
            }
        }
    }

    fn cycle_headless_focus(&mut self, forward: bool) {
        let focusables: Vec<&RenderedElement> = self
            .rendered
            .elements
            .iter()
            .filter(|el| is_focusable_element(el))
            .collect();
        if focusables.is_empty() {
            self.focused_id = None;
            return;
        }
        let current_idx = self.focused_id.as_deref().and_then(|cur| {
            focusables.iter().position(|el| {
                el.id.as_deref() == Some(cur)
                    || el.test_id.as_deref() == Some(cur)
                    || el.draki_id == cur
            })
        });
        let next_idx = match (current_idx, forward) {
            (Some(i), true) => (i + 1) % focusables.len(),
            (Some(i), false) => (i + focusables.len() - 1) % focusables.len(),
            (None, true) => 0,
            (None, false) => focusables.len() - 1,
        };
        let target = focusables[next_idx];
        let label = target
            .id
            .as_deref()
            .or(target.test_id.as_deref())
            .unwrap_or(target.draki_id.as_str());
        self.focused_id = Some(label.to_string());
    }

    fn emit_web_event(&self, event: &WebEvent) {
        for listener in &self.listeners {
            listener.on_web_event(event);
        }
    }

    fn notify_lifecycle(&self, event: &SystemEvent) {
        let Some(lifecycle) = &self.lifecycle else {
            return;
        };
        match lifecycle.try_lock() {
            Ok(mut guard) => {
                guard.dispatch_event(event);
                drop(guard);
                self.flush_deferred_lifecycle();
            }
            Err(std::sync::TryLockError::WouldBlock) => {
                if let Ok(mut deferred) = self.lifecycle_deferred.lock() {
                    deferred.push(event.clone());
                }
            }
            Err(std::sync::TryLockError::Poisoned(_)) if std::thread::panicking() => {}
            Err(std::sync::TryLockError::Poisoned(err)) => {
                err.into_inner().dispatch_event(event);
            }
        }
    }

    fn flush_deferred_lifecycle(&self) {
        let Some(lifecycle) = &self.lifecycle else {
            return;
        };
        loop {
            let pending = {
                let Ok(mut deferred) = self.lifecycle_deferred.lock() else {
                    return;
                };
                if deferred.is_empty() {
                    return;
                }
                std::mem::take(&mut *deferred)
            };
            match lifecycle.try_lock() {
                Ok(mut guard) => {
                    for event in &pending {
                        guard.dispatch_event(event);
                    }
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    if let Ok(mut deferred) = self.lifecycle_deferred.lock() {
                        deferred.splice(0..0, pending);
                    }
                    return;
                }
                Err(std::sync::TryLockError::Poisoned(_)) if std::thread::panicking() => return,
                Err(std::sync::TryLockError::Poisoned(err)) => {
                    let mut guard = err.into_inner();
                    for event in &pending {
                        guard.dispatch_event(event);
                    }
                }
            }
        }
    }

    fn handle_host_command(&mut self, cmd: AppCommand) {
        self.emit_web_event(&WebEvent::HostCommand(cmd.clone()));
        match &cmd {
            AppCommand::Exit => {
                self.exited = true;
            }
            AppCommand::Window(WindowCommand::SetTitle(title)) => {
                self.title_overridden_in_turn = true;
                if title != &self.current_title {
                    self.current_title = title.clone();
                    self.emit_web_event(&WebEvent::TitleChanged(title.clone()));
                }
            }
            AppCommand::Window(WindowCommand::Open(opts)) => {
                let label = opts.label.clone();
                self.secondary_windows.insert(label.clone(), opts.clone());
                self.notify_lifecycle(&SystemEvent::WindowReady {
                    window_id: label.clone(),
                });
                self.emit_web_event(&WebEvent::SecondaryWindowOpened(label));
            }
            AppCommand::Window(WindowCommand::Target { label, command }) => {
                if matches!(command.as_ref(), WindowCommand::Close) {
                    self.secondary_windows.remove(label);
                    self.notify_lifecycle(&SystemEvent::WindowClosed {
                        window_id: label.clone(),
                    });
                    self.emit_web_event(&WebEvent::SecondaryWindowClosed(label.clone()));
                }
            }
            AppCommand::Plugin(event) => {
                let callback = take_plugin_callback(&mut self.pending_plugin_results, event);
                self.notify_lifecycle(&SystemEvent::Plugin(event.clone()));
                if let Some(cb) = callback {
                    let payload = parse_plugin_result_payload(&event.payload);
                    let msg = cb(payload);
                    let fx = self.app.update(msg);
                    self.enqueue_effect(fx);
                }
            }
            _ => {}
        }

        let fx = self.app.on_host_command(cmd);
        self.enqueue_effect(fx);
    }

    fn remember_combobox_query(&mut self, key: String, query: String) {
        if !self.combobox_queries.contains_key(&key)
            && self.combobox_queries.len() >= MAX_COMBOBOX_QUERIES
            && let Some(oldest) = self.combobox_queries.keys().next().cloned()
        {
            self.combobox_queries.remove(&oldest);
        }
        self.combobox_queries.insert(key, query);
    }

    fn record_snapped_to_end(&mut self, id: String) {
        if self.snapped_to_end.len() >= MAX_SNAPPED_TO_END {
            let overflow = self.snapped_to_end.len() + 1 - MAX_SNAPPED_TO_END;
            self.snapped_to_end.drain(0..overflow);
        }
        self.snapped_to_end.push(id);
    }

    fn enqueue_effect(&mut self, effect: WebEffect<A::Message>) {
        self.effect_queue.push_back(effect);
        if self.draining_effects {
            return;
        }
        self.draining_effects = true;
        while let Some(next) = self.effect_queue.pop_front() {
            self.dispatch_effect(next);
        }
        self.draining_effects = false;
    }

    fn dispatch_effect(&mut self, effect: WebEffect<A::Message>) {
        match effect {
            WebEffect::None => {}
            WebEffect::Message(msg) => {
                let fx = self.app.update(msg);
                self.enqueue_effect(fx);
            }
            WebEffect::ClipboardWrite(text) => {
                self.clipboard = Some(text.clone());
                #[cfg(target_arch = "wasm32")]
                crate::dom::write_browser_clipboard(&text);
            }
            WebEffect::ClipboardRead(cb) => {
                #[cfg(target_arch = "wasm32")]
                {
                    let fallback = self.clipboard.clone();
                    if let Some(promise) = crate::dom::read_browser_clipboard_promise() {
                        let tx = self.async_tx.clone();
                        let wake = self.async_wake.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            let text = match wasm_bindgen_futures::JsFuture::from(promise).await {
                                Ok(val) => val.as_string().or(fallback),
                                Err(_) => fallback,
                            };
                            let msg = cb(text);
                            if tx.send_async(msg).await.is_ok()
                                && let Some(wake) = wake
                            {
                                wake();
                            }
                        });
                    } else {
                        let msg = cb(fallback);
                        let fx = self.app.update(msg);
                        self.enqueue_effect(fx);
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let msg = cb(self.clipboard.clone());
                    let fx = self.app.update(msg);
                    self.enqueue_effect(fx);
                }
            }
            WebEffect::Navigate(url) => {
                self.handle_host_command(AppCommand::Navigate(draki_runtime::Location::parse(
                    &url,
                )));
            }
            WebEffect::SetTitle(title) => {
                self.title_overridden_in_turn = true;
                if title != self.current_title {
                    self.current_title = title.clone();
                    self.emit_web_event(&WebEvent::TitleChanged(title));
                }
            }
            WebEffect::Focus(id) => {
                self.focused_id = Some(id.clone());
                self.pending_headless_focus
                    .push_back(HeadlessFocusOp::Focus(id.clone()));
                #[cfg(target_arch = "wasm32")]
                self.pending_dom_effects
                    .push_back(PendingDomEffect::Focus(id));
            }
            WebEffect::FocusNext => {
                self.pending_headless_focus
                    .push_back(HeadlessFocusOp::FocusNext);
                #[cfg(target_arch = "wasm32")]
                self.pending_dom_effects
                    .push_back(PendingDomEffect::FocusNext);
            }
            WebEffect::FocusPrevious => {
                self.pending_headless_focus
                    .push_back(HeadlessFocusOp::FocusPrevious);
                #[cfg(target_arch = "wasm32")]
                self.pending_dom_effects
                    .push_back(PendingDomEffect::FocusPrevious);
            }
            WebEffect::SnapToEnd(id) => {
                self.record_snapped_to_end(id.clone());
                #[cfg(target_arch = "wasm32")]
                self.pending_dom_effects
                    .push_back(PendingDomEffect::SnapToEnd(id));
            }
            WebEffect::PluginEffect { event, on_result } => {
                if let Some(cb) = on_result {
                    let capacity = self.config.event_capacity.max(1);
                    if self.pending_plugin_results.len() >= capacity {
                        self.pending_plugin_results.pop_front();
                    }
                    let correlation_id =
                        draki_runtime::plugin_util::extract_plugin_correlation_id(&event.payload);
                    self.pending_plugin_results.push_back(PendingPluginResult {
                        plugin: event.plugin.clone(),
                        correlation_id,
                        callback: cb,
                    });
                }
                self.notify_lifecycle(&SystemEvent::Plugin(event));
            }
            WebEffect::Spawn(fut) => {
                let tx = self.async_tx.clone();
                #[cfg(target_arch = "wasm32")]
                {
                    let wake = self.async_wake.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        let msg = fut.await;
                        if tx.send_async(msg).await.is_ok()
                            && let Some(wake) = wake
                        {
                            wake();
                        }
                    });
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let spawned = std::thread::Builder::new()
                        .name("draki-web-spawn".into())
                        .spawn(move || {
                            let _permit = NativeSpawnPermit::acquire();
                            let msg = block_on_future(fut);
                            let _ = tx.send(msg);
                        });
                    if spawned.is_err() {
                        // Thread creation failed; drop the future instead of panicking.
                    }
                }
            }
            WebEffect::Batch(items) => {
                for item in items {
                    self.enqueue_effect(item);
                }
            }
        }
    }
}

impl<A: WebApplication> Drop for WebController<A> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn is_plugin_result_kind(kind: &str) -> bool {
    matches!(kind, "result" | "pong" | "picked" | "saved" | "captured") || kind.ends_with("_result")
}

fn is_plugin_error_kind(kind: &str) -> bool {
    matches!(kind, "error" | "failed") || kind.ends_with("_error")
}

fn take_plugin_callback<M>(
    pending: &mut VecDeque<PendingPluginResult<M>>,
    event: &PluginEvent,
) -> Option<PendingPluginCb<M>> {
    let correlation_id = draki_runtime::plugin_util::extract_plugin_correlation_id(&event.payload);
    let idx = if let Some(ref id) = correlation_id {
        pending.iter().position(|entry| {
            entry.plugin == event.plugin && entry.correlation_id.as_deref() == Some(id.as_str())
        })
    } else {
        pending
            .iter()
            .position(|entry| entry.plugin == event.plugin)
    };
    let idx = idx?;
    if is_plugin_error_kind(&event.kind) {
        let _ = pending.remove(idx);
        return None;
    }
    if is_plugin_result_kind(&event.kind) {
        return pending.remove(idx).map(|entry| entry.callback);
    }
    None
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
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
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

#[cfg(not(target_arch = "wasm32"))]
struct NativeSpawnPermit;

#[cfg(not(target_arch = "wasm32"))]
struct SpawnGate {
    inflight: Mutex<usize>,
    cv: std::sync::Condvar,
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_gate() -> &'static SpawnGate {
    static GATE: std::sync::OnceLock<SpawnGate> = std::sync::OnceLock::new();
    GATE.get_or_init(|| SpawnGate {
        inflight: Mutex::new(0),
        cv: std::sync::Condvar::new(),
    })
}

#[cfg(not(target_arch = "wasm32"))]
impl NativeSpawnPermit {
    fn acquire() -> Self {
        let gate = spawn_gate();
        let mut inflight = gate.inflight.lock().unwrap_or_else(|err| err.into_inner());
        while *inflight >= MAX_NATIVE_SPAWN_THREADS {
            inflight = gate.cv.wait(inflight).unwrap_or_else(|err| err.into_inner());
        }
        *inflight += 1;
        Self
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for NativeSpawnPermit {
    fn drop(&mut self) {
        let gate = spawn_gate();
        let mut inflight = gate.inflight.lock().unwrap_or_else(|err| err.into_inner());
        *inflight = inflight.saturating_sub(1);
        gate.cv.notify_one();
    }
}

fn is_focusable_element(el: &RenderedElement) -> bool {
    if el.attrs.contains_key("disabled")
        || el.attrs.get("aria-disabled").map(String::as_str) == Some("true")
    {
        return false;
    }
    if let Some(tab) = el.attrs.get("tabindex")
        && let Ok(val) = tab.trim().parse::<i32>()
    {
        return val >= 0;
    }
    if el
        .attrs
        .get("contenteditable")
        .is_some_and(|v| v.is_empty() || v.eq_ignore_ascii_case("true"))
    {
        return true;
    }
    match el.tag.as_str() {
        "button" | "textarea" | "select" => true,
        "input" => el.attrs.get("type").map(String::as_str) != Some("hidden"),
        "a" => el.attrs.contains_key("href"),
        _ => false,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn block_on_future<T>(mut fut: Pin<Box<dyn Future<Output = T> + Send + 'static>>) -> T {
    use std::task::{Context, Poll, Wake, Waker};

    struct ThreadWaker(std::thread::Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::park(),
        }
    }
}

type LifecycleStep = Box<dyn FnOnce(&mut AppLifecycle) -> Result<(), PluginError>>;

/// Fluent builder for configuring and launching a Draki Web application.
pub struct WebAppBuilder<A: WebApplication> {
    app: A,
    config: WebAppConfig,
    target: TargetPlatform,
    lifecycle_steps: Vec<LifecycleStep>,
    listeners: Vec<Arc<dyn WebEventListener>>,
}

impl<A: WebApplication> WebAppBuilder<A> {
    pub fn new(app: A) -> Self {
        Self {
            app,
            config: WebAppConfig::default(),
            target: TargetPlatform::current(),
            lifecycle_steps: Vec::new(),
            listeners: Vec::new(),
        }
    }

    pub fn app_identity(
        mut self,
        name: impl Into<String>,
        app_id: impl Into<String>,
    ) -> Self {
        self.config.app_name = name.into();
        self.config.app_id = app_id.into();
        self
    }

    pub fn target_platform(mut self, target: TargetPlatform) -> Self {
        self.target = target;
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.config.title = Some(title.into());
        self
    }

    pub fn window(mut self, host: HostWindowConfig) -> Self {
        if let Some(title) = host.title {
            self.config.title = Some(title);
        }
        self
    }

    pub fn mount_selector(mut self, selector: impl Into<String>) -> Self {
        self.config.mount_selector = selector.into();
        self
    }

    pub fn use_hash_routing(mut self, enabled: bool) -> Self {
        self.config.use_hash_routing = enabled;
        self
    }

    pub fn sync_browser_history(mut self, enabled: bool) -> Self {
        self.config.sync_browser_history = enabled;
        self
    }

    pub fn sync_system_theme(mut self, enabled: bool) -> Self {
        self.config.sync_system_theme = enabled;
        self
    }

    pub fn hydrate(mut self, enabled: bool) -> Self {
        self.config.hydrate = enabled;
        self
    }

    pub fn devtools(mut self, enabled: bool) -> Self {
        self.config.devtools = enabled;
        self
    }

    pub fn event_capacity(mut self, capacity: usize) -> Self {
        self.config.event_capacity = capacity.max(1);
        self
    }

    /// Registers a [`DrakiPlugin`], failing during [`Self::build`] if unsupported by the Web engine.
    pub fn plugin<P: DrakiPlugin>(mut self, plugin: P) -> Self {
        self.lifecycle_steps.push(Box::new(move |lc| {
            lc.register_plugin(plugin)?;
            Ok(())
        }));
        self
    }

    /// Registers a [`DrakiPlugin`] if supported by the Web engine and active target platform.
    pub fn plugin_if_supported<P: DrakiPlugin>(mut self, plugin: P) -> Self {
        self.lifecycle_steps.push(Box::new(move |lc| {
            lc.register_plugin_if_supported(plugin)?;
            Ok(())
        }));
        self
    }

    pub fn on_boot<F>(mut self, hook: F) -> Self
    where
        F: FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static,
    {
        self.lifecycle_steps.push(Box::new(move |lc| {
            lc.on_boot(hook);
            Ok(())
        }));
        self
    }

    pub fn on_window_ready<F>(mut self, hook: F) -> Self
    where
        F: FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static,
    {
        self.lifecycle_steps.push(Box::new(move |lc| {
            lc.on_window_ready(hook);
            Ok(())
        }));
        self
    }

    pub fn on_event<F>(mut self, hook: F) -> Self
    where
        F: FnMut(&BootContext, &SystemEvent) + Send + 'static,
    {
        self.lifecycle_steps.push(Box::new(move |lc| {
            lc.on_event(hook);
            Ok(())
        }));
        self
    }

    pub fn on_shutdown<F>(mut self, hook: F) -> Self
    where
        F: FnMut(&BootContext) + Send + 'static,
    {
        self.lifecycle_steps.push(Box::new(move |lc| {
            lc.on_shutdown(hook);
            Ok(())
        }));
        self
    }

    pub fn add_system_listener(mut self, listener: Arc<dyn SystemEventListener>) -> Self {
        self.lifecycle_steps.push(Box::new(move |lc| {
            lc.add_listener(listener);
            Ok(())
        }));
        self
    }

    pub fn add_web_listener(mut self, listener: Arc<dyn WebEventListener>) -> Self {
        self.listeners.push(listener);
        self
    }

    /// Builds a configured [`WebApp`] ready to mount in the browser, serve natively, or test.
    pub fn build(self) -> Result<WebApp<A>, WebError> {
        let mut lifecycle = AppLifecycle::with_target_and_capacity(
            self.config.app_name.clone(),
            self.config.app_id.clone(),
            EngineKind::Web,
            self.target,
            self.config.event_capacity,
        );
        for step in self.lifecycle_steps {
            step(&mut lifecycle)?;
        }
        Ok(WebApp {
            controller: WebController::new(
                self.app,
                self.config,
                Some(Arc::new(Mutex::new(lifecycle))),
                self.listeners,
            ),
        })
    }

    /// Builds and launches the Web application (`BrowserDom` on `wasm32`, preview/SSR on native).
    pub fn run(self) -> Result<(), WebError>
    where
        A: 'static,
    {
        self.build()?.run()
    }

    /// Builds and mounts into a headless [`WebTestDriver`] for deterministic testing.
    pub fn into_driver(self) -> Result<WebTestDriver<A>, WebError> {
        let mut app = self.build()?;
        app.controller.mount()?;
        Ok(WebTestDriver {
            controller: app.controller,
        })
    }
}

/// Runnable Draki Web application wrapping a [`WebController`].
pub struct WebApp<A: WebApplication> {
    controller: WebController<A>,
}

impl<A: WebApplication> WebApp<A> {
    pub fn builder(app: A) -> WebAppBuilder<A> {
        WebAppBuilder::new(app)
    }

    pub fn into_controller(self) -> WebController<A> {
        self.controller
    }

    /// Runs the application on the active platform:
    /// - On `wasm32`: mounts into the live browser DOM (`#draki-app` / `document.body`).
    /// - On native hosts: runs the lightweight SSR preview host (`DRAKI_WEB_SSR_ONCE=1` prints HTML and exits).
    pub fn run(self) -> Result<(), WebError>
    where
        A: 'static,
    {
        #[cfg(target_arch = "wasm32")]
        {
            crate::dom::mount_web_app(self.controller)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            crate::preview::run_native_preview(self.controller)
        }
    }
}

/// Deterministic headless test driver for Draki Web applications across native and WASM targets.
pub struct WebTestDriver<A: WebApplication> {
    controller: WebController<A>,
}

impl<A: WebApplication> WebTestDriver<A> {
    /// Creates and mounts a headless test driver for `app` using `TargetPlatform::Wasm`.
    pub fn mount(app: A) -> Result<Self, WebError> {
        WebAppBuilder::new(app)
            .target_platform(TargetPlatform::Wasm)
            .into_driver()
    }

    pub fn app(&self) -> &A {
        self.controller.app()
    }

    pub fn app_mut(&mut self) -> &mut A {
        self.controller.app_mut()
    }

    pub fn title(&self) -> &str {
        self.controller.title()
    }

    pub fn current_url(&self) -> Option<String> {
        self.controller.current_url()
    }

    pub fn has_active_animations(&self) -> bool {
        self.controller.has_active_animations()
    }

    pub fn focused_id(&self) -> Option<&str> {
        self.controller.focused_id()
    }

    pub fn last_snapped_to_end(&self) -> Option<&str> {
        self.controller.last_snapped_to_end()
    }

    pub fn snapped_to_end(&self) -> &[String] {
        self.controller.snapped_to_end()
    }

    pub fn html(&self) -> &str {
        &self.controller.rendered().html
    }

    pub fn rendered(&self) -> &RenderedTree<A::Message> {
        self.controller.rendered()
    }

    pub fn scoped_css(&self) -> &str {
        &self.controller.rendered().scoped_css
    }

    pub fn document_html(&self) -> String {
        self.controller.document_html()
    }

    pub fn text_content(&self) -> String {
        self.controller.rendered().text_content()
    }

    pub fn find_by_id(&self, id: &str) -> Option<&RenderedElement> {
        self.controller.rendered().find_by_id(id)
    }

    pub fn find_by_test_id(&self, test_id: &str) -> Option<&RenderedElement> {
        self.controller.rendered().find_by_test_id(test_id)
    }

    pub fn find_by_role(&self, role: &str) -> Vec<&RenderedElement> {
        self.controller.rendered().find_by_role(role)
    }

    pub fn find_by_attr(&self, key: &str, value: &str) -> Vec<&RenderedElement> {
        self.controller.rendered().find_by_attr(key, value)
    }

    pub fn handle(&self) -> Option<AppHandle> {
        self.controller.handle()
    }

    pub fn lifecycle_metadata(&self) -> Vec<PluginMetadata> {
        self.controller.lifecycle_metadata()
    }

    pub fn secondary_windows(&self) -> &BTreeMap<String, WindowOpenOptions> {
        self.controller.secondary_windows()
    }

    pub fn dispatch(&mut self, msg: A::Message) {
        self.controller.dispatch(msg);
    }

    pub fn click(&mut self, target: &str) -> bool {
        self.controller.click(target)
    }

    pub fn input(&mut self, target: &str, value: impl Into<String>) -> bool {
        self.controller.input(target, value)
    }

    pub fn submit(&mut self, target: &str) -> bool {
        self.controller.submit(target)
    }

    pub fn mouse_enter(&mut self, target: &str) -> bool {
        self.controller.mouse_enter(target)
    }

    pub fn mouse_leave(&mut self, target: &str) -> bool {
        self.controller.mouse_leave(target)
    }

    pub fn is_exited(&self) -> bool {
        self.controller.is_exited()
    }

    pub fn shutdown(&mut self) {
        self.controller.shutdown();
    }

    pub fn toggle(&mut self, target: &str, checked: bool) -> bool {
        self.controller.toggle(target, checked)
    }

    pub fn slide(&mut self, target: &str, value: f32) -> bool {
        self.controller.slide(target, value)
    }

    pub fn select(&mut self, target: &str, value: impl Into<String>) -> bool {
        self.controller.select(target, value)
    }

    pub fn key_down(&mut self, target: &str, event: WebKeyEvent) -> bool {
        self.controller.key_down(target, event)
    }

    pub fn pointer_down(&mut self, target: &str, event: WebPointerEvent) -> bool {
        self.controller.pointer_down(target, event)
    }

    pub fn pointer_move(&mut self, target: &str, event: WebPointerEvent) -> bool {
        self.controller.pointer_move(target, event)
    }

    pub fn pointer_up(&mut self, target: &str, event: WebPointerEvent) -> bool {
        self.controller.pointer_up(target, event)
    }

    pub fn scroll(&mut self, target: &str, offset: f32) -> bool {
        self.controller.scroll(target, offset)
    }

    pub fn click_markdown_link(&mut self, target: &str, href: impl Into<String>) -> bool {
        self.controller.click_markdown_link(target, href)
    }

    pub fn resize(&mut self, target: &str, width: f32, height: f32) -> bool {
        self.controller.resize(target, width, height)
    }

    pub fn navigate(&mut self, url: &str) {
        self.controller.navigate(url);
    }

    pub fn sync_system_theme(&mut self, mode: ThemeMode) {
        self.controller.sync_system_theme(mode);
    }

    pub fn shortcut_key(&mut self, event: ShortcutKeyEvent, focused_in_input: bool) -> bool {
        self.controller.shortcut_key(event, focused_in_input)
    }

    pub fn tick(&mut self, dt_secs: f32) -> bool {
        self.controller.tick(dt_secs)
    }

    pub fn pump(&mut self) {
        self.controller.pump_channels();
        self.controller.render();
    }

    #[cfg(feature = "devtools")]
    pub fn devtools_hub(&self) -> Option<&Arc<draki_devtools::DevToolsHub>> {
        self.controller.devtools_hub()
    }

    #[cfg(feature = "devtools")]
    pub fn devtools_snapshot(&self) -> Option<draki_devtools::DevToolsSnapshot> {
        self.controller.devtools_hub().map(|h| h.snapshot())
    }

    #[cfg(feature = "devtools")]
    pub fn devtools_nodes(&self) -> Option<draki_devtools::LiveNodesSnapshot> {
        self.controller.devtools_hub().map(|h| h.live_nodes())
    }

    #[cfg(feature = "devtools")]
    pub fn devtools_windows(&self) -> Option<draki_devtools::LiveWindowsSnapshot> {
        self.controller.devtools_hub().map(|h| h.live_windows())
    }

    #[cfg(feature = "devtools")]
    pub fn devtools_command(
        &mut self,
        cmd: draki_devtools::DevToolsCommand,
    ) -> Option<draki_devtools::DevToolsSnapshot> {
        self.controller.apply_devtools_command(cmd)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_for_async(&mut self, timeout: std::time::Duration) -> bool {
        self.controller.wait_for_async(timeout)
    }
}
