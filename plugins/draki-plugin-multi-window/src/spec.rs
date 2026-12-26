use std::collections::HashSet;

use draki_runtime::{PRIMARY_WINDOW_LABEL, WindowOpenOptions};
use serde::{Deserialize, Serialize};

use crate::MultiWindowError;

/// Default maximum number of concurrently open windows (including `"main"`).
pub const DEFAULT_MAX_WINDOWS: usize = 16;

/// Maximum length of a logical window label.
const MAX_LABEL_LEN: usize = 64;

/// Application exit behavior when windows are closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClosePolicy {
    /// Closing `"main"` closes all secondary windows and exits the application.
    #[default]
    ExitOnPrimaryClose,
    /// The application stays alive while any window remains open and exits when the last closes.
    ExitWhenAllClosed,
    /// Closing all windows keeps the process running (e.g. menu bar / tray daemon apps).
    KeepAlive,
}

/// Configuration for [`crate::MultiWindowPlugin`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiWindowConfig {
    #[serde(default = "default_max_windows")]
    pub max_windows: usize,
    #[serde(default)]
    pub close_policy: ClosePolicy,
    #[serde(default)]
    pub initial_windows: Vec<WindowOpenOptions>,
}

fn default_max_windows() -> usize {
    DEFAULT_MAX_WINDOWS
}

impl Default for MultiWindowConfig {
    fn default() -> Self {
        Self {
            max_windows: DEFAULT_MAX_WINDOWS,
            close_policy: ClosePolicy::ExitOnPrimaryClose,
            initial_windows: Vec::new(),
        }
    }
}

impl MultiWindowConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_max_windows(mut self, max_windows: usize) -> Self {
        self.max_windows = max_windows;
        self
    }

    pub fn with_close_policy(mut self, close_policy: ClosePolicy) -> Self {
        self.close_policy = close_policy;
        self
    }

    pub fn with_initial_window(mut self, window: WindowOpenOptions) -> Self {
        self.initial_windows.push(window);
        self
    }

    /// Validates limits, unique labels, and every configured initial secondary window.
    pub fn validate(&self) -> Result<(), MultiWindowError> {
        if self.max_windows == 0 {
            return Err(MultiWindowError::InvalidMaxWindows {
                max: self.max_windows,
            });
        }
        if 1 + self.initial_windows.len() > self.max_windows {
            return Err(MultiWindowError::MaxWindowsReached {
                max: self.max_windows,
            });
        }
        let mut seen = HashSet::new();
        for opts in &self.initial_windows {
            let normalized = validate_open_options(opts)?;
            if !seen.insert(normalized.label.clone()) {
                return Err(MultiWindowError::DuplicateWindow {
                    label: normalized.label,
                });
            }
        }
        Ok(())
    }
}

/// Live metadata snapshot tracked for an open application window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub label: String,
    pub route: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    pub is_primary: bool,
    pub focused: bool,
    pub ready: bool,
    pub decorations: bool,
    pub resizable: bool,
    pub always_on_top: bool,
}

impl WindowInfo {
    pub(crate) fn primary() -> Self {
        Self {
            label: PRIMARY_WINDOW_LABEL.to_string(),
            route: "/".to_string(),
            title: None,
            width: 1280.0,
            height: 820.0,
            x: None,
            y: None,
            is_primary: true,
            focused: true,
            ready: false,
            decorations: true,
            resizable: true,
            always_on_top: false,
        }
    }

    pub(crate) fn from_open_options(opts: &WindowOpenOptions) -> Self {
        Self {
            label: opts.label.clone(),
            route: opts.route.clone(),
            title: opts.title.clone(),
            width: opts.width,
            height: opts.height,
            x: opts.x,
            y: opts.y,
            is_primary: false,
            focused: false,
            ready: false,
            decorations: opts.decorations,
            resizable: opts.resizable,
            always_on_top: opts.always_on_top,
        }
    }
}

/// Cross-window message routed through [`crate::MultiWindowPlugin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowMessage {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub topic: String,
    pub payload: String,
}

/// Lifecycle and messaging events emitted to [`MultiWindowEventListener`] observers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MultiWindowEvent {
    Opened { label: String, route: String },
    Ready { label: String },
    Closed { label: String },
    Focused { label: String },
    Navigated { label: String, route: String },
    TitleChanged { label: String, title: String },
    Message(WindowMessage),
}

