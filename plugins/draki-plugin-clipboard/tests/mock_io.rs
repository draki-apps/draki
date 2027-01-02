//! Verifies `DRAKI_MOCK_IO` routing: default constructors use `MockIoHub`, never the OS pasteboard.

use std::sync::Arc;

use draki_plugin_clipboard::{
    ClipboardBackend, ClipboardError, ClipboardImage, ClipboardPlugin, MockIoClipboardBackend,
};
use draki_runtime::mock_io::{MockIoHub, install_scoped};
use draki_runtime::{
    AppCommand, AppLifecycle, EngineKind, PluginEvent, SystemEvent, TargetPlatform,
};

#[test]
fn system_constructor_routes_through_scoped_mock_hub_with_monotonic_journal() {
    let hub = Arc::new(MockIoHub::new());
    let _guard = install_scoped(Arc::clone(&hub));

    let plugin = ClipboardPlugin::system().expect("mock clipboard never touches the OS");
    assert!(matches!(plugin.read_text(), Err(ClipboardError::Empty)));
    plugin.write_text("hello mock").expect("write");
    assert_eq!(plugin.read_text().expect("read"), "hello mock");
    assert_eq!(hub.clipboard_snapshot().text, "hello mock");
    plugin.clear().expect("clear");
    assert!(matches!(plugin.read_text(), Err(ClipboardError::Empty)));

    let journal = hub.journal();
    let ops: Vec<_> = journal.iter().map(|e| e.op.as_str()).collect();
    assert_eq!(ops, ["read", "write", "read", "clear", "read"]);
    assert!(journal.iter().all(|e| e.plugin == "clipboard"));
    let seqs: Vec<_> = journal.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [1, 2, 3, 4, 5]);
}

#[test]
fn mock_backend_keeps_text_and_image_mutually_exclusive() {
    let backend = MockIoClipboardBackend::new(Arc::new(MockIoHub::new()));
    let image = ClipboardImage::new(1, 1, vec![1, 2, 3, 255]).expect("valid image");

    backend.write_text("abc").expect("write text");
    assert!(matches!(backend.read_image(), Err(ClipboardError::Empty)));
    backend.write_image(&image).expect("write image");
    assert_eq!(backend.read_image().expect("read image"), image);
    assert!(matches!(backend.read_text(), Err(ClipboardError::Empty)));
    backend.write_text("again").expect("overwrite image");
    assert!(matches!(backend.read_image(), Err(ClipboardError::Empty)));
}

#[test]
fn plugin_events_round_trip_with_correlation_ids() {
    let hub = Arc::new(MockIoHub::new());
    let _guard = install_scoped(Arc::clone(&hub));

    let mut host = AppLifecycle::with_target_and_capacity(
        "ClipboardMock",
        "dev.draki.clipboard-mock",
        EngineKind::Gpui,
        TargetPlatform::Macos,
        16,
    );
    let rx = host.command_receiver();
    host.register_plugin(ClipboardPlugin::system().expect("mock clipboard"))
        .expect("register clipboard");
    host.boot().expect("boot");

    let send = |host: &mut AppLifecycle, kind: &str, payload: &str| {
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "clipboard",
            kind,
            payload,
        )));
    };
    send(&mut host, "read_text", r#"{"correlationId":"r0"}"#);
    send(
        &mut host,
        "write_text",
        r#"{"correlationId":"w1","text":"héllo \"q\""}"#,
    );
    send(&mut host, "read_text", r#"{"requestId":"r1"}"#);
    send(&mut host, "write_text", r#"{"correlationId":"bad"}"#);
    send(&mut host, "clear", r#"{"correlationId":"c1"}"#);
    send(&mut host, "read_text", "");
    // Foreign plugins and result kinds must be ignored.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        "other",
        "read_text",
        "",
    )));
    send(&mut host, "read_text_result", "");

    let mut raw_cmds = Vec::with_capacity(6);
    while raw_cmds.len() < 6 {
        match rx.recv_timeout(std::time::Duration::from_secs(2)) {
            Ok(cmd) => raw_cmds.push(cmd),
            Err(_) => break,
        }
    }
    raw_cmds.extend(rx.try_iter());
    let events: Vec<(String, serde_json::Value)> = raw_cmds
        .into_iter()
        .filter_map(|cmd| match cmd {
            AppCommand::Plugin(ev) if ev.plugin == "clipboard" => Some((
                ev.kind.clone(),
                serde_json::from_str(&ev.payload).expect("payload is JSON"),
            )),
            _ => None,
        })
        .collect();

    let kinds: Vec<_> = events.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "read_text_result",
            "write_text_result",
            "read_text_result",
            "error",
            "clear_result",
            "read_text_result"
        ]
    );
    assert!(events[0].1["text"].is_null());
    assert_eq!(events[0].1["correlationId"], "r0");
    assert_eq!(events[1].1["ok"], true);
    assert_eq!(events[1].1["correlationId"], "w1");
    assert_eq!(events[2].1["text"], "héllo \"q\"");
    assert_eq!(events[2].1["correlationId"], "r1");
    assert_eq!(events[3].1["kind"], "write_text");
    assert_eq!(events[3].1["correlationId"], "bad");
    assert_eq!(events[4].1["correlationId"], "c1");
    assert!(events[5].1["text"].is_null());
    assert!(events[5].1.get("correlationId").is_none());
    assert_eq!(hub.clipboard_snapshot().text, "");
}
