//! Tests for incremental VDOM diff/patching, vector SVG QR codes, baked Lottie playback,
//! and focus/scroll `WebEffect` operations in `draki-web-core`.

use std::collections::BTreeMap;

#[cfg(feature = "motion")]
use draki_motion::{MotionConfig, MotionPose, SpringParams, TransitionDriver};
#[cfg(feature = "motion")]
use draki_web_core::{WebMotionSpec, motion};
use draki_web_core::{
    DomPatch, RenderedTree, VElement, VHandlerFlags, VNamespace, VNode, WebAppBuilder,
    WebApplication, WebColor, WebEffect, WebLottieProgram, WebLottieShape, WebLottieSpec, WebNode,
    WebNodeKind, WebStyle, WebTestDriver, button, checkbox, column, container, diff_vdom, empty,
    fragment, input, link, lottie, qr_code, qr_code_with_size, radio, render_lottie_frame_svg,
    render_tree, select, serialize_vnodes_to_html, slider, svg, switch, text, text_editor,
    web_html,
};

fn render_node<M: Clone>(node: &WebNode<M>) -> RenderedTree<M> {
    #[cfg(feature = "motion")]
    {
        render_tree(node, None)
    }
    #[cfg(not(feature = "motion"))]
    {
        render_tree(node)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SimNode {
    kind: SimKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SimKind {
    Text(String),
    Element {
        tag: String,
        ns: VNamespace,
        attrs: BTreeMap<String, String>,
        input_value: Option<String>,
        input_checked: Option<bool>,
        raw_html: Option<String>,
        handlers: VHandlerFlags,
        children: Vec<SimNode>,
    },
    RawSvg {
        attrs: BTreeMap<String, String>,
        markup: String,
        handlers: VHandlerFlags,
    },
}

fn push_sim_nodes(nodes: &[VNode], out: &mut Vec<SimNode>) {
    for node in nodes {
        match node {
            VNode::Fragment(children) => push_sim_nodes(children, out),
            other => out.push(vnode_to_sim(other)),
        }
    }
}

fn vnode_to_sim(node: &VNode) -> SimNode {
    match node {
        VNode::Text(s) => SimNode {
            kind: SimKind::Text(s.clone()),
        },
        VNode::Element(el) => {
            let mut attrs = el.attrs.clone();
            if el.tag == "input" {
                if el.input_value.is_some() {
                    attrs.remove("value");
                }
                if el.input_checked.is_some() {
                    attrs.remove("checked");
                }
            }
            let mut children = Vec::new();
            push_sim_nodes(&el.children, &mut children);
            SimNode {
                kind: SimKind::Element {
                    tag: el.tag.clone(),
                    ns: el.ns,
                    attrs,
                    input_value: el.input_value.clone(),
                    input_checked: el.input_checked,
                    raw_html: el.raw_html.clone(),
                    handlers: el.handlers,
                    children,
                },
            }
        }
        VNode::RawSvg {
            draki_id,
            markup,
            attrs,
            style,
            handlers,
            ..
        } => {
            let mut eff = attrs.clone();
            eff.insert("data-draki-id".to_string(), draki_id.clone());
            if style.is_empty() {
                eff.remove("style");
            } else {
                eff.insert("style".to_string(), style.clone());
            }
            SimNode {
                kind: SimKind::RawSvg {
                    attrs: eff,
                    markup: markup.clone(),
                    handlers: *handlers,
                },
            }
        }
        VNode::Fragment(_) => panic!("fragments must be flattened before vnode_to_sim"),
    }
}

fn vnodes_to_sim_list(nodes: &[VNode]) -> Vec<SimNode> {
    let mut out = Vec::new();
    push_sim_nodes(nodes, &mut out);
    out
}

fn sim_children_mut<'a>(root: &'a mut Vec<SimNode>, parent_path: &[usize]) -> &'a mut Vec<SimNode> {
    let mut cur = root;
    for &idx in parent_path {
        cur = match &mut cur[idx].kind {
            SimKind::Element { children, .. } => children,
            other => panic!("expected Element at parent_path {parent_path:?}, got {other:?}"),
        };
    }
    cur
}

fn sim_node_mut<'a>(root: &'a mut [SimNode], path: &[usize]) -> &'a mut SimNode {
    let (first, rest) = path.split_first().expect("non-empty patch path");
    let mut cur = &mut root[*first];
    for &idx in rest {
        cur = match &mut cur.kind {
            SimKind::Element { children, .. } => &mut children[idx],
            other => panic!("expected Element along path {path:?}, got {other:?}"),
        };
    }
    cur
}

fn apply_sim_patches(root: &mut Vec<SimNode>, patches: &[DomPatch]) {
    for patch in patches {
        match patch {
            DomPatch::SetText { path, text } => match &mut sim_node_mut(root, path).kind {
                SimKind::Text(t) => *t = text.clone(),
                other => panic!("SetText on non-Text node: {other:?}"),
            },
            DomPatch::ReplaceNode { path, node } => {
                let (&idx, parent_path) = path.split_last().expect("non-empty path");
                let list = sim_children_mut(root, parent_path);
                list[idx] = vnode_to_sim(node);
            }
            DomPatch::InsertChild {
                parent_path,
                index,
                node,
            } => {
                let list = sim_children_mut(root, parent_path);
                list.insert(*index, vnode_to_sim(node));
            }
            DomPatch::RemoveChild { parent_path, index } => {
                let list = sim_children_mut(root, parent_path);
                list.remove(*index);
            }
            DomPatch::MoveChild {
                parent_path,
                from,
                to,
            } => {
                let list = sim_children_mut(root, parent_path);
                let item = list.remove(*from);
                list.insert(*to, item);
            }
            DomPatch::SetAttr { path, name, value } => match &mut sim_node_mut(root, path).kind {
                SimKind::Element { attrs, .. } | SimKind::RawSvg { attrs, .. } => {
                    attrs.insert(name.clone(), value.clone());
                }
                other => panic!("SetAttr on non-element: {other:?}"),
            },
            DomPatch::RemoveAttr { path, name } => match &mut sim_node_mut(root, path).kind {
                SimKind::Element { attrs, .. } | SimKind::RawSvg { attrs, .. } => {
                    attrs.remove(name);
                }
                other => panic!("RemoveAttr on non-element: {other:?}"),
            },
            DomPatch::SetInputValue { path, value } => match &mut sim_node_mut(root, path).kind {
                SimKind::Element { input_value, .. } => *input_value = Some(value.clone()),
                other => panic!("SetInputValue on non-element: {other:?}"),
            },
            DomPatch::SetInputChecked { path, checked } => {
                match &mut sim_node_mut(root, path).kind {
                    SimKind::Element { input_checked, .. } => *input_checked = Some(*checked),
                    other => panic!("SetInputChecked on non-element: {other:?}"),
                }
            }
            DomPatch::SetInnerHtml { path, html } => match &mut sim_node_mut(root, path).kind {
                SimKind::Element { raw_html, .. } => *raw_html = Some(html.clone()),
                SimKind::RawSvg { markup, .. } => *markup = html.clone(),
                other => panic!("SetInnerHtml on incompatible node: {other:?}"),
            },
            DomPatch::UpdateHandlers { path, handlers } => {
                match &mut sim_node_mut(root, path).kind {
                    SimKind::Element { handlers: h, .. } | SimKind::RawSvg { handlers: h, .. } => {
                        *h = *handlers;
                    }
                    other => panic!("UpdateHandlers on non-element: {other:?}"),
                }
            }
        }
    }
}

