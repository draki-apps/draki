mod generated;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use draki_iced_core as _;
use draki_plugin_multi_window::{
    ClosePolicy, MultiWindowConfig, MultiWindowEvent, MultiWindowEventListener, MultiWindowPlugin,
    PLUGIN_NAME, WindowRegistry,
};
use draki_runtime::{AppHandle, ThemeMessage, WindowOpenOptions};
use generated::App;

const MAX_HTTP_BODY_BYTES: usize = 1024 * 1024;

struct EventCollector(Arc<Mutex<Vec<MultiWindowEvent>>>);

impl MultiWindowEventListener for EventCollector {
    fn on_window_event(&self, event: &MultiWindowEvent) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event.clone());
    }
}

fn config_from_env() -> MultiWindowConfig {
    let policy = match std::env::var("DRAKI_MULTI_WINDOW_POLICY")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "all-closed" | "exit-when-all-closed" => ClosePolicy::ExitWhenAllClosed,
        "keep-alive" => ClosePolicy::KeepAlive,
        _ => ClosePolicy::ExitOnPrimaryClose,
    };
    let mut cfg = MultiWindowConfig::new().with_close_policy(policy);
    if let Ok(raw) = std::env::var("DRAKI_MULTI_WINDOW_INITIAL") {
        for entry in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let parts: Vec<&str> = entry.split(':').collect();
            let mut opts = WindowOpenOptions::new(parts[0]).size(520.0, 420.0);
            if let Some(route) = parts.get(1)
                && !route.is_empty()
            {
                opts = opts.route(*route);
            }
            if let Some(title) = parts.get(2)
                && !title.is_empty()
            {
                opts = opts.title(*title);
            }
            cfg = cfg.with_initial_window(opts);
        }
    }
    cfg
}

fn maybe_start_telemetry_server(
    handle: AppHandle,
    registry: WindowRegistry,
    events: Arc<Mutex<Vec<MultiWindowEvent>>>,
) {
    let Ok(port_str) = std::env::var("DRAKI_BDD_TELEMETRY_PORT") else {
        return;
    };
    let Ok(port) = port_str.trim().parse::<u16>() else {
        return;
    };
    let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) else {
        eprintln!("failed to bind telemetry port {port}");
        return;
    };
    std::thread::Builder::new()
        .name("draki-mw-telemetry".to_string())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                handle_http_client(stream, &handle, &registry, &events);
            }
        })
        .expect("spawn telemetry thread");
}

fn handle_http_client(
    mut stream: TcpStream,
    handle: &AppHandle,
    registry: &WindowRegistry,
    events: &Arc<Mutex<Vec<MultiWindowEvent>>>,
) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let (method, path) = (parts[0], parts[1]);
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line == "\r\n" || line == "\n" || line.is_empty()
        {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = v
                .trim()
                .parse::<usize>()
                .unwrap_or(0)
                .min(MAX_HTTP_BODY_BYTES);
        }
    }
    let mut body_bytes = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body_bytes).is_err() {
        return;
    }
    let body = String::from_utf8_lossy(&body_bytes);

    let (status, payload) = match (method, path) {
        ("GET", "/health") => ("200 OK", serde_json::json!({ "ok": true }).to_string()),
        ("GET", "/state") => {
            let windows = registry.list();
            let labels = registry.labels();
            let focused = registry.focused_label();
            let recorded = events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            (
                "200 OK",
                serde_json::json!({
                    "count": windows.len(),
                    "labels": labels,
                    "focused": focused,
                    "windows": windows,
                    "events": recorded,
                })
                .to_string(),
            )
        }
        ("POST", "/cmd") => match serde_json::from_str::<serde_json::Value>(&body) {
            Ok(val) => {
                let kind = val["kind"].as_str().unwrap_or("");
                let cmd_payload = match &val["payload"] {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Null => String::new(),
                    other => other.to_string(),
                };
                match handle.emit_plugin_event(PLUGIN_NAME, kind, cmd_payload) {
                    Ok(()) => ("200 OK", serde_json::json!({ "ok": true }).to_string()),
                    Err(err) => (
                        "500 Internal Server Error",
                        serde_json::json!({ "error": err.to_string() }).to_string(),
                    ),
                }
            }
            Err(err) => (
                "400 Bad Request",
                serde_json::json!({ "error": err.to_string() }).to_string(),
            ),
        },
        ("POST", "/theme/toggle") => match handle.set_theme(ThemeMessage::Toggle) {
            Ok(()) => ("200 OK", serde_json::json!({ "ok": true }).to_string()),
            Err(err) => (
                "500 Internal Server Error",
                serde_json::json!({ "error": err.to_string() }).to_string(),
            ),
        },
        _ => ("404 Not Found", serde_json::json!({ "error": "not found" }).to_string()),
    };

    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

