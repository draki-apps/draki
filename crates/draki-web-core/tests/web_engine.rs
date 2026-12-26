//! Integration tests for `draki-web-core` widgets, styles, motion, charts, plugins, and lifecycle.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use draki_chart::{ChartKind, ChartSeries, ChartSpec};
use draki_motion::{MotionConfig, MotionPose, SpringParams, TransitionDriver};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppCommand, BootContext, DESKTOP_ENGINES, DrakiPlugin, EngineKind,
    PluginError, PluginEvent, SystemEvent, TargetPlatform, ThemeMode, WindowCommand,
    WindowOpenOptions,
};
use draki_web_core::{
    WebAppBuilder, WebApplication, WebColor, WebEffect, WebError, WebEvent, WebEventListener,
    WebKeyEvent, WebLength, WebMotionSpec, WebNode, WebPointerEvent, WebSpacing, WebStyle,
    WebTestDriver, WebTextSpan, button, chart, checkbox, column, container, input, markdown,
    motion, mouse_area, progress, render_document_html, render_tree, render_tree_with_theme,
    rich_text, row, select, slider, switch, table, text, web_anchor, web_canvas, web_html,
    web_portal,
};

#[derive(Debug, Clone, PartialEq)]
enum Msg {
    Increment,
    SetQuery(String),
    SubmitQuery,
    ToggleDark(bool),
    ToggleAgree(bool),
    SetVolume(f32),
    SelectCountry(String),
    PressKey(String),
    PointerClick(f32, f32),
    HoverChanged(bool),
    RunAsync,
    AsyncDone(String),
    CopyClipboard,
    ReadClipboard,
    ClipboardLoaded(Option<String>),
    TriggerPlugin,
    PluginReplied(Option<String>),
    TogglePanel,
}

struct DemoWebApp {
    count: u32,
    query: String,
    submitted_count: u32,
    dark: bool,
    agreed: bool,
    volume: f32,
    country: String,
    last_key: String,
    last_pointer: Option<(f32, f32)>,
    hovered: bool,
    async_result: String,
    clipboard_value: String,
    plugin_reply: String,
    panel_open: bool,
    route: String,
}

impl Default for DemoWebApp {
    fn default() -> Self {
        Self {
            count: 0,
            query: String::new(),
            submitted_count: 0,
            dark: true,
            agreed: false,
            volume: 25.0,
            country: "US".to_string(),
            last_key: String::new(),
            last_pointer: None,
            hovered: false,
            async_result: String::new(),
            clipboard_value: String::new(),
            plugin_reply: String::new(),
            panel_open: false,
            route: "/".to_string(),
        }
    }
}

impl WebApplication for DemoWebApp {
    type Message = Msg;

    fn title(&self) -> String {
        format!("Demo ({}) — {}", self.count, self.route)
    }

