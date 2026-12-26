mod generated;

use std::fs::OpenOptions;
use std::io::Write;

use draki_plugin_notification::{
    NativeNotificationBackend, NotificationBackend, NotificationError, NotificationPlugin,
    NotificationRequest,
};
use generated::App;

/// Notification backend delegating to the native OS daemon while optionally teeing delivered
/// notifications to `DRAKI_NOTIFICATION_LOG` on headless CI runners without `dunst`.
struct ShowcaseNotificationBackend {
    native: NativeNotificationBackend,
}

impl ShowcaseNotificationBackend {
    fn new() -> Self {
        Self {
            native: NativeNotificationBackend::new(),
        }
    }
}

impl NotificationBackend for ShowcaseNotificationBackend {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        if let Ok(log_path) = std::env::var("DRAKI_NOTIFICATION_LOG")
            && !log_path.trim().is_empty()
        {
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log_path) {
                let title = request.title().replace(['\t', '\r', '\n'], " ");
                let body = request
                    .body()
                    .unwrap_or("")
                    .replace(['\t', '\r', '\n'], " ");
                let _ = writeln!(file, "{title}\t{body}");
            }
            return Ok(());
        }
        self.native.send(request)
    }
}

pub fn main() -> iced::Result {
    App::builder()
        .plugin_if_supported(NotificationPlugin::with_backend(
            ShowcaseNotificationBackend::new(),
        ))
        .expect("register notification plugin")
        .run()
}
