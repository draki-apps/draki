//! Web / DOM / WebAssembly bridge to [`draki_devtools`], keeping snapshot, live nodes,
//! live windows, style overrides, layout explain, animation/chart debug, and command
//! semantics 100% consistent with the native Iced and GPUI backends.

use std::sync::Arc;

use draki_devtools::{
    DevToolsCommand, DevToolsHub, DevToolsInputEvent, LiveNodeBounds, LivePollerGuard,
    PointerButton, StyleOverride, parse_pointer_button,
};
use draki_runtime::{Location, PRIMARY_WINDOW_LABEL, RouterMessage, ThemeMessage};

use crate::render::RenderedTree;
use crate::runtime::WEB_ENGINE_NAME;

/// High-level Web DevTools handle owning a shared [`DevToolsHub`] and [`LivePollerGuard`].
pub struct WebDevTools {
    hub: Arc<DevToolsHub>,
    _poller_guard: LivePollerGuard,
}

impl std::fmt::Debug for WebDevTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebDevTools")
            .field("engine", &self.hub.engine())
            .field("frame_seq", &self.hub.frame_seq())
            .finish()
    }
}

impl WebDevTools {
    /// Creates a live in-process [`DevToolsHub`] for the Web backend.
    pub fn new(app_title: &str, manifest_json: &str) -> Self {
        let hub = DevToolsHub::new(WEB_ENGINE_NAME, app_title, manifest_json);
        hub.set_focused_window_label(PRIMARY_WINDOW_LABEL);
        let poller_guard = hub.register_live_poller();
        Self {
            hub,
            _poller_guard: poller_guard,
        }
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.hub
    }
}

/// Translated action produced from a [`DevToolsCommand`] for [`crate::WebController`].
#[derive(Debug, Clone, PartialEq)]
pub enum WebDevToolsAction {
    Router(RouterMessage),
    Theme(ThemeMessage),
    Input {
        event: DevToolsInputEvent,
        window_label: Option<String>,
        test_id: Option<String>,
    },
    FocusWindow {
        label: String,
    },
    CloseWindow {
        label: String,
    },
    FocusInput {
        id: String,
        window_label: Option<String>,
    },
    ClickNode {
        test_id: String,
        button: PointerButton,
        window_label: Option<String>,
    },
    TypeInto {
        test_id: String,
        text: String,
        clear: bool,
        window_label: Option<String>,
    },
    Refresh,
}

/// Maps a raw [`DevToolsCommand`] into a [`WebDevToolsAction`], matching Iced and GPUI 1-to-1.
pub fn map_command(cmd: DevToolsCommand) -> WebDevToolsAction {
    match cmd {
        DevToolsCommand::RouterPush { url } => {
            WebDevToolsAction::Router(RouterMessage::Push(Location::parse(&url)))
        }
        DevToolsCommand::RouterReplace { url } => {
            WebDevToolsAction::Router(RouterMessage::Replace(Location::parse(&url)))
        }
        DevToolsCommand::RouterBack => WebDevToolsAction::Router(RouterMessage::Back),
        DevToolsCommand::RouterForward => WebDevToolsAction::Router(RouterMessage::Forward),
        DevToolsCommand::RouterJump { index } => {
            WebDevToolsAction::Router(RouterMessage::Jump(index))
        }
        DevToolsCommand::ThemeSet { mode } => match mode.trim().to_ascii_lowercase().as_str() {
            "light" => WebDevToolsAction::Theme(ThemeMessage::SetLight),
            "dark" => WebDevToolsAction::Theme(ThemeMessage::SetDark),
            "system" => WebDevToolsAction::Theme(ThemeMessage::SetSystem),
            "toggle" => WebDevToolsAction::Theme(ThemeMessage::Toggle),
            _ => WebDevToolsAction::Refresh,
        },
        DevToolsCommand::InjectInput {
            event,
            window_label,
            test_id,
        } => WebDevToolsAction::Input {
            event,
            window_label,
            test_id,
        },
        DevToolsCommand::FocusWindow { label } => WebDevToolsAction::FocusWindow { label },
        DevToolsCommand::CloseWindow { label } => WebDevToolsAction::CloseWindow { label },
        DevToolsCommand::FocusInput { id, window_label } => {
            WebDevToolsAction::FocusInput { id, window_label }
        }
        DevToolsCommand::ClickNode {
            test_id,
            button,
            window_label,
        } => WebDevToolsAction::ClickNode {
            test_id,
            button: parse_pointer_button(button.as_deref()),
            window_label,
        },
        DevToolsCommand::TypeInto {
            test_id,
            text,
            clear,
            window_label,
        } => WebDevToolsAction::TypeInto {
            test_id,
            text,
            clear: clear.unwrap_or(true),
            window_label,
        },
        DevToolsCommand::SetStyleOverride { .. }
        | DevToolsCommand::ClearStyleOverride { .. }
        | DevToolsCommand::SelectElement { .. }
        | DevToolsCommand::HoverElement { .. }
        | DevToolsCommand::ToggleLayoutExplain { .. }
        | DevToolsCommand::ClearLogs
        | DevToolsCommand::AnimSetPaused { .. }
        | DevToolsCommand::AnimSetTimeScale { .. }
        | DevToolsCommand::AnimSetScrub { .. }
        | DevToolsCommand::AnimReplay
        | DevToolsCommand::AnimReset
        | DevToolsCommand::ChartSetOverride { .. }
        | DevToolsCommand::ChartClearOverride { .. }
        | DevToolsCommand::RecordStart { .. }
        | DevToolsCommand::RecordStop
        | DevToolsCommand::RecordClear
        | DevToolsCommand::RecordToggleOverlay { .. }
        | DevToolsCommand::RecordExport { .. } => WebDevToolsAction::Refresh,
    }
}

