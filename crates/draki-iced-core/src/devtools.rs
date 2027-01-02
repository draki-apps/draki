//! Iced 0.14 bridge to the embedded [`draki_devtools`] server, live element overrides,
//! layout explain overlay, surface draw-epoch tracking, and command subscription polling.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use draki_devtools::{
    CapabilityMode, CompactLoopKey, DevToolsCommand, DevToolsHub, DevToolsInputEvent,
    DevToolsSession, PointerButton, StagedNodeBounds, parse_hex_rgba, parse_pointer_button,
};
use draki_runtime::{Location, PRIMARY_WINDOW_LABEL, RouterMessage, ThemeMessage};

/// Snapshot token proving that [`IcedSurfaceSync`] and [`DevToolsHub`] were both draw-clean at a
/// specific `(mutation_seq, hub_gen)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceCleanToken {
    mutation_seq: u64,
    hub_gen: u64,
}

/// Lock-free draw-epoch synchronizer preventing offscreen `iced::window::screenshot` captures
/// from sampling `iced_wgpu` renderer layers whose `Weak` text paragraphs or editors were dropped
/// by an intervening `AboutToWait` view/layout rebuild before `RedrawRequested` repopulated them.
#[derive(Debug)]
pub struct IcedSurfaceSync {
    mutation_seq: AtomicU64,
    drawn_seq: AtomicU64,
    drawn_hub_gen: AtomicU64,
}

impl Default for IcedSurfaceSync {
    fn default() -> Self {
        Self::new()
    }
}

impl IcedSurfaceSync {
    /// Creates a synchronizer initially marked dirty (`mutation_seq = 1`, `drawn_seq = 0`) so no
    /// offscreen capture runs before the window's very first `Widget::draw` pass.
    pub const fn new() -> Self {
        Self {
            mutation_seq: AtomicU64::new(1),
            drawn_seq: AtomicU64::new(0),
            drawn_hub_gen: AtomicU64::new(0),
        }
    }

    /// Marks the window surface dirty before or during a state, widget, or viewport-size mutation.
    #[inline]
    pub fn mark_dirty(&self) {
        self.mutation_seq.fetch_add(1, Ordering::AcqRel);
    }

    /// Marks the window surface drawn for a view constructed at `view_hub_gen`.
    #[inline]
    pub fn mark_drawn_generation(&self, view_hub_gen: u64) {
        let seq = self.mutation_seq.load(Ordering::Acquire);
        self.drawn_hub_gen.store(view_hub_gen, Ordering::Release);
        self.drawn_seq.store(seq, Ordering::Release);
    }

    /// Marks the window surface drawn against `hub`'s current [`DevToolsHub::visual_generation`].
    #[inline]
    pub fn mark_drawn(&self, hub: &DevToolsHub) {
        self.mark_drawn_generation(hub.visual_generation());
    }

    /// Returns `Some(token)` iff the window has completed at least one `draw()` pass, zero state
    /// or layout mutations have occurred since that `draw()`, no [`DevToolsHub`] commands are
    /// queued, and `hub`'s visual generation matches the drawn view.
    #[inline]
    pub fn clean_token(&self, hub: &DevToolsHub) -> Option<SurfaceCleanToken> {
        if hub.has_pending_commands() {
            return None;
        }
        let drawn_seq = self.drawn_seq.load(Ordering::Acquire);
        let mutation_seq = self.mutation_seq.load(Ordering::Acquire);
        if drawn_seq == 0 || drawn_seq != mutation_seq {
            return None;
        }
        let hub_gen = hub.visual_generation();
        if self.drawn_hub_gen.load(Ordering::Acquire) != hub_gen {
            return None;
        }
        Some(SurfaceCleanToken {
            mutation_seq: drawn_seq,
            hub_gen,
        })
    }

    /// Verifies on the main thread right alongside `compositor.screenshot` that no batched
    /// message, widget invalidation, viewport resize, or background [`DevToolsHub`] mutation
    /// dirtied the surface after `token` was issued.
    #[inline]
    pub fn is_clean_at(&self, hub: &DevToolsHub, token: SurfaceCleanToken) -> bool {
        token.mutation_seq != 0
            && !hub.has_pending_commands()
            && self.mutation_seq.load(Ordering::Acquire) == token.mutation_seq
            && self.drawn_seq.load(Ordering::Acquire) == token.mutation_seq
            && hub.visual_generation() == token.hub_gen
            && self.drawn_hub_gen.load(Ordering::Acquire) == token.hub_gen
    }
}

/// High-level Iced DevTools handle owning an optional live JSON-RPC IPC [`DevToolsSession`],
/// an always-available shared [`DevToolsHub`], and an [`IcedSurfaceSync`] draw tracker.
pub struct IcedDevTools {
    session: Option<DevToolsSession>,
    hub: Arc<DevToolsHub>,
    surface_sync: Arc<IcedSurfaceSync>,
}

impl std::fmt::Debug for IcedDevTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IcedDevTools")
            .field("server_active", &self.session.is_some())
            .field("endpoint", &self.endpoint())
            .finish()
    }
}

impl IcedDevTools {
    /// Constructs a dormant [`IcedDevTools`] identified by `build_id` without consulting
    /// process environment variables, performing zero sidecar disk I/O, sockets, or threads.
    pub fn dormant_with_build_id(app_title: &str, build_id: u64) -> Self {
        Self {
            session: None,
            hub: DevToolsHub::with_build_id("iced", app_title, build_id),
            surface_sync: Arc::new(IcedSurfaceSync::new()),
        }
    }

    /// Starts a live DevTools JSON-RPC IPC session identified by a compact deterministic `build_id`
    /// (zero embedded manifest JSON) when `DRAKI_DEVTOOLS` / `DRAKI_DEVTOOLS_ENDPOINT` or
    /// recording/overlay toggles are set; otherwise stays dormant with zero disk I/O, zero sockets,
    /// zero background threads, and `hub().is_active() == false`.
    pub fn with_build_id(app_title: &str, build_id: u64) -> Self {
        if let Some(session) =
            DevToolsSession::start_from_env_with_build_id("iced", app_title, build_id)
        {
            let hub = Arc::clone(session.hub());
            Self {
                session: Some(session),
                hub,
                surface_sync: Arc::new(IcedSurfaceSync::new()),
            }
        } else {
            Self::dormant_with_build_id(app_title, build_id)
        }
    }

    /// Explicitly starts a live DevTools JSON-RPC server on `endpoint` with compact `build_id`.
    pub fn start_on_endpoint_with_build_id(
        endpoint: &str,
        mode: CapabilityMode,
        app_title: &str,
        build_id: u64,
    ) -> io::Result<Self> {
        let session = DevToolsSession::start_on_endpoint_with_build_id(
            endpoint, mode, "iced", app_title, build_id,
        )?;
        let hub = Arc::clone(session.hub());
        Ok(Self {
            session: Some(session),
            hub,
            surface_sync: Arc::new(IcedSurfaceSync::new()),
        })
    }

    /// Starts a live DevTools JSON-RPC IPC session when `DRAKI_DEVTOOLS` or
    /// `DRAKI_DEVTOOLS_ENDPOINT` is set in the environment; otherwise keeps a lightweight
    /// in-process [`DevToolsHub`] with zero sockets or background threads.
    pub fn new(app_title: &str, manifest_json: &str) -> Self {
        let surface_sync = Arc::new(IcedSurfaceSync::new());
        if let Some(session) = DevToolsSession::start_from_env("iced", app_title, manifest_json) {
            let hub = Arc::clone(session.hub());
            Self {
                session: Some(session),
                hub,
                surface_sync,
            }
        } else {
            let hub = DevToolsHub::new("iced", app_title, manifest_json);
            Self {
                session: None,
                hub,
                surface_sync,
            }
        }
    }

    /// Explicitly starts a live DevTools JSON-RPC server on `endpoint`.
    pub fn start_on_endpoint(
        endpoint: &str,
        mode: CapabilityMode,
        app_title: &str,
        manifest_json: &str,
    ) -> io::Result<Self> {
        let session =
            DevToolsSession::start_on_endpoint(endpoint, mode, "iced", app_title, manifest_json)?;
        let hub = Arc::clone(session.hub());
        Ok(Self {
            session: Some(session),
            hub,
            surface_sync: Arc::new(IcedSurfaceSync::new()),
        })
    }

    pub fn is_server_active(&self) -> bool {
        self.session.is_some()
    }

    pub fn endpoint(&self) -> Option<&str> {
        self.session.as_ref().map(DevToolsSession::endpoint)
    }

    pub fn mode(&self) -> Option<CapabilityMode> {
        self.session.as_ref().map(DevToolsSession::mode)
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.hub
    }

    pub fn surface_sync(&self) -> &Arc<IcedSurfaceSync> {
        &self.surface_sync
    }

    /// Returns a 25ms polling [`iced::Subscription`] that triggers `make()` while the embedded
    /// DevTools server, test recorder, live pointer overlay, or on-demand screenshot request is
    /// active, or [`iced::Subscription::none()`] when all are inactive.
    ///
    /// Uses a bounded single-slot channel without requiring `iced/tokio` or `iced/smol`, registers
    /// a [`draki_devtools::LivePollerGuard`] so `ControlApi.*` calls with `await_frame: true` wait
    /// for post-drain frame commits, and terminates its background ticker immediately on drop.
    pub fn poll_subscription<M: Send + 'static>(&self, make: fn() -> M) -> iced::Subscription<M> {
        if !self.is_server_active()
            && !self.hub.is_recording()
            && !self.hub.is_overlay_enabled()
            && !self.hub.has_pending_screenshot_requests()
        {
            return iced::Subscription::none();
        }
        let key = TickSubKey {
            id: Arc::as_ptr(&self.hub) as usize,
            hub: Arc::clone(&self.hub),
            make,
        };
        iced::Subscription::run_with(key, tick_poll_stream)
    }
}

impl Drop for IcedDevTools {
    fn drop(&mut self) {
        crate::recorder::clear_synthetic_hub_events(&self.hub);
    }
}

/// Translated action produced from a [`DevToolsCommand`] for an Iced application's `update` loop.
#[derive(Debug, Clone, PartialEq)]
pub enum IcedDevToolsPoll {
    Router(RouterMessage),
    Theme(ThemeMessage),
    Input {
        event: DevToolsInputEvent,
        window_label: Option<String>,
        test_id: Option<String>,
    },
    FocusWindow {
        label: String,
    },
    CloseWindow {
        label: String,
    },
    FocusInput {
        id: String,
        window_label: Option<String>,
    },
    ClickNode {
        test_id: String,
        button: PointerButton,
        window_label: Option<String>,
    },
    TypeInto {
        test_id: String,
        text: String,
        clear: bool,
        window_label: Option<String>,
    },
    Refresh,
}