pub fn main() -> iced::Result {
    let events = Arc::new(Mutex::new(Vec::new()));
    let base_plugin = MultiWindowPlugin::with_config(config_from_env()).unwrap_or_else(|err| {
        eprintln!("invalid multi-window config ({err}); falling back to default config");
        MultiWindowPlugin::new()
    });
    let plugin = base_plugin.with_listener(Arc::new(EventCollector(Arc::clone(&events))));
    let registry = plugin.registry();

    let builder = App::builder()
        .app_name("Draki MultiWindow Iced")
        .app_id("dev.draki.multiwindow.iced")
        .plugin(plugin)
        .expect("register multi-window plugin");
    let handle = builder.handle();
    maybe_start_telemetry_server(handle, registry, events);
    builder.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::*;

    #[test]
    fn iced_multi_window_app_opens_navigates_renames_updates_and_closes_secondary_windows() {
        let plugin = MultiWindowPlugin::new();
        let registry = plugin.registry();
        let builder = App::builder()
            .app_name("TestMW")
            .app_id("dev.draki.testmw")
            .plugin(plugin)
            .expect("register plugin");
        let (mut app, _boot_task) = builder.build_app().expect("build app");
        assert_eq!(app.title(), "Draki MultiWindow · Main");
        assert!(app.secondary_window_labels().is_empty());

        // 1. Exercise real TSX -> MultiWindowPlugin -> registry + result callback roundtrip.
        let _ = app.update(AppMessage::PageHome(page_home::Message::EmitPluginEvent(
            PluginEvent::new(
                PLUGIN_NAME,
                "open",
                r#"{"label":"inspector","route":"/inspector","title":"Custom Inspector","width":520,"height":420,"decorations":true,"resizable":true,"alwaysOnTop":false,"focusIfExists":true}"#,
            ),
            Some(page_home::Message::PluginResultLastResult),
        )));
        assert!(registry.exists("inspector"));
        assert_eq!(registry.get("inspector").unwrap().route, "/inspector");

        let _ = app.update(AppMessage::HostCommand(AppCommand::Plugin(
            PluginEvent::new(PLUGIN_NAME, "open_result", "\"inspector\""),
        )));
        match &app.page {
            PageState::Home(state) => assert_eq!(state.last_result, "inspector"),
            other => panic!("expected Home page, got {other:?}"),
        }

        // 2. Open the secondary window in App and verify independent routing, state, title, and close.
        let _ = app.update(AppMessage::HostCommand(AppCommand::Window(
            WindowCommand::Open(
                WindowOpenOptions::new("inspector")
                    .route("/inspector")
                    .title("Custom Inspector")
                    .size(520.0, 420.0),
            ),
        )));
        assert_eq!(app.secondary_window_labels(), vec!["inspector"]);
        let sec_id = app
            .window_id("inspector")
            .expect("inspector window id must exist");
        assert_eq!(app.title_for_window(sec_id), "Custom Inspector");

        // Local state mutation inside secondary window via WindowMessage.
        let _ = app.update(AppMessage::WindowMessage(
            sec_id,
            Box::new(AppMessage::PageInspector(page_inspector::Message::IncHits)),
        ));
        match &app.secondary_window("inspector").unwrap().page {
            PageState::Inspector(state) => assert_eq!(state.hits, 1),
            other => panic!("expected Inspector page, got {other:?}"),
        }

        // Duplicate open with focus_if_exists(true) navigates existing secondary without spawning a 2nd.
        let _ = app.update(AppMessage::HostCommand(AppCommand::Window(
            WindowCommand::Open(
                WindowOpenOptions::new("inspector")
                    .route("/settings")
                    .focus_if_exists(true),
            ),
        )));
        assert_eq!(app.secondary_window_labels(), vec!["inspector"]);
        assert_eq!(app.router.pathname(), "/");
        assert_eq!(
            app.secondary_window("inspector").unwrap().router.pathname(),
            "/settings"
        );
        assert!(matches!(
            app.secondary_window("inspector").unwrap().page,
            PageState::Settings(_)
        ));

        // Rename secondary window without overriding primary window title.
        let _ = app.update(AppMessage::HostCommand(AppCommand::Window(
            WindowCommand::for_window(
                "inspector",
                WindowCommand::SetTitle("Renamed Inspector".to_string()),
            ),
        )));
        assert_eq!(app.title(), "Draki MultiWindow · Main");
        assert_eq!(app.title_for_window(sec_id), "Renamed Inspector");

        // Closing secondary window removes it from both App and MultiWindowPlugin registry.
        let _ = app.update(AppMessage::WindowClosed(sec_id));
        assert!(app.secondary_window_labels().is_empty());
        assert_eq!(app.window_id("inspector"), None);
        assert!(!registry.exists("inspector"));
        assert!(registry.exists(PRIMARY_WINDOW_LABEL));
    }
}
