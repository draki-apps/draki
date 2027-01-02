use std::sync::Arc;

use draki_runtime::{AppHandle, PRIMARY_WINDOW_LABEL, WindowCommand, WindowOpenOptions};

use crate::MultiWindowError;
use crate::PLUGIN_NAME;
use crate::registry::{OpenReservation, WindowRegistry};
use crate::spec::{
    DummyMultiWindowEventListener, MultiWindowEvent, MultiWindowEventListener, WindowInfo,
    WindowMessage, clamp_position, sanitize_window_title, validate_dimensions, validate_label,
    validate_open_options, validate_route, validate_topic,
};

/// Thread-safe controller for opening, navigating, commanding, and messaging multiple windows.
#[derive(Clone)]
pub struct MultiWindowManager {
    handle: AppHandle,
    registry: WindowRegistry,
    listener: Arc<dyn MultiWindowEventListener>,
}

impl std::fmt::Debug for MultiWindowManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MultiWindowManager")
            .field("handle", &self.handle)
            .field("registry", &self.registry)
            .finish_non_exhaustive()
    }
}

impl MultiWindowManager {
    pub fn new(handle: AppHandle, registry: WindowRegistry) -> Self {
        Self::with_listener(handle, registry, Arc::new(DummyMultiWindowEventListener))
    }

    pub(crate) fn with_listener(
        handle: AppHandle,
        registry: WindowRegistry,
        listener: Arc<dyn MultiWindowEventListener>,
    ) -> Self {
        Self {
            handle,
            registry,
            listener,
        }
    }

    pub fn handle(&self) -> &AppHandle {
        &self.handle
    }

    pub fn registry(&self) -> &WindowRegistry {
        &self.registry
    }

    pub fn list(&self) -> Vec<WindowInfo> {
        self.registry.list()
    }

    pub fn get(&self, label: &str) -> Option<WindowInfo> {
        self.registry.get(label)
    }

    pub fn count(&self) -> usize {
        self.registry.len()
    }

    /// Validates `options`, reserves the label in the registry, and dispatches `WindowCommand::Open`.
    ///
    /// When `options.focus_if_exists` is `true` and the window is already open, focuses that window
    /// (and navigates it when `options.route` differs) without creating a duplicate window.
    pub fn open(&self, options: WindowOpenOptions) -> Result<WindowInfo, MultiWindowError> {
        self.open_with_outcome(options).map(|(info, _)| info)
    }

    /// Same as [`Self::open`], also returning `true` when a brand-new window was created and
    /// `false` when an existing window was focused via `focus_if_exists`.
    pub(crate) fn open_with_outcome(
        &self,
        options: WindowOpenOptions,
    ) -> Result<(WindowInfo, bool), MultiWindowError> {
        let normalized = validate_open_options(&options)?;
        match self.registry.reserve_open(&normalized)? {
            OpenReservation::Opened(info) => {
                if let Err(err) = self.handle.open_window(normalized.clone()) {
                    self.registry.rollback_open(&normalized.label);
                    return Err(MultiWindowError::CommandDispatch(err));
                }
                self.listener.on_window_event(&MultiWindowEvent::Opened {
                    label: info.label.clone(),
                    route: info.route.clone(),
                });
                Ok((info, true))
            }
            OpenReservation::FocusExisting { info, navigate_to } => {
                self.handle.window_for(&info.label, WindowCommand::Focus)?;
                if let Some(next_route) = navigate_to {
                    self.handle.navigate_window(&info.label, &next_route)?;
                    let updated = self.registry.update_route(&info.label, &next_route)?;
                    self.listener.on_window_event(&MultiWindowEvent::Navigated {
                        label: updated.label.clone(),
                        route: updated.route.clone(),
                    });
                    return Ok((updated, false));
                }
                Ok((info, false))
            }
        }
    }