/// Maps a raw [`DevToolsCommand`] into an [`IcedDevToolsPoll`] action.
///
/// Commands whose state is already mutated inside [`DevToolsHub`], `anim_debug`, or `chart_debug`
/// map to [`IcedDevToolsPoll::Refresh`] so the Iced UI re-renders with the updated state.
pub fn map_command(cmd: DevToolsCommand) -> IcedDevToolsPoll {
    match cmd {
        DevToolsCommand::RouterPush { url } => {
            IcedDevToolsPoll::Router(RouterMessage::Push(Location::parse(&url)))
        }
        DevToolsCommand::RouterReplace { url } => {
            IcedDevToolsPoll::Router(RouterMessage::Replace(Location::parse(&url)))
        }
        DevToolsCommand::RouterBack => IcedDevToolsPoll::Router(RouterMessage::Back),
        DevToolsCommand::RouterForward => IcedDevToolsPoll::Router(RouterMessage::Forward),
        DevToolsCommand::RouterJump { index } => {
            IcedDevToolsPoll::Router(RouterMessage::Jump(index))
        }
        DevToolsCommand::ThemeSet { mode } => match mode.trim().to_ascii_lowercase().as_str() {
            "light" => IcedDevToolsPoll::Theme(ThemeMessage::SetLight),
            "dark" => IcedDevToolsPoll::Theme(ThemeMessage::SetDark),
            "system" => IcedDevToolsPoll::Theme(ThemeMessage::SetSystem),
            "toggle" => IcedDevToolsPoll::Theme(ThemeMessage::Toggle),
            _ => IcedDevToolsPoll::Refresh,
        },
        DevToolsCommand::InjectInput {
            event,
            window_label,
            test_id,
        } => IcedDevToolsPoll::Input {
            event,
            window_label,
            test_id,
        },
        DevToolsCommand::FocusWindow { label } => IcedDevToolsPoll::FocusWindow { label },
        DevToolsCommand::CloseWindow { label } => IcedDevToolsPoll::CloseWindow { label },
        DevToolsCommand::FocusInput { id, window_label } => {
            IcedDevToolsPoll::FocusInput { id, window_label }
        }
        DevToolsCommand::ClickNode {
            test_id,
            button,
            window_label,
        } => IcedDevToolsPoll::ClickNode {
            test_id,
            button: parse_pointer_button(button.as_deref()),
            window_label,
        },
        DevToolsCommand::TypeInto {
            test_id,
            text,
            clear,
            window_label,
        } => IcedDevToolsPoll::TypeInto {
            test_id,
            text,
            clear: clear.unwrap_or(true),
            window_label,
        },
        DevToolsCommand::SetStyleOverride { .. }
        | DevToolsCommand::ClearStyleOverride { .. }
        | DevToolsCommand::SelectElement { .. }
        | DevToolsCommand::HoverElement { .. }
        | DevToolsCommand::ToggleLayoutExplain { .. }
        | DevToolsCommand::ClearLogs
        | DevToolsCommand::AnimSetPaused { .. }
        | DevToolsCommand::AnimSetTimeScale { .. }
        | DevToolsCommand::AnimSetScrub { .. }
        | DevToolsCommand::AnimReplay
        | DevToolsCommand::AnimReset
        | DevToolsCommand::ChartSetOverride { .. }
        | DevToolsCommand::ChartClearOverride { .. }
        | DevToolsCommand::RecordStart { .. }
        | DevToolsCommand::RecordStop
        | DevToolsCommand::RecordClear
        | DevToolsCommand::RecordToggleOverlay { .. }
        | DevToolsCommand::RecordExport { .. } => IcedDevToolsPoll::Refresh,
    }
}

struct HubSubKey<M: 'static> {
    id: usize,
    hub: Arc<DevToolsHub>,
    map: fn(IcedDevToolsPoll) -> M,
}

impl<M: 'static> std::hash::Hash for HubSubKey<M> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        (self.map as usize).hash(state);
    }
}

const MAX_PENDING_POLLS: usize = 256;

fn enqueue_coalesced(pending: &mut VecDeque<IcedDevToolsPoll>, item: IcedDevToolsPoll) {
    if matches!(item, IcedDevToolsPoll::Refresh)
        && matches!(pending.back(), Some(IcedDevToolsPoll::Refresh))
    {
        return;
    }
    if pending.len() >= MAX_PENDING_POLLS {
        pending.pop_front();
    }
    pending.push_back(item);
}

struct HubPollState<M> {
    weak_hub: std::sync::Weak<DevToolsHub>,
    wake_rx: draki_devtools::PollerWakeSubscription,
    pending: VecDeque<IcedDevToolsPoll>,
    map: fn(IcedDevToolsPoll) -> M,
}

fn hub_poll_stream<M: Send + 'static>(
    key: &HubSubKey<M>,
) -> impl iced::futures::Stream<Item = M> + Send + use<M> {
    let state = HubPollState {
        weak_hub: Arc::downgrade(&key.hub),
        wake_rx: key.hub.subscribe_poller_wake(),
        pending: VecDeque::new(),
        map: key.map,
    };
    iced::futures::stream::unfold(state, |mut st| async move {
        loop {
            if let Some(item) = st.pending.pop_front() {
                let msg = (st.map)(item);
                return Some((msg, st));
            }
            st.wake_rx.try_drain();
            {
                // Scope the upgraded `Arc<DevToolsHub>` strictly before `.await` so the
                // suspended stream future never retains a strong reference preventing `Drop`.
                let hub = st.weak_hub.upgrade()?;
                for cmd in hub.drain_commands() {
                    enqueue_coalesced(&mut st.pending, map_command(cmd));
                }
            }
            if let Some(item) = st.pending.pop_front() {
                let msg = (st.map)(item);
                return Some((msg, st));
            }
            if !st.wake_rx.recv_async().await {
                if let Some(hub) = st.weak_hub.upgrade() {
                    for cmd in hub.drain_commands() {
                        enqueue_coalesced(&mut st.pending, map_command(cmd));
                    }
                    if let Some(item) = st.pending.pop_front() {
                        let msg = (st.map)(item);
                        return Some((msg, st));
                    }
                }
                return None;
            }
        }
    })
}

/// Streams mapped [`IcedDevToolsPoll`] messages drained from `hub` into an event-driven (`0 Hz`
/// idle) Iced subscription.
pub fn subscription<M: Send + 'static>(
    hub: &Arc<DevToolsHub>,
    map: fn(IcedDevToolsPoll) -> M,
) -> iced::Subscription<M> {
    let key = HubSubKey {
        id: Arc::as_ptr(hub) as usize,
        hub: Arc::clone(hub),
        map,
    };
    iced::Subscription::run_with(key, hub_poll_stream)
}

struct TickSubKey<M: 'static> {
    id: usize,
    hub: Arc<DevToolsHub>,
    make: fn() -> M,
}

impl<M: 'static> std::hash::Hash for TickSubKey<M> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        (self.make as usize).hash(state);
    }
}

struct TickPollState<M> {
    _poller_guard: draki_devtools::LivePollerGuard,
    weak_hub: std::sync::Weak<DevToolsHub>,
    wake_rx: draki_devtools::PollerWakeSubscription,
    make: fn() -> M,
    initial_check_done: bool,
}

fn tick_poll_stream<M: Send + 'static>(
    key: &TickSubKey<M>,
) -> impl iced::futures::Stream<Item = M> + Send + use<M> {
    let poller_guard = key.hub.register_live_poller();
    let wake_rx = key.hub.subscribe_poller_wake();
    if key.hub.is_recording() {
        key.hub.ensure_recording_poller_ticker();
    }
    let state = TickPollState {
        _poller_guard: poller_guard,
        weak_hub: Arc::downgrade(&key.hub),
        wake_rx,
        make: key.make,
        initial_check_done: false,
    };
    iced::futures::stream::unfold(state, |mut st| async move {
        if !st.initial_check_done {
            st.initial_check_done = true;
            st.wake_rx.try_drain();
            if st.weak_hub.upgrade().is_some_and(|hub| {
                if hub.is_recording() {
                    hub.ensure_recording_poller_ticker();
                }
                hub.has_pending_commands()
                    || hub.has_pending_screenshot_requests()
                    || hub.is_recording()
            }) {
                let msg = (st.make)();
                return Some((msg, st));
            }
        }
        if !st.wake_rx.recv_async().await {
            return None;
        }
        if let Some(hub) = st.weak_hub.upgrade()
            && hub.is_recording()
        {
            hub.ensure_recording_poller_ticker();
        }
        let msg = (st.make)();
        Some((msg, st))
    })
}

fn hex_to_iced_color(hex: &str) -> Option<iced::Color> {
    let (r, g, b, a) = parse_hex_rgba(hex)?;
    Some(iced::Color::from_rgba8(r, g, b, a))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResolvedWrapStyle {
    pub padding: Option<f32>,
    pub text_color: Option<iced::Color>,
    pub background: Option<iced::Color>,
    pub border: iced::Border,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResolvedWrapAction {
    Passthrough,
    Hidden,
    Wrap(ResolvedWrapStyle),
}

pub(crate) fn resolve_wrap_style(node_id: &str, hub: &DevToolsHub) -> ResolvedWrapAction {
    if !hub.has_visual_state() {
        return ResolvedWrapAction::Passthrough;
    }
    resolve_wrap_style_from_parts(hub.style_override(node_id), hub.is_highlighted(node_id))
}

pub(crate) fn resolve_wrap_style_uid(uid: u32, hub: &DevToolsHub) -> ResolvedWrapAction {
    if !hub.has_visual_state() || uid == 0 {
        return ResolvedWrapAction::Passthrough;
    }
    resolve_wrap_style_from_parts(hub.style_override_by_uid(uid), hub.is_highlighted_uid(uid))
}

fn resolve_wrap_style_from_parts(
    ov: Option<draki_devtools::StyleOverride>,
    highlighted: bool,
) -> ResolvedWrapAction {
    if let Some(ref style_ov) = ov
        && style_ov.hidden == Some(true)
    {
        return ResolvedWrapAction::Hidden;
    }

    let bg_color = ov
        .as_ref()
        .and_then(|s| s.bg.as_deref())
        .and_then(hex_to_iced_color);
    let text_color = ov
        .as_ref()
        .and_then(|s| s.color.as_deref())
        .and_then(hex_to_iced_color);
    let border_color = ov
        .as_ref()
        .and_then(|s| s.border_color.as_deref())
        .and_then(hex_to_iced_color);
    let border_width = ov.as_ref().and_then(|s| s.border_width);
    let padding = ov.as_ref().and_then(|s| s.padding);
    let radius = ov.as_ref().and_then(|s| s.radius);
    let opacity = ov.as_ref().and_then(|s| s.opacity);

    let has_visual_override = bg_color.is_some()
        || text_color.is_some()
        || border_color.is_some()
        || border_width.is_some()
        || padding.is_some()
        || radius.is_some()
        || opacity.is_some();

    if !has_visual_override && !highlighted {
        return ResolvedWrapAction::Passthrough;
    }

    let alpha = opacity.unwrap_or(1.0);
    let alpha = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let background = bg_color.map(|c| c.scale_alpha(alpha));
    let text_color = text_color.map(|c| c.scale_alpha(alpha));
    let highlight_color = iced::Color::from_rgb8(56, 189, 248);

    let border = if highlighted {
        iced::Border {
            color: border_color.unwrap_or(highlight_color).scale_alpha(alpha),
            width: border_width.unwrap_or(2.0).max(2.0),
            radius: radius.unwrap_or(4.0).into(),
        }
    } else if border_color.is_some() || border_width.is_some() || radius.is_some() {
        iced::Border {
            color: border_color
                .unwrap_or(iced::Color::TRANSPARENT)
                .scale_alpha(alpha),
            width: border_width.unwrap_or(if border_color.is_some() { 1.0 } else { 0.0 }),
            radius: radius.unwrap_or(0.0).into(),
        }
    } else {
        iced::Border::default()
    };

    ResolvedWrapAction::Wrap(ResolvedWrapStyle {
        padding,
        text_color,
        background,
        border,
    })
}

/// Compact compile-time descriptor for a tracked Iced UI node (zero source-path strings in binary;
/// retains interned static `tag` and optional `test_id` so raw mode works without `DRAKI_CODEMAP`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedNodeSpec {
    pub uid: u32,
    pub test_id: Option<&'static str>,
    pub tag: &'static str,
    pub clip_children: bool,
}

fn apply_resolved_wrap_action<'a, M: 'a>(
    element: iced::Element<'a, M>,
    action: ResolvedWrapAction,
) -> iced::Element<'a, M> {
    match action {
        ResolvedWrapAction::Passthrough => element,
        ResolvedWrapAction::Hidden => iced::widget::Space::new().width(0).height(0).into(),
        ResolvedWrapAction::Wrap(resolved) => {
            let mut container = iced::widget::container(element);
            if let Some(pad) = resolved.padding {
                container = container.padding(pad);
            }
            container
                .style(move |_theme: &iced::Theme| iced::widget::container::Style {
                    text_color: resolved.text_color,
                    background: resolved.background.map(iced::Background::Color),
                    border: resolved.border,
                    ..Default::default()
                })
                .into()
        }
    }
}