fn assert_diff_roundtrips(old: &[VNode], new: &[VNode]) -> Vec<DomPatch> {
    let patches = diff_vdom(old, new);
    let mut sim = vnodes_to_sim_list(old);
    apply_sim_patches(&mut sim, &patches);
    assert_eq!(
        sim,
        vnodes_to_sim_list(new),
        "applying patches must exactly reproduce target VDOM.\npatches: {patches:#?}"
    );
    patches
}

#[test]
fn vdom_unchanged_empty_and_in_place_updates_produce_minimal_patches() {
    assert!(assert_diff_roundtrips(&[], &[]).is_empty());

    let single = render_node(&text::<()>("Hello"));
    let ins_patches = assert_diff_roundtrips(&[], &single.vdom);
    assert_eq!(ins_patches.len(), 1);
    assert!(matches!(
        &ins_patches[0],
        DomPatch::InsertChild { parent_path, index: 0, .. } if parent_path.is_empty()
    ));

    let rem_patches = assert_diff_roundtrips(&single.vdom, &[]);
    assert_eq!(rem_patches.len(), 1);
    assert!(matches!(
        &rem_patches[0],
        DomPatch::RemoveChild { parent_path, index: 0 } if parent_path.is_empty()
    ));

    let build = |label: &str, active: bool| -> WebNode<()> {
        let mut btn = button(text(label)).test_id("action-btn").on_click(());
        if active {
            btn = btn
                .class("active")
                .style(WebStyle::new().opacity(0.8))
                .attr("data-state", "on");
        }
        column(vec![
            btn,
            svg("<svg viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"4\"/></svg>")
                .test_id("icon"),
            qr_code("https://draki.dev").test_id("qr"),
        ])
    };

    let t1 = render_node(&build("Save", true));
    let t1_again = render_node(&build("Save", true));
    let empty_patches = assert_diff_roundtrips(&t1.vdom, &t1_again.vdom);
    assert!(
        empty_patches.is_empty(),
        "identical trees must produce 0 patches, got: {empty_patches:?}"
    );

    let t2 = render_node(&build("Saved!", false));
    let patches = assert_diff_roundtrips(&t1.vdom, &t2.vdom);
    assert!(
        !patches.iter().any(|p| matches!(
            p,
            DomPatch::ReplaceNode { .. }
                | DomPatch::InsertChild { .. }
                | DomPatch::RemoveChild { .. }
                | DomPatch::SetInnerHtml { .. }
                | DomPatch::UpdateHandlers { .. }
        )),
        "in-place text/attr/style change must not replace nodes, re-parse SVG, or rebind unchanged handlers: {patches:?}"
    );
    assert!(patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetText { text, .. } if text == "Saved!")));
    assert!(patches
        .iter()
        .any(|p| matches!(p, DomPatch::RemoveAttr { name, .. } if name == "class")));
    assert!(patches
        .iter()
        .any(|p| matches!(p, DomPatch::RemoveAttr { name, .. } if name == "data-state")));
    assert!(patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetAttr { name, .. } if name == "style")));
}

#[test]
fn vdom_keyed_reconciliation_enforces_precedence_reuses_nodes_and_handles_fragments() {
    let item = |k: &str, label: &str| -> WebNode<()> { web_html("li", vec![text(label)]).data("key", k) };
    let old = render_node(&web_html(
        "ul",
        vec![
            item("a", "Alpha").id("row-a"),
            item("b", "Beta").test_id("row-b"),
            item("c", "Gamma"),
            item("d", "Delta"),
        ],
    ));
    let new = render_node(&web_html(
        "ul",
        vec![
            item("d", "Delta"),
            item("a", "Alpha").id("row-a"),
            item("e", "Epsilon"),
            item("c", "Gamma Updated"),
        ],
    ));

    let patches = assert_diff_roundtrips(&old.vdom, &new.vdom);
    assert_eq!(
        patches
            .iter()
            .filter(|p| matches!(p, DomPatch::RemoveChild { parent_path, .. } if parent_path == &[0]))
            .count(),
        1
    );
    assert_eq!(
        patches
            .iter()
            .filter(|p| matches!(p, DomPatch::InsertChild { parent_path, .. } if parent_path == &[0]))
            .count(),
        1
    );
    assert_eq!(
        patches
            .iter()
            .filter(|p| matches!(p, DomPatch::MoveChild { parent_path, .. } if parent_path == &[0]))
            .count(),
        1
    );
    assert!(patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetText { text, .. } if text == "Gamma Updated")));
    assert!(
        !patches
            .iter()
            .any(|p| matches!(p, DomPatch::ReplaceNode { .. })),
        "keyed list reorder/insert/remove must reuse existing DOM nodes"
    );

    // Isolate key precedence: `id` beats `data-testid` and `data-key`; `data-testid` beats `data-key`.
    let prec_old = render_node::<()>(&web_html(
        "ul",
        vec![
            web_html("li", vec![text("A")])
                .id("stable-id")
                .test_id("old-tid")
                .data("key", "old-k"),
            web_html("li", vec![text("B")])
                .test_id("stable-tid")
                .data("key", "old-k2"),
        ],
    ));
    let prec_new = render_node::<()>(&web_html(
        "ul",
        vec![
            web_html("li", vec![text("B2")])
                .test_id("stable-tid")
                .data("key", "changed-k2"),
            web_html("li", vec![text("A2")])
                .id("stable-id")
                .test_id("changed-tid")
                .data("key", "changed-k"),
        ],
    ));
    let prec_patches = assert_diff_roundtrips(&prec_old.vdom, &prec_new.vdom);
    assert!(
        !prec_patches.iter().any(|p| matches!(
            p,
            DomPatch::InsertChild { .. }
                | DomPatch::RemoveChild { .. }
                | DomPatch::ReplaceNode { .. }
        )),
        "higher-precedence key must preserve identity when lower-precedence keys change: {prec_patches:?}"
    );
    assert!(prec_patches
        .iter()
        .any(|p| matches!(p, DomPatch::MoveChild { parent_path, .. } if parent_path == &[0])));

    // Nested fragments + duplicate keys reuse surviving nodes rather than rebuilding.
    let frag_old = render_node(&fragment::<()>(vec![
        fragment(vec![text("first").data("key", "dup")]),
        text("second").data("key", "dup"),
        empty(),
        text("third"),
    ]));
    let frag_new = render_node(&fragment::<()>(vec![
        text("third-edited"),
        fragment(vec![text("first").data("key", "dup")]),
    ]));
    let frag_patches = assert_diff_roundtrips(&frag_old.vdom, &frag_new.vdom);
    assert!(!frag_patches.iter().any(|p| matches!(
        p,
        DomPatch::ReplaceNode { .. } | DomPatch::InsertChild { .. }
    )));
    assert_eq!(
        frag_patches
            .iter()
            .filter(|p| matches!(p, DomPatch::RemoveChild { .. }))
            .count(),
        1
    );
    assert!(frag_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetText { text, .. } if text == "third-edited")));
}

