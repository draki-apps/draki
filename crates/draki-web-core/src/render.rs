//! Pure-Rust virtual DOM renderer producing HTML, scoped CSS, and queryable event trees.

use std::collections::BTreeMap;

use draki_runtime::ThemeMode;

use crate::node::{WebHandlers, WebNode, WebNodeKind, WebTextSpan};
use crate::style::WebStyle;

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

/// Rendered output of a [`WebNode`] tree: HTML markup, scoped CSS rules, element index,
/// and interactive event handlers keyed by `data-draki-id`.
pub struct RenderedTree<M> {
    pub html: String,
    pub scoped_css: String,
    pub elements: Vec<RenderedElement>,
    pub handlers: BTreeMap<String, WebHandlers<M>>,
}

impl<M> Default for RenderedTree<M> {
    fn default() -> Self {
        Self {
            html: String::new(),
            scoped_css: String::new(),
            elements: Vec::new(),
            handlers: BTreeMap::new(),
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

struct RenderCtx<M> {
    next_id: usize,
    theme: ThemeMode,
    css_rules: Vec<String>,
    elements: Vec<RenderedElement>,
    handlers: BTreeMap<String, WebHandlers<M>>,
}

impl<M> RenderCtx<M> {
    fn new(theme: ThemeMode) -> Self {
        Self {
            next_id: 0,
            theme,
            css_rules: Vec::new(),
            elements: Vec::new(),
            handlers: BTreeMap::new(),
        }
    }

    fn alloc_id(&mut self, explicit: Option<&str>) -> String {
        self.next_id += 1;
        if let Some(id) = explicit {
            let clean: String = id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .collect();
            if !clean.is_empty() {
                return format!("dk-{clean}-{}", self.next_id);
            }
        }
        format!("dk-{}", self.next_id)
    }

    fn push_pseudo_rules(
        &mut self,
        draki_id: &str,
        hover: Option<&WebStyle>,
        active: Option<&WebStyle>,
        focus: Option<&WebStyle>,
    ) {
        for (pseudo, style_opt) in [(":hover", hover), (":active", active), (":focus", focus)] {
            if let Some(style) = style_opt {
                let css = style.to_inline_css();
                if !css.is_empty() {
                    self.css_rules
                        .push(format!("[data-draki-id=\"{draki_id}\"]{pseudo} {{ {css}; }}"));
                }
            }
        }
    }
}

/// Renders a [`WebNode`] tree to HTML, scoped CSS, and a handler lookup table using [`ThemeMode::Dark`].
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
    let mut ctx = RenderCtx::new(theme);
    #[cfg(feature = "motion")]
    let html = render_node(node, &mut ctx, motion, None);
    #[cfg(not(feature = "motion"))]
    let html = render_node(node, &mut ctx, None);

    RenderedTree {
        html,
        scoped_css: ctx.css_rules.join("\n"),
        elements: ctx.elements,
        handlers: ctx.handlers,
    }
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
             html, body {{ margin: 0; padding: 0; min-height: 100%; background: {bg}; color: {fg}; font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif; }}\n\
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

fn render_node<M: Clone>(
    node: &WebNode<M>,
    ctx: &mut RenderCtx<M>,
    #[cfg(feature = "motion")] mut motion: Option<&mut crate::motion::WebMotionManager>,
    extra_style: Option<&WebStyle>,
) -> String {
    let draki_id = ctx.alloc_id(node.id.as_deref());
    let mut merged_style = node.style.clone();
    if let Some(extra) = extra_style {
        merged_style.merge_from(extra);
    }

    ctx.push_pseudo_rules(
        &draki_id,
        node.hover_style.as_ref(),
        node.active_style.as_ref(),
        node.focus_style.as_ref(),
    );

    if has_any_handler(&node.handlers) {
        ctx.handlers.insert(draki_id.clone(), node.handlers.clone());
    }

    match &node.kind {
        WebNodeKind::Empty => String::new(),
        WebNodeKind::Fragment(children) => {
            let mut out = String::new();
            for child in children {
                #[cfg(feature = "motion")]
                let piece = render_node(child, ctx, motion.as_deref_mut(), None);
                #[cfg(not(feature = "motion"))]
                let piece = render_node(child, ctx, None);
                out.push_str(&piece);
            }
            out
        }
        WebNodeKind::Text(content) => {
            let inline = merged_style.to_inline_css();
            let has_wrapper_attrs = node.id.is_some()
                || node.test_id.is_some()
                || !node.classes.is_empty()
                || !node.attrs.is_empty()
                || !inline.is_empty()
                || has_any_handler(&node.handlers);
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "span".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: content.clone(),
            });
            if has_wrapper_attrs {
                let open = format_open_tag("span", &draki_id, node, &merged_style, &[]);
                format!("{open}{}</span>", escape_html(content))
            } else {
                format!(
                    "<span data-draki-id=\"{}\">{}</span>",
                    escape_attr(&draki_id),
                    escape_html(content)
                )
            }
        }
        WebNodeKind::RichText(spans) => {
            let mut inner = String::new();
            let mut plain = String::new();
            for span in spans {
                plain.push_str(&span.text);
                inner.push_str(&render_text_span(span));
            }
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "p".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: plain,
            });
            let open = format_open_tag("p", &draki_id, node, &merged_style, &[]);
            format!("{open}{inner}</p>")
        }
        WebNodeKind::RawHtml { tag, html } => {
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: tag.clone(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: String::new(),
            });
            let open = format_open_tag(tag, &draki_id, node, &merged_style, &[]);
            format!("{open}{html}</{tag}>")
        }
        WebNodeKind::Element { tag, children } => {
            let is_void = matches!(tag.as_str(), "hr" | "br" | "img" | "input");
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: tag.clone(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: String::new(),
            });
            let open = format_open_tag(tag, &draki_id, node, &merged_style, &[]);
            if is_void {
                open
            } else {
                let mut inner = String::new();
                for child in children {
                    #[cfg(feature = "motion")]
                    let piece = render_node(child, ctx, motion.as_deref_mut(), None);
                    #[cfg(not(feature = "motion"))]
                    let piece = render_node(child, ctx, None);
                    inner.push_str(&piece);
                }
                format!("{open}{inner}</{tag}>")
            }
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
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "input".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: value.clone(),
            });
            format_open_tag("input", &draki_id, node, &merged_style, &extra)
        }
        WebNodeKind::TextArea {
            value,
            placeholder,
            rows,
            disabled,
        } => {
            let rows_str = rows.map(|r| r.to_string());
            let mut extra: Vec<(&str, &str)> = vec![("placeholder", placeholder.as_str())];
            if let Some(r) = rows_str.as_deref() {
                extra.push(("rows", r));
            }
            if *disabled {
                extra.push(("disabled", "true"));
            }
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "textarea".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: value.clone(),
            });
            let open = format_open_tag("textarea", &draki_id, node, &merged_style, &extra);
            format!("{open}{}</textarea>", escape_html(value))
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
            let mut attrs = node.attrs.clone();
            if is_switch {
                attrs.insert("role".to_string(), "switch".to_string());
                attrs.insert(
                    "aria-checked".to_string(),
                    if *checked { "true" } else { "false" }.to_string(),
                );
            }
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "input".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs,
                text_content: label.clone(),
            });
            let open = format_open_tag("input", &draki_id, node, &merged_style, &extra);
            if label.is_empty() {
                open
            } else {
                format!("<label>{open}<span>{}</span></label>", escape_html(label))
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
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "input".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: val_s.clone(),
            });
            format_open_tag("input", &draki_id, node, &merged_style, &extra)
        }
        WebNodeKind::Progress { value, max } => {
            let val_s = value.to_string();
            let max_s = max.to_string();
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "progress".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: val_s.clone(),
            });
            let open = format_open_tag(
                "progress",
                &draki_id,
                node,
                &merged_style,
                &[("value", val_s.as_str()), ("max", max_s.as_str())],
            );
            format!("{open}</progress>")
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
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "select".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: selected.clone().unwrap_or_default(),
            });
            let open = format_open_tag("select", &draki_id, node, &merged_style, &extra);
            let mut inner = String::new();
            if selected.is_none() && !placeholder.is_empty() {
                inner.push_str(&format!(
                    "<option value=\"\" disabled selected>{}</option>",
                    escape_html(placeholder)
                ));
            }
            for opt in options {
                let sel = if selected.as_deref() == Some(opt.as_str()) {
                    " selected"
                } else {
                    ""
                };
                inner.push_str(&format!(
                    "<option value=\"{}\"{sel}>{}</option>",
                    escape_attr(opt),
                    escape_html(opt)
                ));
            }
            format!("{open}{inner}</select>")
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
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "input".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: label.clone(),
            });
            let open = format_open_tag("input", &draki_id, node, &merged_style, &extra);
            format!("<label>{open}<span>{}</span></label>", escape_html(label))
        }
        WebNodeKind::Image { src, alt } => {
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "img".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: alt.clone(),
            });
            format_open_tag(
                "img",
                &draki_id,
                node,
                &merged_style,
                &[("src", src.as_str()), ("alt", alt.as_str())],
            )
        }
        WebNodeKind::Svg { markup } => {
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "div".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: String::new(),
            });
            let open = format_open_tag(
                "div",
                &draki_id,
                node,
                &merged_style,
                &[("data-draki-svg", "true")],
            );
            format!("{open}{markup}</div>")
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
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "canvas".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: String::new(),
            });
            let open = format_open_tag("canvas", &draki_id, node, &merged_style, &extra);
            format!("{open}</canvas>")
        }
        WebNodeKind::Portal { target, children } => {
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "div".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs: node.attrs.clone(),
                text_content: String::new(),
            });
            let open = format_open_tag(
                "div",
                &draki_id,
                node,
                &merged_style,
                &[("data-draki-portal", target.as_str())],
            );
            let mut inner = String::new();
            for child in children {
                #[cfg(feature = "motion")]
                let piece = render_node(child, ctx, motion.as_deref_mut(), None);
                #[cfg(not(feature = "motion"))]
                let piece = render_node(child, ctx, None);
                inner.push_str(&piece);
            }
            format!("{open}{inner}</div>")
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
                return String::new();
            }
            let mut combined = merged_style;
            combined.merge_from(&motion_style);
            render_node(child, ctx, motion, Some(&combined))
        }
        #[cfg(feature = "chart")]
        WebNodeKind::Chart {
            spec,
            width,
            height,
        } => {
            let svg_markup = crate::chart::render_static_chart_svg(
                spec,
                *width,
                *height,
                ctx.theme.is_dark(),
            );
            let mut attrs = node.attrs.clone();
            attrs.insert("data-draki-chart".to_string(), "true".to_string());
            let chart_label = spec
                .x_axis
                .title
                .clone()
                .or_else(|| spec.y_axis.title.clone())
                .or_else(|| spec.series.first().map(|s| s.label.clone()))
                .unwrap_or_default();
            ctx.elements.push(RenderedElement {
                draki_id: draki_id.clone(),
                tag: "div".to_string(),
                id: node.id.clone(),
                test_id: node.test_id.clone(),
                classes: node.classes.clone(),
                attrs,
                text_content: chart_label,
            });
            let open = format_open_tag(
                "div",
                &draki_id,
                node,
                &merged_style,
                &[("data-draki-chart", "true")],
            );
            format!("{open}{svg_markup}</div>")
        }
    }
}