/// Zero-cost dormant-path element wrapper for generated Iced views.
///
/// When `active` is `false` (the default dormant state), immediately converts and returns
/// `element` without evaluating `loop_key` / `text` closures or allocating a [`BoundsTracker`].
#[inline(always)]
pub fn track_node_if_active<'a, M: 'a>(
    active: bool,
    element: impl Into<iced::Element<'a, M>>,
    spec: TrackedNodeSpec,
    loop_key: impl FnOnce() -> Option<String>,
    text: impl FnOnce() -> Option<String>,
    hub: &'a DevToolsHub,
) -> iced::Element<'a, M> {
    let el = element.into();
    if !active {
        return el;
    }
    track_node_slow(el, spec, loop_key(), text(), hub)
}

#[cold]
#[inline(never)]
fn track_node_slow<'a, M: 'a>(
    element: iced::Element<'a, M>,
    spec: TrackedNodeSpec,
    loop_key: Option<String>,
    text: Option<String>,
    hub: &'a DevToolsHub,
) -> iced::Element<'a, M> {
    let wrapped = apply_resolved_wrap_action(element, resolve_wrap_style_uid(spec.uid, hub));
    iced::Element::new(BoundsTracker {
        content: wrapped,
        uid: spec.uid,
        loop_key: loop_key.map(CompactLoopKey::from),
        node_id: None,
        test_id: spec.test_id,
        tag: Some(spec.tag),
        text,
        clip_children: spec.clip_children,
        hub,
    })
}

/// Wraps `element` with live DevTools style overrides, hiding (`hidden: true`), or a crisp 2px
/// cyan (`#38bdf8`) selection/hover highlight border. Returns `element` untouched when no
/// override or highlight is active for `node_id`.
pub fn wrap_element<'a, M: 'a>(
    element: iced::Element<'a, M>,
    node_id: &str,
    hub: &DevToolsHub,
) -> iced::Element<'a, M> {
    apply_resolved_wrap_action(element, resolve_wrap_style(node_id, hub))
}

/// Wraps `element` with live DevTools style overrides, hiding, highlight border, AND transparent
/// per-frame bounding-box + optional rendered-text reporting into `hub` for `StateApi.nodes`.
pub fn wrap_tracked_element<'a, M: 'a>(
    element: iced::Element<'a, M>,
    node_id: &'static str,
    test_id: Option<&'static str>,
    tag: &'static str,
    text: Option<String>,
    hub: &'a DevToolsHub,
) -> iced::Element<'a, M> {
    let wrapped = wrap_element(element, node_id, hub);
    iced::Element::new(BoundsTracker {
        content: wrapped,
        uid: 0,
        loop_key: None,
        node_id: Some(node_id),
        test_id,
        tag: Some(tag),
        text,
        clip_children: false,
        hub,
    })
}

/// Applies Iced's built-in layout wireframe overlay when DevTools layout explain is enabled.
pub fn maybe_explain<'a, M: 'a>(
    element: iced::Element<'a, M>,
    hub: &DevToolsHub,
) -> iced::Element<'a, M> {
    if hub.layout_explain() {
        element.explain(iced::Color::from_rgb8(56, 189, 248))
    } else {
        element
    }
}

/// Scopes atomic per-frame live node-bounds reporting (`GET /api/nodes`) around an Iced root view.
pub fn wrap_frame_bounds_scope<'a, M: 'a>(
    element: iced::Element<'a, M>,
    hub: &'a DevToolsHub,
) -> iced::Element<'a, M> {
    wrap_frame_bounds_scope_for_window(element, hub, PRIMARY_WINDOW_LABEL)
}

/// Scopes atomic per-frame live node-bounds reporting (`GET /api/nodes`) for a named window.
pub fn wrap_frame_bounds_scope_for_window<'a, M: 'a>(
    element: iced::Element<'a, M>,
    hub: &'a DevToolsHub,
    window_label: &'a str,
) -> iced::Element<'a, M> {
    iced::Element::new(FrameBoundsScope {
        content: element,
        hub,
        sync: None,
        window_label,
        view_hub_gen: hub.visual_generation(),
    })
}

/// Scopes atomic per-frame live node-bounds reporting (`GET /api/nodes`) AND [`IcedSurfaceSync`]
/// draw-epoch synchronization around an Iced root view.
pub fn wrap_frame_bounds_scope_synced<'a, M: 'a>(
    element: iced::Element<'a, M>,
    hub: &'a DevToolsHub,
    sync: &'a IcedSurfaceSync,
) -> iced::Element<'a, M> {
    wrap_frame_bounds_scope_synced_for_window(element, hub, sync, PRIMARY_WINDOW_LABEL)
}

/// Scopes atomic per-frame live node-bounds reporting (`GET /api/nodes`) AND [`IcedSurfaceSync`]
/// draw-epoch synchronization around a named Iced window root view.
pub fn wrap_frame_bounds_scope_synced_for_window<'a, M: 'a>(
    element: iced::Element<'a, M>,
    hub: &'a DevToolsHub,
    sync: &'a IcedSurfaceSync,
    window_label: &'a str,
) -> iced::Element<'a, M> {
    iced::Element::new(FrameBoundsScope {
        content: element,
        hub,
        sync: Some(sync),
        window_label,
        view_hub_gen: hub.visual_generation(),
    })
}

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

#[inline]
fn fnv1a_u32(mut hash: u64, val: u32) -> u64 {
    for byte in val.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn hash_layout_node(node: &iced::advanced::layout::Node, mut hash: u64) -> u64 {
    let b = node.bounds();
    hash = fnv1a_u32(hash, b.x.to_bits());
    hash = fnv1a_u32(hash, b.y.to_bits());
    hash = fnv1a_u32(hash, b.width.to_bits());
    hash = fnv1a_u32(hash, b.height.to_bits());
    let children = node.children();
    hash = fnv1a_u32(hash, children.len() as u32);
    for child in children {
        hash = hash_layout_node(child, hash);
    }
    hash
}

#[inline]
fn layout_tree_hash(node: &iced::advanced::layout::Node) -> u64 {
    hash_layout_node(node, FNV_OFFSET_BASIS)
}

#[derive(Debug, Default)]
struct FrameBoundsScopeState {
    last_max_size: Option<iced::Size>,
    latest_layout_hash: u64,
    last_drawn_layout_hash: AtomicU64,
    has_drawn_layout: AtomicBool,
    synthetic_cursor: Option<iced::Point>,
    synthetic_modifiers: iced::keyboard::Modifiers,
    synthetic_tracker: crate::recorder::IcedInputTracker,
}

struct FrameBoundsScope<'a, M> {
    content: iced::Element<'a, M>,
    hub: &'a DevToolsHub,
    sync: Option<&'a IcedSurfaceSync>,
    window_label: &'a str,
    view_hub_gen: u64,
}

