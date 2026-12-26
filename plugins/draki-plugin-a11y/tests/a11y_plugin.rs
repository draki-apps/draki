use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use draki_plugin_a11y::{
    A11yAuditOptions, A11yAuditRule, A11yAuditSeverity, A11yBackend, A11yError, A11yEvent,
    A11yEventListener, A11yLivePoliteness, A11yNode, A11yNodeId, A11yPlugin, A11yPreferences,
    A11yRect, A11yRole, A11yState, A11yTree, AccessKitBackend, AnnouncementRecord, CheckedState,
    FocusManager, InMemoryA11yBackend, LiveRegionAnnouncer, PLUGIN_NAME, WCAG_AAA_NORMAL_CONTRAST,
    audit_tree, audit_tree_with_options, composite_over, contrast_ratio, relative_luminance,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandTryRecvError, EngineKind, PluginError, PluginEvent,
    SystemEvent, TargetPlatform, WindowHandleRef,
};

fn id(raw: &str) -> A11yNodeId {
    A11yNodeId::new(raw).expect("test node id must be valid")
}

struct RecordingListener {
    events: Arc<Mutex<Vec<A11yEvent>>>,
}

impl RecordingListener {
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

impl A11yEventListener for RecordingListener {
    fn on_a11y_event(&self, event: &A11yEvent) {
        let mut guard = self
            .events
            .lock()
            .expect("recording a11y listener mutex poisoned");
        guard.push(event.clone());
    }
}

struct ToggleableBackend {
    fail_next: Arc<AtomicBool>,
    message: String,
    inner: InMemoryA11yBackend,
}

impl ToggleableBackend {
    fn new(fail_initially: bool, message: &str) -> Self {
        Self {
            fail_next: Arc::new(AtomicBool::new(fail_initially)),
            message: message.to_string(),
            inner: InMemoryA11yBackend::new(),
        }
    }