#[test]
fn vdom_form_controls_diff_live_value_and_checked_bidirectionally_without_attr_churn() {
    let old = render_node(&column::<()>(vec![
        input("hello", "Search").test_id("q").on_input(|_| ()),
        text_editor("line 1", "Body").test_id("notes"),
        checkbox(false, "Agree").test_id("chk"),
        switch(false, "Dark").test_id("sw"),
        radio("plan", "pro", false, "Pro").test_id("rad"),
        slider(0.0, 100.0, 5.0, 20.0).test_id("vol"),
        select(
            vec!["US".into(), "JP".into()],
            Some("US".into()),
            "Country",
        )
        .test_id("sel"),
    ]));
    let new = render_node(&column::<()>(vec![
        input("", "Search").test_id("q").on_input(|_| ()),
        text_editor("line 1\nline 2", "Body").test_id("notes"),
        checkbox(true, "Agree").test_id("chk"),
        switch(true, "Dark").test_id("sw"),
        radio("plan", "pro", true, "Pro").test_id("rad"),
        slider(0.0, 100.0, 5.0, 75.0).test_id("vol"),
        select(vec!["US".into(), "JP".into()], None, "Country").test_id("sel"),
    ]));

    let fwd_patches = assert_diff_roundtrips(&old.vdom, &new.vdom);
    assert!(fwd_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInputValue { value, .. } if value.is_empty())));
    assert!(fwd_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInputValue { value, .. } if value == "line 1\nline 2")));
    assert!(fwd_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInputValue { value, .. } if value == "75")));
    assert_eq!(
        fwd_patches
            .iter()
            .filter(|p| matches!(p, DomPatch::SetInputChecked { checked: true, .. }))
            .count(),
        3
    );
    assert!(
        !fwd_patches.iter().any(|p| matches!(
            p,
            DomPatch::SetAttr { name, .. } | DomPatch::RemoveAttr { name, .. }
                if name == "value" || name == "checked"
        )),
        "forward form transitions must not touch value/checked attrs: {fwd_patches:?}"
    );

    // Reverse transition (`checked: true -> false`, `select: None -> Some("US")`, `input: "" -> "hello"`):
    let rev_patches = assert_diff_roundtrips(&new.vdom, &old.vdom);
    assert_eq!(
        rev_patches
            .iter()
            .filter(|p| matches!(p, DomPatch::SetInputChecked { checked: false, .. }))
            .count(),
        3
    );
    assert!(rev_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInputValue { value, .. } if value == "hello")));
    assert!(rev_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInputValue { value, .. } if value == "US")));
    assert!(
        !rev_patches.iter().any(|p| matches!(
            p,
            DomPatch::SetAttr { name, .. } | DomPatch::RemoveAttr { name, .. }
                if name == "value" || name == "checked"
        )),
        "reverse form transitions must not emit SetAttr/RemoveAttr for value/checked: {rev_patches:?}"
    );
}

#[test]
fn vdom_handlers_raw_svg_raw_html_and_same_tag_incompatibilities_patch_accurately() {
    // Handler addition and removal.
    let without_click = render_node(&button::<()>(text("Go")).test_id("b"));
    let with_click = render_node(&button::<()>(text("Go")).test_id("b").on_click(()));

    let patches_add = assert_diff_roundtrips(&without_click.vdom, &with_click.vdom);
    assert!(patches_add
        .iter()
        .any(|p| matches!(p, DomPatch::UpdateHandlers { handlers, .. } if handlers.click)));

    let patches_remove = assert_diff_roundtrips(&with_click.vdom, &without_click.vdom);
    assert!(patches_remove
        .iter()
        .any(|p| matches!(p, DomPatch::UpdateHandlers { handlers, .. } if !handlers.click)));

    // Stable ids derived from `test_id` must not churn when a sibling is inserted.
    let shifted_a = render_node(&column::<()>(vec![
        button(text("Go")).test_id("b").on_click(()),
    ]));
    let shifted_b = render_node(&column::<()>(vec![
        text("Banner").test_id("banner"),
        button(text("Go")).test_id("b").on_click(()),
    ]));
    fn draki_id_for_testid(nodes: &[VNode], test_id: &str) -> Option<String> {
        for node in nodes {
            match node {
                VNode::Element(el) => {
                    if el.attrs.get("data-testid").map(String::as_str) == Some(test_id) {
                        return el.attrs.get("data-draki-id").cloned();
                    }
                    if let Some(found) = draki_id_for_testid(&el.children, test_id) {
                        return Some(found);
                    }
                }
                VNode::Fragment(children) => {
                    if let Some(found) = draki_id_for_testid(children, test_id) {
                        return Some(found);
                    }
                }
                _ => {}
            }
        }
        None
    }
    let id_a = draki_id_for_testid(&shifted_a.vdom, "b").expect("id a");
    let id_b = draki_id_for_testid(&shifted_b.vdom, "b").expect("id b");
    assert_eq!(id_a, id_b);
    assert!(id_a.contains("b"), "{id_a}");
    let shift_patches = assert_diff_roundtrips(&shifted_a.vdom, &shifted_b.vdom);
    assert!(!shift_patches.iter().any(|p| matches!(
        p,
        DomPatch::UpdateHandlers { .. }
            | DomPatch::ReplaceNode { .. }
            | DomPatch::RemoveChild { .. }
    )));
    assert!(!shift_patches.iter().any(|p| matches!(
        p,
        DomPatch::SetAttr { name, .. } if name == "data-draki-id"
    )));

    // RawSvg markup, handler, and style-removal updates patch in place without replacing wrapper div.
    let svg_a = render_node(
        &svg::<()>("<svg><rect width=\"4\" height=\"4\"/></svg>")
            .style(WebStyle::new().opacity(0.5))
            .on_click(()),
    );
    let svg_b = render_node(&svg::<()>("<svg><circle r=\"4\"/></svg>"));
    let svg_patches = assert_diff_roundtrips(&svg_a.vdom, &svg_b.vdom);
    assert!(svg_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInnerHtml { html, .. } if html.contains("<circle"))));
    assert!(svg_patches
        .iter()
        .any(|p| matches!(p, DomPatch::RemoveAttr { name, .. } if name == "style")));
    assert!(svg_patches
        .iter()
        .any(|p| matches!(p, DomPatch::UpdateHandlers { handlers, .. } if !handlers.click)));
    assert!(!svg_patches
        .iter()
        .any(|p| matches!(p, DomPatch::ReplaceNode { .. })));

    // RawHtml in-place SetInnerHtml vs same-tag normal element ReplaceNode.
    let raw_a = render_node(&WebNode::<()>::from_kind(WebNodeKind::RawHtml {
        tag: "div".into(),
        html: "<p>one</p>".into(),
    }));
    let raw_b = render_node(&WebNode::<()>::from_kind(WebNodeKind::RawHtml {
        tag: "div".into(),
        html: "<p>two</p>".into(),
    }));
    let raw_patches = assert_diff_roundtrips(&raw_a.vdom, &raw_b.vdom);
    assert!(raw_patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInnerHtml { html, .. } if html == "<p>two</p>")));
    assert!(!raw_patches
        .iter()
        .any(|p| matches!(p, DomPatch::ReplaceNode { .. })));

    let normal_div = render_node(&container::<()>(text("normal")));
    let raw_to_normal = assert_diff_roundtrips(&raw_a.vdom, &normal_div.vdom);
    assert_eq!(raw_to_normal.len(), 1);
    assert!(matches!(&raw_to_normal[0], DomPatch::ReplaceNode { path, .. } if path == &[0]));

    // Same-tag `<input>` switching between text (`input_value`) and checkbox (`input_checked`) must replace.
    let text_input = render_node(&input::<()>("abc", ""));
    let check_input = render_node(&checkbox::<()>(true, ""));
    let input_swap = assert_diff_roundtrips(&text_input.vdom, &check_input.vdom);
    assert_eq!(input_swap.len(), 1);
    assert!(matches!(&input_swap[0], DomPatch::ReplaceNode { path, .. } if path == &[0]));

    // Isolate `old_el.ns != new_el.ns` using the exact same tag `"a"` in HTML vs SVG namespaces.
    let html_a = vec![VNode::Element(VElement {
        tag: "a".into(),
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
    })];
    let svg_a = vec![VNode::Element(VElement {
        ns: VNamespace::Svg,
        ..match &html_a[0] {
            VNode::Element(el) => el.clone(),
            _ => unreachable!(),
        }
    })];
    let ns_patches = assert_diff_roundtrips(&html_a, &svg_a);
    assert_eq!(ns_patches.len(), 1);
    assert!(matches!(
        &ns_patches[0],
        DomPatch::ReplaceNode {
            path,
            node: VNode::Element(VElement { tag, ns: VNamespace::Svg, .. })
        } if path == &[0] && tag == "a"
    ));
}