impl<M> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for FrameBoundsScope<'_, M> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<FrameBoundsScopeState>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(FrameBoundsScopeState::default())
    }

    fn size(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size_hint()
    }

    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        let state = tree.state.downcast_mut::<FrameBoundsScopeState>();
        let max_size = limits.max();
        let mut dirty = false;
        if state.last_max_size != Some(max_size) {
            let had_previous = state.last_max_size.replace(max_size).is_some();
            if had_previous {
                dirty = true;
            }
        }
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let layout_hash = layout_tree_hash(&node);
        state.latest_layout_hash = layout_hash;
        if state.has_drawn_layout.load(Ordering::Acquire)
            && state.last_drawn_layout_hash.load(Ordering::Acquire) != layout_hash
        {
            dirty = true;
        }
        if dirty && let Some(sync) = self.sync {
            sync.mark_dirty();
        }
        node
    }

    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, M>,
        viewport: &iced::Rectangle,
    ) {
        if let iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) = event
            && position.x.is_finite()
            && position.y.is_finite()
        {
            tree.state
                .downcast_mut::<FrameBoundsScopeState>()
                .synthetic_cursor = Some(*position);
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let capture_active = self.hub.is_recording() || self.hub.is_overlay_enabled();
        if matches!(
            event,
            iced::Event::Window(iced::window::Event::RedrawRequested(_))
        ) {
            let masked = is_secure_input_method(shell.input_method());
            self.hub.set_focused_input_masked(masked);
            tree.state
                .downcast_mut::<FrameBoundsScopeState>()
                .synthetic_tracker
                .set_focused_input_masked(masked);
        } else if capture_active && is_focus_changing_event(event) {
            let mut probe_msgs: Vec<M> = Vec::new();
            let mut probe_shell = iced::advanced::Shell::new(&mut probe_msgs);
            let probe_ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ));
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                &probe_ev,
                layout,
                cursor,
                renderer,
                clipboard,
                &mut probe_shell,
                viewport,
            );
            let masked = is_secure_input_method(probe_shell.input_method());
            self.hub.set_focused_input_masked(masked);
            tree.state
                .downcast_mut::<FrameBoundsScopeState>()
                .synthetic_tracker
                .set_focused_input_masked(masked);
        }
        let queued = crate::recorder::drain_synthetic_window_events(self.hub, self.window_label);
        let mut synthetic_mutated = false;
        if !queued.is_empty() {
            let steps = {
                let state = tree.state.downcast_mut::<FrameBoundsScopeState>();
                crate::recorder::expand_synthetic_iced_events(
                    &queued,
                    &mut state.synthetic_cursor,
                    &mut state.synthetic_modifiers,
                )
            };
            for (iced_ev, synth_pt) in steps {
                {
                    let state = tree.state.downcast_mut::<FrameBoundsScopeState>();
                    let _ = crate::recorder::record_iced_event(
                        &mut state.synthetic_tracker,
                        &iced_ev,
                        self.hub,
                    );
                }
                let synth_cursor = synth_pt
                    .map(iced::mouse::Cursor::Available)
                    .unwrap_or(cursor);
                let mut local_messages = Vec::new();
                let mut sub_shell = iced::advanced::Shell::new(&mut local_messages);
                self.content.as_widget_mut().update(
                    &mut tree.children[0],
                    &iced_ev,
                    layout,
                    synth_cursor,
                    renderer,
                    clipboard,
                    &mut sub_shell,
                    viewport,
                );
                if !sub_shell.is_empty()
                    || sub_shell.is_layout_invalid()
                    || sub_shell.are_widgets_invalid()
                {
                    synthetic_mutated = true;
                }
                shell.merge(sub_shell, std::convert::identity);
                if capture_active && is_focus_changing_event(&iced_ev) {
                    let mut probe_msgs: Vec<M> = Vec::new();
                    let mut probe_shell = iced::advanced::Shell::new(&mut probe_msgs);
                    let probe_ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                        iced::time::Instant::now(),
                    ));
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        &probe_ev,
                        layout,
                        synth_cursor,
                        renderer,
                        clipboard,
                        &mut probe_shell,
                        viewport,
                    );
                    let masked = is_secure_input_method(probe_shell.input_method());
                    self.hub.set_focused_input_masked(masked);
                    tree.state
                        .downcast_mut::<FrameBoundsScopeState>()
                        .synthetic_tracker
                        .set_focused_input_masked(masked);
                }
            }
            shell.request_redraw();
        }
        if let Some(sync) = self.sync
            && (synthetic_mutated
                || (!matches!(
                    event,
                    iced::Event::Window(iced::window::Event::RedrawRequested(_))
                ) && (shell.is_layout_invalid() || shell.are_widgets_invalid())))
        {
            sync.mark_dirty();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let _scroll_reset = DrawScrollResetGuard::enter();
        let draw_start = self.hub.is_active().then(std::time::Instant::now);
        let bounds = layout.bounds();
        self.hub
            .begin_frame_nodes_for(self.window_label, bounds.width, bounds.height);
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        self.hub.commit_frame_nodes_for(self.window_label);
        if let Some(started) = draw_start {
            let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            self.hub.record_frame_duration_us(elapsed_us);
        }
        let state = tree.state.downcast_ref::<FrameBoundsScopeState>();
        state
            .last_drawn_layout_hash
            .store(state.latest_layout_hash, Ordering::Release);
        state.has_drawn_layout.store(true, Ordering::Release);
        if let Some(sync) = self.sync {
            sync.mark_drawn_generation(self.view_hub_gen);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &iced::Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[derive(Debug, Clone, Copy)]
struct ScrollScopeFrame {
    outer_viewport: iced::Rectangle,
    visible_bounds: iced::Rectangle,
    base_tx: f32,
    base_ty: f32,
    resolved_delta: Option<(f32, f32)>,
}

std::thread_local! {
    static DRAW_SCROLL_STACK: std::cell::RefCell<Vec<ScrollScopeFrame>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct DrawScrollResetGuard;

impl DrawScrollResetGuard {
    fn enter() -> Self {
        DRAW_SCROLL_STACK.with(|stack| stack.borrow_mut().clear());
        Self
    }
}

impl Drop for DrawScrollResetGuard {
    fn drop(&mut self) {
        DRAW_SCROLL_STACK.with(|stack| stack.borrow_mut().clear());
    }
}

struct ScrollScopeGuard {
    pushed: bool,
}

impl ScrollScopeGuard {
    fn enter(
        tag: Option<&str>,
        bounds: iced::Rectangle,
        outer_viewport: &iced::Rectangle,
        base_tx: f32,
        base_ty: f32,
    ) -> Self {
        let is_scrollable = matches!(
            tag,
            Some("ScrollArea" | "VirtualList" | "VirtualGrid" | "VirtualTable")
        );
        if is_scrollable && let Some(visible_bounds) = bounds.intersection(outer_viewport) {
            DRAW_SCROLL_STACK.with(|stack| {
                stack.borrow_mut().push(ScrollScopeFrame {
                    outer_viewport: *outer_viewport,
                    visible_bounds,
                    base_tx,
                    base_ty,
                    resolved_delta: None,
                });
            });
            return Self { pushed: true };
        }
        Self { pushed: false }
    }
}

impl Drop for ScrollScopeGuard {
    fn drop(&mut self) {
        if self.pushed {
            DRAW_SCROLL_STACK.with(|stack| {
                let _ = stack.borrow_mut().pop();
            });
        }
    }
}

fn current_draw_scroll_translation(viewport: &iced::Rectangle) -> (f32, f32) {
    DRAW_SCROLL_STACK.with(|stack| {
        let mut guard = stack.borrow_mut();
        let Some(top) = guard.last_mut() else {
            return (0.0, 0.0);
        };
        let (dx, dy) = match top.resolved_delta {
            Some(delta) => delta,
            None => {
                // `iced_widget::Scrollable::draw` passes `&Rectangle { x: vis.x + tx, y: vis.y + ty, ..vis }`
                // when its scrollbars are active, or forwards `outer_viewport` unchanged when inactive.
                let delta = if *viewport == top.outer_viewport {
                    (0.0, 0.0)
                } else {
                    (
                        viewport.x - top.visible_bounds.x,
                        viewport.y - top.visible_bounds.y,
                    )
                };
                top.resolved_delta = Some(delta);
                delta
            }
        };
        (top.base_tx + dx, top.base_ty + dy)
    })
}

#[inline]
fn is_secure_input_method(im: &iced::advanced::InputMethod) -> bool {
    matches!(
        im,
        iced::advanced::InputMethod::Enabled {
            purpose: iced::advanced::input_method::Purpose::Secure,
            ..
        }
    )
}

#[inline]
fn is_focus_changing_event(ev: &iced::Event) -> bool {
    matches!(
        ev,
        iced::Event::Mouse(
            iced::mouse::Event::ButtonPressed(_) | iced::mouse::Event::ButtonReleased(_)
        ) | iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(
                iced::keyboard::key::Named::Tab | iced::keyboard::key::Named::Escape
            ),
            ..
        })
    )
}

struct BoundsTracker<'a, M> {
    content: iced::Element<'a, M>,
    uid: u32,
    loop_key: Option<CompactLoopKey>,
    node_id: Option<&'static str>,
    test_id: Option<&'static str>,
    tag: Option<&'static str>,
    text: Option<String>,
    clip_children: bool,
    hub: &'a DevToolsHub,
}

