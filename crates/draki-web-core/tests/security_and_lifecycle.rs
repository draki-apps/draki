//! Security, sanitization, motion lifecycle, plugin routing, shortcut, and preview tests.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use draki_motion::{MotionConfig, MotionPose, TransitionDriver};
use draki_runtime::shortcut::{
    KeyCode, Shortcut, ShortcutBinding, ShortcutKeyEvent, ShortcutModifiers,
};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppCommand, BootContext, DrakiPlugin, EngineKind, PluginError,
    PluginEvent, SystemEvent, TargetPlatform, ThemeMode, WindowHandleRef,
};
use draki_web_core::preview::{build_preview_response, handle_preview_stream};
use draki_web_core::{
    WebAppBuilder, WebApplication, WebColor, WebEffect, WebError, WebEvent, WebEventListener,
    WebKeyEvent, WebLength, WebMotionManager, WebMotionSpec, WebNode, WebNodeKind, WebPointerEvent,
    WebSpacing, WebStyle, WebTestDriver, button, column, container, image, input, link, markdown,
    motion, pose_to_web_style, render_tree, svg, text, web_anchor, web_html,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum EventMsg {
    Item(&'static str),
    AsyncDone(usize),
    ShortcutTriggered(&'static str),
    ToggleSpinner,
    NavigateAndRetitle(&'static str, &'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemePreference {
    System,
    Explicit(ThemeMode),
}

struct SecurityLifecycleApp {
    route: String,
    full_url: String,
    theme_pref: ThemePreference,
    resolved_theme: ThemeMode,
    show_spinner: bool,
    log: Vec<String>,
    async_items: Vec<usize>,
    shortcut_hits: Vec<&'static str>,
    direct_shortcut_count: usize,
}

impl Default for SecurityLifecycleApp {
    fn default() -> Self {
        Self {
            route: "/initial".to_string(),
            full_url: "/initial".to_string(),
            theme_pref: ThemePreference::System,
            resolved_theme: ThemeMode::Dark,
            show_spinner: true,
            log: Vec::new(),
            async_items: Vec::new(),
            shortcut_hits: Vec::new(),
            direct_shortcut_count: 0,
        }
    }
}

impl WebApplication for SecurityLifecycleApp {
    type Message = EventMsg;

    fn title(&self) -> String {
        format!("App {}", self.full_url)
    }

    fn theme_mode(&self) -> ThemeMode {
        self.resolved_theme
    }

    fn pathname(&self) -> Option<&str> {
        Some(&self.route)
    }

    fn current_url(&self) -> Option<String> {
        Some(self.full_url.clone())
    }

    fn sync_system_theme(&mut self, mode: ThemeMode) -> WebEffect<Self::Message> {
        if self.theme_pref == ThemePreference::System {
            self.resolved_theme = mode;
        }
        WebEffect::None
    }

    fn on_shortcut_key(
        &mut self,
        event: ShortcutKeyEvent,
        focused_in_input: bool,
    ) -> Option<WebEffect<Self::Message>> {
        let palette = ShortcutBinding::new(
            ShortcutModifiers::NONE,
            true,
            KeyCode::KeyK,
            false,
            false,
        );
        let escape = ShortcutBinding::new(
            ShortcutModifiers::NONE,
            false,
            KeyCode::Escape,
            true,
            false,
        );
        let direct_save = ShortcutBinding::new(
            ShortcutModifiers::NONE,
            true,
            KeyCode::KeyS,
            true,
            false,
        );
        if palette.matches_event_for_platform(event, focused_in_input, TargetPlatform::Linux) {
            return Some(WebEffect::Message(EventMsg::ShortcutTriggered("palette")));
        }
        if escape.matches_event_for_platform(event, focused_in_input, TargetPlatform::Linux) {
            return Some(WebEffect::Message(EventMsg::ShortcutTriggered("escape")));
        }
        if direct_save.matches_event_for_platform(event, focused_in_input, TargetPlatform::Linux) {
            self.direct_shortcut_count += 1;
            return Some(WebEffect::None);
        }
        None
    }

    fn on_host_command(&mut self, cmd: AppCommand) -> WebEffect<Self::Message> {
        if let AppCommand::Navigate(loc) = cmd {
            self.route = loc.pathname.clone();
            self.full_url = loc.to_url();
        }
        WebEffect::None
    }

    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
        match msg {
            EventMsg::Item(label) => {
                self.log.push(label.to_string());
                WebEffect::None
            }
            EventMsg::AsyncDone(id) => {
                self.async_items.push(id);
                WebEffect::None
            }
            EventMsg::ShortcutTriggered(name) => {
                self.shortcut_hits.push(name);
                WebEffect::None
            }
            EventMsg::ToggleSpinner => {
                self.show_spinner = !self.show_spinner;
                WebEffect::None
            }
            EventMsg::NavigateAndRetitle(url, title) => WebEffect::Batch(vec![
                WebEffect::Navigate(url.to_string()),
                WebEffect::SetTitle(title.to_string()),
            ]),
        }
    }

    fn view(&self) -> WebNode<Self::Message> {
        let mut children = vec![
            text(format!("URL: {}", self.full_url)).test_id("url-label"),
            text(format!("DirectShortcuts: {}", self.direct_shortcut_count))
                .test_id("direct-shortcut-count"),
            container(text("Interactive Surface"))
                .test_id("multi-surface")
                .on_pointer_down_many(|ev| {
                    if ev.button == 0 {
                        vec![EventMsg::Item("pdown-1"), EventMsg::Item("pdown-2")]
                    } else {
                        Vec::new()
                    }
                })
                .on_pointer_move_many(|ev| {
                    if ev.x > 10.0 {
                        vec![EventMsg::Item("pmove-a"), EventMsg::Item("pmove-b")]
                    } else {
                        Vec::new()
                    }
                })
                .on_pointer_up_many(|ev| {
                    if ev.button == 0 {
                        vec![EventMsg::Item("pup-1")]
                    } else {
                        Vec::new()
                    }
                })
                .on_key_down_many(|ev| {
                    if ev.key == "Enter" {
                        vec![EventMsg::Item("key-1"), EventMsg::Item("key-2")]
                    } else {
                        Vec::new()
                    }
                }),
            container(text("Coexisting Surface"))
                .test_id("coexist-surface")
                .on_pointer_down(|_| EventMsg::Item("single-down"))
                .on_pointer_down_many(|_| {
                    vec![EventMsg::Item("many-down-1"), EventMsg::Item("many-down-2")]
                })
                .on_key_down(|_| EventMsg::Item("single-key"))
                .on_key_down_many(|_| vec![EventMsg::Item("many-key-1")]),
            button(text("Toggle Spinner"))
                .test_id("toggle-spinner")
                .on_click(EventMsg::ToggleSpinner),
        ];

        if self.show_spinner {
            let infinite_cfg = MotionConfig {
                initial: MotionPose {
                    rotate: 0.0,
                    ..MotionPose::IDENTITY
                },
                animate: MotionPose {
                    rotate: 360.0,
                    ..MotionPose::IDENTITY
                },
                driver: TransitionDriver::default(),
                repeat: -1,
                ..MotionConfig::default()
            };
            children.push(motion(
                WebMotionSpec::new("infinite-spinner", infinite_cfg, true),
                container(text("Loading")).test_id("spinner-body"),
            ));
        }

        column(children)
    }
}

struct EventCounter(Arc<Mutex<Vec<WebEvent>>>);

impl WebEventListener for EventCounter {
    fn on_web_event(&self, event: &WebEvent) {
        self.0
            .lock()
            .expect("event counter mutex poisoned")
            .push(event.clone());
    }
}

#[test]
fn url_sanitizer_blocks_dangerous_schemes_across_links_images_attrs_and_markdown() {
    let blocked_urls = [
        "javascript:alert(1)",
        "  \x01\tJaVa\nScRiPt\r:alert(1)",
        "java script:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "data:image/svg+xml;base64,PHN2ZyBvbmxvYWQ9YWxlcnQoMSk+PC9zdmc+",
        "blob:https://example.com/1234",
        "//evil.example/phish",
        "/\\evil.example/phish",
        "\\evil.example/phish",
    ];

    for bad in blocked_urls {
        let a_tree = render_tree::<EventMsg>(&web_anchor(bad, vec![text("go")]), None);
        assert!(
            a_tree.html.contains("href=\"#\""),
            "unsafe anchor URL `{bad}` must fall back to `#`, got: {}",
            a_tree.html
        );
        assert!(!a_tree.html.to_ascii_lowercase().contains("javascript:"));
        assert!(!a_tree.html.to_ascii_lowercase().contains("vbscript:"));
        assert!(!a_tree.html.to_ascii_lowercase().contains("data:"));

        // Direct `render.rs` `a[href]` fallback when bypassing `web_anchor()`/`link()`.
        let raw_anchor = web_html("a", vec![text("go")]).attr("href", bad);
        let raw_a_tree = render_tree::<EventMsg>(&raw_anchor, None);
        assert!(
            raw_a_tree.html.contains("href=\"#\""),
            "direct render.rs a[href] fallback failed for `{bad}`: {}",
            raw_a_tree.html
        );
        assert_eq!(
            raw_a_tree.elements[0].attrs.get("href").map(String::as_str),
            Some("#")
        );

        let link_tree = render_tree::<EventMsg>(&link(bad, text("go")), None);
        assert!(link_tree.html.contains("href=\"#\""));

        let img_tree = render_tree::<EventMsg>(&image(bad, "alt-text"), None);
        assert!(
            !img_tree.html.contains(" src="),
            "unsafe img src `{bad}` must be omitted, got: {}",
            img_tree.html
        );
        assert!(img_tree.html.contains("alt=\"alt-text\""));

        let direct_img = WebNode::<EventMsg>::from_kind(WebNodeKind::Image {
            src: bad.to_string(),
            alt: "direct".to_string(),
        });
        let direct_img_tree = render_tree(&direct_img, None);
        assert!(!direct_img_tree.html.contains(" src="));

        let form_node = web_html(
            "form",
            vec![web_html("button", vec![text("Send")]).attr("formaction", bad)],
        )
        .attr("action", bad)
        .attr("xlink:href", bad)
        .attr("background", bad)
        .attr("ping", bad);
        let form_tree = render_tree::<EventMsg>(&form_node, None);
        assert!(!form_tree.html.contains("action="));
        assert!(!form_tree.html.contains("formaction="));
        assert!(!form_tree.html.contains("xlink:href="));
        assert!(!form_tree.html.contains("background="));
        assert!(!form_tree.html.contains("ping="));
    }

    // `srcset` rejects comma-without-whitespace bypasses, invalid descriptors, and unsafe URLs.
    let invalid_srcsets = [
        "/a.png,javascript:alert(1)",
        "data:image/png;base64,iVBORw0KGgo=,javascript:alert(1)",
        "/a.png 1x\" onclick=alert(1)",
        "/a.png 1x, //evil.example/track.png 2x",
        "/a.png 1x 2x",
        "/a.png,",
    ];
    for bad_ss in invalid_srcsets {
        let rendered = render_tree::<EventMsg>(
            &image("https://cdn.example.com/a.png", "pic")
                .attr("src", "javascript:evil()")
                .attr("srcset", bad_ss),
            None,
        );
        assert!(rendered.html.contains("src=\"https://cdn.example.com/a.png\""));
        assert!(
            !rendered.html.contains("srcset="),
            "unsafe srcset `{bad_ss}` must be omitted, got: {}",
            rendered.html
        );
        assert_eq!(
            rendered.elements[0].attrs.get("src").map(String::as_str),
            Some("https://cdn.example.com/a.png")
        );
    }

    let valid_png = "data:image/png;base64,iVBORw0KGgo=";
    let good_srcset = render_tree::<EventMsg>(
        &image("https://cdn.example.com/a.png", "pic").attr(
            "srcset",
            format!(
                "{valid_png} 1x, /café.png 1.5x, 你好.png 2x, https://cdn.example.com/2x.png 800w"
            ),
        ),
        None,
    );
    assert!(good_srcset.html.contains(&format!(
        "srcset=\"{valid_png} 1x, /café.png 1.5x, 你好.png 2x, https://cdn.example.com/2x.png 800w\""
    )));

    // `ping` preserves valid multi-URL lists and drops mixed safe/unsafe lists.
    let good_ping = render_tree::<EventMsg>(
        &web_anchor("/target", vec![text("ok")]).attr("ping", "https://a.example/p /local/ping"),
        None,
    );
    assert!(good_ping.html.contains("ping=\"https://a.example/p /local/ping\""));
    let mixed_ping = render_tree::<EventMsg>(
        &web_anchor("/target", vec![text("ok")])
            .attr("ping", "https://a.example/p javascript:alert(1)"),
        None,
    );
    assert!(!mixed_ping.html.contains("ping="));

    // Non-Element nodes also sanitize RenderedElement.attrs (e.g. Input) and protect `extra`.
    let input_tree = render_tree::<EventMsg>(
        &input("val", "ph")
            .attr("onclick", "alert(1)")
            .attr("srcdoc", "<script>1</script>")
            .attr("type", "hidden"),
        None,
    );
    assert!(!input_tree.elements[0].attrs.contains_key("onclick"));
    assert!(!input_tree.elements[0].attrs.contains_key("srcdoc"));
    assert_eq!(
        input_tree.elements[0].attrs.get("type").map(String::as_str),
        Some("text")
    );

    // Safe relative and allowed-scheme URLs are preserved.
    let safe_urls = [
        "/settings?tab=security#keys",
        "./local/page",
        "../parent",
        "#section-2",
        "?q=rust",
        "docs/index.html",
        "https://draki.dev/guide",
        "http://localhost:3000/test",
        "mailto:team@draki.dev",
        "tel:+15550199",
    ];
    for good in safe_urls {
        let rendered = render_tree::<EventMsg>(&web_anchor(good, vec![text("ok")]), None);
        assert!(
            rendered.html.contains(&format!("href=\"{good}\"")),
            "safe URL `{good}` must be preserved, got: {}",
            rendered.html
        );
    }

    // Raster data:image/*;base64 is allowed ONLY on img[src], never on a[href] or with non-base64 chars.
    let img_ok = render_tree::<EventMsg>(&image(valid_png, "pixel"), None);
    assert!(img_ok.html.contains(&format!("src=\"{valid_png}\"")));

    let anchor_data = render_tree::<EventMsg>(&web_anchor(valid_png, vec![text("pic")]), None);
    assert!(anchor_data.html.contains("href=\"#\""));
    assert!(!anchor_data.html.contains("data:image/png"));

    let bad_b64_img = render_tree::<EventMsg>(
        &image("data:image/png;base64,iVBOR<script>", "bad"),
        None,
    );
    assert!(!bad_b64_img.html.contains(" src="));

    // Markdown links and images are sanitized.
    let md_source = "[Bad](javascript:alert(1))\n\n\
                     [Good](https://draki.dev)\n\n\
                     ![BadSvg](data:image/svg+xml;base64,PHN2Zz4=)\n\n\
                     ![GoodPng](data:image/png;base64,iVBORw0KGgo=)";
    let md_tree = render_tree::<EventMsg>(&markdown(md_source), None);
    assert!(!md_tree.html.contains("javascript:"));
    assert!(!md_tree.html.contains("image/svg+xml"));
    assert!(md_tree.html.contains("href=\"#\""));
    assert!(md_tree.html.contains("href=\"https://draki.dev\""));
    assert!(md_tree.html.contains(&format!("src=\"{valid_png}\"")));
}

#[test]
fn html_tag_attr_raw_html_and_svg_sanitization_strip_executable_content() {
    // Attribute sanitization blocks on*, spaced/control obfuscations, srcdoc, and managed collisions.
    let attr_node: WebNode<EventMsg> = web_html("div", vec![text("safe")])
        .id("real-id")
        .class("real-class")
        .style(WebStyle::new().gap(4.0))
        .attr("onclick", "alert(1)")
        .attr("OnMouseOver", "alert(2)")
        .attr("on click", "alert(3)")
        .attr("on\0focus", "alert(4)")
        .attr("srcdoc", "<script>alert(5)</script>")
        .attr("SRCDOC", "<script>alert(6)</script>")
        .attr("data-draki-id", "spoofed")
        .attr("id", "spoofed-id")
        .attr("class", "spoofed-class")
        .attr("style", "color:red")
        .attr("data-safe", "ok");
    let rendered = render_tree(&attr_node, None);
    assert!(rendered.html.contains("id=\"real-id\""));
    assert!(rendered.html.contains("class=\"real-class\""));
    assert!(rendered.html.contains("style=\"gap: 4px\""));
    assert!(rendered.html.contains("data-safe=\"ok\""));
    assert_eq!(rendered.elements[0].attrs.len(), 1);
    assert_eq!(
        rendered.elements[0].attrs.get("data-safe").map(String::as_str),
        Some("ok")
    );
    for forbidden in [
        "onclick",
        "onmouseover",
        "on click",
        "on\0focus",
        "onfocus",
        "alert(",
        "srcdoc",
        "spoofed",
        "color:red",
    ] {
        assert!(
            !rendered.html.to_ascii_lowercase().contains(forbidden),
            "forbidden token `{forbidden}` leaked into HTML: {}",
            rendered.html
        );
    }

    // Dangerous tags fall back to <div> for both web_html() and direct WebNodeKind construction.
    let dangerous_tags = [
        "script",
        "SCRIPT",
        "style",
        "iframe",
        "frame",
        "frameset",
        "object",
        "embed",
        "applet",
        "base",
        "meta",
        "link",
        "template",
        "noscript",
        "svg",
        "math",
        "foreignobject",
        "div onclick=alert(1)",
    ];
    for tag in dangerous_tags {
        let via_builder = render_tree::<EventMsg>(&web_html(tag, vec![text("x")]), None);
        assert!(
            via_builder.html.starts_with("<div "),
            "tag `{tag}` escaped: {}",
            via_builder.html
        );
        assert!(via_builder.html.ends_with("</div>"));

        let direct_el = WebNode::<EventMsg>::from_kind(WebNodeKind::Element {
            tag: tag.to_string(),
            children: vec![text("x")],
        });
        let via_direct = render_tree(&direct_el, None);
        assert!(
            via_direct.html.starts_with("<div "),
            "direct element `{tag}` escaped: {}",
            via_direct.html
        );
        assert_eq!(via_direct.elements[0].tag, "div");

        let direct_raw = WebNode::<EventMsg>::from_kind(WebNodeKind::RawHtml {
            tag: tag.to_string(),
            html: "<p>hello</p>".to_string(),
        });
        let via_raw = render_tree(&direct_raw, None);
        assert!(
            via_raw.html.starts_with("<div "),
            "raw html wrapper `{tag}` escaped: {}",
            via_raw.html
        );
        assert!(via_raw.html.contains("<p>hello</p>"));
    }

    // RawHtml preserves safe semantic markup while stripping executable payloads, RCDATA, and parser differentials.
    let raw_payload = concat!(
        "<!-- secret-comment -->",
        "<p class=\"lead\" onclick=\"alert(1)\" data-draki-id=\"dk-1\"><strong>hi</strong></p>",
        "<script>alert('xss')</script>",
        "<script/>alert('self-closing-script')</script>",
        "<style/>body{display:none}</style>",
        "<style>body{color:blue}</style/x><p>after-slash-style</p>",
        "<scr<script>ipt>alert('nested')</script>",
        "<iframe srcdoc=\"<script>alert(1)</script>\"><iframe>iframe-hidden</iframe><p>after-iframe</p>",
        "<template><template>tpl-inner</template>tpl-outer</template><p>after-template</p>",
        "<textarea><script>ta-xss</script></textarea><p>after-textarea</p>",
        "<frameset><frame src=\"evil.html\"></frameset>",
        "<svg><a title=\"</svg>\"><p>leaked-attr</p></svg>",
        "<svg><!--</svg>--><p>leaked-comment</p></svg>",
        "<object data=\"evil.swf\">obj</object><embed src=\"evil.swf\">",
        "<a href=\"&#106;avascript:alert(1)\">dec-entity</a>",
        "<a href=\"&#x6a;avascript:alert(1)\">hex-entity</a>",
        "<a href=\"&#106avascript:alert(1)\">nosemi-entity</a>",
        "<a href=\"javascript&colon;alert(1)\">named-entity</a>",
        "<a href=\"https://draki.dev\" ping=\"//evil.example/p\">valid-link</a>",
        "<form action=\"javascript:alert(1)\"><button formaction=\"vbscript:x\">Go</button></form>",
        "<img src=javascript:alert(1) alt=unquoted-bad>",
        "<img/src=\"data:image/png;base64,iVBORw0KGgo=\"/onerror=\"alert(1)\" srcset=\"/a.png,javascript:alert(1)\" alt=\"ok\">",
        "<div srcdoc=\"bad\" style=\"color: red; background: url(javascript:alert(1))\">styled</div>",
        "<p>keep-before-eof</p><img src=\"x\" onerror=\"alert(9)\"",
    );
    let raw_node = WebNode::<EventMsg>::from_kind(WebNodeKind::RawHtml {
        tag: "section".to_string(),
        html: raw_payload.to_string(),
    });
    let raw_rendered = render_tree(&raw_node, None);
    assert!(raw_rendered.html.starts_with("<section "));
    assert!(raw_rendered.html.contains("<p class=\"lead\"><strong>hi</strong></p>"));
    assert!(raw_rendered.html.contains("<p>after-slash-style</p>"));
    assert!(raw_rendered.html.contains("<p>after-iframe</p>"));
    assert!(raw_rendered.html.contains("<p>after-template</p>"));
    assert!(raw_rendered.html.contains("<p>after-textarea</p>"));
    assert!(raw_rendered.html.contains("<a>dec-entity</a>"));
    assert!(raw_rendered.html.contains("<a>hex-entity</a>"));
    assert!(raw_rendered.html.contains("<a>nosemi-entity</a>"));
    assert!(raw_rendered.html.contains("<a>named-entity</a>"));
    assert!(raw_rendered.html.contains("<a href=\"https://draki.dev\">valid-link</a>"));
    assert!(raw_rendered.html.contains("<form><button>Go</button></form>"));
    assert!(raw_rendered.html.contains("<img alt=\"unquoted-bad\">"));
    assert!(raw_rendered.html.contains("src=\"data:image/png;base64,iVBORw0KGgo=\""));
    assert!(raw_rendered.html.contains("<div style=\"color: red\">styled</div>"));
    assert!(raw_rendered.html.contains("<p>keep-before-eof</p>"));
    for forbidden in [
        "secret-comment",
        "<script",
        "<style",
        "<iframe",
        "<frame",
        "<textarea",
        "<template",
        "<object",
        "<embed",
        "onclick",
        "onerror",
        "srcdoc",
        "srcset",
        "ping=",
        "javascript:",
        "vbscript:",
        "alert('xss')",
        "alert('self-closing-script')",
        "body{display:none}",
        "body{color:blue}",
        "alert('nested')",
        "iframe-hidden",
        "tpl-inner",
        "tpl-outer",
        "ta-xss",
        "leaked-attr",
        "leaked-comment",
        "alert(9)",
        "data-draki-id=\"dk-1\"><strong>",
    ] {
        assert!(
            !raw_rendered
                .html
                .to_ascii_lowercase()
                .contains(&forbidden.to_ascii_lowercase()),
            "RawHtml leaked `{forbidden}`: {}",
            raw_rendered.html
        );
    }

    // Svg preserves valid SVG primitives and local url(#...) while stripping executable tags,
    // unwrapped <title>/<desc>, events, unsafe hrefs, and external/script presentation url(...).
    let svg_payload = concat!(
        "<title>unwrapped-title</title><desc>unwrapped-desc</desc>",
        "<svg viewBox=\"0 0 24 24\" onload=\"alert(1)\">",
        "<title>ok-title</title><desc>ok-desc</desc>",
        "<defs><clipPath id=\"c\"><rect x=\"0\" y=\"0\" width=\"24\" height=\"24\"/></clipPath></defs>",
        "<g clip-path=\"url(#c)\" fill=\"url(#grad)\" filter=\"url(https://evil.example/f.svg#x)\" mask=\"url(data:image/svg+xml;base64,PHN2Zz4=)\">",
        "<path d=\"M0 0L10 10\" stroke=\"currentColor\" fill=\"url(javascript:alert(1))\" clip-path=\"url(#unclosed\" onmouseover=\"evil()\"/>",
        "<circle cx=\"5\" cy=\"5\" r=\"4\"/>",
        "<line x1=\"0\" y1=\"0\" x2=\"10\" y2=\"10\"/>",
        "<text x=\"2\" y=\"10\">Icon</text>",
        "<use href=\"#c\"/>",
        "<use href=\"https://evil.example/sprite.svg#a\"/>",
        "</g>",
        "<script>alert(1)</script>",
        "<foreignObject><div onclick=\"alert(1)\">nope</div></foreignObject>",
        "<iframe src=\"https://evil.example\"></iframe>",
        "<style>path{fill:red}</style>",
        "<a href=\"javascript:alert(1)\" xlink:href=\"data:text/html,<script>1</script>\"><rect width=\"4\" height=\"4\"/></a>",
        "<a xlink:href=\"vbscript:msgbox(1)\"><circle cx=\"1\" cy=\"1\" r=\"1\"/></a>",
        "</svg>",
    );
    let svg_rendered = render_tree::<EventMsg>(&svg(svg_payload), None);
    assert!(svg_rendered.html.contains("<svg viewBox=\"0 0 24 24\">"));
    assert!(svg_rendered.html.contains("<title>ok-title</title><desc>ok-desc</desc>"));
    assert!(svg_rendered.html.contains("<clipPath id=\"c\">"));
    assert!(svg_rendered.html.contains("<g clip-path=\"url(#c)\" fill=\"url(#grad)\">"));
    assert!(svg_rendered.html.contains("<path d=\"M0 0L10 10\" stroke=\"currentColor\"/>"));
    assert!(svg_rendered.html.contains("<circle cx=\"5\" cy=\"5\" r=\"4\"/>"));
    assert!(svg_rendered.html.contains("<line x1=\"0\" y1=\"0\" x2=\"10\" y2=\"10\"/>"));
    assert!(svg_rendered.html.contains("<text x=\"2\" y=\"10\">Icon</text>"));
    assert!(svg_rendered.html.contains("<use href=\"#c\"/>"));
    assert!(svg_rendered.html.contains("<use/>"));
    assert!(svg_rendered.html.contains("<a><rect width=\"4\" height=\"4\"/></a>"));
    assert!(svg_rendered.html.contains("<a><circle cx=\"1\" cy=\"1\" r=\"1\"/></a>"));
    for forbidden in [
        "unwrapped-title",
        "unwrapped-desc",
        "<script",
        "<foreignobject",
        "<iframe",
        "<style",
        "onload",
        "onmouseover",
        "javascript:",
        "vbscript:",
        "data:text/html",
        "sprite.svg",
        "f.svg",
        "unclosed",
        "alert(1)",
        "nope",
        "fill:red",
    ] {
        assert!(
            !svg_rendered.html.to_ascii_lowercase().contains(forbidden),
            "Svg leaked `{forbidden}`: {}",
            svg_rendered.html
        );
    }
}

#[test]
fn css_sanitizer_blocks_injection_and_guards_non_finite_floats() {
    let style = WebStyle::new()
        .custom_prop("border-left", "2px solid #2563eb")
        .custom_prop("--brand_1", "rgba(15, 23, 42, 0.9)")
        .custom_prop("--", "1")
        .custom_prop("123invalid", "red")
        .custom_prop("-webkit-bad", "red")
        .custom_prop("bad name", "red")
        .custom_prop("color;evil", "red")
        .custom_prop("color", "red; background: blue")
        .custom_prop("outline", "1px solid red } body { display: none")
        .custom_prop("content", "a\nb")
        .custom_prop("caret-color", "red\rblue")
        .custom_prop("accent-color", "red /* comment */")
        .custom_prop("fill", "</style><script>alert(1)</script>")
        .custom_prop("width", "EXPRESSION (alert(1))")
        .custom_prop("height", "\\65xpression(alert(1))")
        .custom_prop("min-width", "e\\xpression(alert(1))")
        .bg_css("url( '  JaVaScRiPt:alert(1)' )")
        .custom_prop("background-clip", "\\75rl(javascript:alert(1))")
        .custom_prop("border-image", "u\\rl(javascript:alert(1))")
        .custom_prop("shape-outside", "image-set(\"javascript:alert(1)\" 1x)")
        .custom_prop("mask", "-webkit-image-set(\"javascript:alert(1)\" 1x)")
        .custom_prop("mask-clip", "-moz-image-set(\"javascript:alert(1)\" 1x)")
        .custom_prop("mask-origin", "-o-image-set(\"javascript:alert(1)\" 1x)")
        .custom_prop("mask-repeat", "image(\"javascript:alert(1)\")")
        .custom_prop("mask-size", "src(\"javascript:alert(1)\")")
        .custom_prop(
            "mask-border",
            "url(https://ok.example/a.png), url(javascript:alert(1))",
        )
        .custom_prop("mask-position", "url(https://ok.example/unclosed")
        .custom_prop("list-style-image", "url(\"vbscript:msgbox(1)\")")
        .custom_prop("mask-image", "url(data:text/html,<script>1</script>)")
        .custom_prop("cursor", "url(\\6a avascript:alert(1)), auto")
        .custom_prop("background-image", "url(https://cdn.example.com/bg.png)");

    let decls = style.to_css_declarations();
    assert_eq!(
        decls,
        vec![
            ("--brand_1".to_string(), "rgba(15, 23, 42, 0.9)".to_string()),
            (
                "background-image".to_string(),
                "url(https://cdn.example.com/bg.png)".to_string()
            ),
            ("border-left".to_string(), "2px solid #2563eb".to_string()),
        ]
    );

    // Non-finite floats serialize to finite CSS tokens without NaN or inf.
    assert_eq!(WebLength::Px(f32::NAN).to_css(), "0");
    assert_eq!(WebLength::Percent(f32::INFINITY).to_css(), "0%");
    assert_eq!(WebLength::Rem(f32::NEG_INFINITY).to_css(), "0rem");
    assert_eq!(WebSpacing::all(f32::NAN).to_css(), "0");
    assert_eq!(
        WebColor::rgba(10, 20, 30, f32::NAN).to_css(),
        "rgba(10, 20, 30, 0.000)"
    );
    assert_eq!(
        WebColor::rgba(10, 20, 30, f32::INFINITY).to_css(),
        "rgba(10, 20, 30, 0.000)"
    );
    assert_eq!(
        WebColor::from_f32(f32::NAN, 1.0, f32::NEG_INFINITY, f32::NAN).to_css(),
        "rgba(0, 255, 0, 0.000)"
    );

    let non_finite_style = WebStyle::new()
        .opacity(f32::NAN)
        .gap(f32::INFINITY)
        .flex_grow(f32::NEG_INFINITY);
    let inline = non_finite_style.to_inline_css();
    assert!(!inline.contains("NaN"));
    assert!(!inline.contains("inf"));
    assert!(inline.contains("opacity: 0"));
    assert!(inline.contains("gap: 0"));
    assert!(inline.contains("flex-grow: 0"));

    let mixed_pose = pose_to_web_style(MotionPose {
        x: 12.0,
        y: f32::NAN,
        scale_x: f32::INFINITY,
        scale_y: 2.0,
        opacity: f32::NEG_INFINITY,
        width: Some(f32::NAN),
        height: Some(40.0),
        ..MotionPose::IDENTITY
    });
    let pose_css = mixed_pose.to_inline_css();
    assert!(!pose_css.contains("NaN"));
    assert!(!pose_css.contains("inf"));
    assert!(pose_css.contains("translate3d(12.00px, 0.00px, 0)"));
    assert!(pose_css.contains("scale(1.0000, 2.0000)"));
    assert!(pose_css.contains("height: 40px"));
    assert!(!pose_css.contains("width:"));
    assert!(!pose_css.contains("opacity:"));
}

#[test]
fn motion_manager_prunes_unmounted_entries_and_tick_renders_only_when_needed() {
    let mut driver = WebTestDriver::mount(SecurityLifecycleApp::default()).expect("mount driver");
    assert!(driver.find_by_test_id("spinner-body").is_some());
    assert!(driver.has_active_animations());
    assert!(driver.tick(1.0 / 60.0));
    assert!(driver.has_active_animations());

    // Removing the infinite-repeat <Motion> node from view() prunes it on the next render.
    assert!(driver.click("toggle-spinner"));
    assert!(driver.find_by_test_id("spinner-body").is_none());
    assert!(
        !driver.has_active_animations(),
        "unmounted infinite motion must be pruned immediately"
    );
    assert!(!driver.tick(1.0 / 60.0));

    // Idle tick with no animations and no queued commands must not trigger spurious renders,
    // while an idle tick that pumps a queued host command MUST render.
    let idle_events = Arc::new(Mutex::new(Vec::new()));
    let mut idle_driver = WebAppBuilder::new(SecurityLifecycleApp {
        show_spinner: false,
        ..Default::default()
    })
    .target_platform(TargetPlatform::Wasm)
    .add_web_listener(Arc::new(EventCounter(Arc::clone(&idle_events))))
    .into_driver()
    .expect("mount idle driver");
    let count_renders = |ev: &Arc<Mutex<Vec<WebEvent>>>| {
        ev.lock()
            .expect("lock")
            .iter()
            .filter(|e| matches!(e, WebEvent::Rendered { .. }))
            .count()
    };

    let renders_before_idle_tick = count_renders(&idle_events);
    assert!(!idle_driver.tick(1.0 / 60.0));
    assert_eq!(
        count_renders(&idle_events),
        renders_before_idle_tick,
        "idle tick must not emit spurious Rendered events"
    );

    idle_driver
        .handle()
        .expect("handle")
        .navigate("/pumped-by-tick")
        .expect("queue navigate");
    assert!(!idle_driver.tick(1.0 / 60.0));
    assert_eq!(count_renders(&idle_events), renders_before_idle_tick + 1);
    assert_eq!(
        idle_driver.current_url().as_deref(),
        Some("/pumped-by-tick")
    );

    // Final settling tick (`had_active && !active`) must still render the settled pose.
    struct OneShotTweenApp;
    impl WebApplication for OneShotTweenApp {
        type Message = ();
        fn title(&self) -> String {
            "Tween".to_string()
        }
        fn update(&mut self, _: ()) -> WebEffect<()> {
            WebEffect::None
        }
        fn view(&self) -> WebNode<()> {
            let cfg = MotionConfig {
                initial: MotionPose {
                    x: 100.0,
                    ..MotionPose::IDENTITY
                },
                animate: MotionPose::IDENTITY,
                driver: TransitionDriver::Tween {
                    duration: 0.1,
                    curve: &draki_motion::LINEAR_CURVE,
                },
                ..MotionConfig::default()
            };
            motion(WebMotionSpec::new("slide", cfg, true), text("box"))
        }
    }
    let tween_events = Arc::new(Mutex::new(Vec::new()));
    let mut tween_driver = WebAppBuilder::new(OneShotTweenApp)
        .target_platform(TargetPlatform::Wasm)
        .add_web_listener(Arc::new(EventCounter(Arc::clone(&tween_events))))
        .into_driver()
        .expect("mount tween driver");
    assert!(tween_driver.html().contains("translate3d(100.00px, 0.00px, 0)"));
    assert!(tween_driver.has_active_animations());
    let renders_before_settle = count_renders(&tween_events);
    // Single tick past duration settles the animation (`had_active == true`, `active == false`).
    assert!(!tween_driver.tick(0.2));
    assert_eq!(count_renders(&tween_events), renders_before_settle + 1);
    assert!(
        !tween_driver.html().contains("translate3d("),
        "final settling tick must render the settled identity pose, got: {}",
        tween_driver.html()
    );

    // Direct WebMotionManager pruning preserves surviving entry animation progress.
    let mut mgr = WebMotionManager::new();
    let cfg = MotionConfig {
        initial: MotionPose {
            x: 100.0,
            ..MotionPose::IDENTITY
        },
        animate: MotionPose::IDENTITY,
        driver: TransitionDriver::Tween {
            duration: 1.0,
            curve: &draki_motion::LINEAR_CURVE,
        },
        ..MotionConfig::default()
    };
    let batch_one = column(
        (0..10)
            .map(|i| {
                motion(
                    WebMotionSpec::new(format!("item-{i}"), cfg, true),
                    text(format!("{i}")),
                )
            })
            .collect(),
    );
    let _ = render_tree::<EventMsg>(&batch_one, Some(&mut mgr));
    assert_eq!(mgr.len(), 10);
    assert!(mgr.tick(0.5)); // item-0 advances halfway to x=50

    let batch_two = column(vec![
        motion(WebMotionSpec::new("item-0", cfg, true), text("0")),
        motion(WebMotionSpec::new("item-99", cfg, true), text("99")),
    ]);
    let rendered_two = render_tree::<EventMsg>(&batch_two, Some(&mut mgr));
    assert_eq!(mgr.len(), 2);
    assert!(
        rendered_two.html.contains("translate3d(50.00px, 0.00px, 0)"),
        "surviving item-0 must keep mid-animation progress: {}",
        rendered_two.html
    );
    assert!(
        rendered_two.html.contains("translate3d(100.00px, 0.00px, 0)"),
        "newly mounted item-99 must start at initial x=100: {}",
        rendered_two.html
    );

    let empty_tree = column(Vec::<WebNode<EventMsg>>::new());
    let _ = render_tree(&empty_tree, Some(&mut mgr));
    assert!(mgr.is_empty());
    assert!(!mgr.has_active_animations());
}

#[test]
fn mount_rolls_back_booted_plugins_when_window_ready_fails() {
    struct RollbackProbePlugin {
        boot_calls: Arc<AtomicUsize>,
        shutdown_calls: Arc<AtomicUsize>,
    }

    impl DrakiPlugin for RollbackProbePlugin {
        fn name(&self) -> &'static str {
            "rollback-probe"
        }

        fn supported_targets(&self) -> &'static [TargetPlatform] {
            ALL_TARGETS
        }

        fn supported_engines(&self) -> &'static [EngineKind] {
            ALL_ENGINES
        }

        fn on_boot(&mut self, _ctx: &BootContext) -> Result<(), PluginError> {
            self.boot_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn on_window_ready(
            &mut self,
            _ctx: &BootContext,
            _window: &WindowHandleRef<'_>,
        ) -> Result<(), PluginError> {
            Err(PluginError::InitFailed {
                plugin: "rollback-probe",
                message: "simulated window ready failure".to_string(),
            })
        }

        fn on_shutdown(&mut self, _ctx: &BootContext) {
            self.shutdown_calls.fetch_add(1, Ordering::SeqCst);
        }
    }

    let boots = Arc::new(AtomicUsize::new(0));
    let shutdowns = Arc::new(AtomicUsize::new(0));
    let err = WebAppBuilder::new(SecurityLifecycleApp::default())
        .target_platform(TargetPlatform::Wasm)
        .plugin(RollbackProbePlugin {
            boot_calls: Arc::clone(&boots),
            shutdown_calls: Arc::clone(&shutdowns),
        })
        .into_driver()
        .err()
        .expect("mount must fail when on_window_ready returns Err");

    assert!(matches!(
        err,
        WebError::Lifecycle(PluginError::InitFailed {
            plugin: "rollback-probe",
            ..
        })
    ));
    assert_eq!(boots.load(Ordering::SeqCst), 1);
    assert_eq!(
        shutdowns.load(Ordering::SeqCst),
        1,
        "booted plugins must be rolled back via shutdown() when notify_window_ready fails"
    );
}

#[test]
fn poisoned_lifecycle_mutex_does_not_double_panic_or_emit_unmounted_on_drop() {
    struct PoisoningPlugin;
    impl DrakiPlugin for PoisoningPlugin {
        fn name(&self) -> &'static str {
            "poisoner"
        }

        fn supported_targets(&self) -> &'static [TargetPlatform] {
            ALL_TARGETS
        }

        fn supported_engines(&self) -> &'static [EngineKind] {
            ALL_ENGINES
        }

        fn on_event(&mut self, _ctx: &BootContext, event: &SystemEvent) {
            if let SystemEvent::Plugin(pe) = event
                && pe.kind == "explode"
            {
                panic!("intentional plugin panic to poison lifecycle mutex");
            }
        }
    }

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_clone = Arc::clone(&recorded);

    let unwind_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let mut driver = WebAppBuilder::new(SecurityLifecycleApp::default())
            .target_platform(TargetPlatform::Wasm)
            .plugin(PoisoningPlugin)
            .add_web_listener(Arc::new(EventCounter(recorded_clone)))
            .into_driver()
            .expect("mount driver");

        let handle = driver.handle().expect("handle");
        handle
            .emit_plugin_event("poisoner", "explode", "boom")
            .expect("emit explode event");
        // This panics while AppLifecycle's mutex is locked; unwinding then drops `driver`.
        driver.pump();
    }));

    let payload = unwind_result
        .expect_err("intentional panic must unwind cleanly without aborting during Drop");
    let msg = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("");
    assert!(
        msg.contains("intentional plugin panic to poison lifecycle mutex"),
        "unexpected panic payload: {msg}"
    );
    let events = recorded.lock().expect("recorded lock");
    assert!(
        !events.iter().any(|e| matches!(e, WebEvent::Unmounted)),
        "poisoned Drop teardown during unwinding must NOT emit Unmounted on corrupted state"
    );
}

