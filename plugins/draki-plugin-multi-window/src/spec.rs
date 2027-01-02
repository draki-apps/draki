use std::collections::HashSet;

use draki_runtime::{PRIMARY_WINDOW_LABEL, WindowOpenOptions};
use serde::{Deserialize, Serialize};

use crate::MultiWindowError;

/// Default maximum number of concurrently open windows (including `"main"`).
pub const DEFAULT_MAX_WINDOWS: usize = 16;

/// Maximum length of a logical window label.
const MAX_LABEL_LEN: usize = 64;

/// Minimum clamped window dimension in logical pixels (prevents sub-pixel 0x0 rounding).
pub const MIN_WINDOW_DIMENSION: f32 = 1.0;

/// Maximum clamped window dimension in logical pixels (prevents swapchain/integer overflow).
pub const MAX_WINDOW_DIMENSION: f32 = 32_768.0;

/// Maximum absolute window coordinate in logical pixels (prevents integer overflow).
pub const MAX_WINDOW_POSITION: f32 = 65_536.0;

/// Maximum sanitized window title length in Unicode scalar values.
pub const MAX_WINDOW_TITLE_CHARS: usize = 512;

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
    pub min_size: Option<(f32, f32)>,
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
            min_size: None,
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
            min_size: opts.min_size,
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

/// Validates and clamps window dimensions into `[MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION]`,
/// respecting an optional `min_size` floor.
pub(crate) fn clamp_dimensions_with_min(
    width: f32,
    height: f32,
    min_size: Option<(f32, f32)>,
) -> Result<(f32, f32), MultiWindowError> {
    validate_dimensions(width, height)?;
    let (floor_w, floor_h) = match min_size {
        Some((mw, mh)) => (
            mw.clamp(MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION),
            mh.clamp(MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION),
        ),
        None => (MIN_WINDOW_DIMENSION, MIN_WINDOW_DIMENSION),
    };
    Ok((
        width.clamp(floor_w, MAX_WINDOW_DIMENSION),
        height.clamp(floor_h, MAX_WINDOW_DIMENSION),
    ))
}

/// Validates that window coordinates are finite.
pub fn validate_position(x: f32, y: f32) -> Result<(), MultiWindowError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(MultiWindowError::InvalidPosition { x, y });
    }
    Ok(())
}

/// Validates and clamps window coordinates into `[-MAX_WINDOW_POSITION, MAX_WINDOW_POSITION]`.
pub(crate) fn clamp_position(x: f32, y: f32) -> Result<(f32, f32), MultiWindowError> {
    validate_position(x, y)?;
    Ok((
        x.clamp(-MAX_WINDOW_POSITION, MAX_WINDOW_POSITION),
        y.clamp(-MAX_WINDOW_POSITION, MAX_WINDOW_POSITION),
    ))
}

/// Sanitizes a window title by replacing control whitespace (`\r`, `\n`, `\t`) with ASCII spaces,
/// stripping NUL/control characters and BiDi directional overrides, and capping length.
pub fn sanitize_window_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_WINDOW_TITLE_CHARS));
    let mut count = 0usize;
    for ch in raw.chars() {
        if count >= MAX_WINDOW_TITLE_CHARS {
            break;
        }
        match ch {
            '\r' | '\n' | '\t' => {
                out.push(' ');
                count += 1;
            }
            c if c.is_control() || is_bidi_control(c) => {}
            c => {
                out.push(c);
                count += 1;
            }
        }
    }
    out
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}'
    )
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

    let (x, y) = match (options.x, options.y) {
        (Some(px), Some(py)) => {
            let (cx, cy) = clamp_position(px, py)?;
            (Some(cx), Some(cy))
        }
        (None, None) => (None, None),
        (Some(_), None) | (None, Some(_)) => return Err(MultiWindowError::IncompletePosition),
    };

    let clamped_min_size = match options.min_size {
        Some((min_w, min_h)) => {
            if !min_w.is_finite() || !min_h.is_finite() || min_w <= 0.0 || min_h <= 0.0 {
                return Err(MultiWindowError::InvalidMinSize {
                    width: min_w,
                    height: min_h,
                });
            }
            Some((
                min_w.clamp(MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION),
                min_h.clamp(MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION),
            ))
        }
        None => None,
    };

    let (width, height) =
        clamp_dimensions_with_min(options.width, options.height, clamped_min_size)?;

    let title = options
        .title
        .as_deref()
        .map(sanitize_window_title)
        .map(|s| s.trim().to_string())
        .filter(|t| !t.is_empty());

    let mut normalized = options.clone();
    normalized.label = label;
    normalized.route = route;
    normalized.width = width;
    normalized.height = height;
    normalized.min_size = clamped_min_size;
    normalized.x = x;
    normalized.y = y;
    normalized.title = title;
    Ok(normalized)
}