fn escape_css_attr_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '<' => out.push_str("\\3c "),
            '>' => out.push_str("\\3e "),
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn is_safe_css_color(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '#' | '(' | ')' | ',' | '.' | '%' | ' ' | '-' | '/')
        })
}

fn emit_style_override_declarations(ov: &StyleOverride, decls: &mut Vec<String>) {
    if let Some(ref bg) = ov.bg
        && is_safe_css_color(bg)
    {
        decls.push(format!("background-color: {} !important;", bg.trim()));
    }
    if let Some(ref color) = ov.color
        && is_safe_css_color(color)
    {
        decls.push(format!("color: {} !important;", color.trim()));
    }
    if let Some(ref border_color) = ov.border_color
        && is_safe_css_color(border_color)
    {
        decls.push(format!("border-color: {} !important;", border_color.trim()));
        if ov.border_width.is_none() {
            decls.push("border-style: solid !important;".to_string());
        }
    }
    if let Some(width) = ov.border_width
        && width.is_finite()
    {
        decls.push(format!("border-width: {}px !important;", width.max(0.0)));
        decls.push("border-style: solid !important;".to_string());
    }
    if let Some(padding) = ov.padding
        && padding.is_finite()
    {
        decls.push(format!("padding: {}px !important;", padding.max(0.0)));
    }
    if let Some(radius) = ov.radius
        && radius.is_finite()
    {
        decls.push(format!("border-radius: {}px !important;", radius.max(0.0)));
    }
    if let Some(opacity) = ov.opacity
        && opacity.is_finite()
    {
        decls.push(format!("opacity: {} !important;", opacity.clamp(0.0, 1.0)));
    }
    if ov.hidden == Some(true) {
        decls.push("visibility: hidden !important;".to_string());
    }
}

/// Builds live DevTools CSS rules for `layout_explain`, `style_overrides`, and
/// `selected_node`/`hovered_node` highlight outlines. Returns an empty string when inactive so
/// SSR markup and CSS remain byte-identical under default runs.
pub fn build_devtools_css(hub: &DevToolsHub) -> String {
    if !hub.has_visual_state() && !hub.layout_explain() {
        return String::new();
    }
    let snap = hub.snapshot();
    let mut css = String::new();

    if snap.layout_explain {
        css.push_str(
            "[data-draki-node-id] { outline: 1px solid rgba(56, 189, 248, 0.35) !important; outline-offset: -1px !important; }\n",
        );
    }

    for (node_id, ov) in &snap.style_overrides {
        let mut decls = Vec::new();
        emit_style_override_declarations(ov, &mut decls);
        if !decls.is_empty() {
            let escaped = escape_css_attr_value(node_id);
            css.push_str(&format!(
                "[data-draki-node-id=\"{escaped}\"], [data-testid=\"{escaped}\"] {{ {} }}\n",
                decls.join(" ")
            ));
        }
    }

    for target in [snap.selected_node.as_deref(), snap.hovered_node.as_deref()]
        .into_iter()
        .flatten()
    {
        let escaped = escape_css_attr_value(target);
        css.push_str(&format!(
            "[data-draki-node-id=\"{escaped}\"], [data-testid=\"{escaped}\"] {{ outline: 2px solid #38bdf8 !important; border-radius: 4px; }}\n"
        ));
    }

    css
}