    /// Requests closing the window identified by `label`.
    pub fn close(&self, label: &str) -> Result<(), MultiWindowError> {
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::Close)
    }

    /// Requests closing every open secondary window, returning how many close commands were sent.
    pub fn close_all_secondary(&self) -> Result<usize, MultiWindowError> {
        let labels = self.registry.secondary_labels();
        let mut closed = 0usize;
        for label in labels {
            self.dispatch_window_command(&label, WindowCommand::Close)?;
            closed += 1;
        }
        Ok(closed)
    }

    /// Focuses and activates the window identified by `label`.
    pub fn focus(&self, label: &str) -> Result<(), MultiWindowError> {
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::Focus)
    }

    /// Navigates the router of `label` to `route`.
    pub fn navigate(&self, label: &str, route: &str) -> Result<WindowInfo, MultiWindowError> {
        let label = self.require_existing_label(label)?;
        let normalized_route = validate_route(route)?;
        self.handle.navigate_window(&label, &normalized_route)?;
        let updated = self.registry.update_route(&label, &normalized_route)?;
        self.listener.on_window_event(&MultiWindowEvent::Navigated {
            label: updated.label.clone(),
            route: updated.route.clone(),
        });
        Ok(updated)
    }

    /// Updates the sanitized native title of window `label`.
    pub fn set_title(
        &self,
        label: &str,
        title: impl Into<String>,
    ) -> Result<WindowInfo, MultiWindowError> {
        let label = self.require_existing_label(label)?;
        let raw_title = title.into();
        let title = sanitize_window_title(&raw_title);
        self.dispatch_window_command(&label, WindowCommand::SetTitle(title.clone()))?;
        let updated = self.registry.update_title(&label, title.clone())?;
        self.listener
            .on_window_event(&MultiWindowEvent::TitleChanged { label, title });
        Ok(updated)
    }

    /// Resizes window `label` to validated, clamped logical dimensions (respecting `min_size`).
    pub fn set_size(
        &self,
        label: &str,
        width: f32,
        height: f32,
    ) -> Result<WindowInfo, MultiWindowError> {
        validate_dimensions(width, height)?;
        let label = self.require_existing_label(label)?;
        let (width, height) = self.registry.resolve_clamped_size(&label, width, height)?;
        self.dispatch_window_command(&label, WindowCommand::SetSize { width, height })?;
        self.registry.update_size(&label, width, height)
    }

    /// Moves window `label` to validated, clamped screen coordinates.
    pub fn set_position(
        &self,
        label: &str,
        x: f32,
        y: f32,
    ) -> Result<WindowInfo, MultiWindowError> {
        let (x, y) = clamp_position(x, y)?;
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::SetPosition { x, y })?;
        self.registry.update_position(&label, x, y)
    }

    /// Shows or hides window `label`.
    pub fn set_visible(&self, label: &str, visible: bool) -> Result<(), MultiWindowError> {
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::SetVisible(visible))
    }

    /// Sets whether window `label` floats above normal windows.
    pub fn set_always_on_top(
        &self,
        label: &str,
        always_on_top: bool,
    ) -> Result<WindowInfo, MultiWindowError> {
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::SetAlwaysOnTop(always_on_top))?;
        self.registry.update_always_on_top(&label, always_on_top)
    }

    /// Sets native chrome decorations on window `label`.
    pub fn set_decorations(
        &self,
        label: &str,
        decorations: bool,
    ) -> Result<WindowInfo, MultiWindowError> {
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::SetDecorations(decorations))?;
        self.registry.update_decorations(&label, decorations)
    }

    /// Minimizes or restores window `label`.
    pub fn set_minimized(&self, label: &str, minimized: bool) -> Result<(), MultiWindowError> {
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::SetMinimized(minimized))
    }

    /// Maximizes or unmaximizes window `label`.
    pub fn set_maximized(&self, label: &str, maximized: bool) -> Result<(), MultiWindowError> {
        let label = self.require_existing_label(label)?;
        self.dispatch_window_command(&label, WindowCommand::SetMaximized(maximized))
    }

    /// Sends a structured cross-window message to a single existing target window `to`.
    pub fn send_message(
        &self,
        from: impl Into<String>,
        to: &str,
        topic: impl Into<String>,
        payload: impl Into<String>,
    ) -> Result<WindowMessage, MultiWindowError> {
        let from_label = validate_label(&from.into())?;
        let target_label = self.require_existing_label(to)?;
        let clean_topic = validate_topic(&topic.into())?;
        let msg = WindowMessage {
            from: from_label,
            to: Some(target_label),
            topic: clean_topic,
            payload: payload.into(),
        };
        self.emit_window_message(msg)
    }

    /// Broadcasts a structured cross-window message to all open windows.
    pub fn broadcast(
        &self,
        from: impl Into<String>,
        topic: impl Into<String>,
        payload: impl Into<String>,
    ) -> Result<WindowMessage, MultiWindowError> {
        let from_label = validate_label(&from.into())?;
        let clean_topic = validate_topic(&topic.into())?;
        let msg = WindowMessage {
            from: from_label,
            to: None,
            topic: clean_topic,
            payload: payload.into(),
        };
        self.emit_window_message(msg)
    }

    fn emit_window_message(&self, msg: WindowMessage) -> Result<WindowMessage, MultiWindowError> {
        let serialized = serde_json::to_string(&msg)
            .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
        self.handle
            .emit_plugin_event(PLUGIN_NAME, "message", serialized)?;
        self.listener
            .on_window_event(&MultiWindowEvent::Message(msg.clone()));
        Ok(msg)
    }

    fn require_existing_label(&self, raw: &str) -> Result<String, MultiWindowError> {
        let label = validate_label(raw)?;
        if !self.registry.exists(&label) {
            return Err(MultiWindowError::WindowNotFound { label });
        }
        Ok(label)
    }

    fn dispatch_window_command(
        &self,
        label: &str,
        command: WindowCommand,
    ) -> Result<(), MultiWindowError> {
        if label == PRIMARY_WINDOW_LABEL {
            self.handle.window(command)?;
        } else {
            self.handle.window_for(label, command)?;
        }
        Ok(())
    }
}