#[test]
fn serialize_vnodes_to_html_handles_escaping_void_svg_textarea_and_boolean_options() {
    let nodes = vec![VNode::Fragment(vec![
        VNode::Text("<script>&\"</script>".into()),
        VNode::Element(VElement {
            tag: "input".into(),
            ns: VNamespace::Html,
            draki_id: Some("dk-1".into()),
            key: None,
            attrs: BTreeMap::from([
                ("data-draki-id".into(), "dk-1".into()),
                ("value".into(), "a\"b'c".into()),
            ]),
            input_value: Some("a\"b'c".into()),
            input_checked: None,
            is_void: true,
            raw_html: None,
            handlers: VHandlerFlags::default(),
            children: Vec::new(),
        }),
        VNode::Element(VElement {
            tag: "textarea".into(),
            ns: VNamespace::Html,
            draki_id: None,
            key: None,
            attrs: BTreeMap::new(),
            input_value: Some("<b>hi</b>".into()),
            input_checked: None,
            is_void: false,
            raw_html: None,
            handlers: VHandlerFlags::default(),
            children: Vec::new(),
        }),
        VNode::Element(VElement {
            tag: "option".into(),
            ns: VNamespace::Html,
            draki_id: None,
            key: None,
            attrs: BTreeMap::from([
                ("value".into(), String::new()),
                ("disabled".into(), String::new()),
                ("selected".into(), String::new()),
            ]),
            input_value: None,
            input_checked: None,
            is_void: false,
            raw_html: None,
            handlers: VHandlerFlags::default(),
            children: vec![VNode::Text("Pick".into())],
        }),
        VNode::Element(VElement {
            tag: "svg".into(),
            ns: VNamespace::Svg,
            draki_id: None,
            key: None,
            attrs: BTreeMap::new(),
            input_value: None,
            input_checked: None,
            is_void: false,
            raw_html: None,
            handlers: VHandlerFlags::default(),
            children: vec![VNode::Element(VElement {
                tag: "rect".into(),
                ns: VNamespace::Svg,
                draki_id: None,
                key: None,
                attrs: BTreeMap::from([("width".into(), "4".into())]),
                input_value: None,
                input_checked: None,
                is_void: false,
                raw_html: None,
                handlers: VHandlerFlags::default(),
                children: Vec::new(),
            })],
        }),
    ])];

    assert_eq!(
        serialize_vnodes_to_html(&nodes),
        "&lt;script&gt;&amp;\"&lt;/script&gt;\
         <input data-draki-id=\"dk-1\" value=\"a&quot;b&#39;c\">\
         <textarea>&lt;b&gt;hi&lt;/b&gt;</textarea>\
         <option disabled selected value=\"\">Pick</option>\
         <svg><rect width=\"4\"/></svg>"
    );
}

#[cfg(feature = "motion")]
#[test]
fn vdom_motion_tick_only_patches_animated_element_style() {
    struct MotionApp;
    impl WebApplication for MotionApp {
        type Message = ();
        fn title(&self) -> String {
            "Motion".into()
        }
        fn update(&mut self, (): ()) -> WebEffect<()> {
            WebEffect::None
        }
        fn view(&self) -> WebNode<()> {
            let cfg = MotionConfig {
                initial: MotionPose {
                    y: 24.0,
                    opacity: 0.0,
                    ..MotionPose::IDENTITY
                },
                animate: MotionPose::IDENTITY,
                driver: TransitionDriver::Spring(SpringParams::SNAPPY),
                ..MotionConfig::default()
            };
            column(vec![
                text("Static Sibling").test_id("static"),
                motion(
                    WebMotionSpec::new("card", cfg, true),
                    container(text("Animated Card")).test_id("card"),
                ),
            ])
        }
    }

    let mut ctrl = WebAppBuilder::new(MotionApp)
        .build()
        .expect("build")
        .into_controller();
    ctrl.mount().expect("mount");
    assert!(ctrl.rendered().html.contains("translate3d(0.00px, 24.00px, 0)"));

    let frame0 = ctrl.rendered().vdom.clone();
    assert!(ctrl.tick(1.0 / 60.0));
    let frame1 = ctrl.rendered().vdom.clone();

    let patches = assert_diff_roundtrips(&frame0, &frame1);
    assert_eq!(
        patches.len(),
        1,
        "motion tick must emit exactly one style SetAttr patch, got: {patches:?}"
    );
    assert!(matches!(
        &patches[0],
        DomPatch::SetAttr { path, name, value }
            if path == &[0, 1]
                && name == "style"
                && !value.contains("NaN")
                && !value.contains("24.00px")
                && value.contains("translate3d(")
    ));
}

