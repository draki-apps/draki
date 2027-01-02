//! Verifies `DRAKI_MOCK_IO` routing: `ScreenshotPlugin::new()` never uses `xcap` and never
//! writes to `/tmp/draki-screenshots-uid-*`.

use std::sync::Arc;

use draki_plugin_screenshot::{
    CaptureBackend, MockIoCaptureBackend, ScreenshotError, ScreenshotPlugin, default_output_dir,
};
use draki_runtime::mock_io::{MockIoHub, MockIoSeed, install_scoped};
use draki_runtime::{
    AppCommand, AppLifecycle, EngineKind, PluginEvent, SystemEvent, TargetPlatform,
};

fn captured_payloads(hub: Arc<MockIoHub>, requests: usize, payload: &str) -> Vec<(String, String)> {
    let _guard = install_scoped(hub);
    let mut host = AppLifecycle::with_target_and_capacity(
        "ShotMock",
        "dev.draki.shot-mock",
        EngineKind::Gpui,
        TargetPlatform::Macos,
        16,
    );
    let rx = host.command_receiver();
    host.register_plugin(ScreenshotPlugin::new())
        .expect("register screenshot");
    host.boot().expect("boot");
    for _ in 0..requests {
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "screenshot",
            "capture_primary",
            payload,
        )));
    }
    let mut out = Vec::with_capacity(requests);
    while out.len() < requests {
        if let AppCommand::Plugin(ev) = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("timed out waiting for mock screenshot event")
            && ev.plugin == "screenshot"
        {
            out.push((ev.kind, ev.payload));
        }
    }
    out
}

#[test]
fn capture_primary_event_reports_virtual_paths_without_host_fs_writes() {
    let host_dir = default_output_dir();
    let before = std::fs::read_dir(&host_dir).map(|d| d.count()).ok();

    let hub = Arc::new(MockIoHub::new());
    let events = captured_payloads(Arc::clone(&hub), 2, "");
    assert_eq!(
        events,
        [
            (
                "captured".to_string(),
                "\"mock://screenshots/capture-0001.png\"".to_string()
            ),
            (
                "captured".to_string(),
                "\"mock://screenshots/capture-0002.png\"".to_string()
            ),
        ]
    );

    let journal = hub.journal();
    assert_eq!(journal.len(), 2);
    assert!(
        journal
            .iter()
            .all(|e| e.plugin == "screenshot" && e.op == "capture")
    );
    assert_eq!(journal.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(hub.screenshot_snapshot().next_seq.into_inner(), 2);

    let after = std::fs::read_dir(&host_dir).map(|d| d.count()).ok();
    assert_eq!(before, after, "mock capture must not touch {host_dir:?}");
}

#[test]
fn capture_primary_event_writes_deterministic_png_into_hub_output_dir() {
    let dir = std::env::temp_dir().join(format!("draki-shot-mock-io-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let hub = Arc::new(MockIoHub::from_seed(MockIoSeed::default()).with_output_dir(&dir));

    let events = captured_payloads(Arc::clone(&hub), 1, "");
    let expected = dir.join("screenshots").join("capture-0001.png");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "captured");
    assert_eq!(
        events[0].1,
        format!(
            "\"{}\"",
            draki_runtime::json_escape_string(expected.to_str().expect("utf-8 path"))
        )
    );
    let bytes = std::fs::read(&expected).expect("png written under hub output dir");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_constructor_client_uses_mock_backend_and_hub_sequence() {
    let hub = Arc::new(MockIoHub::new());
    let _guard = install_scoped(Arc::clone(&hub));
    let plugin = ScreenshotPlugin::new();

    assert!(plugin.has_screen_permission());
    let monitors = plugin.list_monitors().expect("monitors");
    assert_eq!(monitors.len(), 1);
    assert!(monitors[0].is_primary);

    let first = plugin.capture_primary().expect("first");
    let second = plugin.capture_primary().expect("second");
    assert_eq!((first.width, first.height), (4, 4));
    assert_ne!(first.rgba, second.rgba);
    assert_eq!(hub.screenshot_snapshot().captures.len(), 2);

    let window = plugin.capture_window_by_id(1).expect("window");
    assert_eq!(window.rgba.len(), 4 * 4 * 4);
    assert!(matches!(
        plugin.capture_window_by_id(99),
        Err(ScreenshotError::WindowNotFound { id: 99 })
    ));
    let backend = MockIoCaptureBackend::new(hub);
    assert!(matches!(
        backend.capture_monitor(7),
        Err(ScreenshotError::MonitorNotFound { id: 7 })
    ));
}
