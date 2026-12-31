//! Pure-Rust virtual DOM representation, keyed diff/patch engine, and HTML serializer.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::node::WebHandlers;
use crate::render::{escape_attr, escape_html};

/// XML/DOM namespace for virtual DOM elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VNamespace {
    #[default]
    Html,
    Svg,
}

impl VNamespace {
    /// Standard SVG XML namespace URI passed to `Document::createElementNS`.
    pub const SVG_NS: &'static str = "http://www.w3.org/2000/svg";
}

/// Summary flags indicating which browser DOM event listener categories are bound to a node.
///
/// Used by both [`diff_vdom`] and the `wasm32` DOM patcher so unchanged event bindings are
/// preserved across re-renders without detaching or reallocating JS closures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VHandlerFlags {
    pub click: bool,
    pub input: bool,
    pub submit: bool,
    pub toggle: bool,
    pub slide: bool,
    pub select: bool,
    pub mouse_enter: bool,
    pub mouse_leave: bool,
    pub key_down: bool,
    pub pointer_down: bool,
    pub pointer_move: bool,
    pub pointer_up: bool,
    pub scroll: bool,
    pub resize: bool,
    pub link_click: bool,
}

impl VHandlerFlags {
    pub fn from_handlers<M>(h: &WebHandlers<M>) -> Self {
        Self {
            click: h.on_click.is_some(),
            input: h.on_input.is_some(),
            submit: h.on_submit.is_some(),
            toggle: h.on_toggle.is_some(),
            slide: h.on_slide.is_some(),
            select: h.on_select.is_some(),
            mouse_enter: h.on_mouse_enter.is_some(),
            mouse_leave: h.on_mouse_leave.is_some(),
            key_down: h.on_key_down.is_some() || h.on_key_down_many.is_some(),
            pointer_down: h.on_pointer_down.is_some() || h.on_pointer_down_many.is_some(),
            pointer_move: h.on_pointer_move.is_some() || h.on_pointer_move_many.is_some(),
            pointer_up: h.on_pointer_up.is_some() || h.on_pointer_up_many.is_some(),
            scroll: h.on_scroll.is_some(),
            resize: h.on_resize.is_some() || h.on_resize_many.is_some(),
            link_click: h.on_link_click.is_some(),
        }
    }

    pub const fn any(self) -> bool {
        self.click
            || self.input
            || self.submit
            || self.toggle
            || self.slide
            || self.select
            || self.mouse_enter
            || self.mouse_leave
            || self.key_down
            || self.pointer_down
            || self.pointer_move
            || self.pointer_up
            || self.scroll
            || self.resize
            || self.link_click
    }
}

/// Structured virtual DOM element node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VElement {
    pub tag: String,
    pub ns: VNamespace,
    pub draki_id: Option<String>,
    pub key: Option<String>,
    pub attrs: BTreeMap<String, String>,
    pub input_value: Option<String>,
    pub input_checked: Option<bool>,
    pub is_void: bool,
    pub raw_html: Option<String>,
    pub handlers: VHandlerFlags,
    pub children: Vec<VNode>,
}

/// Pure-Rust virtual DOM node built from [`crate::WebNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VNode {
    Text(String),
    Element(VElement),
    RawSvg {
        draki_id: String,
        key: Option<String>,
        markup: String,
        attrs: BTreeMap<String, String>,
        style: String,
        handlers: VHandlerFlags,
    },
    Fragment(Vec<VNode>),
}

impl VNode {
    /// Returns the explicit reconciliation key (`id` > `data-testid` > `data-key`), if present.
    pub fn reconcile_key(&self) -> Option<&str> {
        match self {
            Self::Element(el) => el.key.as_deref(),
            Self::RawSvg { key, .. } => key.as_deref(),
            Self::Text(_) | Self::Fragment(_) => None,
        }
    }
}

/// Lightweight structural summary of an existing DOM node inspected during SSR hydration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SsrDomSummary {
    /// A DOM `Text` node (`nodeType === 3`).
    Text(String),
    /// A DOM `Element` node (`nodeType === 1`) with its tag name and XML namespace.
    Element { tag: String, ns: VNamespace },
    /// Any other DOM node type (comments, processing instructions, etc.).
    Other,
}

/// Hydration compatibility classification returned by [`classify_ssr_node_match`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HydrateMatch {
    Reuse,
    Replace,
}