#[test]
fn qr_code_renders_valid_svg_matrix_finder_patterns_sizing_and_graceful_fallback() {
    let rendered = render_node(&qr_code::<()>("https://draki.dev").test_id("pay-qr"));
    assert!(rendered.html.starts_with("<svg "));
    assert!(rendered.html.ends_with("</svg>"));
    assert!(rendered.html.contains("xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(rendered.html.contains("data-widget=\"qrcode\""));
    assert!(rendered.html.contains("data-qr-value=\"https://draki.dev\""));
    assert!(rendered.html.contains("role=\"img\""));
    assert!(rendered.html.contains("aria-label=\"QR code\""));

    let VNode::Element(svg_el) = &rendered.vdom[0] else {
        panic!("expected SVG VElement for qr_code");
    };
    assert_eq!(svg_el.ns, VNamespace::Svg);
    assert_eq!(svg_el.tag, "svg");
    let vb_parts: Vec<usize> = svg_el
        .attrs
        .get("viewBox")
        .expect("viewBox attr")
        .split_whitespace()
        .map(|s| s.parse::<usize>().expect("integer viewBox"))
        .collect();
    assert_eq!(vb_parts.len(), 4);
    assert_eq!((vb_parts[0], vb_parts[1]), (0, 0));
    assert_eq!(vb_parts[2], vb_parts[3]);
    let total_modules = vb_parts[2];
    assert!(total_modules >= 29);

    let VNode::Element(path_el) = &svg_el.children[1] else {
        panic!("expected <path> child");
    };
    assert_eq!(path_el.ns, VNamespace::Svg);
    let path_d = path_el.attrs.get("d").expect("path d attr");

    // Reconstruct the full 2D grid from `M{x} {y}h{run}v1h-{run}z`, verifying run grammar,
    // all four quiet-zone edges, non-overlap, and ISO 18004 7x7 finder patterns.
    let mut grid = vec![vec![false; total_modules]; total_modules];
    let mut dark_count = 0usize;
    for seg in path_d.split('M').skip(1) {
        let (coords, rest) = seg.split_once('h').expect("expected h{run}");
        let mut xy = coords.split_whitespace();
        let x: usize = xy.next().expect("x").parse().expect("parse x");
        let y: usize = xy.next().expect("y").parse().expect("parse y");
        let (run_str, tail) = rest.split_once("v1h-").expect("expected v1h-{run}z");
        let run: usize = run_str.parse().expect("parse run");
        let back_str = tail.strip_suffix('z').expect("expected closing z");
        assert_eq!(back_str.parse::<usize>().expect("parse back"), run);
        assert!(run >= 1);
        assert!(
            x >= 4 && x + run <= total_modules - 4 && y >= 4 && y < total_modules - 4,
            "run ({x}..{}, {y}) violated 4-module quiet zone in {total_modules}x{total_modules}",
            x + run
        );
        for (cx, cell) in grid[y].iter_mut().enumerate().skip(x).take(run) {
            assert!(!*cell, "overlapping QR module at ({cx}, {y})");
            *cell = true;
            dark_count += 1;
        }
    }
    assert!(dark_count > 100, "expected real QR matrix, got {dark_count} dark modules");

    for (ox, oy) in [(4, 4), (total_modules - 11, 4), (4, total_modules - 11)] {
        for dy in 0..7 {
            for dx in 0..7 {
                let expected_dark = dx == 0
                    || dx == 6
                    || dy == 0
                    || dy == 6
                    || ((2..=4).contains(&dx) && (2..=4).contains(&dy));
                assert_eq!(
                    grid[oy + dy][ox + dx],
                    expected_dark,
                    "finder mismatch at ({}, {}) for origin ({ox}, {oy})",
                    ox + dx,
                    oy + dy
                );
            }
        }
    }

    // Distinct payloads produce distinct QR path data; empty & UTF-8 payloads encode cleanly.
    let other = render_node(&qr_code::<()>("https://example.org"));
    let VNode::Element(other_svg) = &other.vdom[0] else {
        panic!("expected svg");
    };
    let VNode::Element(other_path) = &other_svg.children[1] else {
        panic!("expected path");
    };
    assert_ne!(other_path.attrs.get("d"), Some(path_d));

    for payload in ["", "你好 🚀 Draki"] {
        let r = render_node(&qr_code::<()>(payload));
        assert!(matches!(&r.vdom[0], VNode::Element(el) if el.tag == "svg" && el.ns == VNamespace::Svg));
        assert!(r.html.contains("<path d=\"M"));
    }

    // Custom cell_size, total_size precedence, and invalid/overflow sizing fallbacks.
    let by_cell = render_node(&qr_code_with_size::<()>("hi", Some(10.0), None));
    let VNode::Element(cell_svg) = &by_cell.vdom[0] else {
        panic!("expected svg");
    };
    let expected_px = ((21 + 8) * 10).to_string();
    assert_eq!(cell_svg.attrs.get("width"), Some(&expected_px));
    assert_eq!(cell_svg.attrs.get("height"), Some(&expected_px));

    let by_total = render_node(&qr_code_with_size::<()>("hi", Some(10.0), Some(180.0)));
    assert!(by_total.html.contains("width=\"180\""));
    assert!(by_total.html.contains("height=\"180\""));

    let bad_total_good_cell = render_node(&qr_code_with_size::<()>("hi", Some(10.0), Some(-5.0)));
    assert!(bad_total_good_cell.html.contains("width=\"290\""));
    assert!(bad_total_good_cell.html.contains("height=\"290\""));

    for (cell, total) in [
        (Some(0.0), Some(0.0)),
        (Some(-4.0), Some(f32::NAN)),
        (Some(f32::MAX), Some(f32::INFINITY)),
    ] {
        let safe = render_node(&qr_code_with_size::<()>("hi", cell, total));
        assert!(safe.html.contains("width=\"116\""));
        assert!(safe.html.contains("height=\"116\""));
    }

    // Custom aria-label override and XSS attribute escaping in `data-qr-value`.
    let custom = render_node(
        &qr_code::<()>("\"><script>alert(1)</script>").aria("label", "Custom QR"),
    );
    assert!(custom.html.contains("aria-label=\"Custom QR\""));
    assert!(!custom.html.contains("aria-label=\"QR code\""));
    assert!(!custom.html.contains("<script>"));
    assert!(custom
        .html
        .contains("data-qr-value=\"&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;\""));

    // Oversized payload falls back gracefully to an HTML <div> while keeping QR metadata.
    let huge = "A".repeat(4096);
    let fallback = render_node(&qr_code::<()>(huge));
    assert!(matches!(
        &fallback.vdom[0],
        VNode::Element(el) if el.tag == "div" && el.ns == VNamespace::Html
    ));
    assert!(fallback.html.contains("data-widget=\"qrcode\""));
    assert!(fallback.html.contains("data-qr-fallback=\"true\""));
    assert!(fallback.html.contains("role=\"img\""));
    assert!(fallback.html.contains("aria-label=\"QR code\""));
    assert!(fallback.html.contains("QR payload exceeds capacity"));
    assert_eq!(fallback.find_by_attr("data-widget", "qrcode").len(), 1);
}

