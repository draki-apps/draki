use std::sync::{Arc, Mutex};

use crate::{NotificationError, NotificationRequest};
#[cfg(any(
    all(unix, not(target_os = "macos"), not(target_arch = "wasm32")),
    target_os = "windows"
))]
use crate::NotificationUrgency;

/// Platform delivery backend for desktop or web notifications.
pub trait NotificationBackend: Send + Sync {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError>;
}

impl<B: NotificationBackend + ?Sized> NotificationBackend for Arc<B> {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        (**self).send(request)
    }
}

/// Native platform notification backend (`notify-rust` on desktop, web stub on WASM).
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
}

/// Web Notifications API backend (`web_sys::Notification` on `wasm32`, recording backend on
/// headless hosts for deterministic testing).
#[derive(Debug, Default)]
pub struct WebNotificationBackend {
    delivered: Mutex<Vec<NotificationRequest>>,
}

impl WebNotificationBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns all notifications successfully delivered through this backend.
    pub fn delivered(&self) -> Vec<NotificationRequest> {
        let guard = self
            .delivered
            .lock()
            .expect("web notification backend mutex poisoned");
        guard.clone()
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
        guard.push(request.clone());
        Ok(())
    }
}
