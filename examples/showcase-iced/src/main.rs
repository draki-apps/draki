mod generated;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use draki_plugin_a11y::A11yPlugin;
use draki_plugin_autostart::{AutostartConfig, AutostartPlugin};
use draki_plugin_deep_link::{DeepLinkPlugin, DeepLinkUrl};
use draki_plugin_dialog::DialogPlugin;
use draki_plugin_global_hotkey::GlobalHotkeyPlugin;
use draki_plugin_notification::{
    NativeNotificationBackend, NotificationBackend, NotificationError, NotificationPlugin,
    NotificationRequest,
};
use draki_plugin_opener::OpenerPlugin;
use draki_plugin_screenshot::ScreenshotPlugin;
use draki_plugin_secret_store::SecretStorePlugin;
use draki_plugin_tray::{TrayConfig, TrayMenuItem, TrayPlugin};
use generated::App;

/// Notification backend delegating to the native OS daemon (or `MockIoHub` when `DRAKI_MOCK_IO=1`)
/// while optionally teeing delivered notifications to `DRAKI_NOTIFICATION_LOG` on non-mock CI.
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
        if draki_runtime::mock_io::is_mock_io_enabled() {
            return self.native.send(request);
        }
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

fn showcase_executable_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| {
        #[cfg(windows)]
        {
            PathBuf::from(r"C:\draki\showcase-iced.exe")
        }
        #[cfg(not(windows))]
        {
            PathBuf::from("/usr/local/bin/showcase-iced")
        }
    })
}

fn map_showcase_deep_link(url: &DeepLinkUrl) -> Option<String> {
    let base = match url.host.as_deref() {
        Some(host) if !host.is_empty() => format!("/{host}{}", url.path),
        _ if url.path.starts_with('/') => url.path.clone(),
        _ => format!("/{}", url.path),
    };
    if url.query.is_empty() {
        Some(base)
    } else {
        let qs = url
            .query
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&");
        Some(format!("{base}?{qs}"))
    }
}

pub fn main() -> iced::Result {
    if let Some(hub) = draki_runtime::mock_io::global_hub() {
        hub.opener_add_existing_path("/mock/workspace/readme.md");
    }

    let autostart_cfg = AutostartConfig::new("dev.draki.showcase", showcase_executable_path())
        .expect("valid showcase autostart config");
    let secret_plugin = SecretStorePlugin::new("dev.draki.showcase")
        .expect("valid showcase secret-store service")
        .with_allow_event_get(true)
        .with_allow_event_write(true);

    let mut builder = App::builder()
        .plugin_if_supported(NotificationPlugin::with_backend(
            ShowcaseNotificationBackend::new(),
        ))
        .expect("register notification plugin")
        .plugin_if_supported(DialogPlugin::native())
        .expect("register dialog plugin")
        .plugin_if_supported(OpenerPlugin::system())
        .expect("register opener plugin")
        .plugin_if_supported(ScreenshotPlugin::new())
        .expect("register screenshot plugin")
        .plugin_if_supported(secret_plugin)
        .expect("register secret-store plugin")
        .plugin_if_supported(AutostartPlugin::new(autostart_cfg))
        .expect("register autostart plugin")
        .plugin_if_supported(A11yPlugin::new())
        .expect("register a11y plugin");

    if draki_runtime::mock_io::is_mock_io_enabled() {
        let tray_cfg = TrayConfig::new("showcase-tray")
            .with_tooltip("Draki Showcase")
            .with_menu(vec![TrayMenuItem::Action {
                id: "open".to_string(),
                label: "Open Showcase".to_string(),
                enabled: true,
            }]);
        let tray_plugin = TrayPlugin::new(tray_cfg).expect("create mock tray plugin");

        let mut hotkey_plugin = GlobalHotkeyPlugin::new();
        hotkey_plugin
            .register("quick-open", "CmdOrCtrl+Shift+K")
            .expect("register quick-open global hotkey");

        let deep_link_plugin = DeepLinkPlugin::new(["draki"])
            .expect("create deep-link plugin")
            .with_route_mapper(map_showcase_deep_link);

        builder = builder
            .plugin_if_supported(tray_plugin)
            .expect("register tray plugin")
            .plugin_if_supported(hotkey_plugin)
            .expect("register global-hotkey plugin")
            .plugin_if_supported(deep_link_plugin)
            .expect("register deep-link plugin");
    }

    builder.run()
}