const LOTTIE_SHAPES: [WebLottieShape; 2] = [
    WebLottieShape {
        op_start: 0,
        op_len: 4,
        pt_start: 0,
        fill: Some(WebColor::rgb(59, 130, 246)),
        stroke: Some(WebColor::rgba(255, 255, 255, 0.5)),
        stroke_width: 2.0,
        line_cap: 1,
        line_join: 1,
    },
    WebLottieShape {
        op_start: 4,
        op_len: 3,
        pt_start: 10,
        fill: Some(WebColor::rgb(16, 185, 129)),
        stroke: Some(WebColor::rgb(15, 23, 42)),
        stroke_width: 1.5,
        line_cap: 2,
        line_join: 2,
    },
];

// Genuinely non-identity timeline: tick 0 -> frame 2 (2 paths), tick 1 -> frame 0, tick 2 -> frame 1.
const LOTTIE_SPEC: WebLottieSpec = WebLottieSpec {
    width: 120.0,
    height: 80.0,
    fps: 10.0,
    ops: &[0, 1, 2, 3, 0, 1, 3],
    pts: &[
        0.0, 0.0, 10.0, 0.0, 15.0, 5.0, 20.0, 10.0, 25.0, 20.0, // shape 0
        40.0, 10.0, 90.0, 60.0, // shape 1
    ],
    shapes: &LOTTIE_SHAPES,
    frames: &[(0, 1), (1, 1), (0, 2)],
    timeline: &[2, 0, 1],
};

const ALT_LOTTIE_SPEC: WebLottieSpec = WebLottieSpec {
    width: 64.0,
    height: 64.0,
    fps: 10.0,
    ops: &[0, 1, 3],
    pts: &[1.0, 1.0, 60.0, 60.0],
    shapes: &[WebLottieShape {
        op_start: 0,
        op_len: 3,
        pt_start: 0,
        fill: Some(WebColor::rgb(244, 63, 94)),
        stroke: None,
        stroke_width: 0.0,
        line_cap: 0,
        line_join: 0,
    }],
    frames: &[(0, 1)],
    timeline: &[0],
};

const EMPTY_LOTTIE_SPEC: WebLottieSpec = WebLottieSpec {
    width: 100.0,
    height: 100.0,
    fps: 10.0,
    ops: &[],
    pts: &[],
    shapes: &[],
    frames: &[],
    timeline: &[],
};

const MALFORMED_LOTTIE_SPEC: WebLottieSpec = WebLottieSpec {
    width: f32::NAN,
    height: -10.0,
    fps: 0.0,
    ops: &[0, 1, 2, 3],
    pts: &[f32::NAN, 1.0, 2.0],
    shapes: &[
        WebLottieShape {
            op_start: usize::MAX,
            op_len: 2,
            pt_start: 0,
            fill: Some(WebColor::rgb(255, 0, 0)),
            stroke: None,
            stroke_width: 1.0,
            line_cap: 0,
            line_join: 0,
        },
        WebLottieShape {
            op_start: 0,
            op_len: 4,
            pt_start: 0,
            fill: Some(WebColor::rgb(0, 255, 0)),
            stroke: Some(WebColor::rgb(0, 0, 0)),
            stroke_width: f32::NAN,
            line_cap: 0,
            line_join: 0,
        },
    ],
    frames: &[(0, 2), (99, 5)],
    timeline: &[0, 1],
};

const PARTIAL_LOTTIE_SPEC: WebLottieSpec = WebLottieSpec {
    width: 50.0,
    height: 50.0,
    fps: 10.0,
    ops: &[0, 99, 1, 2, 3],
    pts: &[1.0, 2.0, 3.0, 4.0, 5.0],
    shapes: &[WebLottieShape {
        op_start: 0,
        op_len: 5,
        pt_start: 0,
        fill: None,
        stroke: Some(WebColor::rgb(0, 0, 0)),
        stroke_width: -1.0,
        line_cap: 0,
        line_join: 0,
    }],
    frames: &[(0, 1)],
    timeline: &[0],
};

#[test]
fn lottie_svg_decoding_handles_shapes_stroke_styles_truncation_and_boundaries() {
    let svg0 = render_lottie_frame_svg(&LOTTIE_SPEC, 0);
    assert!(svg0.starts_with("<svg "));
    assert!(svg0.contains("data-widget=\"lottie\""));
    assert!(svg0.contains("viewBox=\"0 0 120 80\""));
    assert!(svg0.contains("d=\"M0 0L10 0C15 5 20 10 25 20Z\""));
    assert!(svg0.contains("fill=\"#3b82f6\""));
    assert!(svg0.contains("stroke-linecap=\"round\""));
    assert!(svg0.contains("stroke-linejoin=\"round\""));

    let svg1 = render_lottie_frame_svg(&LOTTIE_SPEC, 1);
    assert!(svg1.contains("d=\"M40 10L90 60Z\""));
    assert!(svg1.contains("stroke-linecap=\"square\""));
    assert!(svg1.contains("stroke-linejoin=\"bevel\""));

    // All invalid shapes skipped; no `<path>` or `NaN` emitted.
    let bad_svg = render_lottie_frame_svg(&MALFORMED_LOTTIE_SPEC, 0);
    assert!(bad_svg.contains("viewBox=\"0 0 100 100\""));
    assert!(!bad_svg.contains("<path"), "invalid shapes must be skipped: {bad_svg}");
    assert!(!bad_svg.contains("NaN"));
    let oob_svg = render_lottie_frame_svg(&MALFORMED_LOTTIE_SPEC, 1);
    assert!(oob_svg.contains("viewBox=\"0 0 100 100\""));
    assert!(!oob_svg.contains("<path"));

    // MoveTo succeeds, unknown op 99 skipped, LineTo succeeds, truncated CubicTo breaks before trailing Close.
    let partial_svg = render_lottie_frame_svg(&PARTIAL_LOTTIE_SPEC, 0);
    assert!(partial_svg.contains("d=\"M1 2L3 4\""));
    assert!(partial_svg.contains("fill=\"none\""));
    assert!(!partial_svg.contains("stroke="));

    // Boundary resolve_frame checks: empty timeline, single-frame looping, zero/NaN speed/fps.
    assert_eq!(WebLottieProgram::from_spec(&EMPTY_LOTTIE_SPEC).resolve_frame(0.5), (0, false));
    assert_eq!(WebLottieProgram::from_spec(&ALT_LOTTIE_SPEC).resolve_frame(0.5), (0, false));
    assert_eq!(WebLottieProgram::from_spec(&MALFORMED_LOTTIE_SPEC).resolve_frame(0.5), (0, false));
    assert_eq!(
        WebLottieProgram::from_spec(&LOTTIE_SPEC).speed(0.0).resolve_frame(0.5),
        (2, false)
    );
    assert_eq!(
        WebLottieProgram::from_spec(&LOTTIE_SPEC).speed(f32::NAN).resolve_frame(0.5),
        (2, false)
    );
}

