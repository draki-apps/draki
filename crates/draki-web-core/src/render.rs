//! Pure-Rust virtual DOM renderer producing `VNode` trees, HTML, scoped CSS, and queryable event trees.

use std::collections::{BTreeMap, HashSet};

use draki_runtime::ThemeMode;

use crate::lottie::{WebLottieManager, build_lottie_frame_vnodes, lottie_view_box_dims};
use crate::node::{WebHandlers, WebNode, WebNodeKind, WebTextSpan};
use crate::qr::encode_qr_svg_data;
use crate::sanitize::{
    is_url_attr, sanitize_attr_name, sanitize_html_tag, sanitize_raw_html, sanitize_srcset,
    sanitize_svg_markup, sanitize_url_list,
};
pub(crate) use crate::sanitize::sanitize_url;
use crate::style::{WebLength, WebSpacing, WebStyle, trim_float};
use crate::syntax::{SYNTAX_HIGHLIGHT_CSS, tokenize_to_vnodes};
use crate::vdom::{VElement, VHandlerFlags, VNamespace, VNode, serialize_vnodes_to_html};

/// Flattened metadata snapshot of a rendered element used by tests and DOM reconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedElement {
    pub draki_id: String,
    pub tag: String,
    pub id: Option<String>,
    pub test_id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: BTreeMap<String, String>,
    pub text_content: String,
}

/// Rendered output of a [`WebNode`] tree: structured [`VNode`] tree, HTML markup, scoped CSS rules,
/// element index, and interactive event handlers keyed by `data-draki-id`.
pub struct RenderedTree<M> {
    pub html: String,
    pub scoped_css: String,
    pub elements: Vec<RenderedElement>,
    pub handlers: BTreeMap<String, WebHandlers<M>>,
    pub vdom: Vec<VNode>,
}

impl<M> Default for RenderedTree<M> {
    fn default() -> Self {
        Self {
            html: String::new(),
            scoped_css: String::new(),
            elements: Vec::new(),
            handlers: BTreeMap::new(),
            vdom: Vec::new(),
        }
    }
}

impl<M> RenderedTree<M> {
    /// Concatenated visible text of the rendered tree.
    pub fn text_content(&self) -> String {
        self.elements
            .iter()
            .filter(|e| !e.text_content.is_empty())
            .map(|e| e.text_content.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn find_by_id(&self, id: &str) -> Option<&RenderedElement> {
        self.elements
            .iter()
            .find(|el| el.id.as_deref() == Some(id) || el.draki_id == id)
    }

    pub fn find_by_test_id(&self, test_id: &str) -> Option<&RenderedElement> {
        self.elements
            .iter()
            .find(|el| el.test_id.as_deref() == Some(test_id))
    }

    pub fn find_by_role(&self, role: &str) -> Vec<&RenderedElement> {
        self.elements
            .iter()
            .filter(|el| el.attrs.get("role").map(String::as_str) == Some(role))
            .collect()
    }

    pub fn find_by_attr(&self, key: &str, value: &str) -> Vec<&RenderedElement> {
        self.elements
            .iter()
            .filter(|el| el.attrs.get(key).map(String::as_str) == Some(value))
            .collect()
    }
}

/// Internal metadata linking rendered combobox DOM elements back to their logical combobox root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ComboboxBinding {
    pub root_draki_id: String,
    pub logical_key: String,
    pub disabled: bool,
    pub role: ComboboxElementRole,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ComboboxElementRole {
    Root,
    Input,
    Option(String),
}

struct RenderCtx<'a, M> {
    path_stack: Vec<usize>,
    id_stack: Vec<String>,
    id_occ: BTreeMap<String, usize>,
    theme: ThemeMode,
    has_syntax_editor: bool,
    css_rules: Vec<String>,
    elements: Vec<RenderedElement>,
    handlers: BTreeMap<String, WebHandlers<M>>,
    combobox_queries: Option<&'a BTreeMap<String, String>>,
    combobox_bindings: BTreeMap<String, ComboboxBinding>,
}

impl<'a, M> RenderCtx<'a, M> {
    fn new(theme: ThemeMode, combobox_queries: Option<&'a BTreeMap<String, String>>) -> Self {
        Self {
            path_stack: Vec::new(),
            id_stack: Vec::new(),
            id_occ: BTreeMap::new(),
            theme,
            has_syntax_editor: false,
            css_rules: Vec::new(),
            elements: Vec::new(),
            handlers: BTreeMap::new(),
            combobox_queries,
            combobox_bindings: BTreeMap::new(),
        }
    }

    fn ensure_syntax_css(&mut self) {
        if !self.has_syntax_editor {
            self.has_syntax_editor = true;
            self.css_rules.push(SYNTAX_HIGHLIGHT_CSS.to_string());
        }
    }

    fn alloc_id(&mut self, node: &WebNode<M>) -> String {
        if let Some(clean) = stable_identity_token(node.id.as_deref()) {
            let n = self.bump_identity(&format!("id:{clean}"));
            return format!("dk-{clean}-{n}");
        }
        let keyed = node
            .test_id
            .as_deref()
            .or_else(|| node.attrs.get("data-testid").map(String::as_str))
            .or_else(|| node.attrs.get("data-key").map(String::as_str));
        if let Some(clean) = stable_identity_token(keyed) {
            let n = self.bump_identity(&format!("key:{clean}"));
            return format!("dk-{clean}-{n}");
        }
        // Anonymous ids hang off the parent id so a keyed parent's children do not
        // churn when an earlier sibling is inserted.
        let Some(parent) = self.id_stack.last() else {
            return "dk-1".to_string();
        };
        let index = self.path_stack.last().copied().unwrap_or(0);
        format!("{parent}-p{index}")
    }

    fn bump_identity(&mut self, key: &str) -> usize {
        let slot = self.id_occ.entry(key.to_string()).or_insert(0);
        *slot += 1;
        *slot
    }

    fn push_dark_and_pseudo_rules(
        &mut self,
        draki_id: &str,
        dark: Option<&WebStyle>,
        hover: Option<&WebStyle>,
        active: Option<&WebStyle>,
        focus: Option<&WebStyle>,
    ) {
        if let Some(dark_style) = dark {
            let css = dark_style.to_important_inline_css();
            if !css.is_empty() {
                self.css_rules.push(format!(
                    "[data-theme=\"dark\"] [data-draki-id=\"{draki_id}\"] {{ {css}; }}"
                ));
            }
        }
        for (pseudo, style_opt) in [(":hover", hover), (":active", active), (":focus", focus)] {
            if let Some(style) = style_opt {
                let css = style.to_important_inline_css();
                if !css.is_empty() {
                    self.css_rules
                        .push(format!("[data-draki-id=\"{draki_id}\"]{pseudo} {{ {css}; }}"));
                }
            }
        }
        if let Some(dark_hover) = dark.and_then(|d| d.hover.as_deref()) {
            let css = dark_hover.to_important_inline_css();
            if !css.is_empty() {
                self.css_rules.push(format!(
                    "[data-theme=\"dark\"] [data-draki-id=\"{draki_id}\"]:hover {{ {css}; }}"
                ));
            }
        }
    }

