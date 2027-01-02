mod generated;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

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
            let recorded = events.lock().unwrap_or_else(|e| e.into_inner()).clone();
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
        _ => (
            "404 Not Found",
            serde_json::json!({ "error": "not found" }).to_string(),
        ),
    };

    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

pub fn main() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let base_plugin = MultiWindowPlugin::with_config(config_from_env()).unwrap_or_else(|err| {
        eprintln!("invalid multi-window config ({err}); falling back to default config");
        MultiWindowPlugin::new()
    });
    let plugin = base_plugin.with_listener(Arc::new(EventCollector(Arc::clone(&events))));
    let registry = plugin.registry();

    let builder = App::builder()
        .app_name("Draki MultiWindow GPUI")
        .app_id("dev.draki.multiwindow.gpui")
        .plugin(plugin)
        .expect("register multi-window plugin");
    let handle = builder.handle();
    maybe_start_telemetry_server(handle, registry, events);
    builder.run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::*;

    #[test]
    fn gpui_multi_window_app_state_supports_initial_routes_and_plugin_effects() {
        let (mut main_state, _fx) = AppState::new();
        assert_eq!(main_state.router.pathname(), "/");
        assert_eq!(main_state.title(), "Draki MultiWindow · Main");
        assert!(matches!(main_state.page, PageState::Home(_)));

        // Exercise TSX `windows.open(...)` -> GpuiEffect::PluginEffect JSON payload + result callback.
        match main_state.apply(AppMessage::PageHome(
            page_home::Message::PluginMultiWindowOpen,
        )) {
            GpuiEffect::PluginEffect { event, on_result } => {
                assert_eq!(event.plugin, PLUGIN_NAME);
                assert_eq!(event.kind, "open");
                let opts: WindowOpenOptions =
                    serde_json::from_str(&event.payload).expect("valid WindowOpenOptions JSON");
                assert_eq!(opts.label, "inspector");
                assert_eq!(opts.route, "/inspector");
                assert_eq!(opts.title.as_deref(), Some("Draki MultiWindow · Inspector"));
                assert_eq!((opts.width, opts.height), (520.0, 420.0));
                assert!(opts.focus_if_exists);

                let cb = on_result.expect("open action must bind result setter");
                let reply_msg = cb(Some("inspector".to_string()));
                let _ = main_state.apply(reply_msg);
                match &main_state.page {
                    PageState::Home(s) => assert_eq!(s.last_result, "inspector"),
                    other => panic!("expected Home page, got {other:?}"),
                }
            }
            _ => panic!("expected GpuiEffect::PluginEffect for PluginMultiWindowOpen"),
        }

        // Batch `windows.count` + `windows.list` produces 2 plugin effects.
        match main_state.apply(AppMessage::PageHome(page_home::Message::BatchWindowCount)) {
            GpuiEffect::Batch(items) => assert_eq!(items.len(), 2),
            _ => panic!("expected Batch of count + list plugin effects"),
        }

        // Secondary window initial routes, close-self plugin effect, and navigation.
        let (mut inspector_state, _fx) = AppState::new_with_url("/inspector");
        assert_eq!(inspector_state.router.pathname(), "/inspector");
        assert_eq!(inspector_state.title(), "Draki MultiWindow · Inspector");
        assert!(matches!(inspector_state.page, PageState::Inspector(_)));

        let _ = inspector_state.apply(AppMessage::HostCommand(AppCommand::Navigate(
            Location::parse("/settings"),
        )));
        assert_eq!(inspector_state.router.pathname(), "/settings");
        assert_eq!(inspector_state.title(), "Draki MultiWindow · Settings");
        assert!(matches!(inspector_state.page, PageState::Settings(_)));

        let (mut notes_state, _fx) = AppState::new_with_url("/notes");
        assert!(matches!(notes_state.page, PageState::Notes(_)));
        match notes_state.apply(AppMessage::PageNotes(
            page_notes::Message::PluginMultiWindowClose,
        )) {
            GpuiEffect::PluginEffect { event, on_result } => {
                assert_eq!(
                    event,
                    PluginEvent::new(PLUGIN_NAME, "close", r#"{"label":"notes"}"#)
                );
                assert!(on_result.is_none());
            }
            _ => panic!("expected close PluginEffect from Notes window"),
        }

        // Unknown initial route falls back to Home cleanly.
        let (fallback_state, _fx) = AppState::new_with_url("/does-not-exist");
        assert!(matches!(fallback_state.page, PageState::Home(_)));
    }
}