/// Classifies whether an existing SSR DOM node can be reused in place for `target` or must be
/// replaced with a newly created DOM node.
pub fn classify_ssr_node_match(
    existing_tag_or_text: &SsrDomSummary,
    target: &VNode,
) -> HydrateMatch {
    match (existing_tag_or_text, target) {
        (SsrDomSummary::Text(_), VNode::Text(_)) => HydrateMatch::Reuse,
        (
            SsrDomSummary::Element {
                tag: existing_tag,
                ns: existing_ns,
            },
            VNode::Element(vel),
        ) => {
            if *existing_ns != vel.ns {
                return HydrateMatch::Replace;
            }
            let tag_matches = match vel.ns {
                VNamespace::Html => existing_tag.eq_ignore_ascii_case(&vel.tag),
                VNamespace::Svg => existing_tag == &vel.tag,
            };
            if tag_matches {
                HydrateMatch::Reuse
            } else {
                HydrateMatch::Replace
            }
        }
        (
            SsrDomSummary::Element {
                tag: existing_tag,
                ns: VNamespace::Html,
            },
            VNode::RawSvg { .. },
        ) if existing_tag.eq_ignore_ascii_case("div") => HydrateMatch::Reuse,
        _ => HydrateMatch::Replace,
    }
}

/// Minimal DOM mutation produced by [`diff_vdom`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomPatch {
    /// Update a text node's `textContent` in place.
    SetText { path: Vec<usize>, text: String },
    /// Replace the node at `path` with a newly constructed node.
    ReplaceNode { path: Vec<usize>, node: VNode },
    /// Insert a new child into `parent_path` at child index `index`.
    InsertChild {
        parent_path: Vec<usize>,
        index: usize,
        node: VNode,
    },
    /// Remove the child at `index` from `parent_path`.
    RemoveChild {
        parent_path: Vec<usize>,
        index: usize,
    },
    /// Move an existing child within `parent_path` from index `from` to index `to`.
    MoveChild {
        parent_path: Vec<usize>,
        from: usize,
        to: usize,
    },
    /// Set or update an attribute on the element at `path`.
    SetAttr {
        path: Vec<usize>,
        name: String,
        value: String,
    },
    /// Remove an attribute from the element at `path`.
    RemoveAttr { path: Vec<usize>, name: String },
    /// Synchronize the live `.value` property on `<input>`, `<textarea>`, or `<select>` at `path`.
    SetInputValue { path: Vec<usize>, value: String },
    /// Synchronize the live `.checked` property on checkbox/radio `<input>` at `path`.
    SetInputChecked { path: Vec<usize>, checked: bool },
    /// Replace pre-sanitized inner HTML/SVG markup of a `RawHtml` or `RawSvg` container at `path`.
    SetInnerHtml { path: Vec<usize>, html: String },
    /// Update attached DOM event listener categories on the element at `path`.
    UpdateHandlers {
        path: Vec<usize>,
        handlers: VHandlerFlags,
    },
}

/// Flattens nested [`VNode::Fragment`] nodes into a slice-aligned list of concrete DOM nodes.
pub fn flatten_vnodes(nodes: &[VNode]) -> Vec<&VNode> {
    let mut out = Vec::with_capacity(nodes.len());
    flatten_into(nodes, &mut out);
    out
}

fn flatten_into<'a>(nodes: &'a [VNode], out: &mut Vec<&'a VNode>) {
    for node in nodes {
        match node {
            VNode::Fragment(children) => flatten_into(children, out),
            other => out.push(other),
        }
    }
}

/// Computes the minimal list of [`DomPatch`] operations transforming `old` into `new`.
///
/// Sibling lists are reconciled by key (`id` > `data-testid` > `data-key`) when present, and
/// positionally for unkeyed nodes. Identical trees produce an empty patch vector.
pub fn diff_vdom(old: &[VNode], new: &[VNode]) -> Vec<DomPatch> {
    let mut patches = Vec::new();
    diff_children(&[], old, new, &mut patches);
    patches
}