#[test]
fn pending_plugin_results_are_bounded_isolated_and_kind_filtered() {
    struct PluginQueueApp {
        replies: Vec<(usize, String)>,
        forwarded_events: Vec<(String, String, String)>,
    }

    #[derive(Clone)]
    enum QueueMsg {
        SendRequest(&'static str, usize),
        GotReply(usize, Option<String>),
    }

    impl WebApplication for PluginQueueApp {
        type Message = QueueMsg;

        fn title(&self) -> String {
            "Queue".to_string()
        }

        fn view(&self) -> WebNode<Self::Message> {
            text("queue")
        }

        fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
            match msg {
                QueueMsg::SendRequest(plugin, tag) => WebEffect::PluginEffect {
                    event: PluginEvent::new(plugin, "get", format!("k{tag}")),
                    on_result: Some(Box::new(move |val| QueueMsg::GotReply(tag, val))),
                },
                QueueMsg::GotReply(tag, val) => {
                    self.replies.push((tag, val.unwrap_or_default()));
                    WebEffect::None
                }
            }
        }

        fn on_host_command(&mut self, cmd: AppCommand) -> WebEffect<Self::Message> {
            if let AppCommand::Plugin(pe) = cmd {
                self.forwarded_events
                    .push((pe.plugin, pe.kind, pe.payload));
            }
            WebEffect::None
        }
    }

    let mut q_driver = WebAppBuilder::new(PluginQueueApp {
        replies: Vec::new(),
        forwarded_events: Vec::new(),
    })
    .target_platform(TargetPlatform::Wasm)
    .event_capacity(2)
    .into_driver()
    .expect("mount queue driver");

    for tag in 1..=4 {
        q_driver.dispatch(QueueMsg::SendRequest("store", tag));
    }

    let handle = q_driver.handle().expect("handle");
    // Outbound notifications from same plugin & explicit replies from another plugin must NOT hijack "store" callbacks.
    for (plugin, kind, payload) in [
        ("store", "opened", "notif-opened"),
        ("store", "focused", "notif-focused"),
        ("store", "notice", "notif-notice"),
        ("store", "locale_changed", "notif-locale"),
        ("store", "missing_key", "notif-missing"),
        ("other", "result", "other-plugin-reply"),
    ] {
        handle
            .emit_plugin_event(plugin, kind, payload)
            .expect("emit notification");
        q_driver.pump();
    }

    assert!(
        q_driver.app().replies.is_empty(),
        "outbound notifications and cross-plugin replies must not hijack pending callbacks"
    );
    assert_eq!(q_driver.app().forwarded_events.len(), 6);
    assert_eq!(q_driver.app().forwarded_events[0].1, "opened");
    assert_eq!(q_driver.app().forwarded_events[5].0, "other");

    // Explicit reply kinds (`*_result`, `pong`, `result`) consume remaining callbacks (3 and 4 only).
    handle
        .emit_plugin_event("store", "get_result", "val-3")
        .expect("emit get_result");
    handle
        .emit_plugin_event("store", "pong", "val-4")
        .expect("emit pong");
    q_driver.pump();
    handle
        .emit_plugin_event("store", "result", "extra-unmatched")
        .expect("emit extra result");
    q_driver.pump();

    assert_eq!(
        q_driver.app().replies,
        vec![(3, "val-3".to_string()), (4, "val-4".to_string())],
        "bounded capacity 2 must evict callbacks 1 & 2 and resolve 3 & 4"
    );
    assert_eq!(q_driver.app().forwarded_events.last().unwrap().1, "result");

    // `event_capacity(0)` clamps cleanly to 1.
    let mut cap_zero_driver = WebAppBuilder::new(PluginQueueApp {
        replies: Vec::new(),
        forwarded_events: Vec::new(),
    })
    .target_platform(TargetPlatform::Wasm)
    .event_capacity(0)
    .into_driver()
    .expect("mount cap-zero driver");
    cap_zero_driver.dispatch(QueueMsg::SendRequest("store", 10));
    cap_zero_driver.dispatch(QueueMsg::SendRequest("store", 11));
    cap_zero_driver
        .handle()
        .expect("handle")
        .emit_plugin_event("store", "result", "only-latest")
        .expect("emit");
    cap_zero_driver.pump();
    assert_eq!(
        cap_zero_driver.app().replies,
        vec![(11, "only-latest".to_string())]
    );
}