#[test]
fn lottie_playback_advances_frames_smoothly_across_speed_pause_oneshot_spec_swap_and_unmount() {
    #[derive(Clone)]
    enum LottieMsg {
        Playing(bool),
        Speed(f32),
        Visible(bool),
        UseAltSpec(bool),
    }

    struct LottieApp {
        playing: bool,
        looping: bool,
        speed: f32,
        visible: bool,
        use_alt: bool,
    }

    impl WebApplication for LottieApp {
        type Message = LottieMsg;
        fn title(&self) -> String {
            "Lottie".into()
        }
        fn update(&mut self, msg: LottieMsg) -> WebEffect<LottieMsg> {
            match msg {
                LottieMsg::Playing(p) => self.playing = p,
                LottieMsg::Speed(s) => self.speed = s,
                LottieMsg::Visible(v) => self.visible = v,
                LottieMsg::UseAltSpec(a) => self.use_alt = a,
            }
            WebEffect::None
        }
        fn view(&self) -> WebNode<LottieMsg> {
            if !self.visible {
                return container(text("Hidden"));
            }
            let spec = if self.use_alt {
                &ALT_LOTTIE_SPEC
            } else {
                &LOTTIE_SPEC
            };
            container(
                lottie(
                    WebLottieProgram::new("hero-anim", spec)
                        .playing(self.playing)
                        .looping(self.looping)
                        .speed(self.speed),
                )
                .test_id("hero-lottie"),
            )
        }
    }

    // Looping playback with non-identity timeline `&[2, 0, 1]` and incremental VDOM patching.
    let mut ctrl = WebAppBuilder::new(LottieApp {
        playing: true,
        looping: true,
        speed: 1.0,
        visible: true,
        use_alt: false,
    })
    .build()
    .expect("build lottie")
    .into_controller();
    ctrl.mount().expect("mount lottie");

    assert!(ctrl.has_active_animations());
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"2\""));
    assert_eq!(ctrl.rendered().html.matches("<path ").count(), 2);
    let vdom_f2 = ctrl.rendered().vdom.clone();

    // Sub-frame tick (0.04s < 0.1s) and non-positive/NaN dt do not change frame.
    assert!(ctrl.tick(0.04));
    assert!(ctrl.tick(-0.2));
    assert!(ctrl.tick(f32::NAN));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"2\""));

    // +0.08s (total 0.12s -> tick 1 -> timeline[1] = frame 0) patches SVG in place without ReplaceNode.
    assert!(ctrl.tick(0.08));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"0\""));
    assert_eq!(ctrl.rendered().html.matches("<path ").count(), 1);
    let vdom_f0 = ctrl.rendered().vdom.clone();
    let frame_patches = assert_diff_roundtrips(&vdom_f2, &vdom_f0);
    assert!(!frame_patches
        .iter()
        .any(|p| matches!(p, DomPatch::ReplaceNode { .. })));
    assert!(frame_patches.iter().any(|p| matches!(
        p,
        DomPatch::SetAttr { name, value, .. } if name == "data-lottie-frame" && value == "0"
    )));

    // Pause freezes playhead at frame 0 and deactivates RAF.
    ctrl.dispatch(LottieMsg::Playing(false));
    assert!(!ctrl.has_active_animations());
    assert!(!ctrl.tick(0.5));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"0\""));

    // Dynamic speed change to 2x MUST NOT retroactively jump playhead from frame 0.
    ctrl.dispatch(LottieMsg::Speed(2.0));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"0\""));
    ctrl.dispatch(LottieMsg::Playing(true));
    assert!(ctrl.has_active_animations());
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"0\""));

    // +0.05s at 2x speed = +0.10s timeline -> 0.22s -> tick 2 -> frame 1.
    assert!(ctrl.tick(0.05));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"1\""));
    assert!(ctrl.rendered().html.contains("M40 10L90 60Z"));

    // +0.05s at 2x speed = +0.10s timeline -> 0.32s -> tick 3 % 3 = 0 -> wraps to frame 2.
    assert!(ctrl.tick(0.05));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"2\""));
    assert!(ctrl.has_active_animations());

    // Swapping to single-frame ALT_LOTTIE_SPEC resets playhead & stops active RAF.
    ctrl.dispatch(LottieMsg::UseAltSpec(true));
    assert!(!ctrl.has_active_animations());
    assert!(ctrl.rendered().html.contains("viewBox=\"0 0 64 64\""));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"0\""));

    // Swapping back to LOTTIE_SPEC starts cleanly at timeline[0] = frame 2.
    ctrl.dispatch(LottieMsg::UseAltSpec(false));
    assert!(ctrl.has_active_animations());
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"2\""));

    // Advance to frame 0, then unmount and remount -> proves end_render pruned state (restarts at frame 2).
    assert!(ctrl.tick(0.06));
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"0\""));
    ctrl.dispatch(LottieMsg::Visible(false));
    assert!(!ctrl.has_active_animations());
    ctrl.dispatch(LottieMsg::Visible(true));
    assert!(ctrl.has_active_animations());
    assert!(ctrl.rendered().html.contains("data-lottie-frame=\"2\""));

    // Dedicated non-looping one-shot progression from tick 0 -> tick 1 -> tick 2 (settled).
    let mut oneshot = WebTestDriver::mount(LottieApp {
        playing: true,
        looping: false,
        speed: 1.0,
        visible: true,
        use_alt: false,
    })
    .expect("mount oneshot lottie");
    assert!(oneshot.has_active_animations());
    assert!(oneshot.html().contains("data-lottie-frame=\"2\""));
    assert!(oneshot.tick(0.11));
    assert!(oneshot.has_active_animations());
    assert!(oneshot.html().contains("data-lottie-frame=\"0\""));
    assert!(!oneshot.tick(0.11));
    assert!(!oneshot.has_active_animations());
    assert!(oneshot.html().contains("data-lottie-frame=\"1\""));
    assert!(!oneshot.tick(0.5));
    assert!(oneshot.html().contains("data-lottie-frame=\"1\""));
}

