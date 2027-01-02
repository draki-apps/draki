//! Browser popup and `BroadcastChannel` bridge for multi-window web applications.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use draki_runtime::WindowOpenOptions;
use draki_runtime::sync::lock_or_recover;
use serde::{Deserialize, Serialize};

use crate::MultiWindowError;
use crate::spec::{
    WindowMessage, is_reserved_html_target, validate_label, validate_open_options, validate_topic,
};

/// Default maximum number of popup and message records retained per ring buffer in
/// [`WebMultiWindowBridge`].
pub const DEFAULT_WEB_LOG_CAPACITY: usize = 256;

/// Metadata recorded when [`WebMultiWindowBridge::open_popup`] opens a browser popup window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebPopupRecord {
    pub label: String,
    pub url: String,
    pub features: String,
}

#[derive(Debug)]
struct BridgeLog {
    opened_popups: VecDeque<WebPopupRecord>,
    posted_messages: VecDeque<(String, WindowMessage)>,
    focused_labels: VecDeque<String>,
    closed_labels: VecDeque<String>,
    max_entries: usize,
}

impl Default for BridgeLog {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_WEB_LOG_CAPACITY)
    }
}

impl BridgeLog {
    fn with_capacity(max_entries: usize) -> Self {
        let cap = max_entries.max(1);
        Self {
            opened_popups: VecDeque::with_capacity(cap.min(DEFAULT_WEB_LOG_CAPACITY)),
            posted_messages: VecDeque::with_capacity(cap.min(DEFAULT_WEB_LOG_CAPACITY)),
            focused_labels: VecDeque::with_capacity(cap.min(DEFAULT_WEB_LOG_CAPACITY)),
            closed_labels: VecDeque::with_capacity(cap.min(DEFAULT_WEB_LOG_CAPACITY)),
            max_entries: cap,
        }
    }

    fn push_popup(&mut self, record: WebPopupRecord) {
        while self.opened_popups.len() >= self.max_entries {
            self.opened_popups.pop_front();
        }
        self.opened_popups.push_back(record);
    }

    fn push_message(&mut self, channel: String, message: WindowMessage) {
        while self.posted_messages.len() >= self.max_entries {
            self.posted_messages.pop_front();
        }
        self.posted_messages.push_back((channel, message));
    }

    fn push_label(entries: &mut VecDeque<String>, max_entries: usize, label: String) {
        while entries.len() >= max_entries {
            entries.pop_front();
        }
        entries.push_back(label);
    }
}

/// Web bridge opening secondary routes in browser popup windows via
/// `window.open(url, target, features)` and exchanging cross-tab messages over `BroadcastChannel`.
///
/// On `wasm32`, invokes `web_sys::Window::open_with_url_and_target_and_features` and
/// `web_sys::BroadcastChannel::post_message`. On native targets, records opened popups and
/// broadcast payloads in bounded ring buffers for deterministic unit testing.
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

    /// Creates a web multi-window bridge retaining at most `max_entries` (minimum 1) records per
    /// ring buffer (`opened_popups` and `posted_messages`).
    pub fn with_log_capacity(max_entries: usize) -> Self {
        Self {
            channel_name: None,
            log: Arc::new(Mutex::new(BridgeLog::with_capacity(max_entries))),
        }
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
        features.push("noopener".to_string());
        features.push("noreferrer".to_string());
        features.join(",")
    }

    /// Opens a secondary browser popup window for validated `options`.
    ///
    /// On `wasm32`, calls `window.open_with_url_and_target_and_features(url, label, features)`
    /// with `noopener,noreferrer`. Per the HTML specification, `window.open` with `noopener`
    /// returns `null` (`Ok(None)`) even on success, so `Ok(_)` is treated as success.
    pub fn open_popup(
        &self,
        options: &WindowOpenOptions,
    ) -> Result<WebPopupRecord, MultiWindowError> {
        let normalized = validate_open_options(options)?;
        if is_reserved_html_target(&normalized.label) {
            return Err(MultiWindowError::InvalidLabel {
                label: normalized.label,
            });
        }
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
            let _ = window
                .open_with_url_and_target_and_features(&record.url, &record.label, &record.features)
                .map_err(|err| {
                    MultiWindowError::WebBridge(format!("window.open failed: {err:?}"))
                })?;
        }

        {
            let mut guard = lock_or_recover(&self.log);
            guard.push_popup(record.clone());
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
            let mut guard = lock_or_recover(&self.log);
            guard.push_message(channel_name.to_string(), message.clone());
        }
        Ok(())
    }

    /// Returns a snapshot of bounded popup records opened through this bridge.
    pub fn opened_popups(&self) -> Vec<WebPopupRecord> {
        let guard = lock_or_recover(&self.log);
        guard.opened_popups.iter().cloned().collect()
    }

    /// Returns a snapshot of bounded `(channel_name, message)` pairs posted through this bridge.
    pub fn posted_messages(&self) -> Vec<(String, WindowMessage)> {
        let guard = lock_or_recover(&self.log);
        guard.posted_messages.iter().cloned().collect()
    }

    /// Records a focus request for `label` so web hosts can activate an existing popup.
    pub fn focus_popup(&self, label: &str) -> Result<(), MultiWindowError> {
        let label = validate_label(label)?;
        let mut guard = lock_or_recover(&self.log);
        let max_entries = guard.max_entries;
        BridgeLog::push_label(&mut guard.focused_labels, max_entries, label);
        Ok(())
    }

    /// Records a close request for `label` so web hosts can dismiss an existing popup.
    pub fn close_popup(&self, label: &str) -> Result<(), MultiWindowError> {
        let label = validate_label(label)?;
        let mut guard = lock_or_recover(&self.log);
        let max_entries = guard.max_entries;
        BridgeLog::push_label(&mut guard.closed_labels, max_entries, label);
        Ok(())
    }

    /// Returns labels focused through [`WebMultiWindowBridge::focus_popup`].
    pub fn focused_labels(&self) -> Vec<String> {
        let guard = lock_or_recover(&self.log);
        guard.focused_labels.iter().cloned().collect()
    }

    /// Returns labels closed through [`WebMultiWindowBridge::close_popup`].
    pub fn closed_labels(&self) -> Vec<String> {
        let guard = lock_or_recover(&self.log);
        guard.closed_labels.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_web_bridge_mutex_recovers_without_panicking() {
        let bridge = WebMultiWindowBridge::new()
            .with_channel_name("draki:multi-window:poison")
            .unwrap();
        {
            let arc = Arc::clone(&bridge.log);
            let _ = std::thread::spawn(move || {
                let _g = arc.lock().unwrap();
                panic!("poison web bridge log");
            })
            .join();
        }
        assert!(bridge.log.lock().is_err());
        bridge
            .open_popup(&WindowOpenOptions::new("inspector").route("/inspector"))
            .unwrap();
        assert_eq!(bridge.opened_popups().len(), 1);
    }
}
