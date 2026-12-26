//! Browser popup and `BroadcastChannel` bridge for multi-window web applications.

use std::sync::{Arc, Mutex};

use draki_runtime::WindowOpenOptions;
use serde::{Deserialize, Serialize};

use crate::MultiWindowError;
use crate::spec::{WindowMessage, validate_label, validate_open_options, validate_topic};

/// Metadata recorded when [`WebMultiWindowBridge::open_popup`] opens a browser popup window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebPopupRecord {
    pub label: String,
    pub url: String,
    pub features: String,
}

#[derive(Debug, Default)]
struct BridgeLog {
    opened_popups: Vec<WebPopupRecord>,
    posted_messages: Vec<(String, WindowMessage)>,
}

/// Web bridge opening secondary routes in browser popup windows via
/// `window.open(url, target)` and exchanging cross-tab messages over `BroadcastChannel`.
///
/// On `wasm32`, invokes `web_sys::Window::open_with_url_and_target` and
/// `web_sys::BroadcastChannel::post_message`. On native targets, records every opened popup
/// and broadcast payload deterministically in memory for unit testing.
#[derive(Debug, Clone, Default)]
pub struct WebMultiWindowBridge {
    channel_name: Option<String>,
    log: Arc<Mutex<BridgeLog>>,
}

impl WebMultiWindowBridge {
    /// Creates a web multi-window bridge without a cross-tab `BroadcastChannel`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configures the `BroadcastChannel` name used for cross-tab [`WindowMessage`] delivery.
    pub fn with_channel_name(
        mut self,
        channel_name: impl Into<String>,
    ) -> Result<Self, MultiWindowError> {
        let raw = channel_name.into();
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed != raw || trimmed.chars().any(char::is_control) {
            return Err(MultiWindowError::WebBridge(format!(
                "invalid BroadcastChannel name `{raw}`"
            )));
        }
        self.channel_name = Some(raw);
        Ok(self)
    }

    /// Returns the configured `BroadcastChannel` name, if any.
    pub fn channel_name(&self) -> Option<&str> {
        self.channel_name.as_deref()
    }

    /// Formats validated [`WindowOpenOptions`] into a browser `window.open` feature string.
    pub fn format_window_features(options: &WindowOpenOptions) -> String {
        let mut features = vec![
            format!("width={}", options.width.round() as i32),
            format!("height={}", options.height.round() as i32),
            format!("resizable={}", if options.resizable { "yes" } else { "no" }),
            "popup=yes".to_string(),
        ];
        if let (Some(x), Some(y)) = (options.x, options.y) {
            features.push(format!("left={}", x.round() as i32));
            features.push(format!("top={}", y.round() as i32));
        }
        features.join(",")
    }

    /// Opens a secondary browser popup window for validated `options`.
    ///
    /// On `wasm32`, calls `window.open_with_url_and_target(url, label)`.
    pub fn open_popup(
        &self,
        options: &WindowOpenOptions,
    ) -> Result<WebPopupRecord, MultiWindowError> {
        let normalized = validate_open_options(options)?;
        let features = Self::format_window_features(&normalized);
        let record = WebPopupRecord {
            label: normalized.label.clone(),
            url: normalized.route.clone(),
            features,
        };

        #[cfg(target_arch = "wasm32")]
        {
            let window = web_sys::window().ok_or_else(|| {
                MultiWindowError::WebBridge("browser window is unavailable".to_string())
            })?;
            let opened = window
                .open_with_url_and_target_and_features(
                    &record.url,
                    &record.label,
                    &record.features,
                )
                .map_err(|err| {
                    MultiWindowError::WebBridge(format!("window.open failed: {err:?}"))
                })?;
            if opened.is_none() {
                return Err(MultiWindowError::WebBridge(format!(
                    "browser blocked popup window `{}`",
                    record.label
                )));
            }
        }

        {
            let mut guard = self
                .log
                .lock()
                .expect("web multi-window bridge mutex poisoned");
            guard.opened_popups.push(record.clone());
        }
        Ok(record)
    }

    /// Posts a validated cross-window [`WindowMessage`] over the configured `BroadcastChannel`.
    pub fn post_message(&self, message: &WindowMessage) -> Result<(), MultiWindowError> {
        validate_label(&message.from)?;
        if let Some(target) = &message.to {
            validate_label(target)?;
        }
        validate_topic(&message.topic)?;

        let channel_name = self.channel_name.as_deref().ok_or_else(|| {
            MultiWindowError::WebBridge("BroadcastChannel name is not configured".to_string())
        })?;
        let serialized = serde_json::to_string(message)
            .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;

        #[cfg(target_arch = "wasm32")]
        {
            let channel = web_sys::BroadcastChannel::new(channel_name).map_err(|err| {
                MultiWindowError::WebBridge(format!("BroadcastChannel::new failed: {err:?}"))
            })?;
            let result = channel
                .post_message(&wasm_bindgen::JsValue::from_str(&serialized))
                .map_err(|err| {
                    MultiWindowError::WebBridge(format!(
                        "BroadcastChannel::post_message failed: {err:?}"
                    ))
                });
            channel.close();
            result?;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = serialized;

        {
            let mut guard = self
                .log
                .lock()
                .expect("web multi-window bridge mutex poisoned");
            guard
                .posted_messages
                .push((channel_name.to_string(), message.clone()));
        }
        Ok(())
    }

    /// Returns a snapshot of all popup records opened through this bridge.
    pub fn opened_popups(&self) -> Vec<WebPopupRecord> {
        let guard = self
            .log
            .lock()
            .expect("web multi-window bridge mutex poisoned");
        guard.opened_popups.clone()
    }

    /// Returns a snapshot of `(channel_name, message)` pairs posted through this bridge.
    pub fn posted_messages(&self) -> Vec<(String, WindowMessage)> {
        let guard = self
            .log
            .lock()
            .expect("web multi-window bridge mutex poisoned");
        guard.posted_messages.clone()
    }
}
