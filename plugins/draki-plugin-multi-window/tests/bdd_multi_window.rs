//! BDD acceptance scenarios (Given / When / Then) for `draki-plugin-multi-window`.

use std::sync::{Arc, Mutex};

use draki_plugin_multi_window::{
    ClosePolicy, MultiWindowConfig, MultiWindowError, MultiWindowEvent, MultiWindowEventListener,
    MultiWindowPlugin, PLUGIN_NAME, WindowMessage,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandTryRecvError, EngineKind, Location, PRIMARY_WINDOW_LABEL,
    PluginEvent, SystemEvent, TargetPlatform, WindowCommand, WindowHandleRef, WindowOpenOptions,
};

struct EventLog(Arc<Mutex<Vec<MultiWindowEvent>>>);

impl MultiWindowEventListener for EventLog {
    fn on_window_event(&self, event: &MultiWindowEvent) {
        self.0
            .lock()
            .expect("bdd event log mutex poisoned")
            .push(event.clone());
    }
}

#[test]
fn bdd_scenario_open_multiple_named_windows_and_query_registry() {
    // Given a desktop Draki application with MultiWindowPlugin configured with 1 initial secondary window
    let events = Arc::new(Mutex::new(Vec::new()));
    let config = MultiWindowConfig::new()
        .with_max_windows(4)
        .with_initial_window(
            WindowOpenOptions::new("inspector")
                .route("/inspector")
                .title("Inspector")
                .size(520.0, 420.0),
        );
    let plugin = MultiWindowPlugin::with_config(config)
        .expect("valid config")
        .with_listener(Arc::new(EventLog(Arc::clone(&events))));
    let registry = plugin.registry();

    let mut host = AppLifecycle::with_target_and_capacity(
        "DrakiStudio",
        "dev.draki.studio",
        EngineKind::Iced,
        TargetPlatform::Linux,
        32,
    );
    let rx = host.command_receiver();
    host.register_plugin(plugin)
        .expect("register multi-window plugin");

    // When the application boots and both primary and inspector windows report ready
    host.boot().expect("boot succeeds");
    host.notify_window_ready(&WindowHandleRef::headless(PRIMARY_WINDOW_LABEL))
        .expect("main ready");
    host.notify_window_ready(&WindowHandleRef::headless("inspector"))
        .expect("inspector ready");

    // Then the initial inspector open command is dispatched and both windows are tracked as ready
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Window(WindowCommand::Open(
            WindowOpenOptions::new("inspector")
                .route("/inspector")
                .title("Inspector")
                .size(520.0, 420.0)
        ))
    );
    assert_eq!(registry.labels(), vec!["inspector", "main"]);
    assert!(registry.get("main").unwrap().ready);
    assert!(registry.get("inspector").unwrap().ready);

    // When TSX triggers `windows.open` for a second secondary window "notes" via the plugin bus
    let tsx_open_payload = r#"{"label":"notes","route":"/notes","title":"Notes","width":480,"height":360,"decorations":true,"resizable":true,"alwaysOnTop":false,"focusIfExists":true}"#;
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "open",
        tsx_open_payload,
    )));

    // Then "notes" is opened, returned as `open_result`, and list/count reflect 3 windows
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Window(WindowCommand::Open(
            WindowOpenOptions::new("notes")
                .route("/notes")
                .title("Notes")
                .size(480.0, 360.0)
                .focus_if_exists(true)
        ))
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "open_result", "\"notes\""))
    );

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "count",
        "",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "list",
        "",
    )));
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "count_result", "\"3\""))
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "list_result",
            "\"inspector,main,notes\""
        ))
    );

    let recorded = events.lock().expect("bdd event log mutex poisoned").clone();
    assert_eq!(
        recorded,
        vec![
            MultiWindowEvent::Opened {
                label: "inspector".to_string(),
                route: "/inspector".to_string(),
            },
            MultiWindowEvent::Ready {
                label: "main".to_string(),
            },
            MultiWindowEvent::Ready {
                label: "inspector".to_string(),
            },
            MultiWindowEvent::Opened {
                label: "notes".to_string(),
                route: "/notes".to_string(),
            },
        ]
    );
}