    fn set_failing(&self, failing: bool) {
        self.fail_next.store(failing, Ordering::SeqCst);
    }
}

impl A11yBackend for ToggleableBackend {
    fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError> {
        if self.fail_next.load(Ordering::SeqCst) {
            return Err(A11yError::BackendError(self.message.clone()));
        }
        self.inner.push_tree_update(update)
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        if self.fail_next.load(Ordering::SeqCst) {
            return Err(A11yError::BackendError(self.message.clone()));
        }
        self.inner.announce(record)
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        if self.fail_next.load(Ordering::SeqCst) {
            return Err(A11yError::BackendError(self.message.clone()));
        }
        self.inner.set_preferences(prefs)
    }
}

fn expected_accesskit_role(role: A11yRole) -> accesskit::Role {
    match role {
        A11yRole::Window => accesskit::Role::Window,
        A11yRole::Main => accesskit::Role::Main,
        A11yRole::Navigation => accesskit::Role::Navigation,
        A11yRole::Banner => accesskit::Role::Banner,
        A11yRole::Complementary => accesskit::Role::Complementary,
        A11yRole::ContentInfo => accesskit::Role::ContentInfo,
        A11yRole::Region => accesskit::Role::Region,
        A11yRole::Dialog => accesskit::Role::Dialog,
        A11yRole::AlertDialog => accesskit::Role::AlertDialog,
        A11yRole::Alert => accesskit::Role::Alert,
        A11yRole::Button => accesskit::Role::Button,
        A11yRole::Link => accesskit::Role::Link,
        A11yRole::Checkbox => accesskit::Role::CheckBox,
        A11yRole::Switch => accesskit::Role::Switch,
        A11yRole::Radio => accesskit::Role::RadioButton,
        A11yRole::TextInput => accesskit::Role::TextInput,
        A11yRole::Slider => accesskit::Role::Slider,
        A11yRole::ProgressBar => accesskit::Role::ProgressIndicator,
        A11yRole::TabList => accesskit::Role::TabList,
        A11yRole::Tab => accesskit::Role::Tab,
        A11yRole::TabPanel => accesskit::Role::TabPanel,
        A11yRole::Menu => accesskit::Role::Menu,
        A11yRole::MenuItem => accesskit::Role::MenuItem,
        A11yRole::List => accesskit::Role::List,
        A11yRole::ListItem => accesskit::Role::ListItem,
        A11yRole::Tree => accesskit::Role::Tree,
        A11yRole::TreeItem => accesskit::Role::TreeItem,
        A11yRole::Table => accesskit::Role::Table,
        A11yRole::Heading => accesskit::Role::Heading,
        A11yRole::Status => accesskit::Role::Status,
        A11yRole::Tooltip => accesskit::Role::Tooltip,
        A11yRole::Group => accesskit::Role::Group,
        A11yRole::Generic => accesskit::Role::GenericContainer,
    }
}

#[test]
fn exports_valid_accesskit_tree_update_with_labels_children_states_and_actions() {
    let all_roles = [
        A11yRole::Window,
        A11yRole::Main,
        A11yRole::Navigation,
        A11yRole::Banner,
        A11yRole::Complementary,
        A11yRole::ContentInfo,
        A11yRole::Region,
        A11yRole::Dialog,
        A11yRole::AlertDialog,
        A11yRole::Alert,
        A11yRole::Button,
        A11yRole::Link,
        A11yRole::Checkbox,
        A11yRole::Switch,
        A11yRole::Radio,
        A11yRole::TextInput,
        A11yRole::Slider,
        A11yRole::ProgressBar,
        A11yRole::TabList,
        A11yRole::Tab,
        A11yRole::TabPanel,
        A11yRole::Menu,
        A11yRole::MenuItem,
        A11yRole::List,
        A11yRole::ListItem,
        A11yRole::Tree,
        A11yRole::TreeItem,
        A11yRole::Table,
        A11yRole::Heading,
        A11yRole::Status,
        A11yRole::Tooltip,
        A11yRole::Group,
        A11yRole::Generic,
    ];
    for role in all_roles {
        assert_eq!(role.to_accesskit(), expected_accesskit_role(role));
    }

    let mut tree = A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Draki"));
    tree.insert_child(
        &id("win"),
        A11yNode::new(id("main"), A11yRole::Main).with_label("Workspace"),
    )
    .unwrap();
    let mut heading = A11yNode::new(id("title"), A11yRole::Heading)
        .with_label("Settings")
        .with_heading_level(2)
        .unwrap();
    heading.state.fg_rgba = Some([17, 24, 39, 255]);
    heading.state.bg_rgba = Some([255, 255, 255, 255]);
    tree.insert_child(&id("main"), heading).unwrap();
    tree.insert_child(
        &id("main"),
        A11yNode::new(id("select-all"), A11yRole::Checkbox).with_state(A11yState {
            label: Some("Select all files".to_string()),
            description: Some("Toggles every visible document".to_string()),
            checked: Some(CheckedState::Mixed),
            bounds: Some(A11yRect::new(10.0, 20.0, 120.0, 32.0).unwrap()),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("main"),
        A11yNode::new(id("volume"), A11yRole::Slider).with_state(A11yState {
            label: Some("Volume".to_string()),
            value_now: Some(65.0),
            value_min: Some(0.0),
            value_max: Some(100.0),
            value_text: Some("65%".to_string()),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("main"),
        A11yNode::new(id("email"), A11yRole::TextInput).with_state(A11yState {
            label: Some("Email".to_string()),
            required: true,
            invalid: true,
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("main"),
        A11yNode::new(id("accordion"), A11yRole::Button).with_state(A11yState {
            label: Some("Advanced".to_string()),
            pressed: Some(true),
            expanded: Some(false),
            selected: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("main"),
        A11yNode::new(id("disabled-accordion"), A11yRole::Button).with_state(A11yState {
            label: Some("Locked".to_string()),
            disabled: true,
            expanded: Some(false),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("main"),
        A11yNode::new(id("status"), A11yRole::Status).with_state(A11yState {
            label: Some("Saved".to_string()),
            live: A11yLivePoliteness::Polite,
            ..Default::default()
        }),
    )
    .unwrap();

    let mut focus = FocusManager::new();
    focus.focus_node(&mut tree, &id("volume")).unwrap();

    let update = tree.to_accesskit_update();
    assert_eq!(update.tree_id, accesskit::TreeId::ROOT);
    let tree_info = update.tree.expect("TreeUpdate must include TreeInfo");
    assert_eq!(tree_info.root, tree.accesskit_node_id(&id("win")).unwrap());
    assert_eq!(tree_info.toolkit_name.as_deref(), Some("draki"));
    assert_eq!(update.focus, tree.accesskit_node_id(&id("volume")).unwrap());
    assert_eq!(update.nodes.len(), 9);

    let by_author = |author: &str| -> &accesskit::Node {
        update
            .nodes
            .iter()
            .find(|(_, node)| node.author_id() == Some(author))
            .map(|(_, node)| node)
            .unwrap_or_else(|| panic!("missing AccessKit node for `{author}`"))
    };

    let win_node = by_author("win");
    assert_eq!(win_node.label(), Some("Draki"));
    assert_eq!(
        win_node.children(),
        &[tree.accesskit_node_id(&id("main")).unwrap()]
    );

    let main_node = by_author("main");
    assert_eq!(main_node.label(), Some("Workspace"));
    assert_eq!(
        main_node.children(),
        &[
            tree.accesskit_node_id(&id("title")).unwrap(),
            tree.accesskit_node_id(&id("select-all")).unwrap(),
            tree.accesskit_node_id(&id("volume")).unwrap(),
            tree.accesskit_node_id(&id("email")).unwrap(),
            tree.accesskit_node_id(&id("accordion")).unwrap(),
            tree.accesskit_node_id(&id("disabled-accordion")).unwrap(),
            tree.accesskit_node_id(&id("status")).unwrap(),
        ]
    );

    let heading_node = by_author("title");
    assert_eq!(heading_node.role(), accesskit::Role::Heading);
    assert_eq!(heading_node.label(), Some("Settings"));
    assert_eq!(heading_node.level(), Some(1));
    assert_eq!(
        heading_node.foreground_color(),
        Some(accesskit::Color {
            red: 17,
            green: 24,
            blue: 39,
            alpha: 255
        })
    );
    assert_eq!(
        heading_node.background_color(),
        Some(accesskit::Color {
            red: 255,
            green: 255,
            blue: 255,
            alpha: 255
        })
    );
    assert!(!heading_node.supports_action(accesskit::Action::Focus));

    let checkbox_node = by_author("select-all");
    assert_eq!(checkbox_node.label(), Some("Select all files"));
    assert_eq!(checkbox_node.toggled(), Some(accesskit::Toggled::Mixed));
    assert_eq!(
        checkbox_node.description(),
        Some("Toggles every visible document")
    );
    assert_eq!(
        checkbox_node.bounds(),
        Some(accesskit::Rect::new(10.0, 20.0, 130.0, 52.0))
    );
    assert!(checkbox_node.supports_action(accesskit::Action::Focus));
    assert!(checkbox_node.supports_action(accesskit::Action::Click));

    let slider_node = by_author("volume");
    assert_eq!(slider_node.label(), Some("Volume"));
    assert_eq!(slider_node.numeric_value(), Some(65.0));
    assert_eq!(slider_node.min_numeric_value(), Some(0.0));
    assert_eq!(slider_node.max_numeric_value(), Some(100.0));
    assert_eq!(slider_node.value(), Some("65%"));
    assert!(slider_node.supports_action(accesskit::Action::SetValue));
    assert!(slider_node.supports_action(accesskit::Action::Increment));
    assert!(slider_node.supports_action(accesskit::Action::Decrement));

    let email_node = by_author("email");
    assert_eq!(email_node.label(), Some("Email"));
    assert!(email_node.is_required());
    assert_eq!(email_node.invalid(), Some(accesskit::Invalid::True));
    assert!(email_node.supports_action(accesskit::Action::SetValue));

    let accordion_node = by_author("accordion");
    assert_eq!(accordion_node.toggled(), Some(accesskit::Toggled::True));
    assert_eq!(accordion_node.is_expanded(), Some(false));
    assert_eq!(accordion_node.is_selected(), Some(true));
    assert!(accordion_node.supports_action(accesskit::Action::Expand));
    assert!(accordion_node.supports_action(accesskit::Action::Collapse));
    assert!(accordion_node.supports_action(accesskit::Action::Click));

    // Disabled expandable node must NOT advertise Click, Focus, Expand, or Collapse.
    let disabled_accordion = by_author("disabled-accordion");
    assert!(disabled_accordion.is_disabled());
    assert!(!disabled_accordion.supports_action(accesskit::Action::Focus));
    assert!(!disabled_accordion.supports_action(accesskit::Action::Click));
    assert!(!disabled_accordion.supports_action(accesskit::Action::Expand));
    assert!(!disabled_accordion.supports_action(accesskit::Action::Collapse));

    let status_node = by_author("status");
    assert_eq!(status_node.label(), Some("Saved"));
    assert_eq!(status_node.live(), Some(accesskit::Live::Polite));
}

#[test]
fn tree_mutations_enforce_invariants_and_handle_cycles_and_diamonds_safely() {
    assert_eq!(A11yNodeId::new("   "), Err(A11yError::EmptyNodeId));
    assert_eq!(
        A11yNode::new(id("h"), A11yRole::Heading).with_heading_level(0),
        Err(A11yError::InvalidHeadingLevel { level: 0 })
    );
    assert_eq!(
        A11yNode::new(id("h"), A11yRole::Heading).with_heading_level(7),
        Err(A11yError::InvalidHeadingLevel { level: 7 })
    );

    let neg_bounds = A11yRect::new(0.0, 0.0, -5.0, 10.0).unwrap_err();
    assert!(matches!(
        neg_bounds,
        A11yError::InvalidBounds { ref message } if message.contains("non-negative")
    ));
    let nan_bounds = A11yRect::new(f64::NAN, 0.0, 10.0, 10.0).unwrap_err();
    assert!(matches!(
        nan_bounds,
        A11yError::InvalidBounds { ref message } if message.contains("finite")
    ));

    let missing_root = A11yTree::from_raw_nodes(
        id("missing"),
        vec![A11yNode::new(id("other"), A11yRole::Generic)],
    )
    .unwrap_err();
    assert_eq!(
        missing_root,
        A11yError::NodeNotFound {
            id: "missing".to_string()
        }
    );

    let mut tree = A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("Root"));
    assert_eq!(
        tree.insert_child(&id("ghost"), A11yNode::new(id("x"), A11yRole::Button)),
        Err(A11yError::NodeNotFound {
            id: "ghost".to_string()
        })
    );

    tree.insert_child(
        &id("root"),
        A11yNode::new(id("panel"), A11yRole::Region).with_label("Panel"),
    )
    .unwrap();
    tree.insert_child(
        &id("panel"),
        A11yNode::new(id("leaf"), A11yRole::Button).with_label("Leaf"),
    )
    .unwrap();

    let original_ak_id = tree.accesskit_node_id(&id("leaf")).unwrap();
    tree.update_node(A11yNode::new(id("leaf"), A11yRole::Button).with_label("Updated Leaf"))
        .unwrap();
    assert_eq!(
        tree.accesskit_node_id(&id("leaf")),
        Some(original_ak_id),
        "update_node must preserve AccessKit NodeId"
    );
    assert_eq!(
        tree.node(&id("leaf")).unwrap().state.label.as_deref(),
        Some("Updated Leaf")
    );
    assert_eq!(
        tree.update_node(A11yNode::new(id("nonexistent"), A11yRole::Button)),
        Err(A11yError::NodeNotFound {
            id: "nonexistent".to_string()
        })
    );

    let mut focus = FocusManager::new();
    focus.focus_node(&mut tree, &id("leaf")).unwrap();
    tree.remove_subtree(&id("panel")).unwrap();
    assert!(tree.node(&id("panel")).is_none());
    assert!(tree.node(&id("leaf")).is_none());
    assert!(tree.node_id_for_accesskit(original_ak_id).is_none());
    assert_eq!(tree.focused_id(), None);
    assert_eq!(
        tree.remove_subtree(&id("root")),
        Err(A11yError::CannotRemoveRoot {
            id: "root".to_string()
        })
    );
    assert_eq!(
        tree.remove_subtree(&id("panel")),
        Err(A11yError::NodeNotFound {
            id: "panel".to_string()
        })
    );

    // Diamond + duplicate children + cycle back to root in raw snapshot must produce a valid
    // single-parent AccessKit tree and never allow remove_subtree to delete root.
    let mut cyclic = A11yTree::from_raw_nodes(
        id("root"),
        vec![
            A11yNode::new(id("root"), A11yRole::Window).with_children(vec![
                id("p1"),
                id("shared"),
                id("shared"),
            ]),
            A11yNode::new(id("p1"), A11yRole::Group).with_children(vec![id("shared"), id("root")]),
            A11yNode::new(id("shared"), A11yRole::Button).with_label("Shared"),
        ],
    )
    .unwrap();

    let update = cyclic.to_accesskit_update();
    assert_eq!(update.nodes.len(), 3);
    let shared_ak = cyclic.accesskit_node_id(&id("shared")).unwrap();
    let parents_claiming_shared: usize = update
        .nodes
        .iter()
        .map(|(_, n)| n.children().iter().filter(|&&c| c == shared_ak).count())
        .sum();
    assert_eq!(
        parents_claiming_shared, 1,
        "AccessKit tree must claim each child node at most once"
    );

    cyclic.remove_subtree(&id("p1")).unwrap();
    assert!(
        cyclic.node(&id("root")).is_some(),
        "removing a subtree with a cycle back to root must never delete root"
    );
}

#[test]
fn tab_and_shift_tab_honor_tab_index_priority_skip_ineligible_and_support_skip_link_flow() {
    let mut tree = A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("App"));

    tree.insert_child(
        &id("root"),
        A11yNode::new(id("natural-first"), A11yRole::Button).with_label("First"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("pos-3"), A11yRole::Button).with_state(A11yState {
            label: Some("Priority 3".to_string()),
            tab_index: Some(3),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("disabled-btn"), A11yRole::Button).with_state(A11yState {
            label: Some("Disabled".to_string()),
            disabled: true,
            tab_index: Some(1),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("pos-1"), A11yRole::Link).with_state(A11yState {
            label: Some("Priority 1".to_string()),
            tab_index: Some(1),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("pos-2-a"), A11yRole::Button).with_state(A11yState {
            label: Some("Priority 2A".to_string()),
            tab_index: Some(2),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("main-landmark"), A11yRole::Main).with_state(A11yState {
            label: Some("Main Content".to_string()),
            tab_index: Some(-1),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("hidden-panel"), A11yRole::Region).with_state(A11yState {
            hidden: true,
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("hidden-panel"),
        A11yNode::new(id("hidden-child-btn"), A11yRole::Button).with_label("Invisible Action"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("pos-2-b"), A11yRole::Button).with_state(A11yState {
            label: Some("Priority 2B".to_string()),
            tab_index: Some(2),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("main-landmark"),
        A11yNode::new(id("natural-second"), A11yRole::TextInput).with_label("Search"),
    )
    .unwrap();

    let mut focus = FocusManager::new();
    let expected_forward = vec![
        id("pos-1"),
        id("pos-2-a"),
        id("pos-2-b"),
        id("pos-3"),
        id("natural-first"),
        id("natural-second"),
    ];
    assert_eq!(focus.tab_order(&tree), expected_forward);

    let mut visited_forward = Vec::new();
    for _ in 0..expected_forward.len() {
        visited_forward.push(focus.focus_next(&mut tree).expect("next focus"));
    }
    assert_eq!(visited_forward, expected_forward);
    assert_eq!(focus.focus_next(&mut tree), Some(id("pos-1")));

    let mut visited_backward = Vec::new();
    for _ in 0..expected_forward.len() {
        visited_backward.push(focus.focus_prev(&mut tree).expect("prev focus"));
    }
    let mut expected_backward = expected_forward;
    expected_backward.reverse();
    assert_eq!(visited_backward, expected_backward);

    // SkipLink flow: programmatic focus on tab_index = -1 landmark advances into its content on Tab
    // and retreats to the preceding tabbable control on Shift+Tab.
    assert_eq!(
        focus.focus_node(&mut tree, &id("main-landmark")),
        Ok(id("main-landmark"))
    );
    assert_eq!(focus.focus_next(&mut tree), Some(id("natural-second")));
    focus.focus_node(&mut tree, &id("main-landmark")).unwrap();
    assert_eq!(focus.focus_prev(&mut tree), Some(id("pos-2-a")));

    assert_eq!(
        focus.focus_node(&mut tree, &id("disabled-btn")),
        Err(A11yError::NotFocusable {
            id: "disabled-btn".to_string()
        })
    );
    assert_eq!(
        focus.focus_node(&mut tree, &id("hidden-child-btn")),
        Err(A11yError::NotFocusable {
            id: "hidden-child-btn".to_string()
        })
    );
    assert_eq!(
        focus.focus_node(&mut tree, &id("missing")),
        Err(A11yError::NodeNotFound {
            id: "missing".to_string()
        })
    );

    // Tree with zero focusable nodes returns None cleanly on Tab and Shift+Tab.
    let mut inert_tree =
        A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Inert"));
    let mut inert_focus = FocusManager::new();
    assert_eq!(inert_focus.focus_next(&mut inert_tree), None);
    assert_eq!(inert_focus.focus_prev(&mut inert_tree), None);
}

#[test]
fn nested_focus_trap_stack_confines_cycling_handles_empty_traps_and_restores_focus() {
    let mut tree = A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("App"));
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("open-settings"), A11yRole::Button).with_label("Open Settings"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("footer-link"), A11yRole::Link).with_label("Help"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("settings-modal"), A11yRole::Dialog).with_state(A11yState {
            label: Some("Settings".to_string()),
            modal: true,
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("settings-modal"),
        A11yNode::new(id("theme-toggle"), A11yRole::Switch).with_label("Dark Theme"),
    )
    .unwrap();
    tree.insert_child(
        &id("settings-modal"),
        A11yNode::new(id("delete-btn"), A11yRole::Button).with_label("Delete Workspace"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("confirm-dialog"), A11yRole::AlertDialog).with_state(A11yState {
            label: Some("Confirm Deletion".to_string()),
            modal: true,
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("confirm-dialog"),
        A11yNode::new(id("confirm-cancel"), A11yRole::Button).with_label("Cancel"),
    )
    .unwrap();
    tree.insert_child(
        &id("confirm-dialog"),
        A11yNode::new(id("confirm-ok"), A11yRole::Button).with_label("Confirm"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("empty-modal"), A11yRole::Dialog).with_state(A11yState {
            label: Some("Notice".to_string()),
            modal: true,
            tab_index: Some(-1),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("hidden-modal"), A11yRole::Dialog).with_state(A11yState {
            label: Some("Hidden".to_string()),
            hidden: true,
            ..Default::default()
        }),
    )
    .unwrap();

    let mut focus = FocusManager::new();
    assert_eq!(
        focus.push_trap(&mut tree, id("missing-modal")),
        Err(A11yError::NodeNotFound {
            id: "missing-modal".to_string()
        })
    );
    assert_eq!(
        focus.push_trap(&mut tree, id("hidden-modal")),
        Err(A11yError::NotFocusable {
            id: "hidden-modal".to_string()
        })
    );

    // Pushing a trap when nothing was focused restores None on pop.
    assert_eq!(
        focus.push_trap(&mut tree, id("empty-modal")).unwrap(),
        Some(id("empty-modal"))
    );
    assert_eq!(
        focus.focus_next(&mut tree),
        Some(id("empty-modal")),
        "Tab inside an empty trap with tab_index=-1 container must hold focus on the container"
    );
    assert_eq!(focus.pop_trap(&mut tree).unwrap(), None);

    focus.focus_node(&mut tree, &id("open-settings")).unwrap();
    assert_eq!(
        focus.push_trap(&mut tree, id("settings-modal")).unwrap(),
        Some(id("theme-toggle"))
    );
    assert_eq!(focus.trap_depth(), 1);
    assert_eq!(focus.focus_next(&mut tree), Some(id("delete-btn")));
    assert_eq!(focus.focus_next(&mut tree), Some(id("theme-toggle")));
    assert_eq!(focus.focus_prev(&mut tree), Some(id("delete-btn")));
    assert_eq!(
        focus.focus_node(&mut tree, &id("footer-link")),
        Err(A11yError::NotFocusable {
            id: "footer-link".to_string()
        })
    );

    assert_eq!(
        focus.push_trap(&mut tree, id("confirm-dialog")).unwrap(),
        Some(id("confirm-cancel"))
    );
    assert_eq!(focus.trap_depth(), 2);
    assert_eq!(focus.focus_next(&mut tree), Some(id("confirm-ok")));
    assert_eq!(focus.focus_next(&mut tree), Some(id("confirm-cancel")));
    assert_eq!(
        focus.focus_node(&mut tree, &id("delete-btn")),
        Err(A11yError::NotFocusable {
            id: "delete-btn".to_string()
        })
    );

    assert_eq!(focus.pop_trap(&mut tree).unwrap(), Some(id("delete-btn")));
    assert_eq!(focus.trap_depth(), 1);
    assert_eq!(focus.active_trap(), Some(&id("settings-modal")));

    assert_eq!(
        focus.pop_trap(&mut tree).unwrap(),
        Some(id("open-settings"))
    );
    assert_eq!(focus.trap_depth(), 0);
    assert_eq!(focus.active_trap(), None);
    assert_eq!(focus.pop_trap(&mut tree), Err(A11yError::TrapStackEmpty));

    // When the saved restore node is removed while trapped, pop_trap falls back to outer scope.
    focus.push_trap(&mut tree, id("settings-modal")).unwrap();
    tree.remove_subtree(&id("open-settings")).unwrap();
    assert_eq!(focus.pop_trap(&mut tree).unwrap(), Some(id("footer-link")));
}

#[test]
fn roving_tabindex_group_navigation_handles_disabled_wrapping_and_boundaries() {
    let mut tree = A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("Tabs"));
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("tablist"), A11yRole::TabList).with_label("Editor Views"),
    )
    .unwrap();
    tree.insert_child(
        &id("tablist"),
        A11yNode::new(id("tab-code"), A11yRole::Tab).with_state(A11yState {
            label: Some("Code".to_string()),
            tab_index: Some(0),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("tablist"),
        A11yNode::new(id("tab-disabled"), A11yRole::Tab).with_state(A11yState {
            label: Some("Disabled".to_string()),
            disabled: true,
            tab_index: Some(-1),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("tablist"),
        A11yNode::new(id("tab-preview"), A11yRole::Tab).with_state(A11yState {
            label: Some("Preview".to_string()),
            tab_index: Some(-1),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("tablist"),
        A11yNode::new(id("tab-split"), A11yRole::Tab).with_state(A11yState {
            label: Some("Split".to_string()),
            tab_index: Some(-1),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("empty-group"), A11yRole::Menu).with_label("Empty"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("after-tabs"), A11yRole::Button).with_label("Export"),
    )
    .unwrap();

    let mut focus = FocusManager::new();
    // Initial negative delta with no focused item picks the last enabled item.
    assert_eq!(
        focus.move_in_group(&mut tree, &id("tablist"), -1).unwrap(),
        Some(id("tab-split"))
    );
    assert_eq!(
        focus.move_in_group(&mut tree, &id("tablist"), 1).unwrap(),
        Some(id("tab-code"))
    );
    assert_eq!(
        focus.move_in_group(&mut tree, &id("tablist"), 1).unwrap(),
        Some(id("tab-preview"))
    );
    assert_eq!(
        tree.node(&id("tab-code")).unwrap().state.tab_index,
        Some(-1)
    );
    assert_eq!(
        tree.node(&id("tab-preview")).unwrap().state.tab_index,
        Some(0)
    );
    assert_eq!(
        tree.node(&id("tab-split")).unwrap().state.tab_index,
        Some(-1)
    );

    // Large negative delta wraps modulo enabled item count (3): index 1 + (-4) ≡ 0 -> tab-code.
    assert_eq!(
        focus.move_in_group(&mut tree, &id("tablist"), -4).unwrap(),
        Some(id("tab-code"))
    );

    // Pressing Tab once exits TabList straight to the next focusable control.
    assert_eq!(focus.focus_next(&mut tree), Some(id("after-tabs")));

    assert_eq!(
        focus.move_in_group(&mut tree, &id("empty-group"), 1),
        Ok(None)
    );
    assert_eq!(
        focus.move_in_group(&mut tree, &id("missing-group"), 1),
        Err(A11yError::NodeNotFound {
            id: "missing-group".to_string()
        })
    );
}

#[test]
fn live_region_announcer_bounds_history_clears_and_validates_inputs() {
    let mut announcer = LiveRegionAnnouncer::new(3);
    assert_eq!(announcer.capacity(), 3);
    assert_eq!(
        announcer.announce("   ", A11yLivePoliteness::Polite),
        Err(A11yError::EmptyAnnouncement)
    );
    assert_eq!(
        announcer.announce("Muted", A11yLivePoliteness::Off),
        Err(A11yError::AnnouncementPolitenessOff)
    );

    for i in 1..=5 {
        let politeness = if i % 2 == 0 {
            A11yLivePoliteness::Assertive
        } else {
            A11yLivePoliteness::Polite
        };
        let rec = announcer
            .announce(format!("Event {i}"), politeness)
            .unwrap();
        assert_eq!(rec.sequence, i as u64);
    }

    assert_eq!(announcer.history().len(), 3);
    let seqs: Vec<u64> = announcer.history().iter().map(|r| r.sequence).collect();
    assert_eq!(seqs, vec![3, 4, 5]);
    assert_eq!(announcer.latest().unwrap().message, "Event 5");

    announcer.clear();
    assert!(announcer.history().is_empty());
    assert!(announcer.latest().is_none());
}

#[test]
#[should_panic(expected = "max_entries must be greater than 0")]
fn live_region_announcer_rejects_zero_capacity() {
    let _ = LiveRegionAnnouncer::new(0);
}

#[test]
fn wcag_contrast_math_handles_boundaries_and_alpha_compositing() {
    assert!((relative_luminance([0, 0, 0]) - 0.0).abs() < 1e-12);
    assert!((relative_luminance([255, 255, 255]) - 1.0).abs() < 1e-12);
    assert!((contrast_ratio([0, 0, 0, 255], [255, 255, 255, 255]) - 21.0).abs() < 1e-9);
    assert!((contrast_ratio([120, 120, 120, 255], [120, 120, 120, 255]) - 1.0).abs() < 1e-9);

    let aa_pass = contrast_ratio([0x76, 0x76, 0x76, 255], [255, 255, 255, 255]);
    let aa_fail = contrast_ratio([0x77, 0x77, 0x77, 255], [255, 255, 255, 255]);
    assert!(
        aa_pass >= 4.5,
        "expected #767676 on white >= 4.5, got {aa_pass}"
    );
    assert!(
        aa_fail < 4.5,
        "expected #777777 on white < 4.5, got {aa_fail}"
    );

    assert_eq!(composite_over([0, 0, 0, 0], [0, 0, 0, 0]), [0, 0, 0, 0]);
    assert_eq!(
        composite_over([0, 0, 0, 128], [255, 255, 255, 255]),
        [127, 127, 127, 255]
    );
    let alpha_ratio = contrast_ratio([0, 0, 0, 128], [255, 255, 255, 255]);
    assert!(alpha_ratio > 3.9 && alpha_ratio < 4.05);
}

#[test]
fn audit_tree_reports_exact_findings_for_all_eight_rules_and_passes_compliant_trees() {
    let defective = A11yTree::from_raw_nodes(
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
                    id("low-contrast-text"),
                    id("hidden-box"),
                    id("bad-modal"),
                ]),
            A11yNode::new(id("h1"), A11yRole::Heading).with_state(A11yState {
                label: Some("Overview".to_string()),
                level: Some(1),
                ..Default::default()
            }),
            A11yNode::new(id("h4-skip"), A11yRole::Heading).with_state(A11yState {
                label: Some("Deep Section".to_string()),
                level: Some(4),
                ..Default::default()
            }),
            A11yNode::new(id("h-invalid"), A11yRole::Heading).with_state(A11yState {
                label: Some("Invalid".to_string()),
                level: Some(7),
                ..Default::default()
            }),
            A11yNode::new(id("nameless-btn"), A11yRole::Button),
            A11yNode::new(id("dup-node"), A11yRole::Generic).with_label("Original"),
            A11yNode::new(id("dup-node"), A11yRole::Generic).with_label("Duplicate"),
            A11yNode::new(id("low-contrast-text"), A11yRole::Generic).with_state(A11yState {
                label: Some("Muted".to_string()),
                fg_rgba: Some([170, 170, 170, 255]),
                ..Default::default()
            }),
            A11yNode::new(id("hidden-box"), A11yRole::Region)
                .with_state(A11yState {
                    hidden: true,
                    ..Default::default()
                })
                .with_children(vec![id("hidden-focusable")]),
            A11yNode::new(id("hidden-focusable"), A11yRole::Button).with_label("Hidden"),
            A11yNode::new(id("bad-modal"), A11yRole::Dialog).with_state(A11yState {
                modal: true,
                ..Default::default()
            }),
        ],
    )
    .unwrap();

    let report = audit_tree(&defective);
    assert!(!report.is_clean());
    assert!(report.has_errors());
    assert_eq!(report.nodes_checked, 10);
    assert_eq!(report.findings.len(), 8);
    assert_eq!(report.error_count(), 7);
    assert_eq!(report.warning_count(), 1);

    let actual_tuples: Vec<(A11yAuditRule, A11yAuditSeverity, A11yNodeId)> = report
        .findings
        .iter()
        .map(|f| (f.rule, f.severity, f.node_id.clone()))
        .collect();
    assert_eq!(
        actual_tuples,
        vec![
            (
                A11yAuditRule::DuplicateNodeId,
                A11yAuditSeverity::Error,
                id("dup-node")
            ),
            (
                A11yAuditRule::HeadingLevelSkip,
                A11yAuditSeverity::Warning,
                id("h4-skip")
            ),
            (
                A11yAuditRule::InvalidHeadingLevel,
                A11yAuditSeverity::Error,
                id("h-invalid")
            ),
            (
                A11yAuditRule::MissingAccessibleName,
                A11yAuditSeverity::Error,
                id("nameless-btn")
            ),
            (
                A11yAuditRule::InsufficientContrast,
                A11yAuditSeverity::Error,
                id("low-contrast-text")
            ),
            (
                A11yAuditRule::FocusableInsideHidden,
                A11yAuditSeverity::Error,
                id("hidden-focusable")
            ),
            (
                A11yAuditRule::ModalMissingLabel,
                A11yAuditSeverity::Error,
                id("bad-modal")
            ),
            (
                A11yAuditRule::ModalMissingFocusableChild,
                A11yAuditSeverity::Error,
                id("bad-modal")
            ),
        ]
    );

    let contrast_finding = report
        .findings
        .iter()
        .find(|f| f.rule == A11yAuditRule::InsufficientContrast)
        .unwrap();
    let ratio = contrast_finding.contrast_ratio.unwrap();
    assert!((ratio - 2.32).abs() < 0.02, "expected ~2.32:1, got {ratio}");

    // Compliant tree: H1 -> H2 -> H1, translucent glass card over dark surface with white text,
    // button named via visible descendant, labeled modal with focusable child, hidden container
    // with disabled button and tab_index = -1 button.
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
                label: Some("Main".to_string()),
                level: Some(1),
                fg_rgba: Some([102, 102, 102, 255]),
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("win"),
            A11yNode::new(id("h2"), A11yRole::Heading).with_state(A11yState {
                label: Some("Details".to_string()),
                level: Some(2),
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("win"),
            A11yNode::new(id("h1-next"), A11yRole::Heading).with_state(A11yState {
                label: Some("Second Top Section".to_string()),
                level: Some(1),
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("win"),
            A11yNode::new(id("dark-surface"), A11yRole::Region).with_state(A11yState {
                bg_rgba: Some([9, 9, 11, 255]),
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("dark-surface"),
            A11yNode::new(id("glass-card"), A11yRole::Group).with_state(A11yState {
                bg_rgba: Some([255, 255, 255, 26]),
                fg_rgba: Some([250, 250, 250, 255]),
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("win"),
            A11yNode::new(id("desc-named-btn"), A11yRole::Button),
        )
        .unwrap();
    clean
        .insert_child(
            &id("desc-named-btn"),
            A11yNode::new(id("btn-text"), A11yRole::Generic).with_label("Submit"),
        )
        .unwrap();
    clean
        .insert_child(
            &id("win"),
            A11yNode::new(id("dialog"), A11yRole::Dialog).with_state(A11yState {
                label: Some("Export".to_string()),
                modal: true,
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("dialog"),
            A11yNode::new(id("close"), A11yRole::Button).with_label("Close"),
        )
        .unwrap();
    clean
        .insert_child(
            &id("win"),
            A11yNode::new(id("hidden"), A11yRole::Region).with_state(A11yState {
                hidden: true,
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("hidden"),
            A11yNode::new(id("hidden-disabled"), A11yRole::Button).with_state(A11yState {
                label: Some("Disabled".to_string()),
                disabled: true,
                ..Default::default()
            }),
        )
        .unwrap();
    clean
        .insert_child(
            &id("hidden"),
            A11yNode::new(id("hidden-inert"), A11yRole::Button).with_state(A11yState {
                label: Some("Inert".to_string()),
                tab_index: Some(-1),
                ..Default::default()
            }),
        )
        .unwrap();

    let aa_report = audit_tree(&clean);
    assert!(
        aa_report.is_clean(),
        "AA clean tree had findings: {aa_report:?}"
    );

    let aaa_report = audit_tree_with_options(
        &clean,
        A11yAuditOptions {
            min_contrast: WCAG_AAA_NORMAL_CONTRAST,
        },
    );
    assert_eq!(aaa_report.findings.len(), 1);
    assert_eq!(
        aaa_report.findings[0].rule,
        A11yAuditRule::InsufficientContrast
    );
    assert_eq!(aaa_report.findings[0].node_id, id("h1"));
}

#[test]
fn plugin_lifecycle_command_bus_verifies_exact_event_sequence_and_all_targets() {
    for target in [
        TargetPlatform::Macos,
        TargetPlatform::Linux,
        TargetPlatform::Windows,
        TargetPlatform::Wasm,
    ] {
        let backend = Arc::new(InMemoryA11yBackend::with_capacity(2, 2));
        let mut target_host = AppLifecycle::with_target_and_capacity(
            "TargetCheck",
            "dev.draki.a11y.target",
            EngineKind::Iced,
            target,
            4,
        );
        target_host
            .register_plugin(A11yPlugin::with_backend(Arc::clone(&backend)))
            .unwrap_or_else(|err| panic!("a11y plugin must support {target}: {err}"));
        target_host.boot().unwrap();
        target_host
            .notify_window_ready(&WindowHandleRef::headless("main"))
            .unwrap();
        assert_eq!(backend.updates().len(), 2);
    }

    let mut tree = A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Demo"));
    tree.insert_child(
        &id("win"),
        A11yNode::new(id("btn-a"), A11yRole::Button).with_label("Alpha"),
    )
    .unwrap();
    tree.insert_child(
        &id("win"),
        A11yNode::new(id("btn-b"), A11yRole::Button).with_label("Beta"),
    )
    .unwrap();
    tree.insert_child(
        &id("win"),
        A11yNode::new(id("modal"), A11yRole::Dialog).with_state(A11yState {
            label: Some("Modal".to_string()),
            modal: true,
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("modal"),
        A11yNode::new(id("modal-ok"), A11yRole::Button).with_label("OK"),
    )
    .unwrap();
    let btn_a_ak = tree.accesskit_node_id(&id("btn-a")).unwrap();

    let ak_backend = Arc::new(AccessKitBackend::with_capacity(16, 2));
    let (listener, observed) = RecordingListener::new();
    let plugin = A11yPlugin::with_backend(Arc::clone(&ak_backend))
        .with_tree(tree)
        .with_listener(Arc::new(listener));

    let mut host = AppLifecycle::with_target_and_capacity(
        "A11yApp",
        "dev.draki.a11y",
        EngineKind::Gpui,
        TargetPlatform::Wasm,
        64,
    );
    let cmd_rx = host.command_receiver();
    host.register_plugin(plugin).unwrap();
    host.boot().unwrap();
    host.notify_window_ready(&WindowHandleRef::headless("main"))
        .unwrap();

    let initial_updates = ak_backend.drain_pending_updates();
    assert_eq!(initial_updates.len(), 2);
    assert_eq!(initial_updates[0].nodes.len(), 5);

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "announce",
        "{3} items saved\nassertive",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "announce",
        r#"{"message":"Sync ready"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "focus",
        "btn-a",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "focus_next",
        "",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "focus_prev",
        "",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "push_trap",
        r#"{"container_id":"modal"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "pop_trap",
        "",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_reduced_motion",
        "true",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_high_contrast",
        r#"{"enabled":true}"#,
    )));

    // Invalid command emits `failed`; loopback & unrelated plugin events emit nothing.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "focus",
        "does-not-exist",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "announcement",
        r#"{"kind":"announcement"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        "other", "announce", "ignored",
    )));

    assert_eq!(ak_backend.latest_tree_update().unwrap().focus, btn_a_ak);
    assert_eq!(ak_backend.announcements().len(), 2);
    assert_eq!(ak_backend.announcements()[0].message, "{3} items saved");
    assert_eq!(
        ak_backend.announcements()[0].politeness,
        A11yLivePoliteness::Assertive
    );
    assert_eq!(ak_backend.announcements()[1].message, "Sync ready");
    assert_eq!(
        ak_backend.announcements()[1].politeness,
        A11yLivePoliteness::Polite
    );
    assert_eq!(
        ak_backend.preferences(),
        A11yPreferences {
            reduced_motion: true,
            high_contrast: true,
            screen_reader_active: false,
        }
    );

    let events = observed
        .lock()
        .expect("observed events mutex poisoned")
        .clone();
    assert_eq!(
        events,
        vec![
            A11yEvent::Announcement {
                sequence: 1,
                message: "{3} items saved".to_string(),
                politeness: A11yLivePoliteness::Assertive,
            },
            A11yEvent::Announcement {
                sequence: 2,
                message: "Sync ready".to_string(),
                politeness: A11yLivePoliteness::Polite,
            },
            A11yEvent::FocusChanged {
                previous: None,
                current: Some(id("btn-a")),
            },
            A11yEvent::FocusChanged {
                previous: Some(id("btn-a")),
                current: Some(id("btn-b")),
            },
            A11yEvent::FocusChanged {
                previous: Some(id("btn-b")),
                current: Some(id("btn-a")),
            },
            A11yEvent::FocusTrapChanged {
                active_container: Some(id("modal")),
                depth: 1,
            },
            A11yEvent::FocusChanged {
                previous: Some(id("btn-a")),
                current: Some(id("modal-ok")),
            },
            A11yEvent::FocusTrapChanged {
                active_container: None,
                depth: 0,
            },
            A11yEvent::FocusChanged {
                previous: Some(id("modal-ok")),
                current: Some(id("btn-a")),
            },
            A11yEvent::PreferencesChanged(A11yPreferences {
                reduced_motion: true,
                high_contrast: false,
                screen_reader_active: false,
            }),
            A11yEvent::PreferencesChanged(A11yPreferences {
                reduced_motion: true,
                high_contrast: true,
                screen_reader_active: false,
            }),
        ]
    );

    let mut emitted_events = Vec::new();
    let mut failed_error = None;
    while let Ok(cmd) = cmd_rx.try_recv() {
        match cmd {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                if pe.kind == "failed" {
                    let body: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(body["command"].as_str(), Some("focus"));
                    failed_error = body["error"].as_str().map(ToString::to_string);
                } else {
                    let decoded: A11yEvent = serde_json::from_str(&pe.payload)
                        .unwrap_or_else(|e| panic!("invalid A11yEvent JSON for {}: {e}", pe.kind));
                    assert_eq!(decoded.event_kind(), pe.kind);
                    emitted_events.push(decoded);
                }
            }
            other => panic!("unexpected AppCommand: {other:?}"),
        }
    }
    assert_eq!(emitted_events, events);
    assert!(failed_error.unwrap().contains("does-not-exist"));
    assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
}

#[test]
fn plugin_enforces_backend_atomicity_set_tree_sync_and_accesskit_action_guards() {
    let mut tree = A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Demo"));
    tree.insert_child(
        &id("win"),
        A11yNode::new(id("btn-a"), A11yRole::Button).with_label("Alpha"),
    )
    .unwrap();
    tree.insert_child(
        &id("win"),
        A11yNode::new(id("btn-disabled"), A11yRole::Button).with_state(A11yState {
            label: Some("Disabled".to_string()),
            disabled: true,
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("win"),
        A11yNode::new(id("modal"), A11yRole::Dialog).with_state(A11yState {
            label: Some("Modal".to_string()),
            modal: true,
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("modal"),
        A11yNode::new(id("modal-ok"), A11yRole::Button).with_label("OK"),
    )
    .unwrap();

    let backend = Arc::new(ToggleableBackend::new(false, "adapter disconnected"));
    let (listener, events) = RecordingListener::new();
    let plugin = A11yPlugin::with_backend(Arc::clone(&backend))
        .with_tree(tree.clone())
        .with_listener(Arc::new(listener));

    assert!(plugin.audit().is_clean());
    plugin.focus_node(&id("btn-a")).unwrap();
    plugin.push_trap(id("modal")).unwrap();
    assert_eq!(plugin.focused_node(), Some(id("modal-ok")));

    // AccessKit ActionRequest guards: out-of-trap, disabled, wrong tree, unknown node rejected.
    let btn_a_ak = plugin
        .tree_snapshot()
        .accesskit_node_id(&id("btn-a"))
        .unwrap();
    let disabled_ak = plugin
        .tree_snapshot()
        .accesskit_node_id(&id("btn-disabled"))
        .unwrap();
    let modal_ok_ak = plugin
        .tree_snapshot()
        .accesskit_node_id(&id("modal-ok"))
        .unwrap();

    let count_before_rejected = events.lock().expect("events mutex poisoned").len();
    assert!(matches!(
        plugin.handle_accesskit_action(&accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: btn_a_ak,
            data: None,
        }),
        Err(A11yError::NotFocusable { ref id }) if id == "btn-a"
    ));
    assert!(matches!(
        plugin.handle_accesskit_action(&accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: disabled_ak,
            data: None,
        }),
        Err(A11yError::NotFocusable { ref id }) if id == "btn-disabled"
    ));
    assert!(matches!(
        plugin.handle_accesskit_action(&accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId(accesskit::Uuid::from_u128(42)),
            target_node: modal_ok_ak,
            data: None,
        }),
        Err(A11yError::NodeNotFound { ref id }) if id.starts_with("tree:")
    ));
    assert_eq!(
        plugin.handle_accesskit_action(&accesskit::ActionRequest {
            action: accesskit::Action::Focus,
            target_tree: accesskit::TreeId::ROOT,
            target_node: accesskit::NodeId(9999),
            data: None,
        }),
        Err(A11yError::NodeNotFound {
            id: "accesskit#9999".to_string()
        })
    );
    assert_eq!(
        events.lock().expect("events mutex poisoned").len(),
        count_before_rejected,
        "rejected actions must not broadcast events"
    );

    // Valid Click inside active trap broadcasts ActionRequested without changing focus.
    plugin
        .handle_accesskit_action(&accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: modal_ok_ak,
            data: None,
        })
        .unwrap();
    assert_eq!(
        events.lock().expect("events mutex poisoned").last(),
        Some(&A11yEvent::ActionRequested {
            node_id: id("modal-ok"),
            action: "Click".to_string(),
        })
    );

    // Replacing tree without `modal` prunes the stale trap, restores `btn-a`, and broadcasts events.
    let mut reduced_tree =
        A11yTree::new(A11yNode::new(id("win"), A11yRole::Window).with_label("Demo"));
    reduced_tree
        .insert_child(
            &id("win"),
            A11yNode::new(id("btn-a"), A11yRole::Button).with_label("Alpha"),
        )
        .unwrap();
    plugin.set_tree(reduced_tree).unwrap();
    assert_eq!(plugin.active_trap(), None);
    assert_eq!(plugin.trap_depth(), 0);
    assert_eq!(plugin.focused_node(), Some(id("btn-a")));

    // Backend failure atomicity: failed operations leave internal plugin state and event stream untouched.
    backend.set_failing(true);
    let events_before_fail = events.lock().expect("events mutex poisoned").len();
    assert_eq!(
        plugin.announce("Lost", A11yLivePoliteness::Polite),
        Err(A11yError::BackendError("adapter disconnected".to_string()))
    );
    assert!(plugin.announcements().is_empty());

    assert_eq!(
        plugin.set_screen_reader_active(true),
        Err(A11yError::BackendError("adapter disconnected".to_string()))
    );
    assert!(!plugin.preferences().screen_reader_active);
    assert_eq!(
        events.lock().expect("events mutex poisoned").len(),
        events_before_fail
    );

    // Boot and window_ready failure propagation through AppLifecycle.
    let mut failing_boot = AppLifecycle::with_target_and_capacity(
        "FailBoot",
        "dev.draki.failboot",
        EngineKind::Iced,
        TargetPlatform::Linux,
        4,
    );
    failing_boot
        .register_plugin(A11yPlugin::with_backend(ToggleableBackend::new(
            true,
            "boot failure",
        )))
        .unwrap();
    assert!(matches!(
        failing_boot.boot(),
        Err(PluginError::InitFailed {
            plugin: PLUGIN_NAME,
            ref message,
        }) if message.contains("boot failure")
    ));

    let window_backend = Arc::new(ToggleableBackend::new(false, "window adapter error"));
    let mut failing_window = AppLifecycle::with_target_and_capacity(
        "FailWindow",
        "dev.draki.failwindow",
        EngineKind::Iced,
        TargetPlatform::Linux,
        4,
    );
    failing_window
        .register_plugin(A11yPlugin::with_backend(Arc::clone(&window_backend)))
        .unwrap();
    failing_window.boot().unwrap();
    window_backend.set_failing(true);
    assert!(matches!(
        failing_window.notify_window_ready(&WindowHandleRef::headless("main")),
        Err(PluginError::OperationFailed {
            plugin: PLUGIN_NAME,
            ref message,
        }) if message.contains("window adapter error")
    ));
}

#[test]
fn role_wire_parity_diamond_remove_subtree_and_concurrent_plugin_mutations_are_safe() {
    // Wire-format parity with TypeScript AriaRole lowercase tokens and textbox alias.
    assert_eq!(
        serde_json::to_string(&A11yRole::TextInput).unwrap(),
        "\"textinput\""
    );
    assert_eq!(
        serde_json::to_string(&A11yRole::AlertDialog).unwrap(),
        "\"alertdialog\""
    );
    assert_eq!(
        serde_json::from_str::<A11yRole>("\"textbox\"").unwrap(),
        A11yRole::TextInput
    );
    assert_eq!(
        serde_json::from_str::<A11yRole>("\"alertdialog\"").unwrap(),
        A11yRole::AlertDialog
    );

    // Deserialization must enforce A11yNodeId and A11yRect invariants.
    assert!(serde_json::from_str::<A11yNodeId>("\"\"").is_err());
    assert!(serde_json::from_str::<A11yNodeId>("\"   \"").is_err());
    assert!(serde_json::from_str::<A11yNodeId>("\"a\\nb\"").is_err());
    assert!(
        serde_json::from_str::<A11yRect>(r#"{"x":0.0,"y":0.0,"width":-1.0,"height":10.0}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<A11yRect>(r#"{"x":0.0,"y":0.0,"width":10.0,"height":-2.0}"#)
            .is_err()
    );

    // Removing one branch in a diamond-like child reference preserves nodes still reachable from root.
    let mut tree = A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("App"));
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("branch-a"), A11yRole::Group).with_label("A"),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("branch-b"), A11yRole::Group).with_label("B"),
    )
    .unwrap();
    tree.insert_child(
        &id("branch-a"),
        A11yNode::new(id("shared"), A11yRole::Button).with_label("Shared"),
    )
    .unwrap();
    // Simulate a second parent referencing the same child ID while preserving branch-a.
    let mut branch_b = tree.node(&id("branch-b")).unwrap().clone();
    branch_b.children.push(id("shared"));
    tree.update_node(branch_b).unwrap();

    tree.remove_subtree(&id("branch-a")).unwrap();
    assert!(tree.node(&id("branch-a")).is_none());
    assert!(
        tree.node(&id("shared")).is_some(),
        "node still referenced by branch-b must not be deleted"
    );

    // Concurrent plugin mutations across 4 threads must stay serialized with backend state.
    let backend = Arc::new(InMemoryA11yBackend::new());
    let plugin = Arc::new(A11yPlugin::with_backend(Arc::clone(&backend)));
    let mut handles = Vec::new();
    for worker in 0..4usize {
        let plugin = Arc::clone(&plugin);
        handles.push(std::thread::spawn(move || {
            for iter in 0..20usize {
                plugin
                    .announce(
                        format!("worker-{worker}-msg-{iter}"),
                        if iter % 2 == 0 {
                            A11yLivePoliteness::Polite
                        } else {
                            A11yLivePoliteness::Assertive
                        },
                    )
                    .unwrap();
                plugin.set_reduced_motion(iter % 2 == 0).unwrap();
                plugin.set_high_contrast(worker % 2 == 0).unwrap();
            }
        }));
    }
    for handle in handles {
        handle.join().expect("worker thread panicked");
    }
    assert_eq!(
        backend.announcements().len(),
        draki_plugin_a11y::DEFAULT_MAX_ANNOUNCEMENTS
    );
    assert_eq!(backend.announcements().last().unwrap().sequence, 80);
    assert_eq!(backend.preferences(), plugin.preferences());
}

#[test]
fn web_aria_backend_snapshots_attributes_announcements_and_supports_web_engine() {
    use draki_plugin_a11y::WebAriaBackend;
    use draki_runtime::{ALL_ENGINES, DrakiPlugin};

    let mut tree = A11yTree::new(A11yNode::new(id("root"), A11yRole::Window).with_label("Web App"));
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("title"), A11yRole::Heading)
            .with_label("Dashboard")
            .with_heading_level(2)
            .unwrap(),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("toggle-btn"), A11yRole::Button).with_state(A11yState {
            label: Some("Mute".to_string()),
            description: Some("Toggle audio".to_string()),
            pressed: Some(true),
            expanded: Some(false),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("volume"), A11yRole::Slider).with_state(A11yState {
            label: Some("Volume".to_string()),
            value_now: Some(50.0),
            value_min: Some(0.0),
            value_max: Some(100.0),
            value_text: Some("50%".to_string()),
            ..Default::default()
        }),
    )
    .unwrap();
    tree.insert_child(
        &id("root"),
        A11yNode::new(id("disabled-check"), A11yRole::Checkbox).with_state(A11yState {
            label: Some("Agree".to_string()),
            disabled: true,
            checked: Some(CheckedState::Mixed),
            required: true,
            invalid: true,
            ..Default::default()
        }),
    )
    .unwrap();

    let plugin = A11yPlugin::web().with_tree(tree);
    assert_eq!(plugin.supported_engines(), ALL_ENGINES);
    assert!(plugin.metadata().supports_engine(EngineKind::Web));
    assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

    let update = plugin.to_accesskit_update();
    plugin.backend().push_tree_update(update).unwrap();

    let title_attrs = plugin
        .backend()
        .author_aria_attributes("title")
        .expect("title ARIA snapshot must exist");
    assert_eq!(title_attrs.get("role").map(String::as_str), Some("heading"));
    assert_eq!(
        title_attrs.get("aria-label").map(String::as_str),
        Some("Dashboard")
    );
    assert_eq!(
        title_attrs.get("aria-level").map(String::as_str),
        Some("2")
    );

    let toggle_attrs = plugin
        .backend()
        .author_aria_attributes("toggle-btn")
        .expect("toggle-btn ARIA snapshot must exist");
    assert_eq!(toggle_attrs.get("role").map(String::as_str), Some("button"));
    assert_eq!(
        toggle_attrs.get("aria-pressed").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        toggle_attrs.get("aria-expanded").map(String::as_str),
        Some("false")
    );
    assert_eq!(
        toggle_attrs.get("aria-description").map(String::as_str),
        Some("Toggle audio")
    );

    let slider_attrs = plugin
        .backend()
        .author_aria_attributes("volume")
        .expect("slider ARIA snapshot must exist");
    assert_eq!(slider_attrs.get("role").map(String::as_str), Some("slider"));
    assert_eq!(
        slider_attrs.get("aria-valuenow").map(String::as_str),
        Some("50")
    );
    assert_eq!(
        slider_attrs.get("aria-valuemin").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        slider_attrs.get("aria-valuemax").map(String::as_str),
        Some("100")
    );
    assert_eq!(
        slider_attrs.get("aria-valuetext").map(String::as_str),
        Some("50%")
    );

    let check_attrs = plugin
        .backend()
        .author_aria_attributes("disabled-check")
        .expect("checkbox ARIA snapshot must exist");
    assert_eq!(
        check_attrs.get("role").map(String::as_str),
        Some("checkbox")
    );
    assert_eq!(
        check_attrs.get("aria-checked").map(String::as_str),
        Some("mixed")
    );
    assert_eq!(
        check_attrs.get("aria-disabled").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        check_attrs.get("aria-required").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        check_attrs.get("aria-invalid").map(String::as_str),
        Some("true")
    );

    plugin
        .announce("Saved document", A11yLivePoliteness::Polite)
        .unwrap();
    plugin
        .announce("Connection lost", A11yLivePoliteness::Assertive)
        .unwrap();
    assert_eq!(plugin.backend().announcements().len(), 2);
    assert_eq!(
        plugin.backend().announcements()[1].politeness,
        A11yLivePoliteness::Assertive
    );

    plugin.set_reduced_motion(true).unwrap();
    assert!(plugin.backend().preferences().reduced_motion);

    let bounded = Arc::new(WebAriaBackend::with_capacity(2));
    let mut host = AppLifecycle::with_target_and_capacity(
        "WebA11y",
        "dev.draki.weba11y",
        EngineKind::Web,
        TargetPlatform::Wasm,
        16,
    );
    host.register_plugin(A11yPlugin::with_backend(Arc::clone(&bounded)))
        .expect("a11y plugin must register on EngineKind::Web + TargetPlatform::Wasm");
    host.boot().unwrap();
    let root_attrs = bounded
        .author_aria_attributes("root")
        .expect("boot must snapshot root node ARIA attributes");
    assert_eq!(root_attrs.get("role").map(String::as_str), Some("application"));
    assert_eq!(bounded.aria_snapshots().len(), 1);

    for msg in ["first", "second", "third"] {
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "announce",
            format!("{msg}\npolite"),
        )));
    }
    let announcements = bounded.announcements();
    let messages: Vec<&str> = announcements
        .iter()
        .map(|r| r.message.as_str())
        .collect();
    assert_eq!(
        messages,
        vec!["second", "third"],
        "capacity-2 WebAriaBackend must evict oldest announcement in FIFO order"
    );
}