    fn theme_mode(&self) -> ThemeMode {
        if self.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        }
    }

    fn pathname(&self) -> Option<&str> {
        Some(&self.route)
    }

    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
        match msg {
            Msg::Increment => {
                self.count += 1;
                WebEffect::None
            }
            Msg::SetQuery(q) => {
                self.query = q;
                WebEffect::None
            }
            Msg::SubmitQuery => {
                self.submitted_count += 1;
                WebEffect::None
            }
            Msg::ToggleDark(v) => {
                self.dark = v;
                WebEffect::None
            }
            Msg::ToggleAgree(v) => {
                self.agreed = v;
                WebEffect::None
            }
            Msg::SetVolume(v) => {
                self.volume = v;
                WebEffect::None
            }
            Msg::SelectCountry(c) => {
                self.country = c;
                WebEffect::None
            }
            Msg::PressKey(k) => {
                self.last_key = k;
                WebEffect::None
            }
            Msg::PointerClick(x, y) => {
                self.last_pointer = Some((x, y));
                WebEffect::None
            }
            Msg::HoverChanged(h) => {
                self.hovered = h;
                WebEffect::None
            }
            Msg::RunAsync => WebEffect::Spawn(Box::pin(async { Msg::AsyncDone("loaded".into()) })),
            Msg::AsyncDone(val) => {
                self.async_result = val;
                WebEffect::None
            }
            Msg::CopyClipboard => WebEffect::ClipboardWrite("copied-token".to_string()),
            Msg::ReadClipboard => WebEffect::ClipboardRead(Box::new(Msg::ClipboardLoaded)),
            Msg::ClipboardLoaded(val) => {
                self.clipboard_value = val.unwrap_or_default();
                WebEffect::None
            }
            Msg::TriggerPlugin => WebEffect::PluginEffect {
                event: PluginEvent::new("echo", "ping", "hello"),
                on_result: Some(Box::new(Msg::PluginReplied)),
            },
            Msg::PluginReplied(val) => {
                self.plugin_reply = val.unwrap_or_default();
                WebEffect::None
            }
            Msg::TogglePanel => {
                self.panel_open = !self.panel_open;
                WebEffect::None
            }
        }
    }

    fn on_host_command(&mut self, cmd: AppCommand) -> WebEffect<Self::Message> {
        if let AppCommand::Navigate(loc) = cmd {
            self.route = loc.pathname;
        }
        WebEffect::None
    }

    fn view(&self) -> WebNode<Self::Message> {
        let chart_spec = ChartSpec {
            kind: ChartKind::Line,
            labels: vec!["Jan".into(), "Feb".into(), "Mar".into()],
            series: vec![ChartSeries {
                label: "ARR".into(),
                values: vec![10.0, 24.0, 38.0],
                ..ChartSeries::default()
            }],
            ..ChartSpec::default()
        };

        let motion_cfg = MotionConfig {
            initial: MotionPose {
                opacity: 0.0,
                y: 12.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose::IDENTITY,
            exit: Some(MotionPose {
                opacity: 0.0,
                y: -8.0,
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Spring(SpringParams::SNAPPY),
            unmount_on_exit: true,
            ..MotionConfig::default()
        };

        web_html(
            "main",
            vec![
                container(
                    column(vec![
                        text(format!("Count: {}", self.count)).test_id("count"),
                        row(vec![
                            button(text("Increment"))
                                .test_id("inc-btn")
                                .hover_style(WebStyle::new().bg(WebColor::rgb(37, 99, 235)))
                                .on_click(Msg::Increment),
                            button(text("Async"))
                                .test_id("async-btn")
                                .on_click(Msg::RunAsync),
                            button(text("Copy"))
                                .test_id("copy-btn")
                                .on_click(Msg::CopyClipboard),
                            button(text("Paste"))
                                .test_id("paste-btn")
                                .on_click(Msg::ReadClipboard),
                            button(text("Echo"))
                                .test_id("echo-btn")
                                .on_click(Msg::TriggerPlugin),
                            button(text("Toggle Panel"))
                                .test_id("panel-btn")
                                .on_click(Msg::TogglePanel),
                        ])
                        .style(WebStyle::new().gap(8.0)),
                        input(&self.query, "Search...")
                            .test_id("search-input")
                            .on_input(Msg::SetQuery)
                            .on_submit(Msg::SubmitQuery)
                            .on_key_down(|ev: WebKeyEvent| Msg::PressKey(ev.key)),
                        mouse_area(text("Hover Target"))
                            .test_id("hover-zone")
                            .on_mouse_enter(Msg::HoverChanged(true))
                            .on_mouse_leave(Msg::HoverChanged(false)),
                        checkbox(self.agreed, "Accept terms")
                            .test_id("agree-check")
                            .on_toggle(Msg::ToggleAgree),
                        switch(self.dark, "Dark mode")
                            .test_id("theme-switch")
                            .on_toggle(Msg::ToggleDark),
                        slider(0.0, 100.0, 5.0, self.volume)
                            .test_id("volume-slider")
                            .on_slide(Msg::SetVolume),
                        progress(self.volume, 100.0).test_id("volume-progress"),
                        select(
                            vec!["US".into(), "JP".into(), "DE".into()],
                            Some(self.country.clone()),
                            "Country",
                        )
                        .test_id("country-select")
                        .on_select(Msg::SelectCountry),
                        table(
                            vec!["Metric".into(), "Value".into()],
                            vec![vec![text("Route"), text(&self.route)]],
                        ),
                        markdown("# 标题 Heading\n\n你好 **世界** with `code` and 🚀 emoji."),
                        chart(chart_spec, 320.0, 180.0).test_id("revenue-chart"),
                        motion(
                            WebMotionSpec::new("drawer", motion_cfg, self.panel_open),
                            container(text("Animated Drawer")).test_id("drawer-content"),
                        ),
                        web_anchor("https://draki.dev", vec![text("Docs")])
                            .attr("target", "_blank")
                            .test_id("docs-link"),
                        web_canvas(Some(200), Some(100))
                            .test_id("stage-canvas")
                            .on_pointer_down(|ev: WebPointerEvent| Msg::PointerClick(ev.x, ev.y)),
                        web_portal("#modal-root", vec![text("Portal Body")])
                            .test_id("modal-portal"),
                    ])
                    .style(WebStyle::new().padding(WebSpacing::all(16.0)).gap(12.0)),
                )
                .style(WebStyle::new().width(WebLength::Fill)),
            ],
        )
        .role("main")
    }
}

struct EchoPlugin;

impl DrakiPlugin for EchoPlugin {
    fn name(&self) -> &'static str {
        "echo"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        if let SystemEvent::Plugin(pe) = event
            && pe.plugin == "echo"
            && pe.kind == "ping"
        {
            let _ = ctx
                .handle()
                .emit_plugin_event("echo", "pong", format!("reply:{}", pe.payload));
        }
    }
}

struct DesktopOnlyPlugin;

impl DrakiPlugin for DesktopOnlyPlugin {
    fn name(&self) -> &'static str {
        "desktop-only"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
    }
}

