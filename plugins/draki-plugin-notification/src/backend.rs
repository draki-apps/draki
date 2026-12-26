use std::sync::Arc;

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