    fn push_element(
        &mut self,
        draki_id: &str,
        tag: &str,
        node: &WebNode<M>,
        extra: &[(&str, &str)],
        text_content: String,
    ) {
        self.elements.push(RenderedElement {
            draki_id: draki_id.to_string(),
            tag: tag.to_string(),
            id: node.id.clone(),
            test_id: node.test_id.clone(),
            classes: node.classes.clone(),
            attrs: sanitized_element_attrs(tag, &node.attrs, extra),
            text_content,
        });
    }
}

/// Renders a [`WebNode`] tree to VDOM, HTML, scoped CSS, and a handler lookup table using [`ThemeMode::Dark`].
pub fn render_tree<M: Clone>(
    node: &WebNode<M>,
    #[cfg(feature = "motion")] motion: Option<&mut crate::motion::WebMotionManager>,
) -> RenderedTree<M> {
    #[cfg(feature = "motion")]
    {
        render_tree_with_theme(node, ThemeMode::Dark, motion)
    }
    #[cfg(not(feature = "motion"))]
    {
        render_tree_with_theme(node, ThemeMode::Dark)
    }
}

/// Renders a [`WebNode`] tree using an explicit [`ThemeMode`] for theme-aware widgets such as charts.
pub fn render_tree_with_theme<M: Clone>(
    node: &WebNode<M>,
    theme: ThemeMode,
    #[cfg(feature = "motion")] motion: Option<&mut crate::motion::WebMotionManager>,
) -> RenderedTree<M> {
    #[cfg(feature = "motion")]
    {
        render_tree_full(node, theme, motion, None)
    }
    #[cfg(not(feature = "motion"))]
    {
        render_tree_full(node, theme, None)
    }
}

/// Renders a [`WebNode`] tree with full motion and baked Lottie playback manager integration.
pub fn render_tree_full<M: Clone>(
    node: &WebNode<M>,
    theme: ThemeMode,
    #[cfg(feature = "motion")] motion: Option<&mut crate::motion::WebMotionManager>,
    lottie: Option<&mut WebLottieManager>,
) -> RenderedTree<M> {
    #[cfg(feature = "motion")]
    let (tree, _) = render_tree_for_controller(node, theme, motion, lottie, None);
    #[cfg(not(feature = "motion"))]
    let (tree, _) = render_tree_for_controller(node, theme, lottie, None);
    tree
}

pub(crate) fn render_tree_for_controller<M: Clone>(
    node: &WebNode<M>,
    theme: ThemeMode,
    #[cfg(feature = "motion")] mut motion: Option<&mut crate::motion::WebMotionManager>,
    mut lottie: Option<&mut WebLottieManager>,
    combobox_queries: Option<&BTreeMap<String, String>>,
) -> (RenderedTree<M>, BTreeMap<String, ComboboxBinding>) {
    let mut ctx = RenderCtx::new(theme, combobox_queries);
    #[cfg(feature = "motion")]
    if let Some(mgr) = motion.as_deref_mut() {
        mgr.begin_render();
    }
    if let Some(mgr) = lottie.as_deref_mut() {
        mgr.begin_render();
    }

    #[cfg(feature = "motion")]
    let root_vnode = build_vnode(
        node,
        &mut ctx,
        motion.as_deref_mut(),
        lottie.as_deref_mut(),
        None,
        None,
    );
    #[cfg(not(feature = "motion"))]
    let root_vnode = build_vnode(node, &mut ctx, lottie.as_deref_mut(), None, None);

    #[cfg(feature = "motion")]
    if let Some(mgr) = motion {
        mgr.end_render();
    }
    if let Some(mgr) = lottie {
        mgr.end_render();
    }

    let vdom = root_vnode.into_iter().collect::<Vec<_>>();
    let html = serialize_vnodes_to_html(&vdom);

    (
        RenderedTree {
            html,
            scoped_css: ctx.css_rules.join("\n"),
            elements: ctx.elements,
            handlers: ctx.handlers,
            vdom,
        },
        ctx.combobox_bindings,
    )
}

/// Wraps a rendered tree in a complete HTML5 document with base reset and theme variables.
pub fn render_document_html<M>(
    tree: &RenderedTree<M>,
    title: &str,
    theme: ThemeMode,
    mount_id: &str,
) -> String {
    let (bg, fg, theme_name) = match theme {
        ThemeMode::Dark => ("#09090b", "#f4f4f5", "dark"),
        ThemeMode::Light => ("#ffffff", "#09090b", "light"),
    };
    let escaped_title = escape_html(title);
    let escaped_mount = escape_attr(mount_id);

    format!(
        "<!doctype html>\n\
         <html lang=\"en\" data-theme=\"{theme_name}\">\n\
         <head>\n\
           <meta charset=\"utf-8\" />\n\
           <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n\
           <title>{escaped_title}</title>\n\
           <style data-draki-styles>\n\
             *, *::before, *::after {{ box-sizing: border-box; }}\n\
             html, body {{ margin: 0; padding: 0; min-height: 100%; background: {bg}; color: {fg}; --draki-editor-caret: {fg}; font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif; }}\n\
             {scoped}\n\
           </style>\n\
         </head>\n\
         <body>\n\
           <div id=\"{escaped_mount}\">{body}</div>\n\
         </body>\n\
         </html>\n",
        scoped = escape_style_tag_content(&tree.scoped_css),
        body = tree.html,
    )
}

fn build_vnode<M: Clone>(
    node: &WebNode<M>,
    ctx: &mut RenderCtx<'_, M>,
    #[cfg(feature = "motion")] mut motion: Option<&mut crate::motion::WebMotionManager>,
    mut lottie: Option<&mut WebLottieManager>,
    extra_style: Option<&WebStyle>,
    fallback_key: Option<&str>,
) -> Option<VNode> {
    let draki_id = ctx.alloc_id(node);
    ctx.id_stack.push(draki_id.clone());
    let mut merged_style = node.style.clone();
    if let Some(extra) = extra_style {
        merged_style.merge_from(extra);
    }

    let mut merged_dark = merged_style.dark.as_deref().cloned();
    if let Some(node_dark) = node.dark_style.as_deref() {
        match &mut merged_dark {
            Some(existing) => existing.merge_from(node_dark),
            None => merged_dark = Some(node_dark.clone()),
        }
    }
    let mut merged_hover = merged_style.hover.as_deref().cloned();
    if let Some(node_hover) = node.hover_style.as_deref() {
        match &mut merged_hover {
            Some(existing) => existing.merge_from(node_hover),
            None => merged_hover = Some(node_hover.clone()),
        }
    }
    if ctx.theme.is_dark()
        && let Some(ref dark) = merged_dark
    {
        merged_style.merge_from(dark);
    }

    let key = resolve_reconcile_key(node, fallback_key);
    let handlers = VHandlerFlags::from_handlers(&node.handlers);
    let meta = NodeBuildMeta {
        draki_id: &draki_id,
        key,
        node,
        style: &merged_style,
        handlers,
    };

    ctx.push_dark_and_pseudo_rules(
        &draki_id,
        merged_dark.as_ref(),
        merged_hover.as_ref(),
        node.active_style.as_deref(),
        node.focus_style.as_deref(),
    );

    if handlers.any() {
        ctx.handlers.insert(draki_id.clone(), node.handlers.clone());
    }

    let built = match &node.kind {
        WebNodeKind::Empty => None,
        WebNodeKind::Fragment(children) => {
            let mut vchildren = Vec::with_capacity(children.len());
            for (index, child) in children.iter().enumerate() {
                ctx.path_stack.push(index);
                #[cfg(feature = "motion")]
                let built = build_vnode(
                    child,
                    ctx,
                    motion.as_deref_mut(),
                    lottie.as_deref_mut(),
                    None,
                    None,
                );
                #[cfg(not(feature = "motion"))]
                let built = build_vnode(child, ctx, lottie.as_deref_mut(), None, None);
                ctx.path_stack.pop();
                if let Some(vn) = built {
                    vchildren.push(vn);
                }
            }
            Some(VNode::Fragment(vchildren))
        }
        WebNodeKind::Text(content) => {
            ctx.push_element(&draki_id, "span", node, &[], content.clone());
            Some(VNode::Element(build_html_element(
                "span",
                &meta,
                &[],
                vec![VNode::Text(content.clone())],
            )))
        }
        WebNodeKind::RichText(spans) => {
            let mut plain = String::new();
            let mut vspans = Vec::with_capacity(spans.len());
            for span in spans {
                plain.push_str(&span.text);
                vspans.push(build_text_span_vnode(span));
            }
            ctx.push_element(&draki_id, "p", node, &[], plain);
            Some(VNode::Element(build_html_element("p", &meta, &[], vspans)))
        }
        WebNodeKind::RawHtml { tag, html } => {
            let safe_tag = sanitize_html_tag(tag);
            let is_void = is_void_html_tag(&safe_tag);
            let safe_html = sanitize_raw_html(html);
            ctx.push_element(&draki_id, &safe_tag, node, &[], String::new());
            let mut el = build_html_element(&safe_tag, &meta, &[], Vec::new());
            el.is_void = is_void;
            if !is_void {
                el.raw_html = Some(safe_html);
            }
            Some(VNode::Element(el))
        }
        WebNodeKind::Element { tag, children } => {
            let safe_tag = sanitize_html_tag(tag);
            let is_void = is_void_html_tag(&safe_tag);
            ctx.push_element(&draki_id, &safe_tag, node, &[], String::new());
            let vchildren = if is_void {
                Vec::new()
            } else {
                let mut out = Vec::with_capacity(children.len());
                for (index, child) in children.iter().enumerate() {
                    ctx.path_stack.push(index);
                    #[cfg(feature = "motion")]
                    let built = build_vnode(
                        child,
                        ctx,
                        motion.as_deref_mut(),
                        lottie.as_deref_mut(),
                        None,
                        None,
                    );
                    #[cfg(not(feature = "motion"))]
                    let built = build_vnode(child, ctx, lottie.as_deref_mut(), None, None);
                    ctx.path_stack.pop();
                    if let Some(vn) = built {
                        out.push(vn);
                    }
                }
                out
            };
            let mut el = build_html_element(&safe_tag, &meta, &[], vchildren);
            el.is_void = is_void;
            Some(VNode::Element(el))
        }
        WebNodeKind::Input {
            input_type,
            value,
            placeholder,
            disabled,
        } => {
            let mut extra = vec![
                ("type", input_type.as_str()),
                ("value", value.as_str()),
                ("placeholder", placeholder.as_str()),
            ];
            if *disabled {
                extra.push(("disabled", "true"));
            }
            ctx.push_element(&draki_id, "input", node, &extra, value.clone());
            let mut el = build_html_element("input", &meta, &extra, Vec::new());
            el.is_void = true;
            el.input_value = Some(value.clone());
            Some(VNode::Element(el))
        }
        WebNodeKind::TextArea {
            value,
            placeholder,
            rows,
            disabled,
            language,
        } => {
            let trimmed_lang = language
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(lang) = trimmed_lang {
                ctx.ensure_syntax_css();
                Some(build_syntax_text_editor_vnode(
                    &meta,
                    value,
                    placeholder,
                    *rows,
                    *disabled,
                    lang,
                    ctx,
                ))
            } else {
                let rows_str = rows.map(|r| r.to_string());
                let mut extra: Vec<(&str, &str)> = vec![("placeholder", placeholder.as_str())];
                if let Some(r) = rows_str.as_deref() {
                    extra.push(("rows", r));
                }
                if *disabled {
                    extra.push(("disabled", "true"));
                }
                ctx.push_element(&draki_id, "textarea", node, &extra, value.clone());
                let mut el = build_html_element("textarea", &meta, &extra, Vec::new());
                el.input_value = Some(value.clone());
                Some(VNode::Element(el))
            }
        }
        WebNodeKind::Checkbox {
            checked,
            label,
            disabled,
        }
        | WebNodeKind::Switch {
            checked,
            label,
            disabled,
        } => {
            let is_switch = matches!(node.kind, WebNodeKind::Switch { .. });
            let mut extra = vec![("type", "checkbox")];
            if is_switch {
                extra.push(("role", "switch"));
                extra.push(("aria-checked", if *checked { "true" } else { "false" }));
            }
            if *checked {
                extra.push(("checked", "checked"));
            }
            if *disabled {
                extra.push(("disabled", "true"));
            }
            ctx.push_element(&draki_id, "input", node, &extra, label.clone());
            let mut input_el = build_html_element("input", &meta, &extra, Vec::new());
            input_el.is_void = true;
            input_el.input_checked = Some(*checked);
            if label.is_empty() {
                Some(VNode::Element(input_el))
            } else {
                input_el.key = None;
                Some(wrap_labeled_input(input_el, label, meta.key))
            }
        }
        WebNodeKind::Slider {
            min,
            max,
            step,
            value,
            disabled,
        } => {
            let min_s = min.to_string();
            let max_s = max.to_string();
            let step_s = step.to_string();
            let val_s = value.to_string();
            let mut extra = vec![
                ("type", "range"),
                ("min", min_s.as_str()),
                ("max", max_s.as_str()),
                ("step", step_s.as_str()),
                ("value", val_s.as_str()),
            ];
            if *disabled {
                extra.push(("disabled", "true"));
            }
            ctx.push_element(&draki_id, "input", node, &extra, val_s.clone());
            let mut el = build_html_element("input", &meta, &extra, Vec::new());
            el.is_void = true;
            el.input_value = Some(val_s);
            Some(VNode::Element(el))
        }
        WebNodeKind::Progress { value, max } => {
            let val_s = value.to_string();
            let max_s = max.to_string();
            let extra = [("value", val_s.as_str()), ("max", max_s.as_str())];
            ctx.push_element(&draki_id, "progress", node, &extra, val_s.clone());
            Some(VNode::Element(build_html_element(
                "progress",
                &meta,
                &extra,
                Vec::new(),
            )))
        }
        WebNodeKind::Select {
            options,
            selected,
            placeholder,
            disabled,
        } => {
            let mut extra = Vec::new();
            if *disabled {
                extra.push(("disabled", "true"));
            }
            ctx.push_element(
                &draki_id,
                "select",
                node,
                &extra,
                selected.clone().unwrap_or_default(),
            );
            let mut option_nodes = Vec::with_capacity(options.len() + 1);
            if selected.is_none() && !placeholder.is_empty() {
                let mut attrs = BTreeMap::new();
                attrs.insert("value".to_string(), String::new());
                attrs.insert("disabled".to_string(), String::new());
                attrs.insert("selected".to_string(), String::new());
                option_nodes.push(VNode::Element(VElement {
                    tag: "option".to_string(),
                    ns: VNamespace::Html,
                    draki_id: None,
                    key: Some("placeholder".to_string()),
                    attrs,
                    input_value: None,
                    input_checked: None,
                    is_void: false,
                    raw_html: None,
                    handlers: VHandlerFlags::default(),
                    children: vec![VNode::Text(placeholder.clone())],
                }));
            }
            for opt in options {
                let mut attrs = BTreeMap::new();
                attrs.insert("value".to_string(), opt.clone());
                if selected.as_deref() == Some(opt.as_str()) {
                    attrs.insert("selected".to_string(), String::new());
                }
                option_nodes.push(VNode::Element(VElement {
                    tag: "option".to_string(),
                    ns: VNamespace::Html,
                    draki_id: None,
                    key: Some(format!("opt:{opt}")),
                    attrs,
                    input_value: None,
                    input_checked: None,
                    is_void: false,
                    raw_html: None,
                    handlers: VHandlerFlags::default(),
                    children: vec![VNode::Text(opt.clone())],
                }));
            }
            let mut el = build_html_element("select", &meta, &extra, option_nodes);
            el.input_value = Some(selected.clone().unwrap_or_default());
            Some(VNode::Element(el))
        }
        WebNodeKind::ComboBox {
            options,
            selected,
            placeholder,
            disabled,
        } => Some(build_combobox_vnode(
            &meta,
            options,
            selected.as_deref(),
            placeholder,
            *disabled,
            ctx,
        )),
        WebNodeKind::Tooltip {
            trigger,
            content,
            position,
            delay_ms,
        } => {
            let pos = crate::node::normalize_tooltip_position(position);
            let delay_str = delay_ms.to_string();
            let extra = [
                ("data-widget", "tooltip"),
                ("data-tooltip-position", pos),
                ("data-tooltip-delay-ms", delay_str.as_str()),
            ];
            let mut wrapper_style = WebStyle::new()
                .position("relative")
                .display("inline-flex");
            wrapper_style.merge_from(&merged_style);
            let wrapper_meta = NodeBuildMeta {
                style: &wrapper_style,
                ..meta
            };
            ctx.push_element(&draki_id, "div", node, &extra, String::new());

            let mut wrapper_children = Vec::with_capacity(2);
            ctx.path_stack.push(0);
            #[cfg(feature = "motion")]
            let built_trigger = build_vnode(
                trigger,
                ctx,
                motion.as_deref_mut(),
                lottie.as_deref_mut(),
                None,
                None,
            );
            #[cfg(not(feature = "motion"))]
            let built_trigger = build_vnode(trigger, ctx, lottie.as_deref_mut(), None, None);
            ctx.path_stack.pop();
            if let Some(t) = built_trigger {
                wrapper_children.push(t);
            }

            let popover_draki_id = format!("{draki_id}__tooltip_content");
            let pos_css = match pos {
                "bottom" => "top: calc(100% + 6px); left: 50%; transform: translateX(-50%);",
                "left" => "right: calc(100% + 6px); top: 50%; transform: translateY(-50%);",
                "right" => "left: calc(100% + 6px); top: 50%; transform: translateY(-50%);",
                _ => "bottom: calc(100% + 6px); left: 50%; transform: translateX(-50%);",
            };
            let popover_style = format!(
                "position: absolute; z-index: 9999; {pos_css} pointer-events: none; opacity: 0; visibility: hidden; width: max-content; max-width: 320px; transition: opacity 120ms ease {delay_ms}ms, visibility 0s linear {delay_ms}ms"
            );
            let mut popover_meta_attrs = BTreeMap::new();
            popover_meta_attrs.insert("role".to_string(), "tooltip".to_string());
            popover_meta_attrs.insert("data-draki-tooltip-content".to_string(), "true".to_string());
            popover_meta_attrs.insert("data-tooltip-position".to_string(), pos.to_string());
            ctx.elements.push(RenderedElement {
                draki_id: popover_draki_id.clone(),
                tag: "div".to_string(),
                id: None,
                test_id: None,
                classes: Vec::new(),
                attrs: popover_meta_attrs.clone(),
                text_content: String::new(),
            });

            ctx.path_stack.push(1);
            #[cfg(feature = "motion")]
            let built_content = build_vnode(
                content,
                ctx,
                motion.as_deref_mut(),
                lottie.as_deref_mut(),
                None,
                None,
            );
            #[cfg(not(feature = "motion"))]
            let built_content = build_vnode(content, ctx, lottie.as_deref_mut(), None, None);
            ctx.path_stack.pop();

            let mut popover_attrs = popover_meta_attrs;
            popover_attrs.insert("data-draki-id".to_string(), popover_draki_id.clone());
            popover_attrs.insert("style".to_string(), popover_style);

            wrapper_children.push(VNode::Element(VElement {
                tag: "div".to_string(),
                ns: VNamespace::Html,
                draki_id: Some(popover_draki_id),
                key: Some("tooltip-content".to_string()),
                attrs: popover_attrs,
                input_value: None,
                input_checked: None,
                is_void: false,
                raw_html: None,
                handlers: VHandlerFlags::default(),
                children: built_content.into_iter().collect(),
            }));

            ctx.css_rules.push(format!(
                "[data-draki-id=\"{draki_id}\"]:hover > [data-draki-tooltip-content=\"true\"], [data-draki-id=\"{draki_id}\"]:focus-within > [data-draki-tooltip-content=\"true\"] {{ opacity: 1 !important; visibility: visible !important; }}"
            ));

            Some(VNode::Element(build_html_element(
                "div",
                &wrapper_meta,
                &extra,
                wrapper_children,
            )))
        }
        WebNodeKind::Radio {
            name,
            value,
            checked,
            label,
            disabled,
        } => {
            let mut extra = vec![
                ("type", "radio"),
                ("name", name.as_str()),
                ("value", value.as_str()),
            ];
            if *checked {
                extra.push(("checked", "checked"));
            }
            if *disabled {
                extra.push(("disabled", "true"));
            }
            ctx.push_element(&draki_id, "input", node, &extra, label.clone());
            let mut input_el = build_html_element("input", &meta, &extra, Vec::new());
            input_el.key = None;
            input_el.is_void = true;
            input_el.input_checked = Some(*checked);
            Some(wrap_labeled_input(input_el, label, meta.key))
        }
        WebNodeKind::Image { src, alt } => {
            let safe_src = sanitize_url(src, true);
            let mut extra = Vec::with_capacity(2);
            if let Some(ref url) = safe_src {
                extra.push(("src", url.as_str()));
            }
            extra.push(("alt", alt.as_str()));
            ctx.push_element(&draki_id, "img", node, &extra, alt.clone());
            let mut el = build_html_element("img", &meta, &extra, Vec::new());
            el.is_void = true;
            Some(VNode::Element(el))
        }
        WebNodeKind::Svg { markup } => {
            let safe_svg = sanitize_svg_markup(markup);
            let extra = [("data-draki-svg", "true")];
            ctx.push_element(&draki_id, "div", node, &extra, String::new());
            let attrs = build_raw_svg_wrapper_attrs(node, &extra);
            let key = meta.key;
            Some(VNode::RawSvg {
                draki_id,
                key,
                markup: safe_svg,
                attrs,
                style: merged_style.to_inline_css(),
                handlers,
            })
        }
        WebNodeKind::QrCode {
            payload,
            cell_size,
            total_size,
        } => Some(build_qr_code_vnode(
            &meta,
            payload,
            *cell_size,
            *total_size,
            ctx,
        )),
        WebNodeKind::Lottie { program } => {
            let state_key = if program.key.is_empty() {
                draki_id.as_str()
            } else {
                program.key.as_str()
            };
            let frame_idx = if let Some(mgr) = lottie.as_deref_mut() {
                mgr.evaluate(state_key, program)
            } else {
                program.resolve_frame(0.0).0
            };
            let lottie_meta = NodeBuildMeta {
                key: meta
                    .key
                    .or_else(|| (!program.key.is_empty()).then(|| format!("lottie:{}", program.key))),
                ..meta
            };
            Some(build_lottie_vnode(&lottie_meta, program.spec, frame_idx, ctx))
        }
        WebNodeKind::Canvas { width, height } => {
            let w_s = width.map(|w| w.to_string());
            let h_s = height.map(|h| h.to_string());
            let mut extra = Vec::new();
            if let Some(w) = w_s.as_deref() {
                extra.push(("width", w));
            }
            if let Some(h) = h_s.as_deref() {
                extra.push(("height", h));
            }
            ctx.push_element(&draki_id, "canvas", node, &extra, String::new());
            Some(VNode::Element(build_html_element(
                "canvas",
                &meta,
                &extra,
                Vec::new(),
            )))
        }
        WebNodeKind::Portal { target, children } => {
            let extra = [("data-draki-portal", target.as_str())];
            ctx.push_element(&draki_id, "div", node, &extra, String::new());
            let mut vchildren = Vec::with_capacity(children.len());
            for (index, child) in children.iter().enumerate() {
                ctx.path_stack.push(index);
                #[cfg(feature = "motion")]
                let built = build_vnode(
                    child,
                    ctx,
                    motion.as_deref_mut(),
                    lottie.as_deref_mut(),
                    None,
                    None,
                );
                #[cfg(not(feature = "motion"))]
                let built = build_vnode(child, ctx, lottie.as_deref_mut(), None, None);
                ctx.path_stack.pop();
                if let Some(vn) = built {
                    vchildren.push(vn);
                }
            }
            Some(VNode::Element(build_html_element(
                "div",
                &meta,
                &extra,
                vchildren,
            )))
        }
        #[cfg(feature = "motion")]
        WebNodeKind::Motion { spec, child } => {
            let (mounted, motion_style) = if let Some(mgr) = motion.as_deref_mut() {
                mgr.evaluate(spec)
            } else {
                let pose = if spec.when {
                    spec.config.animate
                } else {
                    spec.config.inactive_pose()
                };
                (
                    !(spec.config.unmount_on_exit && !spec.when),
                    crate::motion::pose_to_web_style(pose),
                )
            };
            if !mounted {
                ctx.id_stack.pop();
                return None;
            }
            let mut combined = merged_style;
            combined.merge_from(&motion_style);
            let motion_key = format!("motion:{}", spec.key);
            ctx.path_stack.push(0);
            let built = build_vnode(
                child,
                ctx,
                motion,
                lottie,
                Some(&combined),
                Some(&motion_key),
            );
            ctx.path_stack.pop();
            built
        }
        #[cfg(feature = "chart")]
        WebNodeKind::Chart {
            spec,
            width,
            height,
        } => {
            let chart_debug_id = node
                .attrs
                .get("data-draki-node-id")
                .or(node.test_id.as_ref())
                .map(String::as_str);
            let svg_markup = crate::chart::render_static_chart_svg_with_debug_id(
                spec,
                *width,
                *height,
                ctx.theme.is_dark(),
                chart_debug_id,
            );
            let chart_label = spec
                .x_axis
                .title
                .clone()
                .or_else(|| spec.y_axis.title.clone())
                .or_else(|| spec.series.first().map(|s| s.label.clone()))
                .unwrap_or_default();
            let extra = [("data-draki-chart", "true")];
            ctx.push_element(&draki_id, "div", node, &extra, chart_label);
            let attrs = build_raw_svg_wrapper_attrs(node, &extra);
            let key = meta.key;
            Some(VNode::RawSvg {
                draki_id,
                key,
                markup: svg_markup,
                attrs,
                style: merged_style.to_inline_css(),
                handlers,
            })
        }
    };
    ctx.id_stack.pop();
    built
}

struct NodeBuildMeta<'a, M> {
    draki_id: &'a str,
    key: Option<String>,
    node: &'a WebNode<M>,
    style: &'a WebStyle,
    handlers: VHandlerFlags,
}

