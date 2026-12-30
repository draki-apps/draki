//! Integration tests for searchable `ComboBox`, rich `Tooltip`, SSR hydration matching,
//! and element resize hooks (`on_resize` / `WebController::resize` / `WebTestDriver::resize`).

use std::collections::BTreeMap;

use draki_web_core::{
    DomPatch, HydrateMatch, SsrDomSummary, VElement, VHandlerFlags, VNamespace, VNode,
    WebAppBuilder, WebAppConfig, WebApplication, WebEffect, WebKeyEvent, WebNode, WebStyle,
    WebTestDriver, button, checkbox, classify_ssr_node_match, column, combo_box, container,
    diff_vdom, empty, input, password_input, radio, render_tree, row, scroll_area, select, slider,
    svg, switch, text, text_editor, tooltip, tooltip_node,
};

fn render_node<M: Clone>(node: &WebNode<M>) -> draki_web_core::RenderedTree<M> {
    #[cfg(feature = "motion")]
    {
        render_tree(node, None)
    }
    #[cfg(not(feature = "motion"))]
    {
        render_tree(node)
    }
}

fn find_velement_by_test_id<'a>(nodes: &'a [VNode], test_id: &str) -> Option<&'a VElement> {
    for node in nodes {
        match node {
            VNode::Element(el) => {
                if el.attrs.get("data-testid").map(String::as_str) == Some(test_id) {
                    return Some(el);
                }
                if let Some(found) = find_velement_by_test_id(&el.children, test_id) {
                    return Some(found);
                }
            }
            VNode::Fragment(children) => {
                if let Some(found) = find_velement_by_test_id(children, test_id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn assert_tooltip_node(
    vdom: &[VNode],
    test_id: &str,
    expected_pos: &str,
    expected_delay_ms: u32,
    expected_anchor_prop: &str,
) {
    let wrapper = find_velement_by_test_id(vdom, test_id)
        .unwrap_or_else(|| panic!("missing tooltip wrapper `{test_id}`"));
    assert_eq!(
        wrapper.attrs.get("data-widget").map(String::as_str),
        Some("tooltip")
    );
    assert_eq!(
        wrapper
            .attrs
            .get("data-tooltip-position")
            .map(String::as_str),
        Some(expected_pos)
    );
    let delay_str = expected_delay_ms.to_string();
    assert_eq!(
        wrapper
            .attrs
            .get("data-tooltip-delay-ms")
            .map(String::as_str),
        Some(delay_str.as_str())
    );
    let wrapper_style = wrapper.attrs.get("style").map(String::as_str).unwrap_or("");
    assert!(
        wrapper_style.contains("position: relative"),
        "{test_id} wrapper style missing position: relative: {wrapper_style}"
    );
    assert!(
        wrapper_style.contains("display: inline-flex"),
        "{test_id} wrapper style missing display: inline-flex: {wrapper_style}"
    );

    let popover = wrapper
        .children
        .iter()
        .find_map(|c| match c {
            VNode::Element(el)
                if el
                    .attrs
                    .get("data-draki-tooltip-content")
                    .map(String::as_str)
                    == Some("true") =>
            {
                Some(el)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing tooltip popover child for `{test_id}`"));
    assert_eq!(
        popover.attrs.get("role").map(String::as_str),
        Some("tooltip")
    );
    assert_eq!(
        popover
            .attrs
            .get("data-tooltip-position")
            .map(String::as_str),
        Some(expected_pos)
    );
    let pop_style = popover.attrs.get("style").map(String::as_str).unwrap_or("");
    assert!(
        pop_style.contains("position: absolute"),
        "{test_id} popover style: {pop_style}"
    );
    assert!(
        pop_style.contains("pointer-events: none"),
        "{test_id} popover style: {pop_style}"
    );
    assert!(
        pop_style.contains("opacity: 0"),
        "{test_id} popover style: {pop_style}"
    );
    assert!(
        pop_style.contains("visibility: hidden"),
        "{test_id} popover style: {pop_style}"
    );
    assert!(
        pop_style.contains(expected_anchor_prop),
        "{test_id}: expected anchor `{expected_anchor_prop}` for position `{expected_pos}`, got: {pop_style}"
    );
    let delay_token = format!("{expected_delay_ms}ms");
    assert!(
        pop_style.contains("transition:") && pop_style.contains(&delay_token),
        "{test_id}: expected transition delay `{delay_token}`, got: {pop_style}"
    );
}

#[derive(Debug, Clone, PartialEq)]
enum ComboMsg {
    SelectLang(String),
    QueryChanged(String),
    Submitted,
    KeyPressed(String),
    SelectFramework(String),
    ToggleDisabled,
}

struct ComboApp {
    options: Vec<String>,
    selected: Option<String>,
    queries: Vec<String>,
    submitted_count: usize,
    last_key: Option<String>,
    framework: Option<String>,
    disabled: bool,
}

impl Default for ComboApp {
    fn default() -> Self {
        Self {
            options: vec![
                "Rust".into(),
                "TypeScript".into(),
                "Python".into(),
                "Scala".into(),
            ],
            selected: Some("Rust".into()),
            queries: Vec::new(),
            submitted_count: 0,
            last_key: None,
            framework: None,
            disabled: false,
        }
    }
}

impl WebApplication for ComboApp {
    type Message = ComboMsg;

    fn title(&self) -> String {
        "ComboBox Test".into()
    }

    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
        match msg {
            ComboMsg::SelectLang(val) => {
                self.selected = Some(val);
            }
            ComboMsg::QueryChanged(q) => {
                self.queries.push(q);
            }
            ComboMsg::Submitted => {
                self.submitted_count += 1;
            }
            ComboMsg::KeyPressed(key) => {
                self.last_key = Some(key);
            }
            ComboMsg::SelectFramework(val) => {
                self.framework = Some(val);
            }
            ComboMsg::ToggleDisabled => {
                self.disabled = !self.disabled;
            }
        }
        WebEffect::None
    }

    fn view(&self) -> WebNode<Self::Message> {
        column(vec![
            combo_box(
                self.options.clone(),
                self.selected.clone(),
                "Search languages...",
            )
            .test_id("lang-cb")
            .disabled(self.disabled)
            .on_input(ComboMsg::QueryChanged)
            .on_submit(ComboMsg::Submitted)
            .on_key_down(|ev| ComboMsg::KeyPressed(ev.key))
            .on_select(ComboMsg::SelectLang),
            // Keyed by explicit `id`, no `on_input` bound, initially unselected
            combo_box(
                vec!["React".into(), "Solid".into(), "Svelte".into()],
                self.framework.clone(),
                "Pick framework...",
            )
            .id("fw-cb")
            .on_select(ComboMsg::SelectFramework),
            // Empty-options combobox
            combo_box(Vec::new(), None, "No items").test_id("empty-cb"),
            // Unkeyed combobox (falls back to `draki_id`) with no `on_select` handler
            combo_box(vec!["Alpha".into(), "Beta".into()], None, "Unkeyed"),
            button(text("Toggle Disabled"))
                .test_id("toggle-disabled")
                .on_click(ComboMsg::ToggleDisabled),
        ])
    }
}

#[test]
fn combobox_filters_selects_submits_recovers_from_disabled_and_handles_boundaries() {
    let mut driver = WebTestDriver::mount(ComboApp::default()).expect("mount combobox app");

    // Semantic WAI-ARIA combobox attributes and aria-controls linkage to listbox id
    let root = driver.find_by_test_id("lang-cb").expect("combobox root");
    assert_eq!(root.tag, "div");
    assert_eq!(
        root.attrs.get("data-widget").map(String::as_str),
        Some("combobox")
    );
    assert_eq!(root.attrs.get("role").map(String::as_str), Some("combobox"));
    assert_eq!(
        root.attrs.get("aria-haspopup").map(String::as_str),
        Some("listbox")
    );
    assert_eq!(
        root.attrs.get("aria-expanded").map(String::as_str),
        Some("true")
    );
    let root_controls = root
        .attrs
        .get("aria-controls")
        .cloned()
        .expect("root aria-controls");

    let listboxes = driver.find_by_role("listbox");
    assert_eq!(listboxes.len(), 4);
    assert_eq!(listboxes[0].id.as_deref(), Some(root_controls.as_str()));

    let inputs = driver.find_by_attr("data-combobox-input", "true");
    assert_eq!(inputs.len(), 4);
    assert_eq!(
        inputs[0].attrs.get("role").map(String::as_str),
        Some("searchbox")
    );
    assert_eq!(
        inputs[0].attrs.get("placeholder").map(String::as_str),
        Some("Search languages...")
    );
    assert_eq!(
        inputs[0].attrs.get("value").map(String::as_str),
        Some("Rust")
    );
    assert_eq!(
        inputs[0].attrs.get("aria-controls").map(String::as_str),
        Some(root_controls.as_str())
    );
    // Unselected combobox starts with empty input value and aria-selected="false"
    assert_eq!(inputs[1].attrs.get("value").map(String::as_str), Some(""));
    for fw in ["React", "Solid", "Svelte"] {
        assert_eq!(
            driver.find_by_attr("data-combobox-option", fw)[0]
                .attrs
                .get("aria-selected")
                .map(String::as_str),
            Some("false")
        );
    }

    // Empty-options combobox starts collapsed with aria-expanded="false"
    assert_eq!(
        driver
            .find_by_test_id("empty-cb")
            .unwrap()
            .attrs
            .get("aria-expanded")
            .map(String::as_str),
        Some("false")
    );

    // Filter case-insensitively by typing into combobox root target
    assert!(driver.input("lang-cb", "SC"));
    assert_eq!(driver.app().queries, vec!["SC".to_string()]);
    assert_eq!(
        driver
            .find_by_attr("data-combobox-option", "TypeScript")
            .len(),
        1
    );
    assert_eq!(driver.find_by_attr("data-combobox-option", "Scala").len(), 1);
    assert!(driver.find_by_attr("data-combobox-option", "Rust").is_empty());
    assert!(driver.find_by_attr("data-combobox-option", "Python").is_empty());
    assert_eq!(
        driver.find_by_attr("data-combobox-input", "true")[0]
            .attrs
            .get("value")
            .map(String::as_str),
        Some("SC")
    );

    // Submit and key_down dispatched via inner search input forward to combobox handlers
    let lang_input_id = driver.find_by_attr("data-combobox-input", "true")[0]
        .draki_id
        .clone();
    assert!(driver.submit(&lang_input_id));
    assert_eq!(driver.app().submitted_count, 1);
    assert!(driver.key_down(
        &lang_input_id,
        WebKeyEvent {
            key: "ArrowDown".into(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }
    ));
    assert_eq!(driver.app().last_key.as_deref(), Some("ArrowDown"));

    // Click filtered option button: clears filter query and dispatches on_select
    let ts_opt_id = driver.find_by_attr("data-combobox-option", "TypeScript")[0]
        .draki_id
        .clone();
    assert!(driver.click(&ts_opt_id));
    assert_eq!(driver.app().selected.as_deref(), Some("TypeScript"));
    for lang in ["Rust", "TypeScript", "Python", "Scala"] {
        assert_eq!(driver.find_by_attr("data-combobox-option", lang).len(), 1);
    }
    assert_eq!(
        driver.find_by_attr("data-combobox-option", "TypeScript")[0]
            .attrs
            .get("aria-selected")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        driver.find_by_attr("data-combobox-option", "Rust")[0]
            .attrs
            .get("aria-selected")
            .map(String::as_str),
        Some("false")
    );
    assert_eq!(
        driver.find_by_attr("data-combobox-input", "true")[0]
            .attrs
            .get("value")
            .map(String::as_str),
        Some("TypeScript")
    );

    // Query matching currently selected option verbatim shows all 4 language options
    assert!(driver.input("lang-cb", "TypeScript"));
    for lang in ["Rust", "TypeScript", "Python", "Scala"] {
        assert_eq!(driver.find_by_attr("data-combobox-option", lang).len(), 1);
    }

    // Filter matching nothing collapses aria-expanded and hides all 4 language options
    assert!(driver.input("lang-cb", "zzzz"));
    assert_eq!(
        driver
            .find_by_test_id("lang-cb")
            .unwrap()
            .attrs
            .get("aria-expanded")
            .map(String::as_str),
        Some("false")
    );
    for lang in ["Rust", "TypeScript", "Python", "Scala"] {
        assert!(
            driver.find_by_attr("data-combobox-option", lang).is_empty(),
            "expected `{lang}` hidden when query matches nothing"
        );
    }
    // Other comboboxes' 3 + 2 = 5 options remain untouched
    assert_eq!(driver.find_by_role("option").len(), 5);

    // Empty query restores all 4 language options and clears input value
    assert!(driver.input("lang-cb", ""));
    for lang in ["Rust", "TypeScript", "Python", "Scala"] {
        assert_eq!(driver.find_by_attr("data-combobox-option", lang).len(), 1);
    }
    assert_eq!(driver.find_by_role("option").len(), 9);
    assert_eq!(
        driver.find_by_attr("data-combobox-input", "true")[0]
            .attrs
            .get("value")
            .map(String::as_str),
        Some("")
    );

    // Direct input targeting inner <input> draki_id works without on_input bound (fw-cb)
    let fw_input_id = driver.find_by_attr("data-combobox-input", "true")[1]
        .draki_id
        .clone();
    assert!(driver.input(&fw_input_id, "s"));
    assert_eq!(driver.find_by_attr("data-combobox-option", "Solid").len(), 1);
    assert_eq!(driver.find_by_attr("data-combobox-option", "Svelte").len(), 1);
    assert!(driver.find_by_attr("data-combobox-option", "React").is_empty());

    // driver.select works directly by `id` and `test_id` and clears active filter query
    assert!(driver.select("fw-cb", "Svelte"));
    assert_eq!(driver.app().framework.as_deref(), Some("Svelte"));
    assert_eq!(driver.find_by_attr("data-combobox-option", "React").len(), 1);

    assert!(driver.select("lang-cb", "Python"));
    assert_eq!(driver.app().selected.as_deref(), Some("Python"));

    // Unkeyed combobox (draki_id fallback key) filters and clears on option click even without on_select
    let unkeyed_input_id = driver.find_by_attr("data-combobox-input", "true")[3]
        .draki_id
        .clone();
    assert!(driver.input(&unkeyed_input_id, "alp"));
    assert_eq!(driver.find_by_attr("data-combobox-option", "Alpha").len(), 1);
    assert!(driver.find_by_attr("data-combobox-option", "Beta").is_empty());
    let alpha_opt_id = driver.find_by_attr("data-combobox-option", "Alpha")[0]
        .draki_id
        .clone();
    assert!(driver.click(&alpha_opt_id));
    assert_eq!(driver.find_by_attr("data-combobox-option", "Beta").len(), 1);
    let unkeyed_root_id = driver.find_by_role("combobox")[3].draki_id.clone();
    assert!(!driver.select(&unkeyed_root_id, "Alpha"));

    // Disabled state disables input & option buttons and blocks filtering, selection, submit, and key_down
    assert!(driver.click("toggle-disabled"));
    let disabled_root = driver.find_by_test_id("lang-cb").unwrap();
    assert_eq!(
        disabled_root.attrs.get("aria-disabled").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        disabled_root.attrs.get("aria-expanded").map(String::as_str),
        Some("false")
    );
    let disabled_input = driver.find_by_attr("data-combobox-input", "true")[0];
    assert_eq!(
        disabled_input.attrs.get("disabled").map(String::as_str),
        Some("true")
    );
    let disabled_opt = driver.find_by_attr("data-combobox-option", "Rust")[0];
    assert_eq!(
        disabled_opt.attrs.get("disabled").map(String::as_str),
        Some("true")
    );
    let disabled_opt_id = disabled_opt.draki_id.clone();
    let disabled_input_id = disabled_input.draki_id.clone();
    let prev_query_count = driver.app().queries.len();

    assert!(!driver.input("lang-cb", "ru"));
    assert!(!driver.input(&disabled_input_id, "ru"));
    assert!(!driver.click(&disabled_opt_id));
    assert!(!driver.select("lang-cb", "Rust"));
    assert!(!driver.submit(&disabled_input_id));
    assert!(!driver.key_down(
        &disabled_input_id,
        WebKeyEvent {
            key: "Enter".into(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }
    ));
    assert_eq!(driver.app().selected.as_deref(), Some("Python"));
    assert_eq!(driver.app().queries.len(), prev_query_count);
    assert_eq!(driver.app().submitted_count, 1);

    // Re-enabling clears disabled attrs and restores filtering and selection
    assert!(driver.click("toggle-disabled"));
    assert!(driver.input("lang-cb", "ru"));
    assert_eq!(driver.find_by_attr("data-combobox-option", "Rust").len(), 1);
    assert!(driver.find_by_attr("data-combobox-option", "Python").is_empty());
    let rust_opt_id = driver.find_by_attr("data-combobox-option", "Rust")[0]
        .draki_id
        .clone();
    assert!(driver.click(&rust_opt_id));
    assert_eq!(driver.app().selected.as_deref(), Some("Rust"));
}

#[test]
fn combobox_vdom_diff_reuses_input_and_surviving_option_without_reinsertion() {
    let mut ctrl = WebAppBuilder::new(ComboApp::default())
        .build()
        .expect("build")
        .into_controller();
    ctrl.mount().expect("mount");
    let before = ctrl.rendered().vdom.clone();
    assert!(ctrl.input("lang-cb", "py"));
    let after = ctrl.rendered().vdom.clone();

    let patches = diff_vdom(&before, &after);
    assert!(
        !patches
            .iter()
            .any(|p| matches!(p, DomPatch::ReplaceNode { .. } | DomPatch::InsertChild { .. })),
        "narrowing combobox filter must neither replace nodes nor re-insert surviving options: {patches:?}"
    );
    assert!(
        patches.iter().any(|p| matches!(
            p,
            DomPatch::SetInputValue { path, value } if path == &[0, 0, 0] && value == "py"
        )),
        "expected SetInputValue on search input [0, 0, 0]: {patches:?}"
    );
    let removed_parents: Vec<&[usize]> = patches
        .iter()
        .filter_map(|p| match p {
            DomPatch::RemoveChild { parent_path, .. } => Some(parent_path.as_slice()),
            _ => None,
        })
        .collect();
    assert_eq!(removed_parents, vec![&[0, 0, 1][..]; 3]);
}

#[test]
fn disabled_toggle_renders_and_clears_disabled_attrs_for_all_interactive_controls() {
    let controls: Vec<(&str, WebNode<()>)> = vec![
        ("combo_box", combo_box(vec!["A".into()], None, "p").disabled(true)),
        ("select", select(vec!["A".into()], None, "p").disabled(true)),
        ("radio", radio("g", "v", false, "L").disabled(true)),
        ("slider", slider(0.0, 10.0, 1.0, 5.0).disabled(true)),
        ("input", input("v", "p").disabled(true)),
        ("password_input", password_input("v", "p").disabled(true)),
        ("text_editor", text_editor("v", "p").disabled(true)),
        ("checkbox", checkbox(false, "L").disabled(true)),
        ("switch", switch(false, "L").disabled(true)),
        ("button", button(text("Go")).disabled(true)),
    ];

    for (name, node) in controls {
        let disabled_tree = render_node(&node);
        assert!(
            disabled_tree
                .elements
                .iter()
                .any(|el| el.attrs.get("disabled").map(String::as_str) == Some("true")),
            "{name}: rendered disabled tree must contain disabled=\"true\""
        );
        assert!(
            disabled_tree
                .elements
                .iter()
                .any(|el| el.attrs.get("aria-disabled").map(String::as_str) == Some("true")),
            "{name}: rendered disabled tree must contain aria-disabled=\"true\""
        );

        let re_enabled = node.disabled(false);
        let enabled_tree = render_node(&re_enabled);
        assert!(
            enabled_tree.elements.iter().all(|el| {
                !el.attrs.contains_key("disabled") && !el.attrs.contains_key("aria-disabled")
            }),
            "{name}: re-enabled rendered tree must not retain disabled or aria-disabled attrs"
        );
        assert!(
            !enabled_tree.html.contains("disabled=\"true\"")
                && !enabled_tree.html.contains("aria-disabled=\"true\""),
            "{name}: re-enabled HTML still contains disabled attrs: {}",
            enabled_tree.html
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TipMsg {
    TriggerClicked,
    MappedTrigger,
    MappedContent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InnerTipMsg {
    Trigger,
    Content,
}

struct TooltipApp {
    clicks: u32,
}

impl WebApplication for TooltipApp {
    type Message = TipMsg;

    fn title(&self) -> String {
        "Tooltip Test".into()
    }

    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
        if msg == TipMsg::TriggerClicked {
            self.clicks += 1;
        }
        WebEffect::None
    }

    fn view(&self) -> WebNode<Self::Message> {
        column(vec![
            tooltip(text("Legacy Target"), "Native title tip").test_id("legacy-tip"),
            tooltip_node(
                button(text("Save"))
                    .test_id("save-btn")
                    .on_click(TipMsg::TriggerClicked),
                column(vec![
                    text("Save changes").test_id("tip-heading"),
                    row(vec![text("Shortcut:"), text("⌘S")]),
                ]),
            )
            .test_id("rich-tip-top")
            .tooltip_position("top")
            .tooltip_delay_ms(250),
            tooltip_node(text("Bottom"), text("Below"))
                .test_id("rich-tip-bottom")
                .tooltip_position("  BoTtOm  "),
            tooltip_node(text("Left"), text("On left"))
                .test_id("rich-tip-left")
                .tooltip_position("left"),
            tooltip_node(text("Right"), text("On right"))
                .test_id("rich-tip-right")
                .tooltip_position("right")
                .tooltip_delay_ms(0),
            tooltip_node(text("Follow"), text("Follows"))
                .test_id("rich-tip-follow")
                .tooltip_position("follow")
                .tooltip_delay_ms(120),
            tooltip_node(text("Invalid"), text("Fallback"))
                .test_id("rich-tip-invalid")
                .tooltip_position("bad;color:red"),
            tooltip_node(empty(), empty())
                .test_id("rich-tip-empty")
                .tooltip_position(""),
        ])
    }
}

#[test]
fn rich_tooltip_popover_positions_delay_scoped_css_vdom_diff_map_and_legacy_tooltip_work() {
    let mut ctrl = WebAppBuilder::new(TooltipApp { clicks: 0 })
        .build()
        .expect("build tooltip app")
        .into_controller();
    ctrl.mount().expect("mount tooltip app");

    // Backwards-compatible tooltip(child, text) still sets title="..." and data-widget="tooltip"
    let legacy = ctrl
        .rendered()
        .find_by_test_id("legacy-tip")
        .expect("legacy tooltip");
    assert_eq!(
        legacy.attrs.get("title").map(String::as_str),
        Some("Native title tip")
    );
    assert_eq!(
        legacy.attrs.get("data-widget").map(String::as_str),
        Some("tooltip")
    );

    // Rich trigger interactivity & nested rich content
    assert!(ctrl.rendered().find_by_test_id("tip-heading").is_some());
    assert!(ctrl.click("save-btn"));
    assert_eq!(ctrl.app().clicks, 1);

    // Per-tooltip assertions on each node's own VElement wrapper & popover
    let vdom = &ctrl.rendered().vdom;
    assert_eq!(ctrl.rendered().find_by_role("tooltip").len(), 7);
    assert_eq!(
        ctrl.rendered()
            .find_by_attr("data-draki-tooltip-content", "true")
            .len(),
        7
    );
    assert_tooltip_node(vdom, "rich-tip-top", "top", 250, "bottom:");
    assert_tooltip_node(vdom, "rich-tip-bottom", "bottom", 0, "top:");
    assert_tooltip_node(vdom, "rich-tip-left", "left", 0, "right:");
    assert_tooltip_node(vdom, "rich-tip-right", "right", 0, "left:");
    assert_tooltip_node(vdom, "rich-tip-follow", "follow", 120, "bottom:");
    assert_tooltip_node(vdom, "rich-tip-invalid", "top", 0, "bottom:");
    assert_tooltip_node(vdom, "rich-tip-empty", "top", 0, "bottom:");
    assert!(!ctrl.rendered().html.contains("bad;color:red"));

    // Scoped CSS reveals popover on hover and focus-within
    let css = ctrl.rendered().scoped_css.as_str();
    let rich_id = &ctrl
        .rendered()
        .find_by_test_id("rich-tip-top")
        .unwrap()
        .draki_id;
    let hover_sel =
        format!("[data-draki-id=\"{rich_id}\"]:hover > [data-draki-tooltip-content=\"true\"]");
    let focus_sel = format!(
        "[data-draki-id=\"{rich_id}\"]:focus-within > [data-draki-tooltip-content=\"true\"]"
    );
    let rule_line = css
        .lines()
        .find(|line| line.contains(&hover_sel) && line.contains(&focus_sel))
        .unwrap_or_else(|| panic!("missing hover/focus tooltip rule for `{rich_id}` in:\n{css}"));
    assert!(rule_line.contains("opacity: 1"));
    assert!(rule_line.contains("visibility: visible"));

    // Updating tooltip position and delay patches attributes in place without ReplaceNode
    let tip_a = render_node(
        &tooltip_node::<()>(text("A"), text("Tip"))
            .test_id("dyn-tip")
            .tooltip_position("top")
            .tooltip_delay_ms(0),
    );
    let tip_b = render_node(
        &tooltip_node::<()>(text("A"), text("Tip"))
            .test_id("dyn-tip")
            .tooltip_position("right")
            .tooltip_delay_ms(300),
    );
    let tip_patches = diff_vdom(&tip_a.vdom, &tip_b.vdom);
    assert!(
        !tip_patches
            .iter()
            .any(|p| matches!(p, DomPatch::ReplaceNode { .. })),
        "updating tooltip position/delay must patch in place: {tip_patches:?}"
    );
    assert!(tip_patches.iter().any(|p| matches!(
        p,
        DomPatch::SetAttr { path, name, value }
            if path == &[0] && name == "data-tooltip-position" && value == "right"
    )));
    assert!(tip_patches.iter().any(|p| matches!(
        p,
        DomPatch::SetAttr { path, name, value }
            if path == &[0] && name == "data-tooltip-delay-ms" && value == "300"
    )));

    // WebNode::map maps both trigger and content handlers and preserves position & delay
    let inner_tip = tooltip_node(
        button(text("Trigger"))
            .test_id("mapped-trigger")
            .on_click(InnerTipMsg::Trigger),
        button(text("Content"))
            .test_id("mapped-content")
            .on_click(InnerTipMsg::Content),
    )
    .test_id("mapped-tip")
    .tooltip_position("bottom")
    .tooltip_delay_ms(80);
    let mapped: WebNode<TipMsg> = inner_tip.map(|m| match m {
        InnerTipMsg::Trigger => TipMsg::MappedTrigger,
        InnerTipMsg::Content => TipMsg::MappedContent,
    });
    let rendered = render_node(&mapped);
    assert_tooltip_node(&rendered.vdom, "mapped-tip", "bottom", 80, "top:");
    let trig_id = rendered
        .find_by_test_id("mapped-trigger")
        .unwrap()
        .draki_id
        .clone();
    let cont_id = rendered
        .find_by_test_id("mapped-content")
        .unwrap()
        .draki_id
        .clone();
    assert_eq!(
        rendered.handlers.get(&trig_id).and_then(|h| h.on_click.clone()),
        Some(TipMsg::MappedTrigger)
    );
    assert_eq!(
        rendered.handlers.get(&cont_id).and_then(|h| h.on_click.clone()),
        Some(TipMsg::MappedContent)
    );
}

#[test]
fn ssr_hydration_matcher_and_config_default_cover_html_svg_text_raw_svg_and_mismatches() {
    assert!(WebAppConfig::default().hydrate);

    let cfg_disabled = WebAppBuilder::new(TooltipApp { clicks: 0 })
        .hydrate(false)
        .build()
        .expect("build")
        .into_controller();
    assert!(!cfg_disabled.config().hydrate);

    let html_div = VNode::Element(VElement {
        tag: "div".into(),
        ns: VNamespace::Html,
        draki_id: Some("dk-1".into()),
        key: None,
        attrs: BTreeMap::new(),
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: Vec::new(),
    });
    let svg_clip = VNode::Element(VElement {
        tag: "clipPath".into(),
        ns: VNamespace::Svg,
        draki_id: None,
        key: None,
        attrs: BTreeMap::new(),
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: Vec::new(),
    });
    let text_vnode = VNode::Text("hello".into());
    let empty_text = VNode::Text(String::new());
    let raw_svg = render_node(&svg::<()>("<svg><rect width=\"4\" height=\"4\"/></svg>")).vdom[0]
        .clone();

    // HTML case-insensitive reuse vs tag/empty-tag/namespace mismatch
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "DIV".into(),
                ns: VNamespace::Html,
            },
            &html_div
        ),
        HydrateMatch::Reuse
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "div".into(),
                ns: VNamespace::Html,
            },
            &html_div
        ),
        HydrateMatch::Reuse
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "SPAN".into(),
                ns: VNamespace::Html,
            },
            &html_div
        ),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: String::new(),
                ns: VNamespace::Html,
            },
            &html_div
        ),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "div".into(),
                ns: VNamespace::Svg,
            },
            &html_div
        ),
        HydrateMatch::Replace
    );

    // SVG exact case match
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "clipPath".into(),
                ns: VNamespace::Svg,
            },
            &svg_clip
        ),
        HydrateMatch::Reuse
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "clippath".into(),
                ns: VNamespace::Svg,
            },
            &svg_clip
        ),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "clipPath".into(),
                ns: VNamespace::Html,
            },
            &svg_clip
        ),
        HydrateMatch::Replace
    );

    // Text reuse (including empty text and updated text) vs element mismatch
    assert_eq!(
        classify_ssr_node_match(&SsrDomSummary::Text("stale".into()), &text_vnode),
        HydrateMatch::Reuse
    );
    assert_eq!(
        classify_ssr_node_match(&SsrDomSummary::Text(String::new()), &empty_text),
        HydrateMatch::Reuse
    );
    assert_eq!(
        classify_ssr_node_match(&SsrDomSummary::Text("hello".into()), &html_div),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "SPAN".into(),
                ns: VNamespace::Html,
            },
            &text_vnode
        ),
        HydrateMatch::Replace
    );

    // RawSvg matches HTML <div> (upper/lower) and rejects wrong tags, SVG namespace, text, and Other
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "DIV".into(),
                ns: VNamespace::Html,
            },
            &raw_svg
        ),
        HydrateMatch::Reuse
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "div".into(),
                ns: VNamespace::Html,
            },
            &raw_svg
        ),
        HydrateMatch::Reuse
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "div".into(),
                ns: VNamespace::Svg,
            },
            &raw_svg
        ),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "svg".into(),
                ns: VNamespace::Svg,
            },
            &raw_svg
        ),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "SPAN".into(),
                ns: VNamespace::Html,
            },
            &raw_svg
        ),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(&SsrDomSummary::Text("svg".into()), &raw_svg),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(&SsrDomSummary::Other, &raw_svg),
        HydrateMatch::Replace
    );

    // Comment / Other nodes and unflattened fragments (empty or non-empty) always replace
    assert_eq!(
        classify_ssr_node_match(&SsrDomSummary::Other, &html_div),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(&SsrDomSummary::Other, &text_vnode),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "DIV".into(),
                ns: VNamespace::Html,
            },
            &VNode::Fragment(vec![html_div])
        ),
        HydrateMatch::Replace
    );
    assert_eq!(
        classify_ssr_node_match(
            &SsrDomSummary::Element {
                tag: "DIV".into(),
                ns: VNamespace::Html,
            },
            &VNode::Fragment(Vec::new())
        ),
        HydrateMatch::Replace
    );
}

