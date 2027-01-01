use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::{self, MockIoHub, MockNotificationEntry};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, DESKTOP_ENGINES, DESKTOP_TARGETS, EngineKind, TargetPlatform,
};

use crate::{NotificationError, NotificationRequest, NotificationUrgency};

/// Default maximum number of delivered notification records retained in [`WebNotificationBackend`].
pub const DEFAULT_WEB_DELIVERED_CAPACITY: usize = 256;

/// Platform delivery backend for desktop or web notifications.
pub trait NotificationBackend: Send + Sync {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError>;

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

impl<B: NotificationBackend + ?Sized> NotificationBackend for Arc<B> {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        (**self).send(request)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        (**self).supported_engines()
    }
}

/// Native platform notification backend (`notify-rust` on desktop, web stub on WASM).
///
/// When `draki_runtime::mock_io::global_hub()` is active, desktop delivery is transparently
/// routed through [`MockIoNotificationBackend`] so no OS notification service is contacted.
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeNotificationBackend;

impl NativeNotificationBackend {
    pub fn new() -> Self {
        Self
    }
}

impl NotificationBackend for NativeNotificationBackend {
    #[cfg(not(target_arch = "wasm32"))]
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        // Under `DRAKI_MOCK_IO=1` (or an installed scoped/process hub) never touch D-Bus,
        // Windows toast, or macOS UNUserNotificationCenter.
        if let Some(mock) = MockIoNotificationBackend::from_global() {
            return mock.send(request);
        }
        let mut notif = notify_rust::Notification::new();
        notif.summary(request.title());

        if let Some(body) = request.body() {
            notif.body(body);
        }
        if let Some(subtitle) = request.subtitle() {
            notif.subtitle(subtitle);
        }
        if let Some(sound) = request.sound() {
            notif.sound_name(sound);
        }
        if let Some(timeout_ms) = request.timeout_ms() {
            notif.timeout(notify_rust::Timeout::Milliseconds(timeout_ms));
        }

        #[cfg(any(all(unix, not(target_os = "macos")), target_os = "windows"))]
        {
            let urgency = match request.urgency() {
                NotificationUrgency::Low => notify_rust::Urgency::Low,
                NotificationUrgency::Normal => notify_rust::Urgency::Normal,
                NotificationUrgency::Critical => notify_rust::Urgency::Critical,
            };
            notif.urgency(urgency);
        }

        notif
            .show()
            .map(|_| ())
            .map_err(|err| NotificationError::DeliveryFailed(err.to_string()))
    }

    #[cfg(target_arch = "wasm32")]
    fn send(&self, _request: &NotificationRequest) -> Result<(), NotificationError> {
        Err(NotificationError::UnsupportedPlatform)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
    }
}

/// Web Notifications API backend (`web_sys::Notification` on `wasm32`, bounded recording backend
/// on headless hosts for deterministic testing).
#[derive(Debug)]
pub struct WebNotificationBackend {
    delivered: Mutex<VecDeque<NotificationRequest>>,
    max_delivered: usize,
}

impl Default for WebNotificationBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebNotificationBackend {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_WEB_DELIVERED_CAPACITY)
    }

    /// Creates a web notification backend retaining at most `max_delivered` (minimum 1)
    /// delivered notification records in FIFO order.
    pub fn with_capacity(max_delivered: usize) -> Self {
        let cap = max_delivered.max(1);
        Self {
            delivered: Mutex::new(VecDeque::with_capacity(
                cap.min(DEFAULT_WEB_DELIVERED_CAPACITY),
            )),
            max_delivered: cap,
        }
    }

    /// Returns bounded notification requests successfully delivered through this backend.
    pub fn delivered(&self) -> Vec<NotificationRequest> {
        let guard = self
            .delivered
            .lock()
            .expect("web notification backend mutex poisoned");
        guard.iter().cloned().collect()
    }

    /// Clears the recorded notification log.
    pub fn clear_delivered(&self) {
        let mut guard = self
            .delivered
            .lock()
            .expect("web notification backend mutex poisoned");
        guard.clear();
    }
}

impl NotificationBackend for WebNotificationBackend {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        request.validate()?;

        #[cfg(target_arch = "wasm32")]
        {
            let ctor = js_sys::Reflect::get(
                &js_sys::global(),
                &wasm_bindgen::JsValue::from_str("Notification"),
            )
            .map_err(|_| NotificationError::UnsupportedPlatform)?;
            if ctor.is_undefined() || ctor.is_null() {
                return Err(NotificationError::UnsupportedPlatform);
            }

            if web_sys::Notification::permission() != web_sys::NotificationPermission::Granted {
                return Err(NotificationError::DeliveryFailed(
                    "browser notification permission is not granted".to_string(),
                ));
            }
            let options = web_sys::NotificationOptions::new();
            if let Some(body) = request.body() {
                options.set_body(body);
            }
            web_sys::Notification::new_with_options(request.title(), &options).map_err(|_| {
                NotificationError::DeliveryFailed(
                    "failed to create browser Notification instance".to_string(),
                )
            })?;
        }

        let mut guard = self
            .delivered
            .lock()
            .expect("web notification backend mutex poisoned");
        while guard.len() >= self.max_delivered {
            guard.pop_front();
        }
        guard.push_back(request.clone());
        Ok(())
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

/// [`NotificationBackend`] recording every notification in a shared [`MockIoHub`].
///
/// [`MockIoHub::notification_send`] stores the entry, journals the operation, and tees
/// `DRAKI_NOTIFICATION_LOG` when configured. An armed `fail_next` error surfaces as
/// [`NotificationError::DeliveryFailed`].
#[derive(Debug, Clone)]
pub struct MockIoNotificationBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoNotificationBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    /// Returns a backend bound to [`mock_io::global_hub`] when Mock IO is active.
    pub fn from_global() -> Option<Self> {
        mock_io::global_hub().map(Self::new)
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl NotificationBackend for MockIoNotificationBackend {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        let urgency = match request.urgency() {
            NotificationUrgency::Low => "low",
            NotificationUrgency::Normal => "normal",
            NotificationUrgency::Critical => "critical",
        };
        self.hub
            .notification_send(MockNotificationEntry {
                title: request.title().to_string(),
                body: request.body().map(str::to_string),
                subtitle: request.subtitle().map(str::to_string),
                sound: request.sound().map(str::to_string),
                timeout_ms: request.timeout_ms(),
                urgency: Some(urgency.to_string()),
            })
            .map_err(NotificationError::DeliveryFailed)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}