fn build_syntax_text_editor_vnode<M>(
    meta: &NodeBuildMeta<'_, M>,
    value: &str,
    placeholder: &str,
    rows: Option<u32>,
    disabled: bool,
    language: &str,
    ctx: &mut RenderCtx<'_, M>,
) -> VNode {
    let font_family = meta
        .style
        .font_family
        .as_deref()
        .unwrap_or("ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace");
    let font_size = meta.style.font_size.unwrap_or(14.0);
    let line_height = meta.style.line_height.unwrap_or(1.5);
    let padding = meta
        .style
        .padding
        .unwrap_or_else(|| WebSpacing::xy(12.0, 10.0));

    // Container holds outer box/layout styling; `<pre>` and `<textarea>` share exact typography.
    let mut wrap_style = WebStyle::new()
        .position("relative")
        .overflow(crate::style::WebOverflow::Hidden)
        .width(meta.style.width.clone().unwrap_or(WebLength::Fill));
    wrap_style.height = meta.style.height.clone();
    wrap_style.min_width = meta.style.min_width.clone();
    wrap_style.min_height = meta.style.min_height.clone();
    wrap_style.max_width = meta.style.max_width.clone();
    wrap_style.max_height = meta.style.max_height.clone();
    wrap_style.margin = meta.style.margin;
    wrap_style.background = meta.style.background;
    wrap_style.background_css = meta.style.background_css.clone();
    wrap_style.color = meta.style.color;
    wrap_style.border = meta.style.border.clone();
    wrap_style.border_radius = meta.style.border_radius;
    wrap_style.shadow = meta.style.shadow.clone();
    wrap_style.opacity = meta.style.opacity;
    wrap_style.flex_grow = meta.style.flex_grow;
    wrap_style.flex_shrink = meta.style.flex_shrink;
    wrap_style.align_self = meta.style.align_self;

    let wrap_draki_id = format!("{}__editor_wrap", meta.draki_id);
    let mut wrap_meta_attrs = BTreeMap::new();
    wrap_meta_attrs.insert("data-widget".to_string(), "text-editor".to_string());
    wrap_meta_attrs.insert("data-language".to_string(), language.to_string());
    wrap_meta_attrs.insert(
        "data-draki-text-editor-wrapper".to_string(),
        "true".to_string(),
    );
    ctx.elements.push(RenderedElement {
        draki_id: wrap_draki_id.clone(),
        tag: "div".to_string(),
        id: None,
        test_id: None,
        classes: vec!["draki-text-editor".to_string()],
        attrs: wrap_meta_attrs.clone(),
        text_content: String::new(),
    });

    let mut shared_text_style = WebStyle::new()
        .font_family(font_family)
        .font_size(font_size)
        .line_height(line_height)
        .padding(padding)
        .custom_prop("tab-size", "4")
        .custom_prop("white-space", "pre-wrap")
        .custom_prop("word-wrap", "break-word")
        .custom_prop("overflow-wrap", "break-word");
    if let Some(ls) = meta.style.letter_spacing {
        shared_text_style = shared_text_style.letter_spacing(ls);
    }

    let mut pre_style = shared_text_style
        .clone()
        .position("absolute")
        .z_index(0)
        .margin(WebSpacing::all(0.0))
        .overflow(crate::style::WebOverflow::Hidden)
        .custom_prop("inset", "0")
        .custom_prop("border", "0")
        .custom_prop("pointer-events", "none");
    if let Some(color) = meta.style.color {
        pre_style = pre_style.text_color(color);
    }

    let pre_draki_id = format!("{}__syntax_layer", meta.draki_id);
    let mut pre_meta_attrs = BTreeMap::new();
    pre_meta_attrs.insert("aria-hidden".to_string(), "true".to_string());
    pre_meta_attrs.insert("data-draki-syntax-layer".to_string(), "true".to_string());
    pre_meta_attrs.insert("data-language".to_string(), language.to_string());
    ctx.elements.push(RenderedElement {
        draki_id: pre_draki_id.clone(),
        tag: "pre".to_string(),
        id: None,
        test_id: None,
        classes: vec!["draki-syntax-layer".to_string()],
        attrs: pre_meta_attrs.clone(),
        text_content: value.to_string(),
    });

    let mut pre_attrs = pre_meta_attrs;
    pre_attrs.insert("data-draki-id".to_string(), pre_draki_id.clone());
    pre_attrs.insert("class".to_string(), "draki-syntax-layer".to_string());
    pre_attrs.insert("style".to_string(), pre_style.to_inline_css());

    let mut token_vnodes = tokenize_to_vnodes(value, language);
    if value.ends_with('\n') {
        match token_vnodes.last_mut() {
            Some(VNode::Text(text)) => text.push(' '),
            _ => token_vnodes.push(VNode::Text(" ".to_string())),
        }
    }

    let pre_vnode = VNode::Element(VElement {
        tag: "pre".to_string(),
        ns: VNamespace::Html,
        draki_id: Some(pre_draki_id),
        key: Some("syntax-layer".to_string()),
        attrs: pre_attrs,
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: token_vnodes,
    });

    let textarea_style = shared_text_style
        .position("relative")
        .z_index(1)
        .display("block")
        .width(WebLength::Fill)
        .height(WebLength::Fill)
        .margin(WebSpacing::all(0.0))
        .bg_css("transparent")
        .custom_prop("color", "transparent")
        .custom_prop("caret-color", "var(--draki-editor-caret, #f4f4f5)")
        .custom_prop("border", "0")
        .custom_prop("outline", "none")
        .custom_prop("resize", "vertical");

    let rows_str = rows.map(|r| r.to_string());
    let mut textarea_extra: Vec<(&str, &str)> = vec![
        ("placeholder", placeholder),
        ("data-draki-editor-input", "true"),
        ("data-language", language),
        ("spellcheck", "false"),
        ("autocomplete", "off"),
        ("autocorrect", "off"),
        ("autocapitalize", "off"),
    ];
    if let Some(r) = rows_str.as_deref() {
        textarea_extra.push(("rows", r));
    }
    if disabled {
        textarea_extra.push(("disabled", "true"));
    }

    ctx.push_element(
        meta.draki_id,
        "textarea",
        meta.node,
        &textarea_extra,
        value.to_string(),
    );
    let textarea_meta = NodeBuildMeta {
        draki_id: meta.draki_id,
        key: Some("editor-input".to_string()),
        node: meta.node,
        style: &textarea_style,
        handlers: meta.handlers,
    };
    let mut textarea_el = build_html_element("textarea", &textarea_meta, &textarea_extra, Vec::new());
    textarea_el.input_value = Some(value.to_string());

    let mut wrap_attrs = wrap_meta_attrs;
    wrap_attrs.insert("data-draki-id".to_string(), wrap_draki_id.clone());
    wrap_attrs.insert("class".to_string(), "draki-text-editor".to_string());
    wrap_attrs.insert("style".to_string(), wrap_style.to_inline_css());

    VNode::Element(VElement {
        tag: "div".to_string(),
        ns: VNamespace::Html,
        draki_id: Some(wrap_draki_id),
        key: meta.key.as_ref().map(|k| format!("editor:{k}")),
        attrs: wrap_attrs,
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: vec![pre_vnode, VNode::Element(textarea_el)],
    })
}