fn diff_children(
    parent_path: &[usize],
    old_raw: &[VNode],
    new_raw: &[VNode],
    patches: &mut Vec<DomPatch>,
) {
    let old_list = flatten_vnodes(old_raw);
    let new_list = flatten_vnodes(new_raw);

    let mut old_key_map: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (idx, node) in old_list.iter().enumerate() {
        if let Some(key) = node.reconcile_key() {
            old_key_map.entry(key).or_default().push_back(idx);
        }
    }

    let mut matched_old: Vec<Option<usize>> = vec![None; new_list.len()];
    let mut old_used = vec![false; old_list.len()];

    // Pass 1: match keyed nodes first so keyed siblings preserve identity across reorders/inserts.
    for (new_idx, new_node) in new_list.iter().enumerate() {
        if let Some(key) = new_node.reconcile_key()
            && let Some(queue) = old_key_map.get_mut(key)
            && let Some(old_idx) = queue.pop_front()
        {
            matched_old[new_idx] = Some(old_idx);
            old_used[old_idx] = true;
        }
    }

    // Pass 2: match unkeyed nodes in order against unused unkeyed old nodes.
    let mut next_unkeyed_old = 0usize;
    for (new_idx, new_node) in new_list.iter().enumerate() {
        if matched_old[new_idx].is_some() || new_node.reconcile_key().is_some() {
            continue;
        }
        while next_unkeyed_old < old_list.len()
            && (old_used[next_unkeyed_old] || old_list[next_unkeyed_old].reconcile_key().is_some())
        {
            next_unkeyed_old += 1;
        }
        if next_unkeyed_old < old_list.len() {
            matched_old[new_idx] = Some(next_unkeyed_old);
            old_used[next_unkeyed_old] = true;
            next_unkeyed_old += 1;
        }
    }

    // Track simulated live child order (`Some(old_idx)` for surviving nodes, `None` for inserts).
    let mut sim: Vec<Option<usize>> = (0..old_list.len()).map(Some).collect();

    // Remove unmatched old nodes from right to left so earlier indices remain stable.
    for pos in (0..sim.len()).rev() {
        if let Some(old_idx) = sim[pos]
            && !old_used[old_idx]
        {
            patches.push(DomPatch::RemoveChild {
                parent_path: parent_path.to_vec(),
                index: pos,
            });
            sim.remove(pos);
        }
    }

    // Reorder surviving nodes, insert new nodes, and recursively diff matched pairs.
    let mut child_path = Vec::with_capacity(parent_path.len() + 1);
    for (new_idx, new_node) in new_list.iter().enumerate() {
        match matched_old[new_idx] {
            Some(old_idx) => {
                if let Some(cur_pos) = sim.iter().position(|&slot| slot == Some(old_idx))
                    && cur_pos != new_idx
                {
                    patches.push(DomPatch::MoveChild {
                        parent_path: parent_path.to_vec(),
                        from: cur_pos,
                        to: new_idx,
                    });
                    let moved = sim.remove(cur_pos);
                    sim.insert(new_idx, moved);
                }

                child_path.clear();
                child_path.extend_from_slice(parent_path);
                child_path.push(new_idx);
                diff_vnode(&child_path, old_list[old_idx], new_node, patches);
            }
            None => {
                patches.push(DomPatch::InsertChild {
                    parent_path: parent_path.to_vec(),
                    index: new_idx,
                    node: (*new_node).clone(),
                });
                sim.insert(new_idx, None);
            }
        }
    }
}

fn diff_vnode(path: &[usize], old: &VNode, new: &VNode, patches: &mut Vec<DomPatch>) {
    match (old, new) {
        (VNode::Text(old_text), VNode::Text(new_text)) => {
            if old_text != new_text {
                patches.push(DomPatch::SetText {
                    path: path.to_vec(),
                    text: new_text.clone(),
                });
            }
        }
        (VNode::Element(old_el), VNode::Element(new_el)) => {
            let incompatible = old_el.tag != new_el.tag
                || old_el.ns != new_el.ns
                || old_el.raw_html.is_some() != new_el.raw_html.is_some()
                || old_el.input_value.is_some() != new_el.input_value.is_some()
                || old_el.input_checked.is_some() != new_el.input_checked.is_some();
            if incompatible {
                patches.push(DomPatch::ReplaceNode {
                    path: path.to_vec(),
                    node: new.clone(),
                });
                return;
            }

            diff_element(path, old_el, new_el, patches);
        }
        (
            VNode::RawSvg {
                draki_id: old_id,
                markup: old_markup,
                attrs: old_attrs,
                style: old_style,
                handlers: old_handlers,
                ..
            },
            VNode::RawSvg {
                draki_id: new_id,
                markup: new_markup,
                attrs: new_attrs,
                style: new_style,
                handlers: new_handlers,
                ..
            },
        ) => {
            let old_eff = raw_svg_effective_attrs(old_id, old_attrs, old_style);
            let new_eff = raw_svg_effective_attrs(new_id, new_attrs, new_style);
            diff_attr_maps(path, &old_eff, &new_eff, |_| false, patches);

            if old_handlers != new_handlers {
                patches.push(DomPatch::UpdateHandlers {
                    path: path.to_vec(),
                    handlers: *new_handlers,
                });
            }
            if old_markup != new_markup {
                patches.push(DomPatch::SetInnerHtml {
                    path: path.to_vec(),
                    html: new_markup.clone(),
                });
            }
        }
        _ => {
            patches.push(DomPatch::ReplaceNode {
                path: path.to_vec(),
                node: new.clone(),
            });
        }
    }
}