#[test]
fn current_url_system_theme_multi_handlers_shortcuts_and_set_title_behave_cleanly() {
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let app = SecurityLifecycleApp {
        show_spinner: false,
        ..Default::default()
    };

    let mut driver = WebAppBuilder::new(app)
        .target_platform(TargetPlatform::Wasm)
        .add_web_listener(Arc::new(EventCounter(Arc::clone(&recorded))))
        .into_driver()
        .expect("mount driver");

    // current_url preserves query + hash across navigate().
    driver.navigate("/search?q=rust#top");
    assert_eq!(driver.current_url().as_deref(), Some("/search?q=rust#top"));
    assert_eq!(driver.app().pathname(), Some("/search"));
    {
        let events = recorded.lock().expect("lock");
        assert!(events
            .iter()
            .any(|e| matches!(e, WebEvent::Navigated(u) if u == "/search?q=rust#top")));
    }

    // sync_system_theme updates ThemePreference::System without clobbering preference.
    driver.sync_system_theme(ThemeMode::Light);
    assert_eq!(driver.app().theme_pref, ThemePreference::System);
    assert_eq!(driver.app().theme_mode(), ThemeMode::Light);
    assert!(driver.document_html().contains("data-theme=\"light\""));

    // Explicit user preference is NOT clobbered and avoids redundant render.
    driver.app_mut().theme_pref = ThemePreference::Explicit(ThemeMode::Dark);
    driver.app_mut().resolved_theme = ThemeMode::Dark;
    let count_renders = |ev: &Arc<Mutex<Vec<WebEvent>>>| {
        ev.lock()
            .expect("lock")
            .iter()
            .filter(|e| matches!(e, WebEvent::Rendered { .. }))
            .count()
    };
    let renders_before = count_renders(&recorded);
    driver.sync_system_theme(ThemeMode::Light);
    assert_eq!(driver.app().theme_mode(), ThemeMode::Dark);
    assert_eq!(
        count_renders(&recorded),
        renders_before,
        "unchanged sync_system_theme must not force a redundant render"
    );

    // on_*_many returning Vec::new() dispatches 0 messages and skips re-render.
    let renders_before_noop = count_renders(&recorded);
    assert!(!driver.pointer_down(
        "multi-surface",
        WebPointerEvent {
            x: 0.0,
            y: 0.0,
            button: 2,
        }
    ));
    assert!(!driver.pointer_move(
        "multi-surface",
        WebPointerEvent {
            x: 5.0,
            y: 0.0,
            button: 0,
        }
    ));
    assert!(!driver.pointer_up(
        "multi-surface",
        WebPointerEvent {
            x: 0.0,
            y: 0.0,
            button: 2,
        }
    ));
    assert!(!driver.key_down(
        "multi-surface",
        WebKeyEvent {
            key: "a".to_string(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }
    ));
    assert!(driver.app().log.is_empty());
    assert_eq!(
        count_renders(&recorded),
        renders_before_noop,
        "0-message on_*_many callbacks must skip re-rendering"
    );

    // on_*_many returning multiple messages dispatches all in order with 1 render per event.
    assert!(driver.pointer_down(
        "multi-surface",
        WebPointerEvent {
            x: 1.0,
            y: 2.0,
            button: 0,
        }
    ));
    assert!(driver.pointer_move(
        "multi-surface",
        WebPointerEvent {
            x: 20.0,
            y: 2.0,
            button: 0,
        }
    ));
    assert!(driver.pointer_up(
        "multi-surface",
        WebPointerEvent {
            x: 20.0,
            y: 2.0,
            button: 0,
        }
    ));
    assert!(driver.key_down(
        "multi-surface",
        WebKeyEvent {
            key: "Enter".to_string(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }
    ));
    // Single + many coexistence dispatches single followed by many in order with 1 render each.
    assert!(driver.pointer_down(
        "coexist-surface",
        WebPointerEvent {
            x: 0.0,
            y: 0.0,
            button: 0,
        }
    ));
    assert!(driver.key_down(
        "coexist-surface",
        WebKeyEvent {
            key: "x".to_string(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }
    ));
    assert_eq!(
        driver.app().log,
        vec![
            "pdown-1",
            "pdown-2",
            "pmove-a",
            "pmove-b",
            "pup-1",
            "key-1",
            "key-2",
            "single-down",
            "many-down-1",
            "many-down-2",
            "single-key",
            "many-key-1",
        ]
    );
    assert_eq!(count_renders(&recorded), renders_before_noop + 6);

    // WebNode::map preserves all 4 *_many handlers.
    let mapped = container(text("mapped"))
        .on_pointer_down_many(|_| vec![1usize, 2])
        .on_pointer_move_many(|_| vec![3usize])
        .on_pointer_up_many(|_| vec![4usize, 5])
        .on_key_down_many(|_| vec![6usize])
        .map(EventMsg::AsyncDone);
    let mapped_tree = render_tree(&mapped, None);
    let handlers = mapped_tree.handlers.values().next().expect("mapped handlers");
    let ptr = WebPointerEvent {
        x: 0.0,
        y: 0.0,
        button: 0,
    };
    let key = WebKeyEvent {
        key: "k".to_string(),
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };
    assert_eq!(
        (handlers.on_pointer_down_many.as_ref().unwrap())(ptr),
        vec![EventMsg::AsyncDone(1), EventMsg::AsyncDone(2)]
    );
    assert_eq!(
        (handlers.on_pointer_move_many.as_ref().unwrap())(ptr),
        vec![EventMsg::AsyncDone(3)]
    );
    assert_eq!(
        (handlers.on_pointer_up_many.as_ref().unwrap())(ptr),
        vec![EventMsg::AsyncDone(4), EventMsg::AsyncDone(5)]
    );
    assert_eq!(
        (handlers.on_key_down_many.as_ref().unwrap())(key),
        vec![EventMsg::AsyncDone(6)]
    );

    // App shortcut_key distinguishes None (unhandled) vs Some(WebEffect::None) (handled direct mutation)
    // vs Some(WebEffect::Message(...)).
    let ctrl_k = ShortcutKeyEvent::new(
        Shortcut::new(ShortcutModifiers::CONTROL, KeyCode::KeyK),
        false,
        false,
    );
    let esc = ShortcutKeyEvent::new(
        Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape),
        false,
        false,
    );
    let ctrl_s = ShortcutKeyEvent::new(
        Shortcut::new(ShortcutModifiers::CONTROL, KeyCode::KeyS),
        false,
        false,
    );
    let unbound = ShortcutKeyEvent::new(
        Shortcut::new(ShortcutModifiers::CONTROL, KeyCode::KeyZ),
        false,
        false,
    );

    let renders_before_shortcut = count_renders(&recorded);
    assert!(!driver.shortcut_key(unbound, false));
    assert!(!driver.shortcut_key(ctrl_k, true));
    assert_eq!(count_renders(&recorded), renders_before_shortcut);

    assert!(driver.shortcut_key(ctrl_k, false));
    assert!(driver.shortcut_key(esc, true));
    assert!(driver.shortcut_key(ctrl_s, true));
    assert_eq!(driver.app().shortcut_hits, vec!["palette", "escape"]);
    assert_eq!(driver.app().direct_shortcut_count, 1);
    assert!(driver.text_content().contains("DirectShortcuts: 1"));
    assert_eq!(count_renders(&recorded), renders_before_shortcut + 3);

    // WebEffect::SetTitle survives dispatch's render() without being clobbered by app.title(),
    // emits exactly one TitleChanged, and yields again when a later navigation changes app.title().
    let title_events_before = recorded
        .lock()
        .expect("lock")
        .iter()
        .filter(|e| matches!(e, WebEvent::TitleChanged(_)))
        .count();
    driver.dispatch(EventMsg::NavigateAndRetitle(
        "/billing?plan=pro#invoices",
        "Billing Override",
    ));
    assert_eq!(
        driver.current_url().as_deref(),
        Some("/billing?plan=pro#invoices")
    );
    assert_eq!(driver.title(), "Billing Override");
    assert!(driver
        .document_html()
        .contains("<title>Billing Override</title>"));
    let new_title_events: Vec<String> = recorded
        .lock()
        .expect("lock")
        .iter()
        .filter_map(|e| match e {
            WebEvent::TitleChanged(t) => Some(t.clone()),
            _ => None,
        })
        .skip(title_events_before)
        .collect();
    assert_eq!(new_title_events, vec!["Billing Override".to_string()]);

    driver.navigate("/next");
    assert_eq!(driver.title(), "App /next");
    assert!(driver.document_html().contains("<title>App /next</title>"));
}

#[test]
fn preview_server_returns_404_for_non_page_requests_and_handles_split_tcp_reads() {
    let mut controller = WebAppBuilder::new(SecurityLifecycleApp::default())
        .build()
        .expect("build")
        .into_controller();
    controller.mount().expect("mount");
    assert_eq!(controller.current_url().as_deref(), Some("/initial"));

    let rejected_requests = [
        "",
        "GET http://evil.example/ HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /favicon.ico HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /FAVICON.ICO HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /robots.txt HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /manifest.json HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /images/logo.png HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /images/avatar HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /fonts/inter.woff2 HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "GET /about HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\n\r\n",
        "GET /about HTTP/1.1\r\nHost: localhost\r\nAccept: image/png, image/webp\r\n\r\n",
        "GET /about HTTP/1.1\r\nHost: localhost\r\nAccept: text/html;q=0, */*;q=0.5\r\n\r\n",
        "GET /about HTTP/1.1\r\nHost: localhost\r\nAccept: */*;q=0\r\n\r\n",
        "POST /about HTTP/1.1\r\nHost: localhost\r\nAccept: text/html\r\n\r\n",
    ];

    for req in rejected_requests {
        let resp = build_preview_response(&mut controller, req);
        assert!(
            resp.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "request `{req}` must return 404, got: {resp}"
        );
        assert_eq!(
            controller.current_url().as_deref(),
            Some("/initial"),
            "non-page request `{req}` must not mutate controller route"
        );
    }

    // HTML routes with asset-like query params, browser Accept, text/*, and curl */* all return 200.
    for (req, expected_url) in [
        (
            "GET /view?img=logo.png HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "/view?img=logo.png",
        ),
        (
            "GET /docs HTTP/1.1\r\nHost: localhost\r\nAccept: text/html,application/xhtml+xml;q=0.9,*/*;q=0.8\r\n\r\n",
            "/docs",
        ),
        (
            "GET /changelog HTTP/1.1\r\nHost: localhost\r\nAccept: text/*\r\n\r\n",
            "/changelog",
        ),
        (
            "GET /about?tab=2 HTTP/1.1\r\nHost: localhost\r\nAccept: */*\r\n\r\n",
            "/about?tab=2",
        ),
    ] {
        let resp = build_preview_response(&mut controller, req);
        assert!(resp.starts_with("HTTP/1.1 200 OK\r\n"));
        let (headers, body) = resp.split_once("\r\n\r\n").expect("HTTP framing");
        let declared_len: usize = headers
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length: "))
            .expect("Content-Length header")
            .parse()
            .expect("numeric Content-Length");
        assert_eq!(declared_len, body.len());
        assert!(body.contains(&format!("URL: {expected_url}")));
        assert_eq!(controller.current_url().as_deref(), Some(expected_url));
    }

    let rebound = build_preview_response(
        &mut controller,
        "GET /secret HTTP/1.1\r\nHost: evil.example\r\n\r\n",
    );
    assert!(
        rebound.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "non-loopback Host must be rejected, got: {rebound}"
    );
    assert_eq!(
        controller.current_url().as_deref(),
        Some("/about?tab=2"),
        "DNS-rebinding Host must not navigate"
    );
    let loopback = build_preview_response(
        &mut controller,
        "GET /loopback HTTP/1.1\r\nHost: 127.0.0.1:9\r\n\r\n",
    );
    assert!(loopback.starts_with("HTTP/1.1 200 OK\r\n"), "{loopback}");
    assert_eq!(controller.current_url().as_deref(), Some("/loopback"));
    // Restore the route the socket checks below expect.
    let restored = build_preview_response(
        &mut controller,
        "GET /about?tab=2 HTTP/1.1\r\nHost: [::1]:3000\r\nAccept: */*\r\n\r\n",
    );
    assert!(restored.starts_with("HTTP/1.1 200 OK\r\n"), "{restored}");
    assert_eq!(controller.current_url().as_deref(), Some("/about?tab=2"));

    // End-to-end loopback socket verification: empty EOF, 404 asset, and split-write partial TCP reads.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    let addr = listener.local_addr().expect("local addr");
    let split_barrier = Arc::new(Barrier::new(2));
    let client_barrier = Arc::clone(&split_barrier);

    let client = std::thread::spawn(move || {
        let io_timeout = Some(Duration::from_secs(3));

        // 1) Empty EOF connection must not crash or mutate route.
        let s0 = TcpStream::connect(addr).expect("connect 0");
        let _ = s0.set_read_timeout(io_timeout);
        let _ = s0.set_write_timeout(io_timeout);
        let _ = s0.shutdown(Shutdown::Write);
        drop(s0);

        // 2) Asset 404 over TCP.
        let mut s1 = TcpStream::connect(addr).expect("connect 1");
        let _ = s1.set_read_timeout(io_timeout);
        let _ = s1.set_write_timeout(io_timeout);
        s1.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .expect("write 1");
        let mut buf1 = String::new();
        s1.read_to_string(&mut buf1).expect("read 1");

        // 3) Split-write TCP request: request line first, then Accept header + CRLFCRLF.
        let mut s2 = TcpStream::connect(addr).expect("connect 2");
        let _ = s2.set_nodelay(true);
        let _ = s2.set_read_timeout(io_timeout);
        let _ = s2.set_write_timeout(io_timeout);
        s2.write_all(b"GET /pricing HTTP/1.1\r\n").expect("write 2a");
        s2.flush().expect("flush 2a");
        client_barrier.wait();
        s2.write_all(b"Host: localhost\r\nAccept: application/json\r\n\r\n")
            .expect("write 2b");
        s2.flush().expect("flush 2b");
        let mut buf2 = String::new();
        s2.read_to_string(&mut buf2).expect("read 2");

        // 4) Split-write valid HTML page request.
        let mut s3 = TcpStream::connect(addr).expect("connect 3");
        let _ = s3.set_nodelay(true);
        let _ = s3.set_read_timeout(io_timeout);
        let _ = s3.set_write_timeout(io_timeout);
        s3.write_all(b"GET /pricing HTTP/1.1\r\n").expect("write 3a");
        s3.flush().expect("flush 3a");
        s3.write_all(b"Host: localhost\r\nAccept: text/html\r\n\r\n")
            .expect("write 3b");
        s3.flush().expect("flush 3b");
        let mut buf3 = String::new();
        s3.read_to_string(&mut buf3).expect("read 3");

        (buf1, buf2, buf3)
    });

    let (stream0, _) = listener.accept().expect("accept 0");
    handle_preview_stream(&mut controller, stream0);
    assert_eq!(controller.current_url().as_deref(), Some("/about?tab=2"));

    let (stream1, _) = listener.accept().expect("accept 1");
    handle_preview_stream(&mut controller, stream1);
    assert_eq!(controller.current_url().as_deref(), Some("/about?tab=2"));

    let (stream2, _) = listener.accept().expect("accept 2");
    split_barrier.wait();
    handle_preview_stream(&mut controller, stream2);
    // Split-written `Accept: application/json` must be read completely and rejected as 404!
    assert_eq!(controller.current_url().as_deref(), Some("/about?tab=2"));

    let (stream3, _) = listener.accept().expect("accept 3");
    handle_preview_stream(&mut controller, stream3);
    assert_eq!(controller.current_url().as_deref(), Some("/pricing"));

    let (resp1, resp2, resp3) = client.join().expect("client thread");
    assert!(resp1.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(resp2.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(resp3.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(resp3.contains("URL: /pricing"));
}

#[test]
fn native_spawn_effect_applies_backpressure_instead_of_dropping_on_full_queue() {
    struct BackpressureApp {
        received: Vec<usize>,
        barrier: Arc<Barrier>,
    }

    #[derive(Clone)]
    enum BpMsg {
        LaunchBurst(usize),
        Done(usize),
    }

    impl WebApplication for BackpressureApp {
        type Message = BpMsg;

        fn title(&self) -> String {
            "Backpressure".to_string()
        }

        fn view(&self) -> WebNode<Self::Message> {
            text("bp")
        }

        fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
            match msg {
                BpMsg::LaunchBurst(count) => {
                    let effects = (0..count)
                        .map(|id| {
                            let barrier = Arc::clone(&self.barrier);
                            WebEffect::Spawn(Box::pin(async move {
                                barrier.wait();
                                BpMsg::Done(id)
                            }))
                        })
                        .collect();
                    WebEffect::Batch(effects)
                }
                BpMsg::Done(id) => {
                    self.received.push(id);
                    WebEffect::None
                }
            }
        }
    }

    const BURST_SIZE: usize = 6;
    let mut driver = WebAppBuilder::new(BackpressureApp {
        received: Vec::new(),
        barrier: Arc::new(Barrier::new(BURST_SIZE)),
    })
    .target_platform(TargetPlatform::Wasm)
    .event_capacity(1)
    .into_driver()
    .expect("mount backpressure driver");

    driver.dispatch(BpMsg::LaunchBurst(BURST_SIZE));

    // Conservation invariant: BURST_SIZE spawned tasks yield exactly BURST_SIZE true returns.
    for completed in 0..BURST_SIZE {
        assert!(
            driver.wait_for_async(Duration::from_secs(3)),
            "timed out waiting for spawned task #{completed}; received only {:?}",
            driver.app().received
        );
    }

    let mut sorted = driver.app().received.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..BURST_SIZE).collect::<Vec<_>>());

    // wait_for_async returns false promptly when no further async tasks are pending.
    assert!(!driver.wait_for_async(Duration::from_millis(10)));
}


#[test]
fn plugin_results_match_correlation_ids_clear_errors_and_still_notify_lifecycle() {
    struct SeenPlugin {
        events: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl DrakiPlugin for SeenPlugin {
        fn name(&self) -> &'static str {
            "corr-watch"
        }

        fn supported_targets(&self) -> &'static [TargetPlatform] {
            ALL_TARGETS
        }

        fn supported_engines(&self) -> &'static [EngineKind] {
            ALL_ENGINES
        }

        fn on_event(&mut self, _ctx: &BootContext, event: &SystemEvent) {
            if let SystemEvent::Plugin(pe) = event {
                self.events
                    .lock()
                    .expect("events")
                    .push((pe.kind.clone(), pe.payload.clone()));
            }
        }
    }

    struct CorrApp {
        replies: Vec<(u64, Option<String>)>,
    }

    #[derive(Clone)]
    enum CorrMsg {
        Ask(u64),
        Got(u64, Option<String>),
    }

    impl WebApplication for CorrApp {
        type Message = CorrMsg;

        fn title(&self) -> String {
            "Corr".into()
        }

        fn view(&self) -> WebNode<Self::Message> {
            text("corr")
        }

        fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
            match msg {
                CorrMsg::Ask(id) => WebEffect::PluginEffect {
                    event: PluginEvent::new("store", "get", format!(r#"{{"correlationId":{id}}}"#)),
                    on_result: Some(Box::new(move |val| CorrMsg::Got(id, val))),
                },
                CorrMsg::Got(id, val) => {
                    self.replies.push((id, val));
                    WebEffect::None
                }
            }
        }
    }

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut driver = WebAppBuilder::new(CorrApp { replies: Vec::new() })
        .target_platform(TargetPlatform::Wasm)
        .plugin(SeenPlugin {
            events: Arc::clone(&seen),
        })
        .into_driver()
        .expect("mount");

    driver.dispatch(CorrMsg::Ask(7));
    driver.dispatch(CorrMsg::Ask(8));
    let handle = driver.handle().expect("handle");
    handle
        .emit_plugin_event("store", "error", r#"{"correlationId":7,"message":"nope"}"#)
        .expect("emit error");
    driver.pump();
    assert!(
        driver.app().replies.is_empty(),
        "error events must drop the callback without a success payload"
    );
    assert!(
        seen.lock().expect("seen").iter().any(|(kind, payload)| {
            kind == "error" && payload.contains("correlationId")
        }),
        "lifecycle must still observe the error plugin event"
    );

    handle
        .emit_plugin_event("store", "result", r#"{"correlationId":8,"ok":true}"#)
        .expect("emit 8");
    handle
        .emit_plugin_event("store", "result", r#""quoted""#)
        .expect("emit quoted");
    driver.pump();
    assert_eq!(
        driver.app().replies,
        vec![(8, Some(r#"{"correlationId":8,"ok":true}"#.to_string()))]
    );

    driver.dispatch(CorrMsg::Ask(9));
    handle
        .emit_plugin_event("store", "saved", r#""ok\n""#)
        .expect("emit saved");
    driver.pump();
    assert_eq!(driver.app().replies.last().map(|(_, v)| v.clone()), Some(Some("ok\n".into())));
}

#[test]
fn svg_inline_style_urls_are_local_only_and_markdown_lists_render_images() {
    let svg_html = render_tree::<EventMsg>(
        &svg(r#"<svg><rect style="fill:url(#grad); stroke:url(https://evil.example/a.png)"/></svg>"#),
        None,
    )
    .html;
    assert!(svg_html.contains("url(#grad)"), "{svg_html}");
    assert!(!svg_html.to_ascii_lowercase().contains("https://evil"), "{svg_html}");

    let md = render_tree::<EventMsg>(
        &markdown("See ![Logo](https://cdn.example/logo.png) now.\n\n- a\n- b\n\n1. c\n2. d"),
        None,
    )
    .html;
    assert!(md.contains("<img"), "{md}");
    assert!(md.contains("https://cdn.example/logo.png"), "{md}");
    assert!(md.contains("Logo"), "{md}");
    assert!(md.contains("<ul"), "{md}");
    assert!(md.contains("<ol"), "{md}");
    assert!(md.contains("<li"), "{md}");

    for tag in ["wbr", "source", "track", "area", "col", "param"] {
        let html = render_tree::<EventMsg>(&web_html(tag, Vec::<WebNode<EventMsg>>::new()), None).html;
        assert!(html.contains(&format!("<{tag}")), "{tag}: {html}");
        assert!(!html.contains(&format!("</{tag}>")), "{tag} must be void: {html}");
    }
}