#[test]
fn web_effects_handle_focus_cycling_edge_cases_on_mount_snap_to_end_and_map() {
    #[derive(Clone)]
    enum FxMsg {
        FocusEmail,
        Next,
        Prev,
        RevealAndFocusDynamic,
        SnapChat,
        SnapLogs,
        FocusThenNextAndSnap,
    }

    struct FocusScrollApp {
        focus_on_mount: bool,
        show_dynamic: bool,
        empty_focusables: bool,
    }

    impl WebApplication for FocusScrollApp {
        type Message = FxMsg;
        fn title(&self) -> String {
            "Focus & Scroll".into()
        }
        fn on_mount(&mut self) -> WebEffect<FxMsg> {
            if self.focus_on_mount {
                WebEffect::FocusNext
            } else {
                WebEffect::None
            }
        }
        fn update(&mut self, msg: FxMsg) -> WebEffect<FxMsg> {
            match msg {
                FxMsg::FocusEmail => WebEffect::Focus("email-input".into()),
                FxMsg::Next => WebEffect::FocusNext,
                FxMsg::Prev => WebEffect::FocusPrevious,
                FxMsg::RevealAndFocusDynamic => {
                    self.show_dynamic = true;
                    WebEffect::Batch(vec![
                        WebEffect::Focus("dynamic-input".into()),
                        WebEffect::FocusNext,
                    ])
                }
                FxMsg::SnapChat => WebEffect::SnapToEnd("chat-scroll".into()),
                FxMsg::SnapLogs => WebEffect::SnapToEnd("log-scroll".into()),
                FxMsg::FocusThenNextAndSnap => WebEffect::Batch(vec![
                    WebEffect::Focus("email-input".into()),
                    WebEffect::FocusNext,
                    WebEffect::SnapToEnd("batch-scroll".into()),
                ]),
            }
        }
        fn view(&self) -> WebNode<FxMsg> {
            if self.empty_focusables {
                return column(vec![text("Read only"), web_html("a", vec![text("No href")])]);
            }
            let mut items = vec![
                text("Heading"),
                input("", "Email").id("email-input"),
                WebNode::from_kind(WebNodeKind::Input {
                    input_type: "hidden".into(),
                    value: "tok".into(),
                    placeholder: String::new(),
                    disabled: false,
                })
                .id("skip-hidden"),
                button(text("Disabled")).id("skip-disabled").disabled(true),
                button(text("Aria Disabled"))
                    .id("skip-aria-disabled")
                    .aria("disabled", "true"),
                button(text("Skipped TabIndex"))
                    .id("skip-tabindex")
                    .attr("tabindex", "-1"),
                web_html("a", vec![text("No Href")]).id("skip-no-href"),
                button(text("Submit")).test_id("submit-btn"),
                text_editor("", "Notes").id("notes-area"),
                select(vec!["A".into()], Some("A".into()), "").id("pick-select"),
                link("https://draki.dev", text("Help")).id("help-link"),
                web_html("div", vec![text("Editable")])
                    .id("editable-box")
                    .attr("contenteditable", "true"),
                web_html("div", vec![text("Focusable Card")])
                    .id("focus-card")
                    .attr("tabindex", "0"),
                web_html("div", vec![text("Chat Log")]).id("chat-scroll"),
            ];
            if self.show_dynamic {
                items.insert(2, input("", "Dynamic").id("dynamic-input"));
            }
            column(items)
        }
    }

    // FocusNext from None picks the first focusable; FocusPrevious from None picks the last focusable.
    let mut from_none_next = WebTestDriver::mount(FocusScrollApp {
        focus_on_mount: false,
        show_dynamic: false,
        empty_focusables: false,
    })
    .expect("mount");
    assert_eq!(from_none_next.focused_id(), None);
    from_none_next.dispatch(FxMsg::Next);
    assert_eq!(from_none_next.focused_id(), Some("email-input"));

    let mut from_none_prev = WebTestDriver::mount(FocusScrollApp {
        focus_on_mount: false,
        show_dynamic: false,
        empty_focusables: false,
    })
    .expect("mount");
    from_none_prev.dispatch(FxMsg::Prev);
    assert_eq!(from_none_prev.focused_id(), Some("focus-card"));

    // on_mount FocusNext resolves against the initial rendered tree.
    let mounted_focused = WebTestDriver::mount(FocusScrollApp {
        focus_on_mount: true,
        show_dynamic: false,
        empty_focusables: false,
    })
    .expect("mount with focus_on_mount");
    assert_eq!(mounted_focused.focused_id(), Some("email-input"));

    // Zero focusable elements leaves focused_id as None cleanly.
    let mut no_focus = WebTestDriver::mount(FocusScrollApp {
        focus_on_mount: false,
        show_dynamic: false,
        empty_focusables: true,
    })
    .expect("mount empty focusables");
    no_focus.dispatch(FxMsg::Next);
    assert_eq!(no_focus.focused_id(), None);
    no_focus.dispatch(FxMsg::Prev);
    assert_eq!(no_focus.focused_id(), None);

    // Full forward/backward cycling verifies every included & excluded focusable rule.
    let mut driver = WebTestDriver::mount(FocusScrollApp {
        focus_on_mount: false,
        show_dynamic: false,
        empty_focusables: false,
    })
    .expect("mount focus/scroll app");
    assert_eq!(driver.last_snapped_to_end(), None);
    assert!(driver.snapped_to_end().is_empty());

    driver.dispatch(FxMsg::FocusEmail);
    assert_eq!(driver.focused_id(), Some("email-input"));

    for expected in [
        "submit-btn",
        "notes-area",
        "pick-select",
        "help-link",
        "editable-box",
        "focus-card",
        "email-input",
    ] {
        driver.dispatch(FxMsg::Next);
        assert_eq!(driver.focused_id(), Some(expected));
    }

    driver.dispatch(FxMsg::Prev);
    assert_eq!(driver.focused_id(), Some("focus-card"));
    driver.dispatch(FxMsg::Prev);
    assert_eq!(driver.focused_id(), Some("editable-box"));

    // Newly rendered element revealed in update() can be focused & stepped from in the same turn.
    driver.dispatch(FxMsg::RevealAndFocusDynamic);
    assert_eq!(driver.focused_id(), Some("submit-btn"));

    // SnapToEnd records targets in order.
    driver.dispatch(FxMsg::SnapChat);
    assert_eq!(driver.last_snapped_to_end(), Some("chat-scroll"));
    driver.dispatch(FxMsg::SnapLogs);
    assert_eq!(driver.last_snapped_to_end(), Some("log-scroll"));
    assert_eq!(driver.snapped_to_end(), &["chat-scroll", "log-scroll"]);

    // Batch executes Focus -> FocusNext -> SnapToEnd in order (now dynamic-input sits right after email-input).
    driver.dispatch(FxMsg::FocusThenNextAndSnap);
    assert_eq!(driver.focused_id(), Some("dynamic-input"));
    assert_eq!(driver.last_snapped_to_end(), Some("batch-scroll"));

    fn lift(x: u8) -> u16 {
        u16::from(x)
    }
    assert!(matches!(
        WebEffect::<u8>::Focus("a".into()).map(lift),
        WebEffect::Focus(id) if id == "a"
    ));
    assert!(matches!(
        WebEffect::<u8>::FocusNext.map(lift),
        WebEffect::FocusNext
    ));
    assert!(matches!(
        WebEffect::<u8>::FocusPrevious.map(lift),
        WebEffect::FocusPrevious
    ));
    assert!(matches!(
        WebEffect::<u8>::SnapToEnd("s".into()).map(lift),
        WebEffect::SnapToEnd(id) if id == "s"
    ));
}