fn diff_element(path: &[usize], old_el: &VElement, new_el: &VElement, patches: &mut Vec<DomPatch>) {
    diff_attr_maps(
        path,
        &old_el.attrs,
        &new_el.attrs,
        |attr_name| is_live_form_prop_attr(new_el, attr_name),
        patches,
    );

    if old_el.handlers != new_el.handlers {
        patches.push(DomPatch::UpdateHandlers {
            path: path.to_vec(),
            handlers: new_el.handlers,
        });
    }

    let mut children_patched = false;
    match (&old_el.raw_html, &new_el.raw_html) {
        (Some(old_raw), Some(new_raw)) => {
            if old_raw != new_raw {
                patches.push(DomPatch::SetInnerHtml {
                    path: path.to_vec(),
                    html: new_raw.clone(),
                });
            }
        }
        (None, None) if !old_el.children.is_empty() || !new_el.children.is_empty() => {
            let before = patches.len();
            diff_children(path, &old_el.children, &new_el.children, patches);
            children_patched = patches.len() > before;
        }
        _ => {}
    }

    if (old_el.input_value != new_el.input_value
        || (children_patched && new_el.tag == "select"))
        && let Some(val) = &new_el.input_value
    {
        patches.push(DomPatch::SetInputValue {
            path: path.to_vec(),
            value: val.clone(),
        });
    }

    if old_el.input_checked != new_el.input_checked
        && let Some(checked) = new_el.input_checked
    {
        patches.push(DomPatch::SetInputChecked {
            path: path.to_vec(),
            checked,
        });
    }
}

