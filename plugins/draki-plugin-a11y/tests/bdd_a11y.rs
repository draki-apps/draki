//! Executable Gherkin BDD runner for `tests/bdd/features/12_a11y_plugin.feature` (`@rust`).

use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_plugin_a11y::{
    A11yAuditReport, A11yAuditRule, A11yAuditSeverity, A11yError, A11yEvent, A11yEventListener,
    A11yLivePoliteness, A11yNode, A11yNodeId, A11yPlugin, A11yPreferences, A11yRect, A11yRole,
    A11yState, A11yTree, AccessKitBackend, CheckedState, FocusManager, LiveRegionAnnouncer,
    PLUGIN_NAME, WebAriaBackend, audit_tree, composite_over, contrast_ratio, relative_luminance,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, EngineKind, PluginEvent,
    SystemEvent, TargetPlatform, WindowHandleRef,
};

fn id(raw: &str) -> A11yNodeId {
    A11yNodeId::new(raw).expect("valid A11yNodeId")
}

struct RecordingA11yListener {
    events: Arc<Mutex<Vec<A11yEvent>>>,
}

impl RecordingA11yListener {
    fn new() -> (Self, Arc<Mutex<Vec<A11yEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                events: Arc::clone(&events),
            },
            events,
        )
    }
}

impl A11yEventListener for RecordingA11yListener {
    fn on_a11y_event(&self, event: &A11yEvent) {
        self.events
            .lock()
            .expect("recording a11y events mutex poisoned")
            .push(event.clone());
    }
}

#[derive(Default)]
struct A11yWorld {
    tree: Option<A11yTree>,
    focus: FocusManager,
    tree_update: Option<accesskit::TreeUpdate>,
    forward_visits: Vec<A11yNodeId>,
    roving_results: Vec<Option<A11yNodeId>>,
    // Desktop + Web (WebAriaBackend) lifecycle state
    desktop_host: Option<AppLifecycle>,
    desktop_rx: Option<CommandReceiver>,
    desktop_backend: Option<Arc<AccessKitBackend>>,
    desktop_listener_events: Option<Arc<Mutex<Vec<A11yEvent>>>>,
    web_host: Option<AppLifecycle>,
    web_rx: Option<CommandReceiver>,
    web_backend: Option<Arc<WebAriaBackend>>,
    web_listener_events: Option<Arc<Mutex<Vec<A11yEvent>>>>,
    announcer: Option<LiveRegionAnnouncer>,
    // Audit state
    defective_tree: Option<A11yTree>,
    audit_report: Option<A11yAuditReport>,
}

fn drain_a11y_commands(rx: &CommandReceiver) -> Vec<A11yEvent> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                let decoded: A11yEvent = serde_json::from_str(&pe.payload)
                    .unwrap_or_else(|e| panic!("invalid A11yEvent JSON for `{}`: {e}", pe.kind));
                assert_eq!(decoded.event_kind(), pe.kind);
                out.push(decoded);
            }
            other => panic!("unexpected AppCommand: {other:?}"),
        }
    }
    assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
    out
}