struct EventRecorder(Arc<Mutex<Vec<WebEvent>>>);

impl WebEventListener for EventRecorder {
    fn on_web_event(&self, event: &WebEvent) {
        self.0
            .lock()
            .expect("recorder mutex poisoned")
            .push(event.clone());
    }
}

#[test]
fn web_driver_renders_widgets_styles_charts_markdown_and_dispatches_events() {
    let mut driver = WebTestDriver::mount(DemoWebApp::default()).expect("mount web driver");

    let doc = driver.document_html();
    assert!(doc.contains("<!doctype html>"));
    assert!(doc.contains("data-theme=\"dark\""));
    assert!(doc.contains("<div id=\"draki-app\">"));
    assert!(doc.contains("<h1 "));
    assert!(doc.contains("标题 Heading"));
    assert!(doc.contains("世界"));
    assert!(doc.contains("🚀"));
    assert!(doc.contains("<code>code</code>"));
    assert!(doc.contains("<svg "));
    assert!(doc.contains("data-draki-chart=\"true\""));
    assert!(doc.contains("data-draki-portal=\"#modal-root\""));
    assert!(driver.scoped_css().contains(":hover"));
    assert_eq!(driver.find_by_role("main").len(), 1);
    assert!(driver.find_by_test_id("drawer-content").is_none());

    assert!(driver.click("inc-btn"));
    assert_eq!(driver.app().count, 1);
    assert!(driver.text_content().contains("Count: 1"));

    assert!(driver.input("search-input", "draki web"));
    assert_eq!(driver.app().query, "draki web");
    assert!(driver.submit("search-input"));
    assert_eq!(driver.app().submitted_count, 1);

    assert!(driver.mouse_enter("hover-zone"));
    assert!(driver.app().hovered);
    assert!(driver.mouse_leave("hover-zone"));
    assert!(!driver.app().hovered);

    assert!(driver.toggle("agree-check", true));
    assert!(driver.app().agreed);

    fn extract_chart_svg(html: &str) -> &str {
        let chart_start = html
            .find("data-draki-chart=\"true\"")
            .expect("chart container");
        let svg_start = html[chart_start..]
            .find("<svg ")
            .expect("chart svg start")
            + chart_start;
        let svg_end = html[svg_start..]
            .find("</svg>")
            .expect("chart svg end")
            + svg_start
            + "</svg>".len();
        &html[svg_start..svg_end]
    }

    let dark_chart_svg = extract_chart_svg(driver.html()).to_string();
    assert!(driver.toggle("theme-switch", false));
    assert_eq!(driver.app().theme_mode(), ThemeMode::Light);
    assert!(driver.document_html().contains("data-theme=\"light\""));
    assert_ne!(
        extract_chart_svg(driver.html()),
        dark_chart_svg,
        "chart SVG theme palette must update when switching dark -> light"
    );

    assert!(driver.slide("volume-slider", 80.0));
    assert_eq!(driver.app().volume, 80.0);

    assert!(driver.select("country-select", "JP"));
    assert_eq!(driver.app().country, "JP");

    assert!(driver.key_down(
        "search-input",
        WebKeyEvent {
            key: "Enter".into(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
        }
    ));
    assert_eq!(driver.app().last_key, "Enter");

    assert!(driver.pointer_down(
        "stage-canvas",
        WebPointerEvent {
            x: 42.0,
            y: 17.0,
            button: 0,
        }
    ));
    assert_eq!(driver.app().last_pointer, Some((42.0, 17.0)));

    // Clipboard roundtrip
    assert!(driver.click("copy-btn"));
    assert!(driver.click("paste-btn"));
    assert_eq!(driver.app().clipboard_value, "copied-token");

    // Motion spring enter: starts at initial y=12 pose, animates, and settles to identity
    assert!(driver.click("panel-btn"));
    assert!(driver.find_by_test_id("drawer-content").is_some());
    assert!(
        driver.html().contains("translate3d(0.00px, 12.00px, 0)"),
        "drawer must start at initial y=12 offset"
    );
    assert!(driver.tick(1.0 / 60.0), "spring must remain active after first tick");
    for _ in 0..120 {
        driver.tick(1.0 / 60.0);
    }
    assert!(!driver.tick(1.0 / 60.0), "spring enter must settle");
    assert!(driver.find_by_test_id("drawer-content").is_some());
    assert!(!driver.html().contains("translate3d(0.00px, 12.00px, 0)"));

    // Motion exit & unmount_on_exit: stays mounted mid-exit, then unmounts once settled
    assert!(driver.click("panel-btn"));
    assert!(driver.tick(1.0 / 60.0));
    assert!(driver.find_by_test_id("drawer-content").is_some());
    for _ in 0..120 {
        driver.tick(1.0 / 60.0);
    }
    assert!(driver.find_by_test_id("drawer-content").is_none());

    // Async Spawn effect (reactive channel wait, no sleep polling)
    assert!(driver.click("async-btn"));
    assert!(
        driver.wait_for_async(Duration::from_secs(2)),
        "spawned async task must deliver result within timeout"
    );
    assert_eq!(driver.app().async_result, "loaded");

    // Navigation & title sync
    driver.navigate("/settings");
    assert_eq!(driver.app().route, "/settings");
    assert_eq!(driver.title(), "Demo (1) — /settings");
}

#[test]
fn web_builder_preserves_plugins_across_builder_order_and_handles_shutdown_idempotently() {
    let err = WebAppBuilder::new(DemoWebApp::default())
        .plugin(DesktopOnlyPlugin)
        .target_platform(TargetPlatform::Wasm)
        .app_identity("WebDemo", "dev.draki.webdemo")
        .build()
        .err()
        .expect("desktop-only engine plugin must still fail when registered before app_identity/target_platform");
    assert!(matches!(
        err,
        WebError::Lifecycle(PluginError::UnsupportedEngine {
            plugin: "desktop-only",
            engine: EngineKind::Web,
        })
    ));

    let events = Arc::new(Mutex::new(Vec::new()));
    let mut driver = WebAppBuilder::new(DemoWebApp::default())
        .plugin_if_supported(DesktopOnlyPlugin)
        .plugin(EchoPlugin)
        .target_platform(TargetPlatform::Wasm)
        .app_identity("WebDemo", "dev.draki.webdemo")
        .add_web_listener(Arc::new(EventRecorder(Arc::clone(&events))))
        .into_driver()
        .expect("build and mount web app with echo plugin");

    let meta = driver.lifecycle_metadata();
    assert_eq!(meta.len(), 1);
    assert_eq!(meta[0].name, "echo");
    assert!(meta[0].supports_engine(EngineKind::Web));
    assert_eq!(driver.handle().unwrap().app_id(), "dev.draki.webdemo");
    assert_eq!(driver.handle().unwrap().target(), TargetPlatform::Wasm);

    assert!(driver.click("echo-btn"));
    driver.pump();
    assert_eq!(driver.app().plugin_reply, "reply:hello");

    let handle = driver.handle().expect("app handle");
    handle
        .open_window(WindowOpenOptions::new("inspector").route("/inspect"))
        .unwrap();
    driver.pump();
    assert!(driver.secondary_windows().contains_key("inspector"));

    handle
        .window_for("inspector", WindowCommand::Close)
        .unwrap();
    driver.pump();
    assert!(!driver.secondary_windows().contains_key("inspector"));

    // Idempotent shutdown + Drop emits Unmounted exactly once
    driver.shutdown();
    driver.shutdown();
    drop(driver);

    let recorded = events.lock().expect("recorder mutex poisoned");
    assert!(recorded
        .iter()
        .any(|e| matches!(e, WebEvent::SecondaryWindowOpened(l) if l == "inspector")));
    assert!(recorded
        .iter()
        .any(|e| matches!(e, WebEvent::SecondaryWindowClosed(l) if l == "inspector")));
    let unmount_count = recorded
        .iter()
        .filter(|e| matches!(e, WebEvent::Unmounted))
        .count();
    assert_eq!(unmount_count, 1, "shutdown + drop must emit Unmounted once");
}

#[test]
fn style_serialization_span_merge_and_xss_escaping_handle_boundaries() {
    assert_eq!(WebLength::Percent(50.0).to_css(), "50%");
    assert_eq!(WebLength::Percent(33.25).to_css(), "33.25%");
    assert_eq!(WebLength::Px(0.0).to_css(), "0");
    assert_eq!(WebLength::Rem(1.5).to_css(), "1.5rem");
    assert_eq!(
        WebColor::rgba(10, 20, 30, 0.5).to_css(),
        "rgba(10, 20, 30, 0.500)"
    );
    assert_eq!(WebSpacing::xy(12.0, 4.0).to_css(), "4px 12px");

    // WebTextSpan::style merges rather than overwriting earlier declarations
    let span = WebTextSpan::new("styled")
        .style(WebStyle::new().text_color(WebColor::rgb(255, 0, 0)))
        .style(WebStyle::new().font_size(18.0));
    let rich_rendered = render_tree::<Msg>(&rich_text(vec![span]), None);
    assert!(rich_rendered.html.contains("color: #ff0000"));
    assert!(rich_rendered.html.contains("font-size: 18px"));

    // HTML, attribute, selector, and <style> breakout XSS defenses
    let xss_node: WebNode<Msg> = web_html(
        "div",
        vec![text("<script>alert('x')&\"</script>")],
    )
    .id("a\"b</style><script>")
    .hover_style(WebStyle::new().custom_prop("--x", "</style><script>evil()</script>"))
    .attr("data-bad onclick", "\" onmouseover=\"evil()");
    let rendered = render_tree_with_theme(&xss_node, ThemeMode::Light, None);
    assert!(rendered
        .html
        .contains("&lt;script&gt;alert('x')&amp;\"&lt;/script&gt;"));
    assert!(rendered.html.contains("id=\"a&quot;b&lt;/style&gt;&lt;script&gt;\""));
    assert!(!rendered.html.contains("onmouseover"));
    assert!(!rendered.html.contains("data-badonclick"));
    assert!(!rendered.scoped_css.contains("</style>"));
    assert!(!rendered.scoped_css.contains("evil()"));

    let doc = render_document_html(&rendered, "</title><script>", ThemeMode::Light, "draki-app");
    assert!(doc.contains("&lt;/title&gt;&lt;script&gt;"));
    assert!(!doc.contains("</style><script>evil()"));

    let raw_tree = draki_web_core::RenderedTree::<Msg> {
        scoped_css: ".x { content: '</style><script>evil()'; }".to_string(),
        ..draki_web_core::RenderedTree::default()
    };
    let defense_doc = render_document_html(&raw_tree, "Safe", ThemeMode::Light, "draki-app");
    assert!(!defense_doc.contains("</style><script>evil()"));
    assert!(defense_doc.contains("<\\/style><script>evil()"));
}

#[test]
fn driver_returns_false_for_unknown_targets_and_handles_empty_clipboard_and_exit() {
    let mut driver = WebTestDriver::mount(DemoWebApp::default()).unwrap();
    assert!(!driver.click("nonexistent-btn"));
    assert!(!driver.input("nonexistent-input", "x"));
    assert!(!driver.submit("nonexistent-input"));
    assert!(!driver.mouse_enter("nonexistent-zone"));
    assert!(!driver.mouse_leave("nonexistent-zone"));
    assert!(!driver.toggle("nonexistent-check", true));
    assert!(!driver.slide("nonexistent-slider", 10.0));
    assert!(!driver.select("nonexistent-select", "US"));

    // Clipboard read before any write resolves cleanly to None -> empty string
    assert!(driver.click("paste-btn"));
    assert_eq!(driver.app().clipboard_value, "");

    assert!(!driver.is_exited());
    driver.handle().unwrap().exit().unwrap();
    driver.pump();
    assert!(driver.is_exited());
}

#[test]
fn wait_for_async_succeeds_even_when_spawn_drained_before_wait_and_times_out_when_idle() {
    let mut driver = WebTestDriver::mount(DemoWebApp::default()).unwrap();

    // Idle driver with no spawned futures returns false on timeout.
    assert!(!driver.wait_for_async(Duration::from_millis(5)));

    // Trigger an immediately-ready Spawn effect, pump until applied before wait_for_async.
    assert!(driver.click("async-btn"));
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while driver.app().async_result != "loaded" && std::time::Instant::now() < deadline {
        driver.pump();
        std::thread::yield_now();
    }
    assert_eq!(driver.app().async_result, "loaded");

    // wait_for_async still observes the already-drained completion immediately without timing out.
    assert!(driver.wait_for_async(Duration::from_millis(5)));
    // Subsequent wait with no additional spawned work times out cleanly.
    assert!(!driver.wait_for_async(Duration::from_millis(5)));
}
