//! Cross-platform notification plugin for Draki desktop and WASM applications.

mod backend;

use draki_runtime::{BootContext, DrakiPlugin, EngineKind, SystemEvent, TargetPlatform};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use backend::{
    DEFAULT_WEB_DELIVERED_CAPACITY, MockIoNotificationBackend, NativeNotificationBackend,
    NotificationBackend, WebNotificationBackend,
};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "notification";

/// Maximum permitted raw JSON payload byte length for `"notification"` plugin events (64 KiB).
pub const MAX_NOTIFICATION_EVENT_BYTES: usize = 64 * 1024;

/// Maximum permitted byte length for a notification title.
pub const MAX_NOTIFICATION_TITLE_BYTES: usize = 512;

/// Maximum permitted byte length for a notification subtitle.
pub const MAX_NOTIFICATION_SUBTITLE_BYTES: usize = 512;

/// Maximum permitted byte length for a notification body.
pub const MAX_NOTIFICATION_BODY_BYTES: usize = 4096;

/// Maximum permitted byte length for a notification sound identifier.
pub const MAX_NOTIFICATION_SOUND_BYTES: usize = 256;

/// Typed errors returned by notification validation, payload parsing, and delivery.
#[derive(Debug, Error)]
pub enum NotificationError {
    #[error("notification title must not be empty")]
    EmptyTitle,

    #[error("failed to deliver notification: {0}")]
    DeliveryFailed(String),

    #[error("notifications are not supported by the active platform backend")]
    UnsupportedPlatform,

    #[error("invalid notification event payload: {0}")]
    InvalidPayload(String),
}

/// Sanitizes a single-line or body notification field by rejecting NUL bytes, enforcing `max_bytes`,
/// collapsing line breaks (`\r\n`, `\r`, `\n`, `\t`, U+2028, U+2029) into single spaces, and
/// stripping all remaining C0/C1 control characters (including ANSI escapes).
pub fn sanitize_notification_text(
    field_name: &str,
    raw: &str,
    max_bytes: usize,
) -> Result<String, NotificationError> {
    if raw.contains('\0') {
        return Err(NotificationError::InvalidPayload(format!(
            "notification {field_name} must not contain NUL bytes"
        )));
    }
    if raw.len() > max_bytes {
        return Err(NotificationError::InvalidPayload(format!(
            "notification {field_name} exceeds maximum length ({} > {max_bytes} bytes)",
            raw.len()
        )));
    }

    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push(' ');
            }
            '\n' | '\t' | '\u{2028}' | '\u{2029}' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    Ok(out)
}