/// Observer interface notified whenever multi-window lifecycle or messaging events occur.
pub trait MultiWindowEventListener: Send + Sync {
    fn on_window_event(&self, event: &MultiWindowEvent);
}

/// Null Object implementation of [`MultiWindowEventListener`] that ignores all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyMultiWindowEventListener;

impl MultiWindowEventListener for DummyMultiWindowEventListener {
    fn on_window_event(&self, _event: &MultiWindowEvent) {}
}

/// Validates any logical window label (including `"main"`).
pub fn validate_label(raw: &str) -> Result<String, MultiWindowError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_LABEL_LEN
        || trimmed != raw
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        return Err(MultiWindowError::InvalidLabel {
            label: raw.to_string(),
        });
    }
    Ok(trimmed.to_string())
}

/// Returns `true` if `label` matches a reserved HTML browsing-context target keyword
/// (`_blank`, `_self`, `_parent`, `_top`) case-insensitively.
pub(crate) fn is_reserved_html_target(label: &str) -> bool {
    matches!(
        label.to_ascii_lowercase().as_str(),
        "_blank" | "_self" | "_parent" | "_top"
    )
}

/// Validates a secondary window label, rejecting the reserved `"main"` label and reserved HTML
/// browsing-context target keywords (`_blank`, `_self`, `_parent`, `_top`).
pub fn validate_secondary_label(raw: &str) -> Result<String, MultiWindowError> {
    let label = validate_label(raw)?;
    if label == PRIMARY_WINDOW_LABEL {
        return Err(MultiWindowError::ReservedPrimaryLabel);
    }
    if is_reserved_html_target(&label) {
        return Err(MultiWindowError::InvalidLabel { label });
    }
    Ok(label)
}

/// Validates a route URL passed to window opening or navigation.
///
/// Rejects protocol-relative paths (`//...`), backslash-prefixed or backslash-containing paths
/// (`/\...`, `...\\...`), and any ASCII control characters (`\r`, `\n`, `\t`, NUL, etc.).
pub fn validate_route(raw: &str) -> Result<String, MultiWindowError> {
    if raw.chars().any(char::is_control) {
        return Err(MultiWindowError::InvalidRoute {
            route: raw.to_string(),
        });
    }
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with('/')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/\\")
        || trimmed.contains('\\')
    {
        return Err(MultiWindowError::InvalidRoute {
            route: raw.to_string(),
        });
    }
    Ok(trimmed.to_string())
}

/// Validates that window width and height are finite and strictly positive.
pub fn validate_dimensions(width: f32, height: f32) -> Result<(), MultiWindowError> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(MultiWindowError::InvalidDimensions { width, height });
    }
    Ok(())
}

/// Validates that window coordinates are finite.
pub fn validate_position(x: f32, y: f32) -> Result<(), MultiWindowError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(MultiWindowError::InvalidPosition { x, y });
    }
    Ok(())
}

/// Validates a cross-window message topic.
pub fn validate_topic(raw: &str) -> Result<String, MultiWindowError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(MultiWindowError::InvalidTopic {
            topic: raw.to_string(),
        });
    }
    Ok(trimmed.to_string())
}

/// Validates and normalizes [`WindowOpenOptions`] for opening a secondary window.
pub fn validate_open_options(
    options: &WindowOpenOptions,
) -> Result<WindowOpenOptions, MultiWindowError> {
    let label = validate_secondary_label(&options.label)?;
    let route = validate_route(&options.route)?;
    validate_dimensions(options.width, options.height)?;

    match (options.x, options.y) {
        (Some(x), Some(y)) => validate_position(x, y)?,
        (None, None) => {}
        (Some(_), None) | (None, Some(_)) => return Err(MultiWindowError::IncompletePosition),
    }

    if let Some((min_w, min_h)) = options.min_size
        && (!min_w.is_finite() || !min_h.is_finite() || min_w <= 0.0 || min_h <= 0.0)
    {
        return Err(MultiWindowError::InvalidMinSize {
            width: min_w,
            height: min_h,
        });
    }

    let title = options
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string);

    let mut normalized = options.clone();
    normalized.label = label;
    normalized.route = route;
    normalized.title = title;
    Ok(normalized)
}