fn build_combobox_vnode<M>(
    meta: &NodeBuildMeta<'_, M>,
    options: &[String],
    selected: Option<&str>,
    placeholder: &str,
    disabled: bool,
    ctx: &mut RenderCtx<'_, M>,
) -> VNode {
    let logical_key = meta
        .node
        .id
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| meta.node.test_id.as_deref().filter(|s| !s.is_empty()))
        .or_else(|| {
            meta.node
                .attrs
                .get("data-testid")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or(meta.draki_id)
        .to_string();

    let effective_disabled = disabled
        || meta.node.attrs.contains_key("disabled")
        || meta
            .node
            .attrs
            .get("aria-disabled")
            .map(String::as_str)
            == Some("true");

    let active_query = ctx
        .combobox_queries
        .and_then(|map| map.get(&logical_key))
        .map(String::as_str);
    let input_val = active_query.unwrap_or_else(|| selected.unwrap_or(""));
    let filter_query = active_query.unwrap_or("");
    let show_all = filter_query.is_empty() || selected == Some(filter_query);
    let filter_lower = if show_all {
        String::new()
    } else {
        filter_query.to_lowercase()
    };
    let filtered_options: Vec<&String> = if show_all {
        options.iter().collect()
    } else {
        options
            .iter()
            .filter(|opt| opt.to_lowercase().contains(&filter_lower))
            .collect()
    };

    let input_draki_id = format!("{}__cb_input", meta.draki_id);
    let listbox_id = format!("{}__cb_listbox", meta.draki_id);
    let expanded = if !effective_disabled && !filtered_options.is_empty() {
        "true"
    } else {
        "false"
    };

    ctx.combobox_bindings.insert(
        meta.draki_id.to_string(),
        ComboboxBinding {
            root_draki_id: meta.draki_id.to_string(),
            logical_key: logical_key.clone(),
            disabled: effective_disabled,
            role: ComboboxElementRole::Root,
        },
    );
    ctx.combobox_bindings.insert(
        input_draki_id.clone(),
        ComboboxBinding {
            root_draki_id: meta.draki_id.to_string(),
            logical_key: logical_key.clone(),
            disabled: effective_disabled,
            role: ComboboxElementRole::Input,
        },
    );

    let mut root_extra = vec![
        ("data-widget", "combobox"),
        ("role", "combobox"),
        ("aria-haspopup", "listbox"),
        ("aria-expanded", expanded),
        ("aria-controls", listbox_id.as_str()),
    ];
    if effective_disabled {
        root_extra.push(("aria-disabled", "true"));
    }

    let mut root_style = WebStyle::new()
        .display("flex")
        .flex_direction("column")
        .gap(4.0);
    root_style.merge_from(meta.style);

    ctx.push_element(meta.draki_id, "div", meta.node, &root_extra, String::new());

    let mut input_meta_attrs = BTreeMap::new();
    input_meta_attrs.insert("type".to_string(), "text".to_string());
    input_meta_attrs.insert("data-combobox-input".to_string(), "true".to_string());
    input_meta_attrs.insert("role".to_string(), "searchbox".to_string());
    input_meta_attrs.insert("placeholder".to_string(), placeholder.to_string());
    input_meta_attrs.insert("value".to_string(), input_val.to_string());
    input_meta_attrs.insert("aria-autocomplete".to_string(), "list".to_string());
    input_meta_attrs.insert("aria-controls".to_string(), listbox_id.clone());
    if effective_disabled {
        input_meta_attrs.insert("disabled".to_string(), "true".to_string());
        input_meta_attrs.insert("aria-disabled".to_string(), "true".to_string());
    }
    ctx.elements.push(RenderedElement {
        draki_id: input_draki_id.clone(),
        tag: "input".to_string(),
        id: None,
        test_id: None,
        classes: Vec::new(),
        attrs: input_meta_attrs.clone(),
        text_content: input_val.to_string(),
    });

    let mut input_attrs = input_meta_attrs;
    input_attrs.insert("data-draki-id".to_string(), input_draki_id.clone());
    let input_vnode = VNode::Element(VElement {
        tag: "input".to_string(),
        ns: VNamespace::Html,
        draki_id: Some(input_draki_id),
        key: Some(format!("cb-input:{logical_key}")),
        attrs: input_attrs,
        input_value: Some(input_val.to_string()),
        input_checked: None,
        is_void: true,
        raw_html: None,
        handlers: VHandlerFlags {
            input: !effective_disabled,
            submit: !effective_disabled && meta.handlers.submit,
            key_down: !effective_disabled && meta.handlers.key_down,
            ..VHandlerFlags::default()
        },
        children: Vec::new(),
    });

    let mut listbox_meta_attrs = BTreeMap::new();
    listbox_meta_attrs.insert("role".to_string(), "listbox".to_string());
    listbox_meta_attrs.insert("data-combobox-listbox".to_string(), "true".to_string());
    ctx.elements.push(RenderedElement {
        draki_id: listbox_id.clone(),
        tag: "div".to_string(),
        id: Some(listbox_id.clone()),
        test_id: None,
        classes: Vec::new(),
        attrs: listbox_meta_attrs.clone(),
        text_content: String::new(),
    });

    let mut option_vnodes = Vec::with_capacity(filtered_options.len());
    for (idx, opt) in filtered_options.iter().enumerate() {
        let opt_draki_id = format!("{}__cb_opt_{idx}", meta.draki_id);
        let is_selected = selected == Some(opt.as_str());
        ctx.combobox_bindings.insert(
            opt_draki_id.clone(),
            ComboboxBinding {
                root_draki_id: meta.draki_id.to_string(),
                logical_key: logical_key.clone(),
                disabled: effective_disabled,
                role: ComboboxElementRole::Option((*opt).clone()),
            },
        );

        let mut opt_meta_attrs = BTreeMap::new();
        opt_meta_attrs.insert("type".to_string(), "button".to_string());
        opt_meta_attrs.insert("role".to_string(), "option".to_string());
        opt_meta_attrs.insert("data-combobox-option".to_string(), (*opt).clone());
        opt_meta_attrs.insert(
            "aria-selected".to_string(),
            if is_selected { "true" } else { "false" }.to_string(),
        );
        if effective_disabled {
            opt_meta_attrs.insert("disabled".to_string(), "true".to_string());
            opt_meta_attrs.insert("aria-disabled".to_string(), "true".to_string());
        }
        ctx.elements.push(RenderedElement {
            draki_id: opt_draki_id.clone(),
            tag: "button".to_string(),
            id: None,
            test_id: None,
            classes: Vec::new(),
            attrs: opt_meta_attrs.clone(),
            text_content: (*opt).clone(),
        });

        let mut opt_attrs = opt_meta_attrs;
        opt_attrs.insert("data-draki-id".to_string(), opt_draki_id.clone());
        option_vnodes.push(VNode::Element(VElement {
            tag: "button".to_string(),
            ns: VNamespace::Html,
            draki_id: Some(opt_draki_id),
            key: Some(format!("cb-opt:{opt}")),
            attrs: opt_attrs,
            input_value: None,
            input_checked: None,
            is_void: false,
            raw_html: None,
            handlers: VHandlerFlags {
                click: !effective_disabled,
                ..VHandlerFlags::default()
            },
            children: vec![VNode::Text((*opt).clone())],
        }));
    }

    let mut listbox_attrs = listbox_meta_attrs;
    listbox_attrs.insert("data-draki-id".to_string(), listbox_id.clone());
    listbox_attrs.insert("id".to_string(), listbox_id.clone());
    let listbox_vnode = VNode::Element(VElement {
        tag: "div".to_string(),
        ns: VNamespace::Html,
        draki_id: Some(listbox_id.clone()),
        key: Some(format!("cb-listbox:{logical_key}")),
        attrs: listbox_attrs,
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: option_vnodes,
    });

    let root_meta = NodeBuildMeta {
        draki_id: meta.draki_id,
        key: meta.key.clone(),
        node: meta.node,
        style: &root_style,
        handlers: VHandlerFlags {
            input: false,
            select: false,
            submit: false,
            key_down: false,
            ..meta.handlers
        },
    };
    VNode::Element(build_html_element(
        "div",
        &root_meta,
        &root_extra,
        vec![input_vnode, listbox_vnode],
    ))
}

fn build_qr_code_vnode<M>(
    meta: &NodeBuildMeta<'_, M>,
    payload: &str,
    cell_size: Option<f32>,
    total_size: Option<f32>,
    ctx: &mut RenderCtx<'_, M>,
) -> VNode {
    let mut extra = Vec::new();
    if !meta.node.attrs.contains_key("data-widget") {
        extra.push(("data-widget", "qrcode"));
    }
    if !meta.node.attrs.contains_key("data-qr-value") {
        extra.push(("data-qr-value", payload));
    }
    if !meta.node.attrs.contains_key("role") {
        extra.push(("role", "img"));
    }
    if !meta.node.attrs.contains_key("aria-label") {
        extra.push(("aria-label", "QR code"));
    }

    if let Some(qr) = encode_qr_svg_data(payload, cell_size, total_size) {
        let vb = qr.view_box_size.to_string();
        let view_box = format!("0 0 {vb} {vb}");
        let px = trim_float(qr.pixel_size);
        extra.push(("viewBox", view_box.as_str()));
        extra.push(("width", px.as_str()));
        extra.push(("height", px.as_str()));
        ctx.push_element(meta.draki_id, "svg", meta.node, &extra, String::new());
        let mut attrs = build_element_attrs("svg", meta.draki_id, meta.node, meta.style, &extra);
        attrs.insert("xmlns".to_string(), VNamespace::SVG_NS.to_string());
        attrs.insert("viewBox".to_string(), view_box);
        attrs.insert("width".to_string(), px.clone());
        attrs.insert("height".to_string(), px);
        attrs.insert("shape-rendering".to_string(), "crispEdges".to_string());

        let mut bg_attrs = BTreeMap::new();
        bg_attrs.insert("width".to_string(), vb.clone());
        bg_attrs.insert("height".to_string(), vb);
        bg_attrs.insert("fill".to_string(), "#ffffff".to_string());

        let mut path_attrs = BTreeMap::new();
        path_attrs.insert("d".to_string(), qr.path_d);
        path_attrs.insert("fill".to_string(), "#000000".to_string());

        VNode::Element(VElement {
            tag: "svg".to_string(),
            ns: VNamespace::Svg,
            draki_id: Some(meta.draki_id.to_string()),
            key: meta.key.clone(),
            attrs,
            input_value: None,
            input_checked: None,
            is_void: false,
            raw_html: None,
            handlers: meta.handlers,
            children: vec![
                VNode::Element(VElement {
                    tag: "rect".to_string(),
                    ns: VNamespace::Svg,
                    draki_id: None,
                    key: None,
                    attrs: bg_attrs,
                    input_value: None,
                    input_checked: None,
                    is_void: false,
                    raw_html: None,
                    handlers: VHandlerFlags::default(),
                    children: Vec::new(),
                }),
                VNode::Element(VElement {
                    tag: "path".to_string(),
                    ns: VNamespace::Svg,
                    draki_id: None,
                    key: None,
                    attrs: path_attrs,
                    input_value: None,
                    input_checked: None,
                    is_void: false,
                    raw_html: None,
                    handlers: VHandlerFlags::default(),
                    children: Vec::new(),
                }),
            ],
        })
    } else {
        extra.push(("data-qr-fallback", "true"));
        let fallback_text = "QR payload exceeds capacity".to_string();
        ctx.push_element(
            meta.draki_id,
            "div",
            meta.node,
            &extra,
            fallback_text.clone(),
        );
        VNode::Element(build_html_element(
            "div",
            meta,
            &extra,
            vec![VNode::Element(VElement {
                tag: "span".to_string(),
                ns: VNamespace::Html,
                draki_id: None,
                key: None,
                attrs: BTreeMap::new(),
                input_value: None,
                input_checked: None,
                is_void: false,
                raw_html: None,
                handlers: VHandlerFlags::default(),
                children: vec![VNode::Text(fallback_text)],
            })],
        ))
    }
}

fn build_lottie_vnode<M>(
    meta: &NodeBuildMeta<'_, M>,
    spec: &crate::lottie::WebLottieSpec,
    frame_idx: usize,
    ctx: &mut RenderCtx<'_, M>,
) -> VNode {
    let frame_str = frame_idx.to_string();
    let mut extra = vec![("data-lottie-frame", frame_str.as_str())];
    if !meta.node.attrs.contains_key("data-widget") {
        extra.push(("data-widget", "lottie"));
    }
    if !meta.node.attrs.contains_key("role") {
        extra.push(("role", "img"));
    }
    ctx.push_element(meta.draki_id, "svg", meta.node, &extra, String::new());

    let (w, h) = lottie_view_box_dims(spec);
    let mut attrs = build_element_attrs("svg", meta.draki_id, meta.node, meta.style, &extra);
    attrs.insert("xmlns".to_string(), VNamespace::SVG_NS.to_string());
    attrs.insert(
        "viewBox".to_string(),
        format!("0 0 {} {}", trim_float(w), trim_float(h)),
    );

    VNode::Element(VElement {
        tag: "svg".to_string(),
        ns: VNamespace::Svg,
        draki_id: Some(meta.draki_id.to_string()),
        key: meta.key.clone(),
        attrs,
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: meta.handlers,
        children: build_lottie_frame_vnodes(spec, frame_idx),
    })
}

fn build_html_element<M>(
    tag: &str,
    meta: &NodeBuildMeta<'_, M>,
    extra: &[(&str, &str)],
    children: Vec<VNode>,
) -> VElement {
    VElement {
        tag: tag.to_string(),
        ns: VNamespace::Html,
        draki_id: Some(meta.draki_id.to_string()),
        key: meta.key.clone(),
        attrs: build_element_attrs(tag, meta.draki_id, meta.node, meta.style, extra),
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: meta.handlers,
        children,
    }
}

fn wrap_labeled_input(input_el: VElement, label: &str, key: Option<String>) -> VNode {
    VNode::Element(VElement {
        tag: "label".to_string(),
        ns: VNamespace::Html,
        draki_id: None,
        key: key.map(|k| format!("label:{k}")),
        attrs: BTreeMap::new(),
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: vec![
            VNode::Element(input_el),
            VNode::Element(VElement {
                tag: "span".to_string(),
                ns: VNamespace::Html,
                draki_id: None,
                key: None,
                attrs: BTreeMap::new(),
                input_value: None,
                input_checked: None,
                is_void: false,
                raw_html: None,
                handlers: VHandlerFlags::default(),
                children: vec![VNode::Text(label.to_string())],
            }),
        ],
    })
}

fn build_text_span_vnode(span: &WebTextSpan) -> VNode {
    if let Some(src) = &span.image_src {
        let mut attrs = BTreeMap::new();
        attrs.insert("src".to_string(), src.clone());
        attrs.insert("alt".to_string(), span.text.clone());
        return VNode::Element(VElement {
            tag: "img".to_string(),
            ns: VNamespace::Html,
            draki_id: None,
            key: None,
            attrs,
            input_value: None,
            input_checked: None,
            is_void: true,
            raw_html: None,
            handlers: VHandlerFlags::default(),
            children: Vec::new(),
        });
    }
    let mut style = span.style.clone();
    if span.bold {
        style = style.font_weight(700);
    }
    if span.italic {
        style = style.italic(true);
    }
    if let Some(color) = span.color {
        style = style.text_color(color);
    }
    if span.underline && span.strikethrough {
        style = style.text_decoration("underline line-through");
    } else if span.underline {
        style = style.text_decoration("underline");
    } else if span.strikethrough {
        style = style.text_decoration("line-through");
    }
    let css = style.to_inline_css();
    let mut attrs = BTreeMap::new();
    if !css.is_empty() {
        attrs.insert("style".to_string(), css);
    }
    let tag = if let Some(raw_href) = &span.href {
        let safe_href = sanitize_url(raw_href, false).unwrap_or_else(|| "#".to_string());
        attrs.insert("href".to_string(), safe_href);
        "a"
    } else if span.code {
        "code"
    } else {
        "span"
    };
    VNode::Element(VElement {
        tag: tag.to_string(),
        ns: VNamespace::Html,
        draki_id: None,
        key: None,
        attrs,
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: vec![VNode::Text(span.text.clone())],
    })
}

fn build_element_attrs<M>(
    tag: &str,
    draki_id: &str,
    node: &WebNode<M>,
    style: &WebStyle,
    extra: &[(&str, &str)],
) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    attrs.insert("data-draki-id".to_string(), draki_id.to_string());
    if let Some(id) = &node.id {
        attrs.insert("id".to_string(), id.clone());
    }
    if !node.classes.is_empty() {
        attrs.insert("class".to_string(), node.classes.join(" "));
    }
    let inline_css = style.to_inline_css();
    if !inline_css.is_empty() {
        attrs.insert("style".to_string(), inline_css);
    }
    for (k, v) in collect_safe_attrs(tag, &node.attrs, extra) {
        attrs.insert(k, v);
    }
    attrs
}