impl<M> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for BoundsTracker<'_, M> {
    fn size(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size_hint()
    }

    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, M>,
        viewport: &iced::Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let bounds = layout.bounds();
        let (tx, ty) = current_draw_scroll_translation(viewport);
        let _node_guard = self.hub.push_staged_node(StagedNodeBounds {
            uid: self.uid,
            loop_key: self.loop_key.clone(),
            parent_idx: None,
            node_id: self.node_id.map(Cow::Borrowed),
            test_id: self.test_id.map(Cow::Borrowed),
            tag: self.tag.map(Cow::Borrowed),
            text: self.text.as_deref().map(|s| Cow::Owned(s.to_owned())),
            x: bounds.x - tx,
            y: bounds.y - ty,
            width: bounds.width,
            height: bounds.height,
            clip_children: self.clip_children,
        });
        let _scroll_guard = ScrollScopeGuard::enter(self.tag, bounds, viewport, tx, ty);
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &iced::Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_devtools::StyleOverride;
    use std::time::Duration;

    #[test]
    fn iced_devtools_starts_on_ipc_endpoint_and_exposes_hub() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let endpoint = draki_devtools::default_ipc_endpoint("iced-unit");
        let dt = IcedDevTools::start_on_endpoint(
            &endpoint,
            CapabilityMode::Control,
            "Iced Demo",
            r#"{"version":1}"#,
        )
        .expect("start devtools");
        assert!(dt.is_server_active());
        assert_eq!(dt.endpoint(), Some(endpoint.as_str()));
        assert_eq!(dt.mode(), Some(CapabilityMode::Control));
        assert_eq!(dt.hub().engine(), "iced");
        assert_eq!(dt.hub().snapshot().app_title, "Iced Demo");
    }

    #[test]
    fn map_command_translates_router_theme_and_refresh_variants() {
        assert_eq!(
            map_command(DevToolsCommand::RouterPush {
                url: "/settings?tab=audio".into()
            }),
            IcedDevToolsPoll::Router(RouterMessage::Push(Location::parse("/settings?tab=audio")))
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterReplace {
                url: "/home".into()
            }),
            IcedDevToolsPoll::Router(RouterMessage::Replace(Location::parse("/home")))
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterBack),
            IcedDevToolsPoll::Router(RouterMessage::Back)
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterForward),
            IcedDevToolsPoll::Router(RouterMessage::Forward)
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterJump { index: 3 }),
            IcedDevToolsPoll::Router(RouterMessage::Jump(3))
        );

        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "Light".into()
            }),
            IcedDevToolsPoll::Theme(ThemeMessage::SetLight)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "DARK".into()
            }),
            IcedDevToolsPoll::Theme(ThemeMessage::SetDark)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "system".into()
            }),
            IcedDevToolsPoll::Theme(ThemeMessage::SetSystem)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "toggle".into()
            }),
            IcedDevToolsPoll::Theme(ThemeMessage::Toggle)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "unknown".into()
            }),
            IcedDevToolsPoll::Refresh
        );

        assert_eq!(
            map_command(DevToolsCommand::ToggleLayoutExplain { enabled: true }),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::AnimReplay),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::ChartClearOverride { chart_id: None }),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordStart {
                fps: Some(30),
                show_overlay: Some(true),
            }),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordStop),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordClear),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordToggleOverlay { enabled: false }),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordExport {
                format: "mp4".into(),
                path: None,
                draw_cursor: Some(true),
            }),
            IcedDevToolsPoll::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::InjectInput {
                event: DevToolsInputEvent::InsertText {
                    text: "hello".into(),
                },
                window_label: Some("inspector".into()),
                test_id: Some("search".into()),
            }),
            IcedDevToolsPoll::Input {
                event: DevToolsInputEvent::InsertText {
                    text: "hello".into(),
                },
                window_label: Some("inspector".into()),
                test_id: Some("search".into()),
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::FocusWindow {
                label: "inspector".into(),
            }),
            IcedDevToolsPoll::FocusWindow {
                label: "inspector".into(),
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::CloseWindow {
                label: "notes".into(),
            }),
            IcedDevToolsPoll::CloseWindow {
                label: "notes".into(),
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::FocusInput {
                id: "email".into(),
                window_label: Some("main".into()),
            }),
            IcedDevToolsPoll::FocusInput {
                id: "email".into(),
                window_label: Some("main".into()),
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::ClickNode {
                test_id: "save-btn".into(),
                button: Some("right".into()),
                window_label: Some("inspector".into()),
            }),
            IcedDevToolsPoll::ClickNode {
                test_id: "save-btn".into(),
                button: PointerButton::Right,
                window_label: Some("inspector".into()),
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::TypeInto {
                test_id: "search-input".into(),
                text: "简体中文 rust!".into(),
                clear: None,
                window_label: None,
            }),
            IcedDevToolsPoll::TypeInto {
                test_id: "search-input".into(),
                text: "简体中文 rust!".into(),
                clear: true,
                window_label: None,
            }
        );
    }

    #[test]
    fn resolve_wrap_style_computes_overrides_alpha_scaling_and_highlight_precedence() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Style Resolve Test", "{}");
        assert_eq!(
            resolve_wrap_style("page:Home#0", &hub),
            ResolvedWrapAction::Passthrough
        );

        // Highlight alone applies 2px cyan (#38bdf8) border and 4px radius.
        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#0".into()),
        });
        assert_eq!(
            resolve_wrap_style("page:Home#0", &hub),
            ResolvedWrapAction::Wrap(ResolvedWrapStyle {
                padding: None,
                text_color: None,
                background: None,
                border: iced::Border {
                    color: iced::Color::from_rgb8(56, 189, 248),
                    width: 2.0,
                    radius: 4.0.into(),
                },
            })
        );

        // Override + opacity scales bg, color, and border color; highlight floors border width to 2.0
        // while respecting explicit border_color and radius.
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#0".into(),
            patch: StyleOverride {
                bg: Some("#1e293b".into()),
                color: Some("#f8fafc".into()),
                border_color: Some("#f43f5e".into()),
                border_width: Some(1.0),
                padding: Some(10.0),
                radius: Some(8.0),
                opacity: Some(0.5),
                ..Default::default()
            },
        });
        let ResolvedWrapAction::Wrap(styled) = resolve_wrap_style("page:Home#0", &hub) else {
            panic!("expected wrapped style");
        };
        assert_eq!(styled.padding, Some(10.0));
        assert_eq!(
            styled.background,
            Some(iced::Color::from_rgb8(0x1e, 0x29, 0x3b).scale_alpha(0.5))
        );
        assert_eq!(
            styled.text_color,
            Some(iced::Color::from_rgb8(0xf8, 0xfa, 0xfc).scale_alpha(0.5))
        );
        assert_eq!(
            styled.border.color,
            iced::Color::from_rgb8(0xf4, 0x3f, 0x5e).scale_alpha(0.5)
        );
        assert_eq!(styled.border.width, 2.0);
        assert_eq!(styled.border.radius, 8.0.into());

        // Clearing highlight uses explicit border width (or 1.0 default when border_color is set).
        hub.apply_command(DevToolsCommand::SelectElement { node_id: None });
        let ResolvedWrapAction::Wrap(unhighlighted) = resolve_wrap_style("page:Home#0", &hub)
        else {
            panic!("expected wrapped style");
        };
        assert_eq!(unhighlighted.border.width, 1.0);

        // Hidden takes precedence over both highlight and visual overrides.
        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#0".into()),
        });
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#0".into(),
            patch: StyleOverride {
                hidden: Some(true),
                ..Default::default()
            },
        });
        assert_eq!(
            resolve_wrap_style("page:Home#0", &hub),
            ResolvedWrapAction::Hidden
        );
    }

    #[test]
    fn wrap_element_handles_passthrough_hidden_override_and_highlight() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Wrap Test", "{}");

        // Untouched passthrough preserves exact boxed widget pointer and Fixed sizing.
        let fixed_el: iced::Element<'_, ()> = iced::widget::Space::new()
            .width(iced::Length::Fixed(120.0))
            .height(iced::Length::Fixed(40.0))
            .into();
        let orig_ptr = fixed_el.as_widget() as *const _ as *const ();
        let passthrough = wrap_element(fixed_el, "page:Home#0", &hub);
        assert_eq!(passthrough.as_widget() as *const _ as *const (), orig_ptr);
        assert_eq!(
            passthrough.as_widget().size(),
            iced::Size::new(iced::Length::Fixed(120.0), iced::Length::Fixed(40.0))
        );

        // Hidden node collapses to 0x0 Space.
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#0".into(),
            patch: StyleOverride {
                hidden: Some(true),
                ..Default::default()
            },
        });
        let el: iced::Element<'_, ()> = iced::widget::Space::new()
            .width(iced::Length::Fixed(120.0))
            .height(iced::Length::Fixed(40.0))
            .into();
        let hidden = wrap_element(el, "page:Home#0", &hub);
        assert_eq!(
            hidden.as_widget().size(),
            iced::Size::new(iced::Length::Fixed(0.0), iced::Length::Fixed(0.0))
        );

        // Visual override + highlight wraps in a new Container (distinct pointer, fluid Fixed->Shrink
        // and preserved Fill->Fill sizing).
        hub.apply_command(DevToolsCommand::ClearStyleOverride {
            node_id: Some("page:Home#0".into()),
        });
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#0".into(),
            patch: StyleOverride {
                bg: Some("#1e293b".into()),
                border_color: Some("#38bdf8".into()),
                border_width: Some(2.0),
                padding: Some(8.0),
                radius: Some(6.0),
                ..Default::default()
            },
        });
        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#0".into()),
        });

        let fixed_child: iced::Element<'_, ()> = iced::widget::Space::new()
            .width(iced::Length::Fixed(120.0))
            .height(iced::Length::Fixed(40.0))
            .into();
        let fixed_ptr = fixed_child.as_widget() as *const _ as *const ();
        let wrapped_fixed = wrap_element(fixed_child, "page:Home#0", &hub);
        assert_ne!(
            wrapped_fixed.as_widget() as *const _ as *const (),
            fixed_ptr
        );
        assert_eq!(
            wrapped_fixed.as_widget().size(),
            iced::Size::new(iced::Length::Shrink, iced::Length::Shrink)
        );

        let fill_el: iced::Element<'_, ()> = iced::widget::Space::new()
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into();
        let fill_ptr = fill_el.as_widget() as *const _ as *const ();
        let wrapped_fill = wrap_element(fill_el, "page:Home#0", &hub);
        assert_ne!(wrapped_fill.as_widget() as *const _ as *const (), fill_ptr);
        assert_eq!(
            wrapped_fill.as_widget().size(),
            iced::Size::new(iced::Length::Fill, iced::Length::Fill)
        );
    }

    #[test]
    fn maybe_explain_toggles_layout_explain_overlay() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Explain Test", "{}");
        assert!(!hub.layout_explain());

        // When disabled, maybe_explain returns the original Element untouched.
        let el: iced::Element<'_, ()> = iced::widget::text("box").into();
        let ptr_before = el.as_widget() as *const _ as *const ();
        let normal = maybe_explain(el, &hub);
        assert_eq!(normal.as_widget() as *const _ as *const (), ptr_before);

        // When enabled, hub.layout_explain() flips true and maybe_explain wraps with Explain.
        hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
        assert!(hub.layout_explain());
        let el2: iced::Element<'_, ()> = iced::widget::text("box").into();
        let ptr_before2 = el2.as_widget() as *const _ as *const ();
        let explained = maybe_explain(el2, &hub);
        assert_ne!(explained.as_widget() as *const _ as *const (), ptr_before2);

        // Toggling back off restores direct passthrough.
        hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: false });
        assert!(!hub.layout_explain());
        let el3: iced::Element<'_, ()> = iced::widget::text("box").into();
        let ptr_before3 = el3.as_widget() as *const _ as *const ();
        let restored = maybe_explain(el3, &hub);
        assert_eq!(restored.as_widget() as *const _ as *const (), ptr_before3);
    }

    #[test]
    fn hub_poll_stream_yields_coalesces_preserves_backpressure_and_terminates_on_drop() {
        use iced::futures::StreamExt as _;
        use std::sync::mpsc;

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Stream Test", "{}");
        hub.apply_command(DevToolsCommand::RouterPush {
            url: "/docs".into(),
        });
        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#1".into()),
        });
        hub.apply_command(DevToolsCommand::HoverElement {
            node_id: Some("page:Home#2".into()),
        });
        hub.apply_command(DevToolsCommand::ThemeSet {
            mode: "light".into(),
        });
        // Enqueue 80 additional distinct commands to exceed the 64-slot channel capacity and
        // verify zero commands are lost under backpressure.
        for index in 0..80 {
            hub.apply_command(DevToolsCommand::RouterJump { index });
        }

        let key = HubSubKey {
            id: Arc::as_ptr(&hub) as usize,
            hub: Arc::clone(&hub),
            map: |poll| poll,
        };
        let stream = hub_poll_stream(&key);

        let (item_tx, item_rx) = mpsc::channel::<Option<IcedDevToolsPoll>>();
        let reader = std::thread::spawn(move || {
            iced::futures::executor::block_on(async move {
                iced::futures::pin_mut!(stream);
                loop {
                    let next = stream.next().await;
                    let done = next.is_none();
                    if item_tx.send(next).is_err() || done {
                        break;
                    }
                }
            });
        });

        let timeout = Duration::from_secs(2);
        let mut received = Vec::with_capacity(83);
        for _ in 0..83 {
            let item = item_rx
                .recv_timeout(timeout)
                .expect("timed out waiting for hub_poll_stream item")
                .expect("stream terminated prematurely");
            received.push(item);
        }

        assert_eq!(
            received[0],
            IcedDevToolsPoll::Router(RouterMessage::Push(Location::parse("/docs")))
        );
        assert_eq!(received[1], IcedDevToolsPoll::Refresh);
        assert_eq!(received[2], IcedDevToolsPoll::Theme(ThemeMessage::SetLight));
        for (i, item) in received[3..].iter().enumerate() {
            assert_eq!(*item, IcedDevToolsPoll::Router(RouterMessage::Jump(i)));
        }

        // Dropping key and hub must cause the background poller to close the stream cleanly.
        drop(key);
        drop(hub);
        let end = item_rx
            .recv_timeout(timeout)
            .expect("timed out waiting for hub_poll_stream termination");
        assert_eq!(end, None);
        reader.join().expect("reader thread panicked");
    }

    #[test]
    fn wrap_tracked_element_and_frame_scope_report_live_bounds_and_text_atomically() {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Bounds Test", "{}");
        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");

        let viewport = iced::Rectangle::with_size(iced::Size::new(640.0, 400.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());

        // Frame 1: two tracked nodes inside a column.
        let btn = wrap_tracked_element(
            iced::widget::container(iced::widget::text("Save"))
                .width(120)
                .height(40)
                .into(),
            "page:Home#1",
            Some("save-btn"),
            "Button",
            Some("Save".into()),
            &hub,
        );
        let label = wrap_tracked_element(
            iced::widget::text("Count: 7").into(),
            "page:Home#2",
            Some("counter-text"),
            "Text",
            Some("Count: 7".into()),
            &hub,
        );
        let mut root: iced::Element<'_, ()> =
            wrap_frame_bounds_scope(iced::widget::column![btn, label].spacing(12).into(), &hub);
        let mut tree = Tree::new(&root);
        let layout_node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let layout = iced::advanced::Layout::new(&layout_node);
        root.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            layout,
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );

        let snap1 = hub.live_nodes();
        assert_eq!(snap1.frame_seq, 1);
        assert_eq!(snap1.nodes.len(), 2);
        assert_eq!(snap1.nodes[0].test_id.as_deref(), Some("save-btn"));
        assert_eq!(snap1.nodes[0].text.as_deref(), Some("Save"));
        assert!((snap1.nodes[0].width - 120.0).abs() < 0.5);
        assert!((snap1.nodes[0].height - 40.0).abs() < 0.5);
        assert_eq!(snap1.nodes[1].test_id.as_deref(), Some("counter-text"));
        assert_eq!(snap1.nodes[1].text.as_deref(), Some("Count: 7"));
        assert!(
            snap1.nodes[1].y >= 51.0,
            "expected y >= 52 after 40px btn + 12px spacing"
        );

        // Frame 2: stale nodes vanish when replaced by a different view.
        let mut root2: iced::Element<'_, ()> =
            wrap_frame_bounds_scope(iced::widget::text("Empty").into(), &hub);
        let mut tree2 = Tree::new(&root2);
        let layout_node2 = root2.as_widget_mut().layout(&mut tree2, &renderer, &limits);
        root2.as_widget().draw(
            &tree2,
            &mut renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&layout_node2),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let snap2 = hub.live_nodes();
        assert_eq!(snap2.frame_seq, 2);
        assert!(snap2.nodes.is_empty());

        // Frame 3: hiding a tracked node via StyleOverride collapses its reported bounds to 0x0.
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#1".into(),
            patch: StyleOverride {
                hidden: Some(true),
                ..StyleOverride::default()
            },
        });
        let hidden_btn = wrap_tracked_element(
            iced::widget::container(iced::widget::text("Save"))
                .width(120)
                .height(40)
                .into(),
            "page:Home#1",
            Some("save-btn"),
            "Button",
            Some("Save".into()),
            &hub,
        );
        let mut root3: iced::Element<'_, ()> = wrap_frame_bounds_scope(hidden_btn, &hub);
        let mut tree3 = Tree::new(&root3);
        let layout_node3 = root3.as_widget_mut().layout(&mut tree3, &renderer, &limits);
        root3.as_widget().draw(
            &tree3,
            &mut renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&layout_node3),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let snap3 = hub.live_nodes();
        assert_eq!(snap3.frame_seq, 3);
        assert_eq!(snap3.nodes.len(), 1);
        assert_eq!((snap3.nodes[0].width, snap3.nodes[0].height), (0.0, 0.0));
    }

    #[test]
    fn surface_sync_tracks_first_draw_mutations_resizes_widget_invalidation_and_hub_generations() {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        struct InvalidatingLeaf {
            invalidate_on_click: bool,
        }
        impl iced::advanced::Widget<(), iced::Theme, iced::Renderer> for InvalidatingLeaf {
            fn size(&self) -> iced::Size<iced::Length> {
                iced::Size::new(iced::Length::Fixed(40.0), iced::Length::Fixed(20.0))
            }
            fn layout(
                &mut self,
                _tree: &mut Tree,
                _renderer: &iced::Renderer,
                _limits: &iced::advanced::layout::Limits,
            ) -> iced::advanced::layout::Node {
                iced::advanced::layout::Node::new(iced::Size::new(40.0, 20.0))
            }
            fn update(
                &mut self,
                _tree: &mut Tree,
                event: &iced::Event,
                _layout: iced::advanced::Layout<'_>,
                _cursor: iced::mouse::Cursor,
                _renderer: &iced::Renderer,
                _clipboard: &mut dyn iced::advanced::Clipboard,
                shell: &mut iced::advanced::Shell<'_, ()>,
                _viewport: &iced::Rectangle,
            ) {
                if self.invalidate_on_click {
                    match event {
                        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
                            shell.invalidate_layout();
                        }
                        iced::Event::Window(iced::window::Event::RedrawRequested(_)) => {
                            shell.invalidate_layout();
                        }
                        _ => {}
                    }
                }
            }
            fn draw(
                &self,
                _tree: &Tree,
                _renderer: &mut iced::Renderer,
                _theme: &iced::Theme,
                _style: &iced::advanced::renderer::Style,
                _layout: iced::advanced::Layout<'_>,
                _cursor: iced::mouse::Cursor,
                _viewport: &iced::Rectangle,
            ) {
            }
        }

        let hub = DevToolsHub::new("iced", "Surface Sync Test", "{}");
        let sync = IcedSurfaceSync::default();
        // Before first draw, surface is dirty so pre-paint screenshots are rejected.
        assert_eq!(sync.clean_token(&hub), None);

        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let viewport = iced::Rectangle::with_size(iced::Size::new(400.0, 300.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());

        let mut root: iced::Element<'_, ()> = wrap_frame_bounds_scope_synced(
            iced::Element::new(InvalidatingLeaf {
                invalidate_on_click: true,
            }),
            &hub,
            &sync,
        );
        let mut tree = Tree::new(&root);
        let node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
        assert_eq!(sync.clean_token(&hub), None);

        // First draw marks the surface clean.
        root.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let tok1 = sync.clean_token(&hub).expect("clean after draw");
        assert!(sync.is_clean_at(&hub, tok1));

        // Re-layout at the exact same viewport limits keeps the surface clean.
        let _ = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
        assert!(sync.is_clean_at(&hub, tok1));

        // RedrawRequested layout invalidation (e.g. DrakiMotion spring tick right before draw)
        // must NOT spuriously poison the draw epoch.
        let mut msgs = Vec::new();
        let mut clipboard = iced::advanced::clipboard::Null;
        let mut redraw_shell = iced::advanced::Shell::new(&mut msgs);
        root.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )),
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard,
            &mut redraw_shell,
            &viewport,
        );
        assert!(sync.is_clean_at(&hub, tok1));

        // Non-RedrawRequested widget invalidation (e.g. internal TextInput / Scrollable update)
        // marks the surface dirty immediately before screenshot.
        let mut click_shell = iced::advanced::Shell::new(&mut msgs);
        root.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard,
            &mut click_shell,
            &viewport,
        );
        assert_eq!(sync.clean_token(&hub), None);
        assert!(!sync.is_clean_at(&hub, tok1));

        // Drawing again restores clean state at a strictly newer token.
        root.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let tok2 = sync.clean_token(&hub).expect("clean after second draw");
        assert_ne!(tok2, tok1);

        // Viewport resize during layout marks surface dirty before draw.
        let resized_limits =
            iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(500.0, 320.0));
        let node_resized = root
            .as_widget_mut()
            .layout(&mut tree, &renderer, &resized_limits);
        assert_eq!(sync.clean_token(&hub), None);
        assert!(!sync.is_clean_at(&hub, tok2));

        // Background DevToolsHub command / visual generation change occurring AFTER view() built
        // `root` keeps surface dirty even if an old cached view is redrawn before view() rebuilds.
        hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
        root.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&node_resized),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        assert_eq!(sync.clean_token(&hub), None);

        // Draining the command, rebuilding the view with the new hub generation, and drawing
        // makes the surface clean again.
        let _ = hub.drain_commands();
        assert_eq!(sync.clean_token(&hub), None);
        let mut root_rebuilt: iced::Element<'_, ()> = wrap_frame_bounds_scope_synced(
            iced::Element::new(InvalidatingLeaf {
                invalidate_on_click: false,
            }),
            &hub,
            &sync,
        );
        tree.diff(root_rebuilt.as_widget());
        let node_rebuilt =
            root_rebuilt
                .as_widget_mut()
                .layout(&mut tree, &renderer, &resized_limits);
        root_rebuilt.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&node_rebuilt),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let tok3 = sync
            .clean_token(&hub)
            .expect("clean after draining command, rebuilding view, and drawing");
        assert!(sync.is_clean_at(&hub, tok3));
    }

    #[test]
    fn surface_sync_catches_internal_layout_change_and_allows_steady_relayout() {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Internal Layout Sync Test", "{}");
        let sync = IcedSurfaceSync::default();
        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let viewport = iced::Rectangle::with_size(iced::Size::new(640.0, 400.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());

        let build_view = |sidebar_w: f32| -> iced::Element<'_, ()> {
            let sidebar = iced::widget::Space::new()
                .width(iced::Length::Fixed(sidebar_w))
                .height(iced::Length::Fill);
            let body = iced::widget::text("Draki Iced");
            wrap_frame_bounds_scope_synced(
                iced::widget::row![sidebar, body].spacing(12).into(),
                &hub,
                &sync,
            )
        };

        let mut root1 = build_view(191.0);
        let mut tree = Tree::new(&root1);
        let node1 = root1.as_widget_mut().layout(&mut tree, &renderer, &limits);
        root1.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&node1),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let tok1 = sync.clean_token(&hub).expect("clean after initial draw");

        // Steady-state AboutToWait view + diff + layout at identical child bounds stays clean.
        let mut root_steady = build_view(191.0);
        tree.diff(root_steady.as_widget());
        let _ = root_steady
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        assert!(sync.is_clean_at(&hub, tok1));

        // Internal child layout shift (e.g. Collapsible settling 191px -> 236px at same outer
        // viewport limits) marks surface dirty during layout BEFORE pre-draw screenshot runs.
        let mut root_shifted = build_view(236.0);
        tree.diff(root_shifted.as_widget());
        let node_shifted = root_shifted
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        assert_eq!(sync.clean_token(&hub), None);
        assert!(!sync.is_clean_at(&hub, tok1));

        // Subsequent RedrawRequested draw repopulates text paragraphs and restores clean state.
        root_shifted.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&node_shifted),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let tok2 = sync.clean_token(&hub).expect("clean after settled draw");
        assert_ne!(tok2, tok1);

        // Steady-state relayout at the new 236px width remains clean.
        let mut root_settled = build_view(236.0);
        tree.diff(root_settled.as_widget());
        let _ = root_settled
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        assert!(sync.is_clean_at(&hub, tok2));
    }

    #[test]
    fn track_node_if_active_is_zero_cost_when_dormant_and_records_parent_hierarchy_when_active() {
        use draki_devtools::CodeMap;
        use std::sync::atomic::AtomicBool;

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let build_id = 0xa1b2_c3d4_e5f6_0718_u64;
        let hub = DevToolsHub::with_build_id("iced", "Dormant & Tree", build_id);
        assert!(!hub.is_active());

        // Dormant fast path must skip closure evaluation and return the exact widget without
        // allocating a BoundsTracker wrapper (proved via widget pointer identity).
        let loop_called = AtomicBool::new(false);
        let text_called = AtomicBool::new(false);
        let raw_el: iced::Element<'_, ()> = iced::widget::Space::new().width(100).height(40).into();
        let raw_ptr = raw_el.as_widget() as *const _ as *const ();
        let dormant: iced::Element<'_, ()> = track_node_if_active(
            hub.is_active(),
            raw_el,
            TrackedNodeSpec {
                uid: 1,
                test_id: Some("dormant-box"),
                tag: "Container",
                clip_children: false,
            },
            || {
                loop_called.store(true, Ordering::SeqCst);
                Some("0".into())
            },
            || {
                text_called.store(true, Ordering::SeqCst);
                Some("ShouldNotRun".into())
            },
            &hub,
        );
        assert!(!loop_called.load(Ordering::SeqCst));
        assert!(!text_called.load(Ordering::SeqCst));
        assert_eq!(dormant.as_widget() as *const _ as *const (), raw_ptr);

        // Verify raw mode (WITHOUT CodeMap attached yet) still populates `test_id`, `tag`,
        // `window_label_for_test_id`, parent-child hierarchy, and clipping anomaly.
        hub.set_inspection_active(true);

        let child = track_node_if_active(
            hub.is_active(),
            iced::widget::Space::new().width(160).height(24),
            TrackedNodeSpec {
                uid: 2,
                test_id: Some("overflow-child"),
                tag: "Input",
                clip_children: false,
            },
            || Some("item-0".into()),
            || Some("Wide Label".into()),
            &hub,
        );
        let parent = track_node_if_active(
            hub.is_active(),
            iced::widget::scrollable(child)
                .direction(iced::widget::scrollable::Direction::Horizontal(
                    iced::widget::scrollable::Scrollbar::default(),
                ))
                .width(80)
                .height(60),
            TrackedNodeSpec {
                uid: 1,
                test_id: None,
                tag: "ScrollArea",
                clip_children: true,
            },
            || None,
            || None,
            &hub,
        );
        let mut root: iced::Element<'_, ()> = wrap_frame_bounds_scope(parent, &hub);

        use iced::advanced::renderer::Headless;
        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let mut tree = iced::advanced::widget::Tree::new(root.as_widget());
        let limits =
            iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(400.0, 300.0));
        let node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let viewport = iced::Rectangle::with_size(iced::Size::new(400.0, 300.0));
        root.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );

        // Raw mode (no CodeMap): test_id, tag, window lookup, and anomalies all work out of the box.
        assert_eq!(
            hub.window_label_for_test_id("overflow-child").as_deref(),
            Some("main")
        );
        let raw_live = hub.live_nodes();
        assert_eq!(raw_live.nodes[0].tag.as_deref(), Some("ScrollArea"));
        assert_eq!(raw_live.nodes[1].tag.as_deref(), Some("Input"));
        assert_eq!(raw_live.nodes[1].test_id.as_deref(), Some("overflow-child"));
        let raw_inspect = hub.inspect(None, false).expect("raw iced inspect");
        assert!(!raw_inspect.symbolized);
        assert_eq!(raw_inspect.nodes[1].tag.as_deref(), Some("Input"));
        assert!(raw_inspect.nodes[1].anomalies.clipped);

        // Now attach sidecar CodeMap and verify symbolized inspect enriches TSX source & stack.
        let cm = CodeMap::from_json_str(
            r#"{
                "version": 1,
                "buildId": "a1b2c3d4e5f60718",
                "engine": "iced",
                "nodes": [
                    {
                        "uid": 1,
                        "id": "page:Home#0",
                        "scope": "page:Home",
                        "tag": "ScrollArea",
                        "componentStack": ["HomePage"],
                        "source": { "file": "app/page.tsx", "line": 4, "col": 5 },
                        "clipChildren": true,
                        "props": { "clip": "true" },
                        "hasDark": false,
                        "hasHover": false,
                        "dataAttrs": []
                    },
                    {
                        "uid": 2,
                        "id": "page:Home#1",
                        "parentUid": 1,
                        "testId": "overflow-child",
                        "scope": "page:Home",
                        "tag": "Input",
                        "componentStack": ["HomePage"],
                        "source": { "file": "app/page.tsx", "line": 5, "col": 7 },
                        "clipChildren": false,
                        "props": {},
                        "hasDark": false,
                        "hasHover": false,
                        "dataAttrs": []
                    }
                ]
            }"#,
        )
        .expect("parse codemap");
        hub.attach_codemap(cm).expect("attach codemap");

        let inspect = hub.inspect(None, true).expect("symbolized iced inspect");
        assert!(inspect.symbolized);
        assert_eq!(inspect.nodes.len(), 2);
        assert_eq!(inspect.nodes[0].node_id, "page:Home#0");
        assert_eq!(inspect.nodes[0].children, vec![1]);
        assert_eq!(inspect.nodes[1].parent_idx, Some(0));
        assert_eq!(inspect.nodes[1].depth, 1);
        assert_eq!(inspect.nodes[1].node_id, "page:Home#1[item-0]");
        assert_eq!(inspect.nodes[1].text.as_deref(), Some("Wide Label"));
        assert_eq!(inspect.nodes[1].source.as_ref().map(|s| s.line), Some(5));
        assert!(inspect.nodes[1].anomalies.clipped);
        assert!((inspect.nodes[1].anomalies.overflow_x - 80.0).abs() < 1e-2);

        // Compact uid style & highlight resolution routes readable-ID overrides through CodeMap.
        assert_eq!(
            resolve_wrap_style_uid(0, &hub),
            ResolvedWrapAction::Passthrough
        );
        assert_eq!(
            resolve_wrap_style_uid(2, &hub),
            ResolvedWrapAction::Passthrough
        );
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#1".into(),
            patch: StyleOverride {
                hidden: Some(true),
                ..Default::default()
            },
        });
        assert_eq!(resolve_wrap_style_uid(2, &hub), ResolvedWrapAction::Hidden);
        hub.apply_command(DevToolsCommand::ClearStyleOverride {
            node_id: Some("page:Home#1".into()),
        });
        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#1".into()),
        });
        assert!(matches!(
            resolve_wrap_style_uid(2, &hub),
            ResolvedWrapAction::Wrap(_)
        ));
    }

    #[test]
    fn dormant_iced_devtools_skips_codemap_and_frame_scope_records_timings_only_when_active() {
        use draki_devtools::CodeMapStatus;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let dt = IcedDevTools::dormant_with_build_id("Dormant Iced", 0x4433_2211);
        assert!(!dt.is_server_active());
        assert!(!dt.hub().is_active());
        assert!(matches!(dt.hub().codemap_status(), CodeMapStatus::None));

        let hub = dt.hub();
        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let viewport = iced::Rectangle::with_size(iced::Size::new(320.0, 200.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());

        let mut root: iced::Element<'_, ()> =
            wrap_frame_bounds_scope(iced::widget::text("Hello").into(), hub);
        let mut tree = Tree::new(&root);
        let layout_node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);

        // Dormant draw must not record frame timings.
        root.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&layout_node),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        assert_eq!(hub.diagnostics_snapshot().frame_count, 0);

        // Active draw records frame timing duration into hub diagnostics.
        hub.set_inspection_active(true);
        root.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &iced::advanced::renderer::Style::default(),
            iced::advanced::Layout::new(&layout_node),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        assert_eq!(hub.diagnostics_snapshot().frame_count, 1);
    }

    #[test]
    fn frame_bounds_scope_dispatches_in_process_click_node_and_unicode_type_into() {
        use draki_devtools::RecorderConfig;
        use iced::advanced::clipboard::Null as NullClipboard;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::{Layout, Shell};

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        #[derive(Debug, Clone, PartialEq, Eq)]
        enum Msg {
            Clicked,
            InputChanged(String),
            Noop,
        }

        let dt = IcedDevTools::dormant_with_build_id("Synth Dispatch", 0x9988_7766);
        let hub = dt.hub();
        hub.set_inspection_active(true);
        hub.start_recording(RecorderConfig {
            fps: 15,
            show_overlay: true,
            ..Default::default()
        });

        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let viewport = iced::Rectangle::with_size(iced::Size::new(420.0, 200.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());
        let mut clipboard = NullClipboard;

        let build_ui = |text_val: &str| -> iced::Element<'_, Msg> {
            let btn = wrap_tracked_element(
                iced::widget::button(iced::widget::text("+1"))
                    .on_press(Msg::Clicked)
                    .into(),
                "page:Home#1",
                Some("inc-btn"),
                "Button",
                Some("+1".into()),
                hub,
            );
            let input = wrap_tracked_element(
                iced::widget::text_input("Task...", text_val)
                    .id(iced::widget::Id::new("task-input"))
                    .on_input(Msg::InputChanged)
                    .into(),
                "page:Home#2",
                Some("task-input"),
                "Input",
                Some(text_val.to_string()),
                hub,
            );
            let col = iced::widget::column![btn, input].spacing(12).padding(12);
            wrap_frame_bounds_scope_synced_for_window(
                col.into(),
                hub,
                dt.surface_sync(),
                "inspector",
            )
        };

        let mut current_text = String::new();
        let mut clicks = 0usize;

        // Initial layout + draw commits live bounds for window "inspector".
        let mut tree = {
            let root = build_ui(&current_text);
            Tree::new(&root)
        };
        let pump_cycle = |tree: &mut Tree,
                          renderer: &mut iced::Renderer,
                          clipboard: &mut NullClipboard,
                          current_text: &mut String,
                          clicks: &mut usize| {
            let mut root = build_ui(current_text);
            root.as_widget_mut().diff(tree);
            let node = root.as_widget_mut().layout(tree, renderer, &limits);
            root.as_widget().draw(
                tree,
                renderer,
                &iced::Theme::Light,
                &iced::advanced::renderer::Style::default(),
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                &viewport,
            );
            let mut msgs = Vec::new();
            let mut shell = Shell::new(&mut msgs);
            let redraw_ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            ));
            root.as_widget_mut().update(
                tree,
                &redraw_ev,
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                renderer,
                clipboard,
                &mut shell,
                &viewport,
            );
            for m in msgs {
                match m {
                    Msg::Clicked => *clicks += 1,
                    Msg::InputChanged(next) => *current_text = next,
                    Msg::Noop => {}
                }
            }
        };

        pump_cycle(
            &mut tree,
            &mut renderer,
            &mut clipboard,
            &mut current_text,
            &mut clicks,
        );

        // 1. Click button with Cursor::Unavailable (simulating OS cursor outside window).
        let _ = crate::recorder::inject_click_node_task(
            None,
            hub,
            Some("inspector"),
            "inc-btn",
            PointerButton::Left,
            || Msg::Noop,
        );
        pump_cycle(
            &mut tree,
            &mut renderer,
            &mut clipboard,
            &mut current_text,
            &mut clicks,
        );
        assert_eq!(clicks, 1);

        // 2. Type Unicode/CJK + spaces + digits into text_input.
        let _ = crate::recorder::inject_type_into_task(
            None,
            hub,
            crate::recorder::TypeIntoRequest {
                window_label: Some("inspector"),
                test_id: "task-input",
                text: "你好 Draki 123".to_string(),
                clear: true,
            },
            || Msg::Noop,
        );
        pump_cycle(
            &mut tree,
            &mut renderer,
            &mut clipboard,
            &mut current_text,
            &mut clicks,
        );
        assert_eq!(current_text, "你好 Draki 123");

        // 3. Immediate second type_into with clear=true replaces existing content cleanly.
        let _ = crate::recorder::inject_type_into_task(
            None,
            hub,
            crate::recorder::TypeIntoRequest {
                window_label: Some("inspector"),
                test_id: "task-input",
                text: "clean-reset".to_string(),
                clear: true,
            },
            || Msg::Noop,
        );
        pump_cycle(
            &mut tree,
            &mut renderer,
            &mut clipboard,
            &mut current_text,
            &mut clicks,
        );
        assert_eq!(current_text, "clean-reset");

        // 4. Third type_into with clear=false appends without clobbering double-clicked word.
        let _ = crate::recorder::inject_type_into_task(
            None,
            hub,
            crate::recorder::TypeIntoRequest {
                window_label: Some("inspector"),
                test_id: "task-input",
                text: "-tail".to_string(),
                clear: false,
            },
            || Msg::Noop,
        );
        pump_cycle(
            &mut tree,
            &mut renderer,
            &mut clipboard,
            &mut current_text,
            &mut clicks,
        );
        assert_eq!(current_text, "clean-reset-tail");
        assert_eq!(hub.recorder_status().click_count, 4);
        // Synthetic mutation during `update` (after `draw`) marks `surface_sync` dirty until redrawn.
        assert!(dt.surface_sync().clean_token(hub).is_none());
        pump_cycle(
            &mut tree,
            &mut renderer,
            &mut clipboard,
            &mut current_text,
            &mut clicks,
        );
        assert!(dt.surface_sync().clean_token(hub).is_some());

        // 5. Unknown test_id / mismatched window_label is a no-op and per-window queues stay isolated.
        let missing_task = crate::recorder::inject_click_node_task(
            None,
            hub,
            Some("other-window"),
            "inc-btn",
            PointerButton::Left,
            || Msg::Noop,
        );
        assert_eq!(missing_task.units(), 0);
        crate::recorder::enqueue_synthetic_window_events(
            hub,
            "other-window",
            crate::recorder::build_click_events(20.0, 20.0, PointerButton::Left),
        );
        pump_cycle(
            &mut tree,
            &mut renderer,
            &mut clipboard,
            &mut current_text,
            &mut clicks,
        );
        assert_eq!(clicks, 1);
        assert_eq!(hub.recorder_status().click_count, 4);
        assert_eq!(
            crate::recorder::drain_synthetic_window_events(hub, "other-window").len(),
            3
        );
    }

    #[test]
    fn bounds_tracker_translates_scrolled_children_to_window_space_and_clicks_hit() {
        use iced::advanced::clipboard::Null as NullClipboard;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::{Layout, Shell};

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        let dt = IcedDevTools::dormant_with_build_id("Scroll Bounds Test", 0);
        let hub = dt.hub();
        hub.set_inspection_active(true);

        #[derive(Debug, Clone)]
        enum Msg {
            BottomClicked,
            Noop,
        }

        let build_ui = || -> iced::Element<'_, Msg> {
            let spacer = iced::widget::Space::new().width(180).height(110);
            let bottom_btn = wrap_tracked_element(
                iced::widget::button(iced::widget::text("Bottom Action"))
                    .width(160)
                    .height(36)
                    .on_press(Msg::BottomClicked)
                    .into(),
                "page:Home#1",
                Some("bottom-btn"),
                "Button",
                Some("Bottom Action".to_string()),
                hub,
            );
            let inner_col = iced::widget::column![spacer, bottom_btn].spacing(0);
            let scroll = wrap_tracked_element(
                iced::widget::scrollable(inner_col)
                    .width(200)
                    .height(100)
                    .into(),
                "page:Home#0",
                Some("main-scroll"),
                "ScrollArea",
                None,
                hub,
            );
            let header = iced::widget::Space::new().width(200).height(24);
            let sidebar = iced::widget::Space::new().width(30).height(124);
            let shell_layout =
                iced::widget::row![sidebar, iced::widget::column![header, scroll].spacing(0)]
                    .spacing(0);
            wrap_frame_bounds_scope(shell_layout.into(), hub)
        };

        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let mut clipboard = NullClipboard;
        let limits =
            iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(260.0, 150.0));
        let viewport = iced::Rectangle::with_size(iced::Size::new(260.0, 150.0));
        let mut tree = {
            let root = build_ui();
            Tree::new(&root)
        };
        let mut clicks = 0usize;

        let pump = |tree: &mut Tree,
                    renderer: &mut iced::Renderer,
                    clipboard: &mut NullClipboard,
                    clicks: &mut usize| {
            let mut root = build_ui();
            root.as_widget_mut().diff(tree);
            let node = root.as_widget_mut().layout(tree, renderer, &limits);
            let mut msgs = Vec::new();
            let mut shell = Shell::new(&mut msgs);
            let redraw = iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            ));
            root.as_widget_mut().update(
                tree,
                &redraw,
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                renderer,
                clipboard,
                &mut shell,
                &viewport,
            );
            for m in msgs {
                if matches!(m, Msg::BottomClicked) {
                    *clicks += 1;
                }
            }
            root.as_widget().draw(
                tree,
                renderer,
                &iced::Theme::Light,
                &iced::advanced::renderer::Style::default(),
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                &viewport,
            );
        };

        // Initial draw: `bottom-btn` is at y=134 (below the 24..124 ScrollArea fold, culled by Column::draw).
        pump(&mut tree, &mut renderer, &mut clipboard, &mut clicks);
        assert!(hub.find_node_bounds("bottom-btn", Some("main")).is_none());

        // Scroll downward inside `main-scroll` (anchored at x=30, y=24).
        crate::recorder::enqueue_synthetic_window_events(
            hub,
            "main",
            vec![DevToolsInputEvent::Scroll {
                x: 110.0,
                y: 74.0,
                delta_x: 0.0,
                delta_y: -4.0,
            }],
        );
        pump(&mut tree, &mut renderer, &mut clipboard, &mut clicks);

        // `main-scroll` stays anchored at (30, 24) while `bottom-btn` translates into window space.
        let scroll_bounds = hub
            .find_node_bounds("main-scroll", Some("main"))
            .expect("main-scroll tracked");
        assert_eq!((scroll_bounds.x, scroll_bounds.y), (30.0, 24.0));
        let scrolled_bounds = hub
            .find_node_bounds("bottom-btn", Some("main"))
            .expect("bottom-btn visible after scroll");
        assert_eq!(scrolled_bounds.x, 30.0);
        assert!(
            (24.0..104.0).contains(&scrolled_bounds.y),
            "expected translated window-space y in 24.0..104.0 after scroll, got {}",
            scrolled_bounds.y
        );

        // Clicking `bottom-btn` via resolved window-space bounds hits `Scrollable::update` cleanly.
        let _ = crate::recorder::inject_click_node_task(
            None,
            hub,
            Some("main"),
            "bottom-btn",
            PointerButton::Left,
            || Msg::Noop,
        );
        pump(&mut tree, &mut renderer, &mut clipboard, &mut clicks);
        assert_eq!(clicks, 1);
    }

    #[test]
    fn tick_poll_stream_is_zero_hz_when_idle_wakes_on_commands_and_exits_on_drop() {
        use iced::futures::StreamExt as _;
        use std::sync::mpsc;

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Zero Hz Idle Test", "{}");
        let key = TickSubKey {
            id: Arc::as_ptr(&hub) as usize,
            hub: Arc::clone(&hub),
            make: || 42usize,
        };
        let stream = tick_poll_stream(&key);
        assert!(hub.has_live_poller());

        let (tx, rx) = mpsc::channel::<Option<usize>>();
        let reader = std::thread::spawn(move || {
            iced::futures::executor::block_on(async move {
                iced::futures::pin_mut!(stream);
                loop {
                    let item = stream.next().await;
                    let done = item.is_none();
                    if tx.send(item).is_err() || done {
                        break;
                    }
                }
            });
        });

        // Over 80ms of complete idle (which previously produced >= 3 25ms ticks), 0 ticks fire.
        assert!(
            rx.recv_timeout(Duration::from_millis(80)).is_err(),
            "idle tick_poll_stream must emit 0 wakeups (0 Hz)"
        );

        // Dispatching a command immediately wakes the parked stream.
        hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1))
                .expect("wake on command"),
            Some(42)
        );
        let _ = hub.drain_commands();

        // Dropping key and hub closes the wake bus and terminates the stream cleanly.
        drop(key);
        drop(hub);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1))
                .expect("clean stream exit on drop"),
            None
        );
        reader.join().expect("reader thread join");
    }

    #[test]
    fn secure_text_input_redacts_key_hud_and_trace_bundle_in_iced_frame_scope() {
        use draki_devtools::{REDACTED_SECRET_INPUT, RecordedInputKind, RecorderConfig};
        use iced::advanced::clipboard::Null as NullClipboard;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::{Layout, Shell};

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        #[derive(Debug, Clone)]
        enum Msg {
            PasswordChanged(String),
            Noop,
        }

        let dt = IcedDevTools::dormant_with_build_id("Iced Secret Masking", 0x1234_5678);
        let hub = dt.hub();
        hub.set_inspection_active(true);
        hub.start_recording(RecorderConfig {
            fps: 15,
            show_overlay: true,
            ..Default::default()
        });

        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let viewport = iced::Rectangle::with_size(iced::Size::new(360.0, 140.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());
        let mut clipboard = NullClipboard;

        let build_ui = |pw_val: &str| -> iced::Element<'_, Msg> {
            let pw_input = wrap_tracked_element(
                iced::widget::text_input("Password...", pw_val)
                    .id(iced::widget::Id::new("pw-input"))
                    .secure(true)
                    .on_input(Msg::PasswordChanged)
                    .into(),
                "page:Login#pw",
                Some("pw-input"),
                "Input",
                None,
                hub,
            );
            wrap_frame_bounds_scope(iced::widget::column![pw_input].padding(12).into(), hub)
        };

        let mut password = String::new();
        let mut tree = {
            let root = build_ui(&password);
            Tree::new(&root)
        };
        let pump = |tree: &mut Tree,
                    renderer: &mut iced::Renderer,
                    clipboard: &mut NullClipboard,
                    password: &mut String| {
            let mut root = build_ui(password);
            root.as_widget_mut().diff(tree);
            let node = root.as_widget_mut().layout(tree, renderer, &limits);
            root.as_widget().draw(
                tree,
                renderer,
                &iced::Theme::Dark,
                &iced::advanced::renderer::Style::default(),
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                &viewport,
            );
            let mut msgs = Vec::new();
            let mut shell = Shell::new(&mut msgs);
            let redraw = iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ));
            root.as_widget_mut().update(
                tree,
                &redraw,
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                renderer,
                clipboard,
                &mut shell,
                &viewport,
            );
            for m in msgs {
                if let Msg::PasswordChanged(next) = m {
                    *password = next;
                }
            }
        };

        pump(&mut tree, &mut renderer, &mut clipboard, &mut password);

        // Click and type `s3cr3t-pw` into the unfocused `<Input secure>` field.
        let _ = crate::recorder::inject_type_into_task(
            None,
            hub,
            crate::recorder::TypeIntoRequest {
                window_label: Some("main"),
                test_id: "pw-input",
                text: "s3cr3t-pw".to_string(),
                clear: true,
            },
            || Msg::Noop,
        );
        pump(&mut tree, &mut renderer, &mut clipboard, &mut password);
        assert_eq!(password, "s3cr3t-pw");
        assert!(hub.is_focused_input_masked());

        let overlay = hub.live_pointer_overlay();
        let hud_labels: Vec<&str> = overlay
            .recent_keys
            .iter()
            .map(|b| b.label.as_str())
            .collect();
        assert!(hud_labels.contains(&REDACTED_SECRET_INPUT));
        for ch in ["s", "3", "c", "r", "t", "p", "w", "s3cr3t-pw"] {
            assert!(
                !hud_labels.iter().any(|l| l.contains(ch)),
                "Iced key HUD leaked `{ch}` in {hud_labels:?}"
            );
        }

        let trace = hub.export_trace_bundle();
        let trace_json = trace.to_json_string().expect("serialize trace");
        assert!(!trace_json.contains("s3cr3t-pw"));
        for ev in &trace.events {
            if let RecordedInputKind::KeyDown { key, .. } | RecordedInputKind::KeyUp { key } =
                &ev.event
            {
                assert_eq!(key, REDACTED_SECRET_INPUT);
            }
        }
    }
}