#[derive(Debug, Clone, PartialEq)]
enum ResizeMsg {
    ViewportResized(f32, f32),
    MappedResize(f32, f32),
}

struct ResizeApp {
    last_size: Option<(f32, f32)>,
    resize_count: usize,
}

impl WebApplication for ResizeApp {
    type Message = ResizeMsg;

    fn title(&self) -> String {
        "Resize Test".into()
    }

    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
        if let ResizeMsg::ViewportResized(w, h) = msg {
            self.last_size = Some((w, h));
            self.resize_count += 1;
        }
        WebEffect::None
    }

    fn view(&self) -> WebNode<Self::Message> {
        let label = match self.last_size {
            Some((w, h)) => format!("Size: {}x{}", w as i32, h as i32),
            None => "Size: unknown".to_string(),
        };
        column(vec![
            scroll_area(container(text(label)).style(WebStyle::new()))
                .id("virtual-viewport")
                .test_id("viewport-box")
                .on_resize(ResizeMsg::ViewportResized),
            container(text("Static")).test_id("no-resize"),
        ])
    }
}

#[test]
fn on_resize_handler_registration_vdom_flag_diff_map_and_dispatch_work() {
    // Exact VHandlerFlags::resize diffing when adding/removing on_resize on Element and RawSvg
    let without_resize = render_node(&container::<ResizeMsg>(text("box")).test_id("box"));
    let with_resize = render_node(
        &container::<ResizeMsg>(text("box"))
            .test_id("box")
            .on_resize(ResizeMsg::ViewportResized),
    );
    let VNode::Element(el_without) = &without_resize.vdom[0] else {
        panic!("expected element");
    };
    let VNode::Element(el_with) = &with_resize.vdom[0] else {
        panic!("expected element");
    };
    assert!(!el_without.handlers.resize);
    assert!(el_with.handlers.resize);
    assert!(el_with.handlers.any());

    assert_eq!(
        diff_vdom(&without_resize.vdom, &with_resize.vdom),
        vec![DomPatch::UpdateHandlers {
            path: vec![0],
            handlers: VHandlerFlags {
                resize: true,
                ..VHandlerFlags::default()
            },
        }]
    );
    assert_eq!(
        diff_vdom(&with_resize.vdom, &without_resize.vdom),
        vec![DomPatch::UpdateHandlers {
            path: vec![0],
            handlers: VHandlerFlags::default(),
        }]
    );
    assert!(diff_vdom(&with_resize.vdom, &with_resize.vdom).is_empty());

    let svg_without = render_node(&svg::<ResizeMsg>("<svg><rect/></svg>").test_id("svg-box"));
    let svg_with = render_node(
        &svg::<ResizeMsg>("<svg><rect/></svg>")
            .test_id("svg-box")
            .on_resize(ResizeMsg::ViewportResized),
    );
    assert_eq!(
        diff_vdom(&svg_without.vdom, &svg_with.vdom),
        vec![DomPatch::UpdateHandlers {
            path: vec![0],
            handlers: VHandlerFlags {
                resize: true,
                ..VHandlerFlags::default()
            },
        }]
    );

    // WebTestDriver::resize dispatches by id, test_id, draki_id, and handles zero-size collapse
    let mut driver = WebTestDriver::mount(ResizeApp {
        last_size: None,
        resize_count: 0,
    })
    .expect("mount resize app");
    assert!(driver.text_content().contains("Size: unknown"));

    assert!(driver.resize("virtual-viewport", 640.0, 480.0));
    assert_eq!(driver.app().last_size, Some((640.0, 480.0)));
    assert_eq!(driver.app().resize_count, 1);
    assert!(driver.text_content().contains("Size: 640x480"));

    assert!(driver.resize("viewport-box", 1024.5, 768.0));
    assert_eq!(driver.app().last_size, Some((1024.5, 768.0)));
    assert_eq!(driver.app().resize_count, 2);

    let draki_id = driver
        .find_by_test_id("viewport-box")
        .unwrap()
        .draki_id
        .clone();
    assert!(driver.resize(&draki_id, 320.0, 240.0));
    assert_eq!(driver.app().last_size, Some((320.0, 240.0)));

    assert!(driver.resize("virtual-viewport", 0.0, 0.0));
    assert_eq!(driver.app().last_size, Some((0.0, 0.0)));
    assert_eq!(driver.app().resize_count, 4);

    // Guards against invalid/unknown targets, non-finite, and negative dimensions
    assert!(!driver.resize("no-resize", 100.0, 100.0));
    assert!(!driver.resize("missing-target", 100.0, 100.0));
    for (w, h) in [
        (f32::NAN, 100.0),
        (100.0, f32::NAN),
        (f32::INFINITY, 100.0),
        (100.0, f32::INFINITY),
        (f32::NEG_INFINITY, 100.0),
        (100.0, f32::NEG_INFINITY),
        (-1.0, 100.0),
        (100.0, -0.5),
    ] {
        assert!(
            !driver.resize("virtual-viewport", w, h),
            "expected resize reject for ({w}, {h})"
        );
    }
    assert_eq!(driver.app().resize_count, 4);
    assert_eq!(driver.app().last_size, Some((0.0, 0.0)));

    // WebNode::map transforms on_resize callbacks cleanly
    let mapped: WebNode<ResizeMsg> = container(text("mapped"))
        .test_id("mapped-box")
        .on_resize(|w, h| (w, h))
        .map(|(w, h)| ResizeMsg::MappedResize(w, h));
    let mapped_tree = render_node(&mapped);
    let mapped_id = mapped_tree
        .find_by_test_id("mapped-box")
        .unwrap()
        .draki_id
        .clone();
    let cb = mapped_tree
        .handlers
        .get(&mapped_id)
        .and_then(|h| h.on_resize.as_ref())
        .expect("mapped on_resize handler");
    assert_eq!(cb((128.0, 64.0)), ResizeMsg::MappedResize(128.0, 64.0));
}