fn sanitize_notification_sound(raw: &str) -> Result<String, NotificationError> {
    let cleaned = sanitize_notification_text("sound", raw, MAX_NOTIFICATION_SOUND_BYTES)?;
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err(NotificationError::InvalidPayload(
            "notification sound identifier must not be empty".to_string(),
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err(NotificationError::InvalidPayload(
            "notification sound identifier must not contain path separators or `..`".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Priority level hinted to the host OS notification daemon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationUrgency {
    Low,
    #[default]
    Normal,
    Critical,
}

/// Validated notification delivery payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRequest {
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sound: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timeout_ms: Option<u32>,
    #[serde(default)]
    urgency: NotificationUrgency,
}

impl NotificationRequest {
    /// Starts a builder for constructing a validated [`NotificationRequest`].
    pub fn builder(title: impl Into<String>) -> NotificationRequestBuilder {
        NotificationRequestBuilder {
            title: title.into(),
            body: None,
            subtitle: None,
            sound: None,
            timeout_ms: None,
            urgency: NotificationUrgency::Normal,
        }
    }

    /// Parses, bounds-checks, and sanitizes a JSON-encoded [`NotificationRequest`] payload.
    pub fn from_json(raw: &str) -> Result<Self, NotificationError> {
        if raw.len() > MAX_NOTIFICATION_EVENT_BYTES {
            return Err(NotificationError::InvalidPayload(format!(
                "notification event payload exceeds maximum length ({} > {MAX_NOTIFICATION_EVENT_BYTES} bytes)",
                raw.len()
            )));
        }
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|err| NotificationError::InvalidPayload(err.to_string()))?;
        parsed.sanitized()
    }

    /// Returns a validated and control-character-sanitized copy of this request.
    pub fn sanitized(&self) -> Result<Self, NotificationError> {
        let title = sanitize_notification_text("title", &self.title, MAX_NOTIFICATION_TITLE_BYTES)?;
        if title.trim().is_empty() {
            return Err(NotificationError::EmptyTitle);
        }

        let body = match &self.body {
            Some(raw) => Some(sanitize_notification_text(
                "body",
                raw,
                MAX_NOTIFICATION_BODY_BYTES,
            )?),
            None => None,
        };
        let subtitle = match &self.subtitle {
            Some(raw) => Some(sanitize_notification_text(
                "subtitle",
                raw,
                MAX_NOTIFICATION_SUBTITLE_BYTES,
            )?),
            None => None,
        };
        let sound = match &self.sound {
            Some(raw) => Some(sanitize_notification_sound(raw)?),
            None => None,
        };

        Ok(Self {
            title,
            body,
            subtitle,
            sound,
            timeout_ms: self.timeout_ms,
            urgency: self.urgency,
        })
    }

    /// Ensures the notification satisfies all invariants (bounds, zero NULs, non-empty title).
    pub fn validate(&self) -> Result<(), NotificationError> {
        self.sanitized().map(|_| ())
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn body(&self) -> Option<&str> {
        self.body.as_deref()
    }

    pub fn subtitle(&self) -> Option<&str> {
        self.subtitle.as_deref()
    }

    pub fn sound(&self) -> Option<&str> {
        self.sound.as_deref()
    }

    pub fn timeout_ms(&self) -> Option<u32> {
        self.timeout_ms
    }

    pub fn urgency(&self) -> NotificationUrgency {
        self.urgency
    }
}

/// Builder for [`NotificationRequest`].
#[derive(Debug, Clone)]
pub struct NotificationRequestBuilder {
    title: String,
    body: Option<String>,
    subtitle: Option<String>,
    sound: Option<String>,
    timeout_ms: Option<u32>,
    urgency: NotificationUrgency,
}

impl NotificationRequestBuilder {
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn sound(mut self, sound: impl Into<String>) -> Self {
        self.sound = Some(sound.into());
        self
    }

    pub fn timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    pub fn urgency(mut self, urgency: NotificationUrgency) -> Self {
        self.urgency = urgency;
        self
    }

    /// Validates, sanitizes control characters/newlines, and returns a [`NotificationRequest`].
    pub fn build(self) -> Result<NotificationRequest, NotificationError> {
        let req = NotificationRequest {
            title: self.title,
            body: self.body,
            subtitle: self.subtitle,
            sound: self.sound,
            timeout_ms: self.timeout_ms,
            urgency: self.urgency,
        };
        req.sanitized()
    }
}

/// Draki plugin delivering system notifications directly or via `"notification"` plugin events.
pub struct NotificationPlugin<B: NotificationBackend = NativeNotificationBackend> {
    backend: std::sync::Arc<B>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: draki_runtime::PluginTaskWorker,
}

impl NotificationPlugin<NativeNotificationBackend> {
    /// Creates a notification plugin using the native OS backend.
    ///
    /// When `draki_runtime::mock_io::global_hub()` is active (e.g. `DRAKI_MOCK_IO=1`), the
    /// native backend routes through [`MockIoNotificationBackend`] instead of the OS.
    pub fn new() -> Self {
        Self::with_backend(NativeNotificationBackend::new())
    }
}

impl NotificationPlugin<WebNotificationBackend> {
    /// Creates a notification plugin using [`WebNotificationBackend`] for Web/DOM targets.
    pub fn web() -> Self {
        Self::with_backend(WebNotificationBackend::new())
    }
}

impl<B: NotificationBackend> NotificationPlugin<B> {
    /// Creates a notification plugin using a custom [`NotificationBackend`].
    pub fn with_backend(backend: B) -> Self {
        Self {
            backend: std::sync::Arc::new(backend),
            #[cfg(not(target_arch = "wasm32"))]
            worker: draki_runtime::PluginTaskWorker::new(PLUGIN_NAME),
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Validates, sanitizes, and sends a notification through the configured backend.
    pub fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        let clean = request.sanitized()?;
        self.backend.send(&clean)
    }
}

impl Default for NotificationPlugin<NativeNotificationBackend> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: NotificationBackend + 'static> DrakiPlugin for NotificationPlugin<B> {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.backend.supported_engines()
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        #[cfg(not(target_arch = "wasm32"))]
        self.worker.stop();
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME || plugin_event.kind != "send" {
            return;
        }

        if plugin_event.payload.len() > MAX_NOTIFICATION_EVENT_BYTES {
            let err = NotificationError::InvalidPayload(format!(
                "notification event payload exceeds maximum length ({} > {MAX_NOTIFICATION_EVENT_BYTES} bytes)",
                plugin_event.payload.len()
            ));
            let fail_payload = serde_json::json!({ "error": err.to_string() }).to_string();
            #[cfg(not(target_arch = "wasm32"))]
            {
                let handle = ctx.handle().clone();
                if let Err(submit_err) = self.worker.submit(move || {
                    let _ = handle.emit_plugin_event(PLUGIN_NAME, "failed", fail_payload);
                }) {
                    let fallback =
                        serde_json::json!({ "error": submit_err.to_string() }).to_string();
                    let _ = ctx
                        .handle()
                        .emit_plugin_event(PLUGIN_NAME, "failed", fallback);
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "failed", fail_payload);
            }
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = std::sync::Arc::clone(&self.backend);
            let payload = plugin_event.payload.clone();
            let handle = ctx.handle().clone();
            if let Err(err) = self.worker.submit(move || {
                deliver_notification_payload(&*backend, &payload, &handle);
            }) {
                let fail_payload = serde_json::json!({ "error": err.to_string() }).to_string();
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "failed", fail_payload);
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            deliver_notification_payload(&*self.backend, &plugin_event.payload, ctx.handle());
        }
    }
}

fn deliver_notification_payload<B: NotificationBackend>(
    backend: &B,
    raw_payload: &str,
    handle: &draki_runtime::AppHandle,
) {
    let outcome = NotificationRequest::from_json(raw_payload)
        .and_then(|req| backend.send(&req).map(|()| req));

    match outcome {
        Ok(req) => {
            let payload = serde_json::json!({ "title": req.title() }).to_string();
            let _ = handle.emit_plugin_event(PLUGIN_NAME, "delivered", payload);
        }
        Err(err) => {
            let payload = serde_json::json!({ "error": err.to_string() }).to_string();
            let _ = handle.emit_plugin_event(PLUGIN_NAME, "failed", payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::{
        ALL_ENGINES, ALL_TARGETS, AppCommand, AppLifecycle, DESKTOP_ENGINES, DESKTOP_TARGETS,
        EngineKind, PluginEvent, lock_or_recover,
    };
    use std::sync::{Arc, Mutex};

    struct MockNotificationBackend {
        delivered: Arc<Mutex<Vec<NotificationRequest>>>,
        fail_message: Option<String>,
    }

    impl MockNotificationBackend {
        fn ok() -> Self {
            Self {
                delivered: Arc::new(Mutex::new(Vec::new())),
                fail_message: None,
            }
        }

        fn failing(msg: &str) -> Self {
            Self {
                delivered: Arc::new(Mutex::new(Vec::new())),
                fail_message: Some(msg.to_string()),
            }
        }
    }

    impl NotificationBackend for MockNotificationBackend {
        fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
            if let Some(msg) = &self.fail_message {
                return Err(NotificationError::DeliveryFailed(msg.clone()));
            }
            lock_or_recover(&self.delivered).push(request.clone());
            Ok(())
        }
    }

    #[test]
    fn builder_and_json_validation_handle_empty_titles_optional_fields_and_invalid_urgency() {
        assert!(matches!(
            NotificationRequest::builder("").build(),
            Err(NotificationError::EmptyTitle)
        ));
        assert!(matches!(
            NotificationRequest::builder("   \t\n  ").build(),
            Err(NotificationError::EmptyTitle)
        ));
        assert!(matches!(
            NotificationRequest::builder("\x07\x1b").build(),
            Err(NotificationError::EmptyTitle)
        ));

        let minimal = NotificationRequest::builder("Minimal")
            .build()
            .expect("title-only notification must build");
        assert_eq!(minimal.title(), "Minimal");
        assert_eq!(minimal.body(), None);
        assert_eq!(minimal.subtitle(), None);
        assert_eq!(minimal.sound(), None);
        assert_eq!(minimal.timeout_ms(), None);
        assert_eq!(minimal.urgency(), NotificationUrgency::Normal);

        let from_minimal_json = NotificationRequest::from_json(r#"{"title":"From JSON"}"#)
            .expect("minimal JSON payload must parse with default optional fields");
        assert_eq!(from_minimal_json.title(), "From JSON");
        assert_eq!(from_minimal_json.body(), None);
        assert_eq!(from_minimal_json.urgency(), NotificationUrgency::Normal);

        assert!(matches!(
            NotificationRequest::from_json(r#"{"title":"Bad","urgency":"extreme"}"#),
            Err(NotificationError::InvalidPayload(_))
        ));

        let req = NotificationRequest::builder("Build Complete")
            .body("All targets compiled cleanly.")
            .subtitle("Draki CLI")
            .sound("Ping")
            .timeout_ms(5000)
            .urgency(NotificationUrgency::Critical)
            .build()
            .expect("valid notification request must build");

        assert_eq!(req.title(), "Build Complete");
        assert_eq!(req.body(), Some("All targets compiled cleanly."));
        assert_eq!(req.subtitle(), Some("Draki CLI"));
        assert_eq!(req.sound(), Some("Ping"));
        assert_eq!(req.timeout_ms(), Some(5000));
        assert_eq!(req.urgency(), NotificationUrgency::Critical);
    }

    #[test]
    fn sanitizes_control_chars_and_newlines_and_enforces_field_and_event_bounds() {
        let req = NotificationRequest::builder("Build\r\nAlert\x1b[31m\tNow")
            .subtitle("Workspace\nSub\x07title")
            .body("Line1\r\nLine2\rLine3\u{2028}Line4\x08!")
            .sound("  Ping\t ")
            .build()
            .expect("control chars and newlines must be sanitized cleanly");
        assert_eq!(req.title(), "Build Alert[31m Now");
        assert_eq!(req.subtitle(), Some("Workspace Subtitle"));
        assert_eq!(req.body(), Some("Line1 Line2 Line3 Line4!"));
        assert_eq!(req.sound(), Some("Ping"));

        // Bypassing builder via raw serde deserialization is still sanitized before reaching backends.
        let raw_deser: NotificationRequest = serde_json::from_str(
            r#"{"title":"Header\nInjected\u001b","body":"Body\r\nLine2\u0007","subtitle":"Sub\t1"}"#,
        )
        .expect("raw serde parse");
        let backend = Arc::new(MockNotificationBackend::ok());
        let plugin = NotificationPlugin::with_backend(Arc::clone(&backend));
        plugin
            .send(&raw_deser)
            .expect("plugin.send sanitizes raw struct");
        let delivered = lock_or_recover(&backend.delivered);
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].title(), "Header Injected");
        assert_eq!(delivered[0].body(), Some("Body Line2"));
        assert_eq!(delivered[0].subtitle(), Some("Sub 1"));
        drop(delivered);

        // NUL bytes in any field must be rejected.
        assert!(matches!(
            NotificationRequest::builder("Bad\0Title").build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("NUL")
        ));
        assert!(matches!(
            NotificationRequest::builder("Ok").body("Bad\0Body").build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("NUL")
        ));
        assert!(matches!(
            NotificationRequest::builder("Ok")
                .subtitle("Bad\0Sub")
                .build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("NUL")
        ));
        assert!(matches!(
            NotificationRequest::builder("Ok").sound("Bad\0Sound").build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("NUL")
        ));

        // Sound traversal / empty sound identifiers must be rejected.
        for bad_sound in ["", "   ", "../alert.wav", "sounds/ping", r"sounds\ping"] {
            assert!(
                matches!(
                    NotificationRequest::builder("Ok").sound(bad_sound).build(),
                    Err(NotificationError::InvalidPayload(_))
                ),
                "bad sound `{bad_sound}` must fail validation"
            );
        }

        // Field and event byte bounds must be enforced.
        assert!(matches!(
            NotificationRequest::builder("T".repeat(MAX_NOTIFICATION_TITLE_BYTES + 1)).build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("title exceeds maximum length")
        ));
        assert!(matches!(
            NotificationRequest::builder("Ok")
                .subtitle("S".repeat(MAX_NOTIFICATION_SUBTITLE_BYTES + 1))
                .build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("subtitle exceeds maximum length")
        ));
        assert!(matches!(
            NotificationRequest::builder("Ok")
                .body("B".repeat(MAX_NOTIFICATION_BODY_BYTES + 1))
                .build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("body exceeds maximum length")
        ));
        assert!(matches!(
            NotificationRequest::builder("Ok")
                .sound("P".repeat(MAX_NOTIFICATION_SOUND_BYTES + 1))
                .build(),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("sound exceeds maximum length")
        ));
        let oversized_json = format!(
            r#"{{"title":"Ok","body":"{}"}}"#,
            "x".repeat(MAX_NOTIFICATION_EVENT_BYTES)
        );
        assert!(matches!(
            NotificationRequest::from_json(&oversized_json),
            Err(NotificationError::InvalidPayload(ref msg)) if msg.contains("event payload exceeds maximum length")
        ));
    }

    #[test]
    fn delivers_via_direct_send_and_handles_valid_malformed_and_loopback_plugin_events() {
        let backend = Arc::new(MockNotificationBackend::ok());
        let delivered = Arc::clone(&backend.delivered);

        let plugin = NotificationPlugin::with_backend(Arc::clone(&backend));
        let direct_req = NotificationRequest::builder("Direct Alert")
            .body("Sent synchronously")
            .build()
            .unwrap();
        plugin.send(&direct_req).unwrap();

        // Bypassing builder via serde deserialization with blank title must still be rejected
        // by `send()` without calling the backend.
        let invalid_deserialized: NotificationRequest =
            serde_json::from_str(r#"{"title":"   "}"#).unwrap();
        assert!(matches!(
            plugin.send(&invalid_deserialized),
            Err(NotificationError::EmptyTitle)
        ));

        // Verify registration succeeds across every target platform (desktop + WASM).
        for target in [
            TargetPlatform::Macos,
            TargetPlatform::Linux,
            TargetPlatform::Windows,
        ] {
            let mut target_host = AppLifecycle::with_target_and_capacity(
                "DesktopNotify",
                "dev.draki.notify.desktop",
                EngineKind::Gpui,
                target,
                4,
            );
            target_host
                .register_plugin(NotificationPlugin::with_backend(Arc::new(
                    MockNotificationBackend::ok(),
                )))
                .unwrap_or_else(|err| panic!("notification plugin must support {target}: {err}"));
        }

        let mut host = AppLifecycle::with_target_and_capacity(
            "NotifyApp",
            "dev.draki.notify",
            EngineKind::Iced,
            TargetPlatform::Wasm,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("notification plugin must support WASM targets");
        host.boot().unwrap();

        // 1. Valid JSON event payload triggers delivery and emits "delivered".
        let event_req = NotificationRequest::builder("Event Alert")
            .body("Dispatched via bus")
            .urgency(NotificationUrgency::Low)
            .build()
            .unwrap();
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "send",
            serde_json::to_string(&event_req).unwrap(),
        )));

        // 2. Malformed JSON payload emits "failed" without panicking.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "send",
            "{not valid json",
        )));

        // 3. Valid JSON with blank title is rejected and emits "failed".
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "send",
            r#"{"title": "   "}"#,
        )));

        // 4. Non-"send" notification events must not recurse or emit anything.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "delivered",
            r#"{"title": "Loopback"}"#,
        )));

        // 5. Unrelated plugin event is ignored.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other-plugin",
            "send",
            r#"{"title": "Ignored"}"#,
        )));

        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected delivered event")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "delivered");
                let body: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(body, serde_json::json!({ "title": "Event Alert" }));
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected malformed-json failure")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "failed");
                let body: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                let msg = body["error"]
                    .as_str()
                    .expect("error string must be present");
                assert!(msg.contains("invalid notification event payload"));
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected empty-title failure")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "failed");
                let body: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(
                    body["error"].as_str(),
                    Some("notification title must not be empty")
                );
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        let sent = lock_or_recover(&delivered).clone();
        assert_eq!(sent, vec![direct_req, event_req]);

        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "loopback and unrelated plugin events must not produce notification commands"
        );
    }

    #[test]
    fn propagates_backend_delivery_failure_both_directly_and_through_event_bus() {
        let backend = Arc::new(MockNotificationBackend::failing("dbus unavailable"));
        let plugin = NotificationPlugin::with_backend(backend);
        let req = NotificationRequest::builder("Alert").build().unwrap();

        let err = plugin.send(&req).expect_err("backend error must propagate");
        assert!(matches!(
            err,
            NotificationError::DeliveryFailed(ref msg) if msg == "dbus unavailable"
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "FailNotify",
            "dev.draki.failnotify",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "send",
            serde_json::to_string(&req).unwrap(),
        )));

        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected failed bus event")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "failed");
                let body: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                let msg = body["error"].as_str().expect("error field must be string");
                assert!(msg.contains("dbus unavailable"));
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
    }

    #[test]
    fn web_notification_backend_delivers_and_registers_on_web_engine() {
        let plugin = NotificationPlugin::web();
        assert_eq!(plugin.supported_engines(), ALL_ENGINES);
        assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
        assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

        let req = NotificationRequest::builder("Deploy Ready")
            .body("Web bundle built cleanly")
            .build()
            .unwrap();
        plugin.send(&req).unwrap();
        assert_eq!(plugin.backend().delivered(), vec![req]);

        plugin.backend().clear_delivered();
        assert!(plugin.backend().delivered().is_empty());

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebNotify",
            "dev.draki.webnotify",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        host.register_plugin(plugin)
            .expect("notification plugin must support EngineKind::Gpui + TargetPlatform::Wasm");
        host.boot().unwrap();
    }

    #[test]
    fn web_notification_bounds_delivered_history_and_native_backend_is_desktop_only() {
        let backend = WebNotificationBackend::with_capacity(2);
        for idx in 1..=4 {
            let req = NotificationRequest::builder(format!("Alert {idx}"))
                .build()
                .unwrap();
            backend.send(&req).unwrap();
        }
        let titles: Vec<String> = backend
            .delivered()
            .into_iter()
            .map(|r| r.title().to_string())
            .collect();
        assert_eq!(titles, vec!["Alert 3", "Alert 4"]);

        let cap_one = WebNotificationBackend::with_capacity(0);
        cap_one
            .send(&NotificationRequest::builder("First").build().unwrap())
            .unwrap();
        cap_one
            .send(&NotificationRequest::builder("Second").build().unwrap())
            .unwrap();
        assert_eq!(
            cap_one
                .delivered()
                .into_iter()
                .map(|r| r.title().to_string())
                .collect::<Vec<_>>(),
            vec!["Second"]
        );

        let web_plugin = NotificationPlugin::web();
        assert_eq!(web_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(web_plugin.supported_engines(), ALL_ENGINES);

        let native_plugin = NotificationPlugin::new();
        assert_eq!(native_plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(native_plugin.supported_engines(), DESKTOP_ENGINES);
        assert!(
            !native_plugin
                .metadata()
                .supports_target(TargetPlatform::Wasm)
        );

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebNativeNotifyReject",
            "dev.draki.webnativenotifyreject",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            4,
        );
        assert!(matches!(
            wasm_host.register_plugin(native_plugin),
            Err(draki_runtime::PluginError::UnsupportedPlatform {
                plugin: PLUGIN_NAME,
                target: TargetPlatform::Wasm,
            })
        ));
    }

    #[test]
    fn on_event_offloads_blocking_notification_delivery_without_stalling_caller_thread() {
        struct GatedNotifyBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
        }

        impl NotificationBackend for GatedNotifyBackend {
            fn send(&self, _request: &NotificationRequest) -> Result<(), NotificationError> {
                let _ = self.entered_tx.send(());
                let _ = lock_or_recover(&self.release_rx).recv();
                Ok(())
            }
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let backend = GatedNotifyBackend {
            entered_tx,
            release_rx: std::sync::Mutex::new(release_rx),
        };

        let mut host = AppLifecycle::with_target_and_capacity(
            "NotifyOffload",
            "dev.draki.notify.offload",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            8,
        );
        let rx = host.command_receiver();
        host.register_plugin(NotificationPlugin::with_backend(backend))
            .unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "send",
            r#"{"title":"Async Alert"}"#,
        )));

        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker must enter notification backend without stalling caller");
        assert!(rx.try_recv().is_err());

        release_tx.send(()).expect("release worker");
        match rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("delivered event")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "delivered");
            }
            other => panic!("unexpected command: {other:?}"),
        }
        host.shutdown();
    }
}