fn execute_step(world: &mut A11yWorld, step: &Step) {
    match step.text.as_str() {
        "a Draki view annotated with a11yProps roles, labels, states, bounds, and heading levels" =>
        {
            let bounds = A11yRect::new(10.0, 20.0, 120.0, 32.0).expect("valid bounds");
            let heading = A11yNode::new(id("settings-heading"), A11yRole::Heading)
                .with_label("Settings")
                .with_heading_level(2)
                .expect("heading level");
            let checkbox =
                A11yNode::new(id("select-all"), A11yRole::Checkbox).with_state(A11yState {
                    label: Some("Select All".to_string()),
                    checked: Some(CheckedState::Mixed),
                    bounds: Some(bounds),
                    ..Default::default()
                });
            let mut tree =
                A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Draki"));
            tree.insert_child(&id("win"), heading)
                .expect("insert heading");
            tree.insert_child(&id("win"), checkbox)
                .expect("insert checkbox");

            let stored_heading = tree.node(&id("settings-heading")).expect("heading node");
            assert_eq!(stored_heading.role, A11yRole::Heading);
            assert_eq!(stored_heading.state.label.as_deref(), Some("Settings"));
            assert_eq!(stored_heading.state.level, Some(2));

            let stored_check = tree.node(&id("select-all")).expect("checkbox node");
            assert_eq!(stored_check.role, A11yRole::Checkbox);
            assert_eq!(stored_check.state.label.as_deref(), Some("Select All"));
            assert_eq!(stored_check.state.checked, Some(CheckedState::Mixed));
            let stored_bounds = stored_check.state.bounds.expect("bounds");
            assert_eq!(stored_bounds.x(), 10.0);
            assert_eq!(stored_bounds.y(), 20.0);
            assert_eq!(stored_bounds.width(), 120.0);
            assert_eq!(stored_bounds.height(), 32.0);
        }
        "an A11yTree containing window, main landmark, heading, checkbox, slider, and button nodes" =>
        {
            let mut tree =
                A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Draki"));
            tree.insert_child(
                &id("win"),
                A11yNode::new(id("main"), A11yRole::Main).with_label("Workspace"),
            )
            .expect("insert main");
            tree.insert_child(
                &id("main"),
                A11yNode::new(id("heading"), A11yRole::Heading)
                    .with_label("Settings")
                    .with_heading_level(2)
                    .expect("valid heading level 2"),
            )
            .expect("insert heading");
            tree.insert_child(
                &id("main"),
                A11yNode::new(id("chk"), A11yRole::Checkbox).with_state(A11yState {
                    label: Some("Select All".to_string()),
                    checked: Some(CheckedState::Mixed),
                    bounds: Some(A11yRect::new(10.0, 20.0, 120.0, 32.0).expect("bounds")),
                    ..Default::default()
                }),
            )
            .expect("insert checkbox");
            tree.insert_child(
                &id("main"),
                A11yNode::new(id("slider"), A11yRole::Slider).with_state(A11yState {
                    label: Some("Volume".to_string()),
                    value_now: Some(60.0),
                    value_min: Some(0.0),
                    value_max: Some(100.0),
                    ..Default::default()
                }),
            )
            .expect("insert slider");
            tree.insert_child(
                &id("main"),
                A11yNode::new(id("save-btn"), A11yRole::Button).with_state(A11yState {
                    label: Some("Save".to_string()),
                    live: A11yLivePoliteness::Polite,
                    ..Default::default()
                }),
            )
            .expect("insert button");
            world.tree = Some(tree);
        }
        "the semantic tree is converted via to_accesskit_update" => {
            let tree = world.tree.as_ref().expect("tree initialized");
            world.tree_update = Some(tree.to_accesskit_update());
        }
        "the resulting accesskit::TreeUpdate contains TreeInfo with root and toolkit metadata" => {
            let tree = world.tree.as_ref().expect("tree");
            let update = world.tree_update.as_ref().expect("tree_update");
            assert_eq!(update.tree_id, accesskit::TreeId::ROOT);
            let info = update.tree.as_ref().expect("TreeInfo must be present");
            assert_eq!(info.root, tree.accesskit_node_id(&id("win")).expect("root"));
            assert_eq!(info.toolkit_name.as_deref(), Some("draki"));
            assert_eq!(update.nodes.len(), 6);
        }
        "every reachable node maps to its corresponding accesskit::Role, Toggled, Live, Rect, and zero-based level" =>
        {
            let update = world.tree_update.as_ref().expect("tree_update");
            let by_author = |author: &str| -> &accesskit::Node {
                update
                    .nodes
                    .iter()
                    .find(|(_, node)| node.author_id() == Some(author))
                    .map(|(_, node)| node)
                    .unwrap_or_else(|| panic!("missing AccessKit node `{author}`"))
            };
            assert_eq!(by_author("win").role(), accesskit::Role::Window);
            assert_eq!(by_author("main").role(), accesskit::Role::Main);

            let heading = by_author("heading");
            assert_eq!(heading.role(), accesskit::Role::Heading);
            assert_eq!(heading.level(), Some(1), "H2 maps to zero-based level 1");

            let chk = by_author("chk");
            assert_eq!(chk.role(), accesskit::Role::CheckBox);
            assert_eq!(chk.toggled(), Some(accesskit::Toggled::Mixed));
            assert_eq!(
                chk.bounds(),
                Some(accesskit::Rect::new(10.0, 20.0, 130.0, 52.0))
            );

            let slider = by_author("slider");
            assert_eq!(slider.role(), accesskit::Role::Slider);
            assert_eq!(slider.numeric_value(), Some(60.0));

            let btn = by_author("save-btn");
            assert_eq!(btn.role(), accesskit::Role::Button);
            assert_eq!(btn.live(), Some(accesskit::Live::Polite));
        }
        "a11yProps rejects invalid heading levels outside 1..=6, empty roles, and blank labels with StaticEvalError" =>
        {
            // Rust counterpart invariant checks for invalid heading levels, empty node IDs, and bad bounds.
            assert_eq!(
                A11yNode::new(id("bad-h0"), A11yRole::Heading).with_heading_level(0),
                Err(A11yError::InvalidHeadingLevel { level: 0 })
            );
            assert_eq!(
                A11yNode::new(id("bad-h7"), A11yRole::Heading).with_heading_level(7),
                Err(A11yError::InvalidHeadingLevel { level: 7 })
            );
            assert_eq!(A11yNodeId::new("   "), Err(A11yError::EmptyNodeId));
            assert!(A11yRect::new(0.0, 0.0, -1.0, 10.0).is_err());
        }
        "an A11yTree with positive tab_index controls, natural tab_index 0 controls, a disabled button, a negative tab_index control, and a hidden subtree containing an interactive button" =>
        {
            let mut tree =
                A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("App"));
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("natural-1"), A11yRole::Button).with_label("Natural 1"),
            )
            .expect("natural-1");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("pos-2"), A11yRole::Button).with_state(A11yState {
                    label: Some("Pos 2".to_string()),
                    tab_index: Some(2),
                    ..Default::default()
                }),
            )
            .expect("pos-2");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("disabled-btn"), A11yRole::Button).with_state(A11yState {
                    label: Some("Disabled".to_string()),
                    disabled: true,
                    tab_index: Some(1),
                    ..Default::default()
                }),
            )
            .expect("disabled-btn");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("pos-1"), A11yRole::Link).with_state(A11yState {
                    label: Some("Pos 1".to_string()),
                    tab_index: Some(1),
                    ..Default::default()
                }),
            )
            .expect("pos-1");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("neg-tab"), A11yRole::Button).with_state(A11yState {
                    label: Some("Negative".to_string()),
                    tab_index: Some(-1),
                    ..Default::default()
                }),
            )
            .expect("neg-tab");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("hidden-panel"), A11yRole::Region).with_state(A11yState {
                    hidden: true,
                    ..Default::default()
                }),
            )
            .expect("hidden-panel");
            tree.insert_child(
                &id("hidden-panel"),
                A11yNode::new(id("hidden-btn"), A11yRole::Button).with_label("Hidden Action"),
            )
            .expect("hidden-btn");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("natural-2"), A11yRole::TextInput).with_label("Search"),
            )
            .expect("natural-2");
            world.tree = Some(tree);
            world.focus = FocusManager::new();
        }
        "the user presses Tab repeatedly through FocusManager::focus_next" => {
            let tree = world.tree.as_mut().expect("tree");
            world.forward_visits.clear();
            for _ in 0..4 {
                world
                    .forward_visits
                    .push(world.focus.focus_next(tree).expect("tabbable control"));
            }
        }
        "focus visits positive tab_index controls in ascending order before natural document order" =>
        {
            assert_eq!(
                world.forward_visits,
                vec![id("pos-1"), id("pos-2"), id("natural-1"), id("natural-2")]
            );
        }
        "focus wraps around cleanly while skipping disabled, negative tab_index, and hidden-subtree nodes" =>
        {
            let tree = world.tree.as_mut().expect("tree");
            assert_eq!(world.focus.focus_next(tree), Some(id("pos-1")));
            for ineligible in ["disabled-btn", "neg-tab", "hidden-btn"] {
                assert!(!world.forward_visits.contains(&id(ineligible)));
            }
        }
        "Shift+Tab via FocusManager::focus_prev traverses the exact reverse order" => {
            let tree = world.tree.as_mut().expect("tree");
            let mut reverse = Vec::new();
            for _ in 0..4 {
                reverse.push(world.focus.focus_prev(tree).expect("prev focus"));
            }
            assert_eq!(
                reverse,
                vec![id("natural-2"), id("natural-1"), id("pos-2"), id("pos-1")]
            );
        }
        "focus is currently on a trigger button in the main document" => {
            let mut tree =
                A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("App"));
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("trigger-btn"), A11yRole::Button).with_label("Open Dialog"),
            )
            .expect("trigger-btn");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("outside-link"), A11yRole::Link).with_label("Docs"),
            )
            .expect("outside-link");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("outer-dialog"), A11yRole::Dialog).with_state(A11yState {
                    label: Some("Settings".to_string()),
                    modal: true,
                    ..Default::default()
                }),
            )
            .expect("outer-dialog");
            tree.insert_child(
                &id("outer-dialog"),
                A11yNode::new(id("outer-toggle"), A11yRole::Switch).with_label("Dark Mode"),
            )
            .expect("outer-toggle");
            tree.insert_child(
                &id("outer-dialog"),
                A11yNode::new(id("outer-delete"), A11yRole::Button).with_label("Delete"),
            )
            .expect("outer-delete");
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("inner-alert"), A11yRole::AlertDialog).with_state(A11yState {
                    label: Some("Confirm Delete".to_string()),
                    modal: true,
                    ..Default::default()
                }),
            )
            .expect("inner-alert");
            tree.insert_child(
                &id("inner-alert"),
                A11yNode::new(id("alert-cancel"), A11yRole::Button).with_label("Cancel"),
            )
            .expect("alert-cancel");
            tree.insert_child(
                &id("inner-alert"),
                A11yNode::new(id("alert-ok"), A11yRole::Button).with_label("Confirm"),
            )
            .expect("alert-ok");

            let mut focus = FocusManager::new();
            focus
                .focus_node(&mut tree, &id("trigger-btn"))
                .expect("focus trigger");
            assert_eq!(focus.focused(), Some(&id("trigger-btn")));
            world.tree = Some(tree);
            world.focus = focus;
        }
        "an outer dialog focus trap is pushed via push_trap" => {
            let tree = world.tree.as_mut().expect("tree");
            assert_eq!(
                world
                    .focus
                    .push_trap(tree, id("outer-dialog"))
                    .expect("push outer trap"),
                Some(id("outer-toggle"))
            );
        }
        "Tab and Shift+Tab cycle strictly within the outer dialog's focusable controls" => {
            let tree = world.tree.as_mut().expect("tree");
            assert_eq!(world.focus.focus_next(tree), Some(id("outer-delete")));
            assert_eq!(world.focus.focus_next(tree), Some(id("outer-toggle")));
            assert_eq!(world.focus.focus_prev(tree), Some(id("outer-delete")));
        }
        "a nested confirmation alert dialog trap is pushed on top of the outer dialog" => {
            let tree = world.tree.as_mut().expect("tree");
            assert_eq!(
                world
                    .focus
                    .push_trap(tree, id("inner-alert"))
                    .expect("push nested trap"),
                Some(id("alert-cancel"))
            );
            assert_eq!(world.focus.trap_depth(), 2);
        }
        "Tab cycles strictly within the nested alert dialog and direct focus outside the trap is rejected" =>
        {
            let tree = world.tree.as_mut().expect("tree");
            assert_eq!(world.focus.focus_next(tree), Some(id("alert-ok")));
            assert_eq!(world.focus.focus_next(tree), Some(id("alert-cancel")));
            assert_eq!(
                world.focus.focus_node(tree, &id("outer-delete")),
                Err(A11yError::NotFocusable {
                    id: "outer-delete".to_string()
                })
            );
            assert_eq!(
                world.focus.focus_node(tree, &id("outside-link")),
                Err(A11yError::NotFocusable {
                    id: "outside-link".to_string()
                })
            );
        }
        "the nested trap is popped via pop_trap" => {
            let tree = world.tree.as_mut().expect("tree");
            let restored = world.focus.pop_trap(tree).expect("pop nested trap");
            assert_eq!(restored, Some(id("outer-delete")));
        }
        "focus automatically restores to the previously focused control inside the outer dialog" => {
            assert_eq!(world.focus.focused(), Some(&id("outer-delete")));
            assert_eq!(world.focus.trap_depth(), 1);
            assert_eq!(world.focus.active_trap(), Some(&id("outer-dialog")));
        }
        "the outer trap is popped via pop_trap" => {
            let tree = world.tree.as_mut().expect("tree");
            let restored = world.focus.pop_trap(tree).expect("pop outer trap");
            assert_eq!(restored, Some(id("trigger-btn")));
        }
        "focus automatically restores to the original trigger button in the main document" => {
            assert_eq!(world.focus.focused(), Some(&id("trigger-btn")));
            assert_eq!(world.focus.trap_depth(), 0);
            assert_eq!(world.focus.active_trap(), None);
        }
        "a TabList container holding three Tab items where the middle tab is disabled" => {
            let mut tree =
                A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("Tabs"));
            tree.insert_child(
                &id("root"),
                A11yNode::new(id("tablist"), A11yRole::TabList).with_label("Views"),
            )
            .expect("tablist");
            tree.insert_child(
                &id("tablist"),
                A11yNode::new(id("tab-1"), A11yRole::Tab).with_state(A11yState {
                    label: Some("Code".to_string()),
                    tab_index: Some(0),
                    ..Default::default()
                }),
            )
            .expect("tab-1");
            tree.insert_child(
                &id("tablist"),
                A11yNode::new(id("tab-2"), A11yRole::Tab).with_state(A11yState {
                    label: Some("Disabled".to_string()),
                    disabled: true,
                    tab_index: Some(-1),
                    ..Default::default()
                }),
            )
            .expect("tab-2");
            tree.insert_child(
                &id("tablist"),
                A11yNode::new(id("tab-3"), A11yRole::Tab).with_state(A11yState {
                    label: Some("Preview".to_string()),
                    tab_index: Some(-1),
                    ..Default::default()
                }),
            )
            .expect("tab-3");
            world.tree = Some(tree);
            world.focus = FocusManager::new();
        }
        "move_in_group is invoked with delta +1 and -1" => {
            let tree = world.tree.as_mut().expect("tree");
            world.focus.focus_node(tree, &id("tab-1")).expect("tab-1");
            let next_a = world
                .focus
                .move_in_group(tree, &id("tablist"), 1)
                .expect("move +1");
            let next_b = world
                .focus
                .move_in_group(tree, &id("tablist"), 1)
                .expect("move +1 wrap");
            let prev_a = world
                .focus
                .move_in_group(tree, &id("tablist"), -1)
                .expect("move -1 wrap");
            world.roving_results = vec![next_a, next_b, prev_a];
        }
        "focus skips the disabled tab and wraps between enabled tabs" => {
            assert_eq!(
                world.roving_results,
                vec![Some(id("tab-3")), Some(id("tab-1")), Some(id("tab-3"))]
            );
        }
        "the active tab receives tab_index 0 while inactive sibling tabs receive tab_index -1" => {
            let tree = world.tree.as_ref().expect("tree");
            assert_eq!(
                tree.node(&id("tab-3")).expect("tab-3").state.tab_index,
                Some(0)
            );
            assert_eq!(
                tree.node(&id("tab-1")).expect("tab-1").state.tab_index,
                Some(-1)
            );
            assert_eq!(
                tree.node(&id("tab-2")).expect("tab-2").state.tab_index,
                Some(-1)
            );
        }
        "an A11yPlugin registered on AppLifecycle across desktop and WASM targets" => {
            let mut sample_tree =
                A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Draki"));
            sample_tree
                .insert_child(
                    &id("win"),
                    A11yNode::new(id("status-live"), A11yRole::Status).with_state(A11yState {
                        label: Some("Ready".to_string()),
                        live: A11yLivePoliteness::Polite,
                        ..Default::default()
                    }),
                )
                .expect("insert status-live");

            // Desktop target using AccessKitBackend (bounded announcement capacity = 3)
            let desktop_backend = Arc::new(AccessKitBackend::with_capacity(16, 3));
            let (desktop_listener, desktop_events) = RecordingA11yListener::new();
            let desktop_plugin = A11yPlugin::with_backend(Arc::clone(&desktop_backend))
                .with_tree(sample_tree.clone())
                .with_listener(Arc::new(desktop_listener));
            let mut desktop_host = AppLifecycle::with_target_and_capacity(
                "A11yDesktopBdd",
                "dev.draki.a11y.desktop",
                EngineKind::Iced,
                TargetPlatform::Macos,
                32,
            );
            let desktop_rx = desktop_host.command_receiver();
            desktop_host
                .register_plugin(desktop_plugin)
                .expect("register desktop a11y plugin");
            desktop_host.boot().expect("boot desktop a11y");
            desktop_host
                .notify_window_ready(&WindowHandleRef::headless("main"))
                .expect("window ready");

            // Web/WASM target using WebAriaBackend (bounded announcement capacity = 3)
            let web_backend = Arc::new(WebAriaBackend::with_capacity(3));
            let (web_listener, web_events) = RecordingA11yListener::new();
            let web_plugin = A11yPlugin::with_backend(Arc::clone(&web_backend))
                .with_tree(sample_tree)
                .with_listener(Arc::new(web_listener));
            let mut web_host = AppLifecycle::with_target_and_capacity(
                "A11yWebBdd",
                "dev.draki.a11y.web",
                EngineKind::Gpui,
                TargetPlatform::Wasm,
                32,
            );
            let web_rx = web_host.command_receiver();
            web_host
                .register_plugin(web_plugin)
                .expect("register web a11y plugin");
            web_host.boot().expect("boot web a11y");

            // Verify WebAriaBackend converted the tree update into inspectable ARIA attributes.
            let status_attrs = web_backend
                .author_aria_attributes("status-live")
                .expect("WebAriaBackend must index status-live ARIA attributes");
            assert_eq!(status_attrs.get("role").map(String::as_str), Some("status"));
            assert_eq!(
                status_attrs.get("aria-live").map(String::as_str),
                Some("polite")
            );
            assert_eq!(
                status_attrs.get("aria-label").map(String::as_str),
                Some("Ready")
            );

            world.desktop_host = Some(desktop_host);
            world.desktop_rx = Some(desktop_rx);
            world.desktop_backend = Some(desktop_backend);
            world.desktop_listener_events = Some(desktop_events);
            world.web_host = Some(web_host);
            world.web_rx = Some(web_rx);
            world.web_backend = Some(web_backend);
            world.web_listener_events = Some(web_events);
            world.announcer = Some(LiveRegionAnnouncer::new(3));
        }
        "polite and assertive announcements are dispatched via a11y.announce or SystemEvent::Plugin commands" =>
        {
            let payloads = [
                "Msg 1\npolite",
                "Msg 2\nassertive",
                r#"{"message":"Msg 3","politeness":"polite"}"#,
                r#"{"message":"Msg 4","politeness":"assertive"}"#,
                "Msg 5\npolite",
            ];
            let desktop_host = world.desktop_host.as_mut().expect("desktop_host");
            let web_host = world.web_host.as_mut().expect("web_host");
            for payload in payloads {
                let ev = SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "announce", payload));
                desktop_host.dispatch_event(&ev);
                web_host.dispatch_event(&ev);
            }

            let announcer = world.announcer.as_mut().expect("announcer");
            for i in 1..=5 {
                let politeness = if i % 2 == 0 {
                    A11yLivePoliteness::Assertive
                } else {
                    A11yLivePoliteness::Polite
                };
                announcer
                    .announce(format!("Msg {i}"), politeness)
                    .expect("announcer record");
            }
        }
        "the bounded announcement history preserves the newest records without exceeding capacity" =>
        {
            let announcer = world.announcer.as_ref().expect("announcer");
            assert_eq!(announcer.history().len(), 3);
            let announcer_seqs: Vec<u64> = announcer.history().iter().map(|r| r.sequence).collect();
            assert_eq!(announcer_seqs, vec![3, 4, 5]);

            let desktop_records = world
                .desktop_backend
                .as_ref()
                .expect("desktop_backend")
                .announcements();
            assert_eq!(desktop_records.len(), 3);
            assert_eq!(
                desktop_records
                    .iter()
                    .map(|r| (r.sequence, r.message.as_str(), r.politeness))
                    .collect::<Vec<_>>(),
                vec![
                    (3, "Msg 3", A11yLivePoliteness::Polite),
                    (4, "Msg 4", A11yLivePoliteness::Assertive),
                    (5, "Msg 5", A11yLivePoliteness::Polite),
                ]
            );

            let web_records = world
                .web_backend
                .as_ref()
                .expect("web_backend")
                .announcements();
            assert_eq!(web_records.len(), 3);
            assert_eq!(
                web_records
                    .iter()
                    .map(|r| (r.sequence, r.message.as_str(), r.politeness))
                    .collect::<Vec<_>>(),
                vec![
                    (3, "Msg 3", A11yLivePoliteness::Polite),
                    (4, "Msg 4", A11yLivePoliteness::Assertive),
                    (5, "Msg 5", A11yLivePoliteness::Polite),
                ]
            );
        }
        "A11yEvent::Announcement is delivered to both A11yEventListener and AppHandle PluginEvent commands" =>
        {
            let expected: Vec<A11yEvent> = (1..=5)
                .map(|seq| A11yEvent::Announcement {
                    sequence: seq,
                    message: format!("Msg {seq}"),
                    politeness: if seq % 2 == 0 {
                        A11yLivePoliteness::Assertive
                    } else {
                        A11yLivePoliteness::Polite
                    },
                })
                .collect();

            let desktop_listener = world
                .desktop_listener_events
                .as_ref()
                .expect("desktop_listener")
                .lock()
                .expect("desktop listener mutex")
                .clone();
            assert_eq!(desktop_listener, expected);
            assert_eq!(
                drain_a11y_commands(world.desktop_rx.as_ref().expect("desktop_rx")),
                expected
            );

            let web_listener = world
                .web_listener_events
                .as_ref()
                .expect("web_listener")
                .lock()
                .expect("web listener mutex")
                .clone();
            assert_eq!(web_listener, expected);
            assert_eq!(
                drain_a11y_commands(world.web_rx.as_ref().expect("web_rx")),
                expected
            );
        }
        "reduced_motion and high_contrast preference updates propagate to the backend and listeners" =>
        {
            let desktop_host = world.desktop_host.as_mut().expect("desktop_host");
            let web_host = world.web_host.as_mut().expect("web_host");
            let rm_ev =
                SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "set_reduced_motion", "true"));
            let hc_ev = SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_high_contrast",
                r#"{"enabled":true}"#,
            ));
            desktop_host.dispatch_event(&rm_ev);
            desktop_host.dispatch_event(&hc_ev);
            web_host.dispatch_event(&rm_ev);
            web_host.dispatch_event(&hc_ev);

            let expected_prefs = A11yPreferences {
                reduced_motion: true,
                high_contrast: true,
                screen_reader_active: false,
            };
            assert_eq!(
                world
                    .desktop_backend
                    .as_ref()
                    .expect("desktop_backend")
                    .preferences(),
                expected_prefs
            );
            assert_eq!(
                world
                    .web_backend
                    .as_ref()
                    .expect("web_backend")
                    .preferences(),
                expected_prefs
            );

            let desktop_cmds = drain_a11y_commands(world.desktop_rx.as_ref().expect("desktop_rx"));
            let web_cmds = drain_a11y_commands(world.web_rx.as_ref().expect("web_rx"));
            assert_eq!(desktop_cmds.len(), 2);
            assert_eq!(
                desktop_cmds[1],
                A11yEvent::PreferencesChanged(expected_prefs)
            );
            assert_eq!(web_cmds, desktop_cmds);
        }
        "a Rust A11yTree and a lowered TypeScript IrNode tree containing accessibility defects" => {
            world.defective_tree = Some(
                A11yTree::from_raw_nodes(
                    id("root"),
                    vec![
                        A11yNode::new(id("root"), A11yRole::Window)
                            .with_state(A11yState {
                                label: Some("App".to_string()),
                                bg_rgba: Some([255, 255, 255, 255]),
                                ..Default::default()
                            })
                            .with_children(vec![
                                id("h1"),
                                id("h4-skip"),
                                id("h-invalid"),
                                id("nameless-btn"),
                                id("dup-node"),
                                id("low-contrast"),
                                id("hidden-box"),
                                id("bad-modal"),
                            ]),
                        A11yNode::new(id("h1"), A11yRole::Heading).with_state(A11yState {
                            label: Some("Overview".to_string()),
                            level: Some(1),
                            ..Default::default()
                        }),
                        A11yNode::new(id("h4-skip"), A11yRole::Heading).with_state(A11yState {
                            label: Some("Deep".to_string()),
                            level: Some(4),
                            ..Default::default()
                        }),
                        A11yNode::new(id("h-invalid"), A11yRole::Heading).with_state(A11yState {
                            label: Some("Invalid".to_string()),
                            level: Some(7),
                            ..Default::default()
                        }),
                        A11yNode::new(id("nameless-btn"), A11yRole::Button),
                        A11yNode::new(id("dup-node"), A11yRole::Generic).with_label("One"),
                        A11yNode::new(id("dup-node"), A11yRole::Generic).with_label("Two"),
                        A11yNode::new(id("low-contrast"), A11yRole::Generic).with_state(
                            A11yState {
                                label: Some("Muted".to_string()),
                                fg_rgba: Some([170, 170, 170, 255]),
                                ..Default::default()
                            },
                        ),
                        A11yNode::new(id("hidden-box"), A11yRole::Region)
                            .with_state(A11yState {
                                hidden: true,
                                ..Default::default()
                            })
                            .with_children(vec![id("hidden-btn")]),
                        A11yNode::new(id("hidden-btn"), A11yRole::Button).with_label("Hidden"),
                        A11yNode::new(id("bad-modal"), A11yRole::Dialog).with_state(A11yState {
                            modal: true,
                            ..Default::default()
                        }),
                    ],
                )
                .expect("build defective tree"),
            );
        }
        "audit_tree and auditIrTree evaluate the trees" => {
            let tree = world.defective_tree.as_ref().expect("defective tree");
            world.audit_report = Some(audit_tree(tree));
        }
        "exact WCAG 2.1 relative luminance and alpha-composited contrast ratios flag light and dark pairs below 4.5:1 AA" =>
        {
            assert!((relative_luminance([0, 0, 0]) - 0.0).abs() < 1e-12);
            assert!((relative_luminance([255, 255, 255]) - 1.0).abs() < 1e-12);
            assert!((contrast_ratio([0, 0, 0, 255], [255, 255, 255, 255]) - 21.0).abs() < 1e-9);
            assert!(contrast_ratio([0x76, 0x76, 0x76, 255], [255, 255, 255, 255]) >= 4.5);
            assert!(contrast_ratio([0x77, 0x77, 0x77, 255], [255, 255, 255, 255]) < 4.5);
            assert_eq!(
                composite_over([0, 0, 0, 128], [255, 255, 255, 255]),
                [127, 127, 127, 255]
            );
            // Dark mode low-contrast pair (#18181b on #09090b) fails 4.5:1 AA
            assert!(contrast_ratio([0x18, 0x18, 0x1b, 255], [0x09, 0x09, 0x0b, 255]) < 4.5);

            let report = world.audit_report.as_ref().expect("audit_report");
            assert!(
                report
                    .findings
                    .iter()
                    .any(|f| f.rule == A11yAuditRule::InsufficientContrast)
            );
        }
        "interactive controls missing accessible names, heading skips (H1 to H4), invalid heading levels, focusable controls inside hidden subtrees, duplicate IDs, and unlabeled or empty modals are reported" =>
        {
            let report = world.audit_report.as_ref().expect("audit_report");
            assert!(report.has_errors());
            let rules: Vec<(A11yAuditRule, A11yAuditSeverity)> = report
                .findings
                .iter()
                .map(|f| (f.rule, f.severity))
                .collect();
            for expected in [
                (A11yAuditRule::DuplicateNodeId, A11yAuditSeverity::Error),
                (A11yAuditRule::HeadingLevelSkip, A11yAuditSeverity::Warning),
                (A11yAuditRule::InvalidHeadingLevel, A11yAuditSeverity::Error),
                (
                    A11yAuditRule::MissingAccessibleName,
                    A11yAuditSeverity::Error,
                ),
                (
                    A11yAuditRule::InsufficientContrast,
                    A11yAuditSeverity::Error,
                ),
                (
                    A11yAuditRule::FocusableInsideHidden,
                    A11yAuditSeverity::Error,
                ),
                (A11yAuditRule::ModalMissingLabel, A11yAuditSeverity::Error),
                (
                    A11yAuditRule::ModalMissingFocusableChild,
                    A11yAuditSeverity::Error,
                ),
            ] {
                assert!(
                    rules.contains(&expected),
                    "missing expected audit finding {expected:?} in {rules:?}"
                );
            }
        }
        "a compliant accessible tree passes both Rust and TypeScript audits with zero findings" => {
            let mut clean = A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_state(
                A11yState {
                    label: Some("Clean App".to_string()),
                    bg_rgba: Some([255, 255, 255, 255]),
                    ..Default::default()
                },
            ));
            clean
                .insert_child(
                    &id("win"),
                    A11yNode::new(id("h1"), A11yRole::Heading).with_state(A11yState {
                        label: Some("Title".to_string()),
                        level: Some(1),
                        fg_rgba: Some([17, 24, 39, 255]),
                        ..Default::default()
                    }),
                )
                .expect("h1");
            clean
                .insert_child(
                    &id("win"),
                    A11yNode::new(id("h2"), A11yRole::Heading).with_state(A11yState {
                        label: Some("Section".to_string()),
                        level: Some(2),
                        fg_rgba: Some([17, 24, 39, 255]),
                        ..Default::default()
                    }),
                )
                .expect("h2");
            clean
                .insert_child(
                    &id("win"),
                    A11yNode::new(id("submit"), A11yRole::Button).with_label("Submit"),
                )
                .expect("submit");
            clean
                .insert_child(
                    &id("win"),
                    A11yNode::new(id("modal"), A11yRole::Dialog).with_state(A11yState {
                        label: Some("Confirm".to_string()),
                        modal: true,
                        ..Default::default()
                    }),
                )
                .expect("modal");
            clean
                .insert_child(
                    &id("modal"),
                    A11yNode::new(id("modal-close"), A11yRole::Button).with_label("Close"),
                )
                .expect("modal-close");

            let report = audit_tree(&clean);
            assert!(
                report.is_clean(),
                "compliant tree must have zero findings, got: {report:?}"
            );
        }
        other => panic!("Unmatched Rust BDD step on line {}: {:?}", step.line, other),
    }
}

#[test]
fn bdd_a11y_plugin_rust_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/features/12_a11y_plugin.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<A11yWorld>(&feature, "rust", execute_step);
    assert_eq!(
        executed, 6,
        "expected all 6 @rust scenarios in 12_a11y_plugin.feature"
    );
}