/// Controlled form fields that must be written back to the live DOM even when the
/// virtual value did not change (the user may have edited the DOM property).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) struct ControlledField {
    pub path: Vec<usize>,
    pub value: Option<String>,
    pub checked: Option<bool>,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn collect_controlled_fields(nodes: &[VNode]) -> Vec<ControlledField> {
    let mut out = Vec::new();
    collect_controlled_fields_at(&[], nodes, &mut out);
    out
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn collect_controlled_fields_at(parent: &[usize], nodes: &[VNode], out: &mut Vec<ControlledField>) {
    for (index, node) in flatten_vnodes(nodes).into_iter().enumerate() {
        let mut path = Vec::with_capacity(parent.len() + 1);
        path.extend_from_slice(parent);
        path.push(index);
        if let VNode::Element(el) = node {
            if el.input_value.is_some() || el.input_checked.is_some() {
                out.push(ControlledField {
                    path: path.clone(),
                    value: el.input_value.clone(),
                    checked: el.input_checked,
                });
            }
            if el.raw_html.is_none() {
                collect_controlled_fields_at(&path, &el.children, out);
            }
        }
    }
}

pub(crate) fn is_live_form_prop_attr(el: &VElement, attr_name: &str) -> bool {
    el.tag == "input"
        && ((attr_name == "value" && el.input_value.is_some())
            || (attr_name == "checked" && el.input_checked.is_some()))
}

pub(crate) fn raw_svg_effective_attrs(
    draki_id: &str,
    attrs: &BTreeMap<String, String>,
    style: &str,
) -> BTreeMap<String, String> {
    let mut out = attrs.clone();
    out.insert("data-draki-id".to_string(), draki_id.to_string());
    if style.is_empty() {
        out.remove("style");
    } else {
        out.insert("style".to_string(), style.to_string());
    }
    out
}

fn diff_attr_maps<F>(
    path: &[usize],
    old_attrs: &BTreeMap<String, String>,
    new_attrs: &BTreeMap<String, String>,
    skip_attr: F,
    patches: &mut Vec<DomPatch>,
) where
    F: Fn(&str) -> bool,
{
    for key in old_attrs.keys() {
        if skip_attr(key) {
            continue;
        }
        if !new_attrs.contains_key(key) {
            patches.push(DomPatch::RemoveAttr {
                path: path.to_vec(),
                name: key.clone(),
            });
        }
    }
    for (key, new_val) in new_attrs {
        if skip_attr(key) {
            continue;
        }
        if old_attrs.get(key) != Some(new_val) {
            patches.push(DomPatch::SetAttr {
                path: path.to_vec(),
                name: key.clone(),
                value: new_val.clone(),
            });
        }
    }
}

/// Serializes a list of [`VNode`]s into HTML5 markup (used for SSR and `RenderedTree.html`).
pub fn serialize_vnodes_to_html(nodes: &[VNode]) -> String {
    let mut out = String::new();
    for node in nodes {
        serialize_vnode_into(node, &mut out);
    }
    out
}

fn serialize_vnode_into(node: &VNode, out: &mut String) {
    match node {
        VNode::Text(content) => out.push_str(&escape_html(content)),
        VNode::Fragment(children) => {
            for child in children {
                serialize_vnode_into(child, out);
            }
        }
        VNode::RawSvg {
            draki_id,
            markup,
            attrs,
            style,
            ..
        } => {
            let eff = raw_svg_effective_attrs(draki_id, attrs, style);
            write_open_tag("div", &eff, out);
            out.push('>');
            out.push_str(markup);
            out.push_str("</div>");
        }
        VNode::Element(el) => {
            write_open_tag(&el.tag, &el.attrs, out);
            if el.ns == VNamespace::Svg {
                if el.children.is_empty() && el.tag != "svg" {
                    out.push_str("/>");
                } else {
                    out.push('>');
                    for child in &el.children {
                        serialize_vnode_into(child, out);
                    }
                    out.push_str("</");
                    out.push_str(&el.tag);
                    out.push('>');
                }
            } else if el.is_void {
                out.push('>');
            } else if let Some(raw) = &el.raw_html {
                out.push('>');
                out.push_str(raw);
                out.push_str("</");
                out.push_str(&el.tag);
                out.push('>');
            } else if el.tag == "textarea" {
                out.push('>');
                if let Some(val) = &el.input_value {
                    out.push_str(&escape_html(val));
                }
                out.push_str("</textarea>");
            } else {
                out.push('>');
                for child in &el.children {
                    serialize_vnode_into(child, out);
                }
                out.push_str("</");
                out.push_str(&el.tag);
                out.push('>');
            }
        }
    }
}

fn write_open_tag(tag: &str, attrs: &BTreeMap<String, String>, out: &mut String) {
    out.push('<');
    out.push_str(tag);

    const PRIORITY_ATTRS: [&str; 4] = ["data-draki-id", "id", "class", "style"];
    for key in PRIORITY_ATTRS {
        if let Some(val) = attrs.get(key) {
            write_attr(key, val, out);
        }
    }
    for (key, val) in attrs {
        if PRIORITY_ATTRS.contains(&key.as_str()) {
            continue;
        }
        if tag == "option" && matches!(key.as_str(), "disabled" | "selected") && val.is_empty() {
            out.push(' ');
            out.push_str(key);
        } else {
            write_attr(key, val, out);
        }
    }
}

fn write_attr(key: &str, val: &str, out: &mut String) {
    out.push(' ');
    out.push_str(key);
    out.push_str("=\"");
    out.push_str(&escape_attr(val));
    out.push('"');
}

#[cfg(test)]
mod controlled_field_tests {
    use super::*;
    use std::collections::BTreeMap;

    fn input(value: &str) -> VNode {
        VNode::Element(VElement {
            tag: "input".into(),
            ns: VNamespace::Html,
            draki_id: Some("dk-field".into()),
            key: Some("field".into()),
            attrs: BTreeMap::new(),
            input_value: Some(value.into()),
            input_checked: None,
            is_void: true,
            raw_html: None,
            handlers: VHandlerFlags::default(),
            children: Vec::new(),
        })
    }

    #[test]
    fn unchanged_controlled_value_still_reports_a_dom_sync_field() {
        let old = vec![input("kept")];
        let new = vec![input("kept")];
        assert!(
            !diff_vdom(&old, &new)
                .iter()
                .any(|patch| matches!(patch, DomPatch::SetInputValue { .. })),
            "equal virtual values do not need a value patch"
        );
        let fields = collect_controlled_fields(&new);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].path, vec![0]);
        assert_eq!(fields[0].value.as_deref(), Some("kept"));
    }
}