fn render_text_span(span: &WebTextSpan) -> String {
    let mut style = span.style.clone();
    if span.bold {
        style = style.font_weight(700);
    }
    if span.italic {
        style = style.italic(true);
    }
    if let Some(color) = &span.color {
        style = style.text_color(color.clone());
    }
    if span.underline && span.strikethrough {
        style = style.text_decoration("underline line-through");
    } else if span.underline {
        style = style.text_decoration("underline");
    } else if span.strikethrough {
        style = style.text_decoration("line-through");
    }
    let tag = if span.code { "code" } else { "span" };
    let css = style.to_inline_css();
    if css.is_empty() {
        format!("<{tag}>{}</{tag}>", escape_html(&span.text))
    } else {
        format!(
            "<{tag} style=\"{}\">{}</{tag}>",
            escape_attr(&css),
            escape_html(&span.text)
        )
    }
}

fn format_open_tag<M>(
    tag: &str,
    draki_id: &str,
    node: &WebNode<M>,
    style: &WebStyle,
    extra: &[(&str, &str)],
) -> String {
    let mut out = format!("<{tag} data-draki-id=\"{}\"", escape_attr(draki_id));
    if let Some(id) = &node.id {
        out.push_str(&format!(" id=\"{}\"", escape_attr(id)));
    }
    if !node.classes.is_empty() {
        out.push_str(&format!(
            " class=\"{}\"",
            escape_attr(&node.classes.join(" "))
        ));
    }
    let inline_css = style.to_inline_css();
    if !inline_css.is_empty() {
        out.push_str(&format!(" style=\"{}\"", escape_attr(&inline_css)));
    }
    for (k, v) in &node.attrs {
        out.push_str(&format!(" {}=\"{}\"", sanitize_attr_name(k), escape_attr(v)));
    }
    for (k, v) in extra {
        if !node.attrs.contains_key(*k) {
            out.push_str(&format!(" {}=\"{}\"", sanitize_attr_name(k), escape_attr(v)));
        }
    }
    out.push('>');
    out
}

fn has_any_handler<M>(h: &WebHandlers<M>) -> bool {
    h.on_click.is_some()
        || h.on_input.is_some()
        || h.on_submit.is_some()
        || h.on_toggle.is_some()
        || h.on_slide.is_some()
        || h.on_select.is_some()
        || h.on_mouse_enter.is_some()
        || h.on_mouse_leave.is_some()
        || h.on_pointer_down.is_some()
        || h.on_pointer_move.is_some()
        || h.on_pointer_up.is_some()
        || h.on_key_down.is_some()
        || h.on_scroll.is_some()
}

fn sanitize_attr_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
        .collect();
    if clean.is_empty() {
        "data-attr".to_string()
    } else {
        clean
    }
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
