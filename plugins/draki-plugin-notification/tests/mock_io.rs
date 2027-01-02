//! Verifies `DRAKI_MOCK_IO` routing: `NotificationPlugin::new()` never reaches the OS daemon.

use std::sync::Arc;

use draki_plugin_notification::{
    MockIoNotificationBackend, NotificationBackend, NotificationError, NotificationPlugin,
    NotificationRequest, NotificationUrgency,
};
use draki_runtime::mock_io::{MockIoHub, install_scoped};
use draki_runtime::{
    AppCommand, AppLifecycle, EngineKind, PluginEvent, SystemEvent, TargetPlatform,
};

fn request(title: &str) -> NotificationRequest {
    NotificationRequest::builder(title)
        .body("body")
        .subtitle("sub")
        .sound("Ping")
        .timeout_ms(1500)
        .urgency(NotificationUrgency::Critical)
        .build()
        .expect("valid request")
}

#[test]
fn new_constructor_routes_through_scoped_hub_and_journals_monotonically() {
    let hub = Arc::new(MockIoHub::new());
    let _guard = install_scoped(Arc::clone(&hub));

    let plugin = NotificationPlugin::new();
    plugin.send(&request("First")).expect("mock delivery");
    plugin.send(&request("Second")).expect("mock delivery");

    let sent = hub.notification_snapshot().sent;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].title, "First");
    assert_eq!(sent[0].body.as_deref(), Some("body"));
    assert_eq!(sent[0].subtitle.as_deref(), Some("sub"));
    assert_eq!(sent[0].sound.as_deref(), Some("Ping"));
    assert_eq!(sent[0].timeout_ms, Some(1500));
    assert_eq!(sent[0].urgency.as_deref(), Some("critical"));
    assert_eq!(sent[1].title, "Second");

    let journal = hub.journal();
    assert_eq!(journal.len(), 2);
    assert!(
        journal
            .iter()
            .all(|e| e.plugin == "notification" && e.op == "send")
    );
    assert_eq!(journal.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn armed_failure_surfaces_as_delivery_failed_once() {
    let hub = Arc::new(MockIoHub::new());
    hub.notification_set_fail_next(Some("daemon unavailable".to_string()));
    let backend = MockIoNotificationBackend::new(Arc::clone(&hub));

    assert!(matches!(
        backend.send(&request("Boom")),
        Err(NotificationError::DeliveryFailed(ref msg)) if msg == "daemon unavailable"
    ));
    backend
        .send(&request("Recovered"))
        .expect("one-shot failure");
    assert_eq!(hub.notification_snapshot().sent.len(), 1);
}

#[test]
fn send_events_deliver_through_hub_under_app_lifecycle() {
    let hub = Arc::new(MockIoHub::new());
    let _guard = install_scoped(Arc::clone(&hub));

    let mut host = AppLifecycle::with_target_and_capacity(
        "NotifyMock",
        "dev.draki.notify-mock",
        EngineKind::Gpui,
        TargetPlatform::Macos,
        16,
    );
    let rx = host.command_receiver();
    host.register_plugin(NotificationPlugin::new())
        .expect("register");
    host.boot().expect("boot");
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        "notification",
        "send",
        r#"{"title":"Via event"}"#,
    )));

    let first = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("delivered event");
    let kinds: Vec<String> = std::iter::once(first)
        .chain(rx.try_iter())
        .filter_map(|cmd| match cmd {
            AppCommand::Plugin(ev) => Some(ev.kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["delivered"]);
    assert_eq!(hub.notification_snapshot().sent[0].title, "Via event");
}