#[test]
fn bdd_scenario_focus_if_exists_prevents_duplicates_and_navigates_existing_window() {
    // Given an open secondary window "inspector" on "/inspector"
    let mut host = AppLifecycle::with_target_and_capacity(
        "DrakiStudio",
        "dev.draki.studio",
        EngineKind::Gpui,
        TargetPlatform::Macos,
        32,
    );
    let rx = host.command_receiver();
    let plugin = MultiWindowPlugin::new();
    let registry = plugin.registry();
    host.register_plugin(plugin).unwrap();
    host.boot().unwrap();

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "open",
        r#"{"label":"inspector","route":"/inspector","title":"Inspector","width":520,"height":420,"decorations":true,"resizable":true,"alwaysOnTop":false,"focusIfExists":false}"#,
    )));
    let _ = rx.try_recv().unwrap(); // Open
    let _ = rx.try_recv().unwrap(); // open_result

    // When opening "inspector" again with focusIfExists=false
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "open",
        r#"{"label":"inspector","route":"/settings","focusIfExists":false}"#,
    )));
    // Then a duplicate-window error is emitted without spawning a second window
    match rx.try_recv().unwrap() {
        AppCommand::Plugin(ev) => {
            assert_eq!(ev.plugin, PLUGIN_NAME);
            assert_eq!(ev.kind, "error");
            assert!(ev.payload.contains("already open"));
        }
        other => panic!("expected duplicate error event, got {other:?}"),
    }
    assert_eq!(registry.len(), 2);

    // When opening "inspector" again with focusIfExists=true and a new route "/settings"
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "open",
        r#"{"label":"inspector","route":"/settings","focusIfExists":true}"#,
    )));
    // Then the existing window is focused and navigated to "/settings" while window count stays 2
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Window(WindowCommand::for_window("inspector", WindowCommand::Focus))
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Window(WindowCommand::NavigateWindow {
            label: "inspector".to_string(),
            location: Location::parse("/settings"),
        })
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "open_result",
            "\"inspector\""
        ))
    );
    assert_eq!(registry.len(), 2);
    assert_eq!(registry.get("inspector").unwrap().route, "/settings");
}

#[test]
fn bdd_scenario_targeted_window_commands_and_cross_window_messaging() {
    // Given an app with "main" and "notes" open
    let events = Arc::new(Mutex::new(Vec::new()));
    let plugin = MultiWindowPlugin::new().with_listener(Arc::new(EventLog(Arc::clone(&events))));
    let registry = plugin.registry();

    let mut host = AppLifecycle::with_target_and_capacity(
        "DrakiNotes",
        "dev.draki.notes",
        EngineKind::Iced,
        TargetPlatform::Linux,
        32,
    );
    let rx = host.command_receiver();
    host.register_plugin(plugin).unwrap();
    host.boot().unwrap();

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "open",
        r#"{"label":"notes","route":"/notes","title":"Notes","width":480,"height":360}"#,
    )));
    let _ = rx.try_iter().count();

    // When resizing, repositioning, renaming, and toggling always-on-top on "notes"
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_size",
        r#"{"label":"notes","width":640,"height":480}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_position",
        r#"{"label":"notes","x":140,"y":90}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_title",
        r#"{"label":"notes","title":"Pinned Notes"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_always_on_top",
        r#"{"label":"notes","value":true}"#,
    )));

    // Then each command targets "notes" specifically in order and registry reflects updated metadata
    let cmds: Vec<AppCommand> = rx.try_iter().collect();
    assert_eq!(
        cmds,
        vec![
            AppCommand::Window(WindowCommand::for_window(
                "notes",
                WindowCommand::SetSize {
                    width: 640.0,
                    height: 480.0,
                },
            )),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_size_result",
                "\"640x480\""
            )),
            AppCommand::Window(WindowCommand::for_window(
                "notes",
                WindowCommand::SetPosition { x: 140.0, y: 90.0 },
            )),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_position_result",
                "\"notes\""
            )),
            AppCommand::Window(WindowCommand::for_window(
                "notes",
                WindowCommand::SetTitle("Pinned Notes".to_string()),
            )),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_title_result",
                "\"Pinned Notes\""
            )),
            AppCommand::Window(WindowCommand::for_window(
                "notes",
                WindowCommand::SetAlwaysOnTop(true),
            )),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_always_on_top_result",
                "\"notes\""
            )),
        ]
    );

    let notes = registry.get("notes").unwrap();
    assert_eq!(notes.width, 640.0);
    assert_eq!(notes.height, 480.0);
    assert_eq!(notes.x, Some(140.0));
    assert_eq!(notes.y, Some(90.0));
    assert_eq!(notes.title.as_deref(), Some("Pinned Notes"));
    assert!(notes.always_on_top);

    // When sending a targeted cross-window message to "notes" and a broadcast from "notes"
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "send_message",
        r#"{"from":"main","to":"notes","topic":"doc.saved","payload":"README.md"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "broadcast",
        r#"{"from":"notes","topic":"theme.sync","payload":"dark"}"#,
    )));
    // And attempting to message a non-existent window
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "send_message",
        r#"{"from":"main","to":"ghost","topic":"ping","payload":""}"#,
    )));

    // Then targeted + broadcast messages arrive in order and unknown target emits an error
    let msg1 = match rx.try_recv().unwrap() {
        AppCommand::Plugin(ev) if ev.kind == "message" => {
            serde_json::from_str::<WindowMessage>(&ev.payload).unwrap()
        }
        other => panic!("expected message 1, got {other:?}"),
    };
    assert_eq!(
        msg1,
        WindowMessage {
            from: "main".to_string(),
            to: Some("notes".to_string()),
            topic: "doc.saved".to_string(),
            payload: "README.md".to_string(),
        }
    );

    let msg2 = match rx.try_recv().unwrap() {
        AppCommand::Plugin(ev) if ev.kind == "message" => {
            serde_json::from_str::<WindowMessage>(&ev.payload).unwrap()
        }
        other => panic!("expected message 2, got {other:?}"),
    };
    assert_eq!(
        msg2,
        WindowMessage {
            from: "notes".to_string(),
            to: None,
            topic: "theme.sync".to_string(),
            payload: "dark".to_string(),
        }
    );

    match rx.try_recv().unwrap() {
        AppCommand::Plugin(ev) => {
            assert_eq!(ev.plugin, PLUGIN_NAME);
            assert_eq!(ev.kind, "error");
            assert!(ev.payload.contains("window `ghost` was not found"));
        }
        other => panic!("expected error for unknown target, got {other:?}"),
    }
    assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

    let recorded = events.lock().expect("bdd event log mutex poisoned");
    assert!(recorded.contains(&MultiWindowEvent::Message(msg1)));
    assert!(recorded.contains(&MultiWindowEvent::Message(msg2)));
}