/// Commits synthetic live-node metadata from a headless [`RenderedTree`] into `hub` so
/// `WebTestDriver` exposes consistent `GET /api/nodes` snapshots outside a browser.
pub fn collect_headless_live_nodes<M>(rendered: &RenderedTree<M>, hub: &DevToolsHub) {
    hub.begin_frame_nodes_for(PRIMARY_WINDOW_LABEL, 1280.0, 900.0);
    for (idx, el) in rendered.elements.iter().enumerate() {
        if el.test_id.is_none() && !el.attrs.contains_key("data-draki-node-id") {
            continue;
        }
        let node_id = el
            .attrs
            .get("data-draki-node-id")
            .cloned()
            .unwrap_or_else(|| el.draki_id.clone());
        let text = el
            .attrs
            .get("value")
            .cloned()
            .or_else(|| (!el.text_content.is_empty()).then(|| el.text_content.clone()));
        hub.record_node_bounds(LiveNodeBounds {
            node_id,
            test_id: el.test_id.clone(),
            tag: Some(el.tag.clone()),
            text,
            window_label: PRIMARY_WINDOW_LABEL.to_string(),
            x: 0.0,
            y: (idx as f32) * 32.0,
            width: 120.0,
            height: 28.0,
        });
    }
    hub.commit_frame_nodes_for(PRIMARY_WINDOW_LABEL);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_devtools_maps_all_cross_backend_commands_consistently() {
        assert_eq!(
            map_command(DevToolsCommand::RouterPush {
                url: "/forms?tab=1".into()
            }),
            WebDevToolsAction::Router(RouterMessage::Push(Location::parse("/forms?tab=1")))
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterBack),
            WebDevToolsAction::Router(RouterMessage::Back)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "light".into()
            }),
            WebDevToolsAction::Theme(ThemeMessage::SetLight)
        );
        assert_eq!(
            map_command(DevToolsCommand::FocusWindow {
                label: "main".into()
            }),
            WebDevToolsAction::FocusWindow {
                label: "main".into()
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::CloseWindow {
                label: "notes".into()
            }),
            WebDevToolsAction::CloseWindow {
                label: "notes".into()
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::FocusInput {
                id: "email".into(),
                window_label: None,
            }),
            WebDevToolsAction::FocusInput {
                id: "email".into(),
                window_label: None,
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::ClickNode {
                test_id: "counter-inc".into(),
                button: Some("right".into()),
                window_label: Some("main".into()),
            }),
            WebDevToolsAction::ClickNode {
                test_id: "counter-inc".into(),
                button: PointerButton::Right,
                window_label: Some("main".into()),
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterReplace {
                url: "/settings".into()
            }),
            WebDevToolsAction::Router(RouterMessage::Replace(Location::parse("/settings")))
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterForward),
            WebDevToolsAction::Router(RouterMessage::Forward)
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterJump { index: 2 }),
            WebDevToolsAction::Router(RouterMessage::Jump(2))
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "dark".into()
            }),
            WebDevToolsAction::Theme(ThemeMessage::SetDark)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "system".into()
            }),
            WebDevToolsAction::Theme(ThemeMessage::SetSystem)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "toggle".into()
            }),
            WebDevToolsAction::Theme(ThemeMessage::Toggle)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "unknown".into()
            }),
            WebDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::InjectInput {
                event: DevToolsInputEvent::MouseMove { x: 10.0, y: 20.0 },
                window_label: Some("main".into()),
                test_id: Some("btn".into()),
            }),
            WebDevToolsAction::Input {
                event: DevToolsInputEvent::MouseMove { x: 10.0, y: 20.0 },
                window_label: Some("main".into()),
                test_id: Some("btn".into()),
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::ClickNode {
                test_id: "counter-inc".into(),
                button: None,
                window_label: None,
            }),
            WebDevToolsAction::ClickNode {
                test_id: "counter-inc".into(),
                button: PointerButton::Left,
                window_label: None,
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::TypeInto {
                test_id: "code-editor".into(),
                text: "你好".into(),
                clear: None,
                window_label: None,
            }),
            WebDevToolsAction::TypeInto {
                test_id: "code-editor".into(),
                text: "你好".into(),
                clear: true,
                window_label: None,
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::TypeInto {
                test_id: "code-editor".into(),
                text: "!".into(),
                clear: Some(false),
                window_label: Some("main".into()),
            }),
            WebDevToolsAction::TypeInto {
                test_id: "code-editor".into(),
                text: "!".into(),
                clear: false,
                window_label: Some("main".into()),
            }
        );
    }

    #[test]
    fn build_devtools_css_rejects_injection_clamps_bounds_and_handles_hover_and_hidden() {
        let dt = WebDevTools::new("Web Security", "{}");
        dt.hub().apply_command(DevToolsCommand::SetStyleOverride {
            node_id: r#"</style><script>alert(1)</script>""#.into(),
            patch: StyleOverride {
                bg: Some("red; } body { display: none } /*".into()),
                color: Some("#fff".repeat(30)),
                border_color: Some("#38bdf8".into()),
                padding: Some(-10.0),
                radius: Some(f32::NAN),
                opacity: Some(2.5),
                hidden: Some(true),
                ..Default::default()
            },
        });
        dt.hub().apply_command(DevToolsCommand::HoverElement {
            node_id: Some("hover-target".into()),
        });

        let css = build_devtools_css(dt.hub());
        let override_line = css.lines().next().unwrap_or("");
        assert!(!css.contains("</style>"));
        assert!(!css.contains("<script>"));
        assert!(!css.contains("display: none"));
        assert!(!override_line.contains("background-color:"));
        assert!(!override_line.contains("color: #fff"));
        assert!(override_line.contains("border-color: #38bdf8 !important;"));
        assert!(override_line.contains("border-style: solid !important;"));
        assert!(override_line.contains("padding: 0px !important;"));
        assert!(!override_line.contains("border-radius:"));
        assert!(override_line.contains("opacity: 1 !important;"));
        assert!(override_line.contains("visibility: hidden !important;"));
        assert!(
            css.contains(r#"[data-testid="hover-target"] { outline: 2px solid #38bdf8 !important;"#)
        );
    }

    #[test]
    fn collect_headless_live_nodes_filters_untracked_and_prefers_input_value() {
        use crate::{column, input, render_tree, text};

        let dt = WebDevTools::new("Nodes", "{}");
        let view: crate::WebNode<()> = column(vec![
            text("untracked"),
            text("Save").test_id("save-label"),
            input("typed-value", "placeholder").test_id("search-box"),
        ]);
        let rendered = render_tree(&view, None);
        collect_headless_live_nodes(&rendered, dt.hub());

        let snap = dt.hub().live_nodes();
        assert_eq!(snap.frame_seq, 1);
        assert_eq!(snap.nodes.len(), 2);
        assert_eq!(snap.nodes[0].test_id.as_deref(), Some("save-label"));
        assert_eq!(snap.nodes[0].text.as_deref(), Some("Save"));
        assert_eq!(snap.nodes[1].test_id.as_deref(), Some("search-box"));
        assert_eq!(snap.nodes[1].text.as_deref(), Some("typed-value"));
    }

    #[test]
    fn build_devtools_css_is_empty_by_default_and_emits_overrides_highlights_and_explain() {
        let dt = WebDevTools::new("Web Test", "{}");
        assert!(dt.hub().has_live_poller());
        assert_eq!(dt.hub().engine(), "web");
        assert_eq!(build_devtools_css(dt.hub()), "");

        dt.hub()
            .apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
        dt.hub().apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#1".into(),
            patch: StyleOverride {
                bg: Some("#1e293b".into()),
                border_color: Some("#38bdf8".into()),
                border_width: Some(2.0),
                opacity: Some(0.8),
                ..Default::default()
            },
        });
        dt.hub().apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#1".into()),
        });

        let css = build_devtools_css(dt.hub());
        assert!(css.contains("outline: 1px solid rgba(56, 189, 248, 0.35)"));
        assert!(css.contains("[data-draki-node-id=\"page:Home#1\"]"));
        assert!(css.contains("background-color: #1e293b !important;"));
        assert!(css.contains("border-color: #38bdf8 !important;"));
        assert!(css.contains("border-width: 2px !important;"));
        assert!(css.contains("opacity: 0.8 !important;"));
        assert!(css.contains("outline: 2px solid #38bdf8 !important;"));

        dt.hub()
            .apply_command(DevToolsCommand::ClearStyleOverride { node_id: None });
        dt.hub()
            .apply_command(DevToolsCommand::SelectElement { node_id: None });
        dt.hub()
            .apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: false });
        assert_eq!(build_devtools_css(dt.hub()), "");
    }
}