fn build_raw_svg_wrapper_attrs<M>(
    node: &WebNode<M>,
    extra: &[(&str, &str)],
) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    if let Some(id) = &node.id {
        attrs.insert("id".to_string(), id.clone());
    }
    if !node.classes.is_empty() {
        attrs.insert("class".to_string(), node.classes.join(" "));
    }
    for (k, v) in collect_safe_attrs("div", &node.attrs, extra) {
        attrs.insert(k, v);
    }
    attrs
}

fn resolve_reconcile_key<M>(node: &WebNode<M>, fallback_key: Option<&str>) -> Option<String> {
    if let Some(id) = node.id.as_deref().filter(|s| !s.is_empty()) {
        return Some(format!("id:{id}"));
    }
    if let Some(test_id) = node
        .test_id
        .as_deref()
        .or_else(|| node.attrs.get("data-testid").map(String::as_str))
        .filter(|s| !s.is_empty())
    {
        return Some(format!("testid:{test_id}"));
    }
    if let Some(data_key) = node
        .attrs
        .get("data-key")
        .map(String::as_str)
        .filter(|s| !s.is_empty())
    {
        return Some(format!("key:{data_key}"));
    }
    fallback_key.map(str::to_string)
}

fn is_void_html_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn stable_identity_token(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn sanitized_element_attrs(
    tag: &str,
    node_attrs: &BTreeMap<String, String>,
    extra: &[(&str, &str)],
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (k, v) in collect_safe_attrs(tag, node_attrs, extra) {
        out.insert(k, v);
    }
    out
}

fn collect_safe_attrs(
    tag: &str,
    node_attrs: &BTreeMap<String, String>,
    extra: &[(&str, &str)],
) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(node_attrs.len() + extra.len());
    let mut seen = HashSet::with_capacity(node_attrs.len() + extra.len());

    let mut push_attr = |raw_name: &str, raw_val: &str| {
        let Some(attr_name) = sanitize_attr_name(raw_name) else {
            return;
        };
        if seen.contains(&attr_name) {
            return;
        }
        let resolved = if is_url_attr(&attr_name) {
            let allow_data_image = tag.eq_ignore_ascii_case("img") && attr_name == "src";
            if let Some(safe_url) = sanitize_url(raw_val, allow_data_image) {
                Some(safe_url)
            } else if tag.eq_ignore_ascii_case("a") && attr_name == "href" {
                Some("#".to_string())
            } else {
                None
            }
        } else if attr_name == "srcset" {
            sanitize_srcset(raw_val)
        } else if attr_name == "ping" {
            sanitize_url_list(raw_val)
        } else {
            Some(raw_val.to_string())
        };

        if let Some(val) = resolved {
            seen.insert(attr_name.clone());
            out.push((attr_name, val));
        }
    };

    for (k, v) in extra {
        push_attr(k, v);
    }
    for (k, v) in node_attrs {
        push_attr(k, v);
    }
    out
}

pub(crate) fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(crate) fn escape_attr(input: &str) -> String {
    escape_html(input)
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn escape_style_tag_content(css: &str) -> String {
    css.replace("</", "<\\/")
}