#[test]
fn bdd_scenario_close_all_secondary_and_close_policies_behave_consistently() {
    // Given an app with ExitWhenAllClosed policy and two secondary windows ("a", "b")
    let cfg = MultiWindowConfig::new()
        .with_close_policy(ClosePolicy::ExitWhenAllClosed)
        .with_initial_window(WindowOpenOptions::new("a").route("/a"))
        .with_initial_window(WindowOpenOptions::new("b").route("/b"));
    let plugin = MultiWindowPlugin::with_config(cfg).unwrap();
    let registry = plugin.registry();

    let mut host = AppLifecycle::with_target_and_capacity(
        "PolicyApp",
        "dev.draki.policy",
        EngineKind::Gpui,
        TargetPlatform::Linux,
        32,
    );
    let rx = host.command_receiver();
    host.register_plugin(plugin).unwrap();
    host.boot().unwrap();
    let _ = rx.try_iter().count(); // drain initial Open commands

    // When TSX triggers `close_all`
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "close_all",
        "",
    )));
    // Then both secondary windows receive Close commands and "close_all_result" reports "2"
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Window(WindowCommand::for_window("a", WindowCommand::Close))
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Window(WindowCommand::for_window("b", WindowCommand::Close))
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "close_all_result", "\"2\""))
    );

    // When the OS closes "a", "b", and finally "main"
    host.dispatch_event(&SystemEvent::WindowClosed {
        window_id: "a".to_string(),
    });
    host.dispatch_event(&SystemEvent::WindowClosed {
        window_id: "b".to_string(),
    });
    assert_eq!(registry.labels(), vec!["main"]);
    assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

    host.dispatch_event(&SystemEvent::WindowClosed {
        window_id: "main".to_string(),
    });
    // Then the app exits cleanly once the final window closes
    assert!(registry.is_empty());
    assert_eq!(rx.try_recv().unwrap(), AppCommand::Exit);

    // Verify invalid plugin config errors are typed
    let err = MultiWindowPlugin::with_config(
        MultiWindowConfig::new().with_initial_window(WindowOpenOptions::new("main")),
    )
    .err()
    .expect("main label must be rejected");
    assert!(matches!(err, MultiWindowError::ReservedPrimaryLabel));
}
