use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_web_core::draki_chart::{ChartKind, ChartSeries, ChartSpec, ChartState};
use draki_web_core::draki_motion::{MotionConfig, MotionPose};
use draki_web_core::draki_runtime::{
    AppCommand, BootContext, DrakiPlugin, EngineKind, PluginError, PluginEvent, SystemEvent,
    TargetPlatform, ThemeMode, WindowCommand, WindowOpenOptions,
};
use draki_web_core::{
    WebAppBuilder, WebApplication, WebColor, WebEffect, WebError, WebKeyEvent, WebMotionManager,
    WebMotionSpec, WebNode, WebStyle, WebTestDriver, button, checkbox, column, input,
    parse_markdown, render_chart_svg, render_document_html, render_static_chart_svg, render_tree,
    select, slider, text,
};

#[derive(Debug, Clone)]
enum InteractiveMsg {
    Increment,
    SetQuery(String),
    ToggleFlag(bool),
    SetVolume(f32),
    SelectTheme(String),
    KeyPressed(String),
    RunEffectBatch,
    ClipboardLoaded(Option<String>),
    PluginReplied(Option<String>),
    AsyncCompleted(String),
}

#[derive(Default)]
struct InteractiveApp {
    count: u32,
    query: String,
    enabled: bool,
    volume: f32,
    theme_choice: String,
    last_key: String,
    title: String,
    pathname: String,
    clipboard_read: Option<String>,
    plugin_reply: Option<String>,
    async_reply: Option<String>,
    async_gate: Option<mpsc::Receiver<()>>,
}

impl InteractiveApp {
    fn new() -> Self {
        Self {
            title: "Initial Web App".into(),
            pathname: "/".into(),
            theme_choice: "dark".into(),
            ..Self::default()
        }
    }

    fn with_async_gate(gate: mpsc::Receiver<()>) -> Self {
        Self {
            title: String::new(),
            async_gate: Some(gate),
            ..Self::new()
        }
    }
}

impl WebApplication for InteractiveApp {
    type Message = InteractiveMsg;

    fn title(&self) -> String {
        self.title.clone()
    }

    fn pathname(&self) -> Option<&str> {
        Some(&self.pathname)
    }

    fn view(&self) -> WebNode<Self::Message> {
        column(vec![
            text(format!("Count: {}", self.count)).test_id("count-label"),
            text(format!("Query: {}", self.query)).test_id("query-label"),
            button(text("Inc"))
                .test_id("inc-btn")
                .on_click(InteractiveMsg::Increment),
            input(&self.query, "Search")
                .test_id("search-input")
                .on_input(InteractiveMsg::SetQuery)
                .on_key_down(|ev: WebKeyEvent| InteractiveMsg::KeyPressed(ev.key)),
            checkbox(self.enabled, "Enabled")
                .test_id("flag-check")
                .on_toggle(InteractiveMsg::ToggleFlag),
            slider(0.0, 100.0, 0.5, self.volume)
                .test_id("vol-slider")
                .on_slide(InteractiveMsg::SetVolume),
            select(
                vec!["dark".into(), "light".into()],
                Some(self.theme_choice.clone()),
                "Select theme",
            )
            .test_id("theme-select")
            .on_select(InteractiveMsg::SelectTheme),
        ])
    }

    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
        match msg {
            InteractiveMsg::Increment => {
                self.count += 1;
                WebEffect::None
            }
            InteractiveMsg::SetQuery(q) => {
                self.query = q;
                WebEffect::None
            }
            InteractiveMsg::ToggleFlag(v) => {
                self.enabled = v;
                WebEffect::None
            }
            InteractiveMsg::SetVolume(v) => {
                self.volume = v;
                WebEffect::None
            }
            InteractiveMsg::SelectTheme(v) => {
                self.theme_choice = v;
                WebEffect::None
            }
            InteractiveMsg::KeyPressed(k) => {
                self.last_key = k;
                WebEffect::None
            }
            InteractiveMsg::RunEffectBatch => {
                let gate = self.async_gate.take();
                WebEffect::Batch(vec![
                    WebEffect::ClipboardWrite("copied-token".into()),
                    WebEffect::ClipboardRead(Box::new(InteractiveMsg::ClipboardLoaded)),
                    WebEffect::SetTitle("Batch Title".into()),
                    WebEffect::Navigate("/workspace?tab=overview".into()),
                    WebEffect::PluginEffect {
                        event: PluginEvent::new("mock-web", "ping", "hello"),
                        on_result: Some(Box::new(InteractiveMsg::PluginReplied)),
                    },
                    WebEffect::Spawn(Box::pin(async move {
                        if let Some(rx) = gate {
                            let _ = rx.recv();
                        }
                        InteractiveMsg::AsyncCompleted("spawn-done".into())
                    })),
                ])
            }
            InteractiveMsg::ClipboardLoaded(v) => {
                self.clipboard_read = v;
                WebEffect::None
            }
            InteractiveMsg::PluginReplied(v) => {
                self.plugin_reply = v;
                WebEffect::None
            }
            InteractiveMsg::AsyncCompleted(v) => {
                self.async_reply = Some(v);
                WebEffect::None
            }
        }
    }

    fn on_host_command(&mut self, cmd: AppCommand) -> WebEffect<Self::Message> {
        match cmd {
            AppCommand::Navigate(loc) => {
                self.pathname = loc.pathname;
                WebEffect::None
            }
            AppCommand::Window(WindowCommand::SetTitle(title)) => {
                self.title = title;
                WebEffect::None
            }
            _ => WebEffect::None,
        }
    }
}

struct DesktopOnlyPlugin;

impl DrakiPlugin for DesktopOnlyPlugin {
    fn name(&self) -> &'static str {
        "desktop-only"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        &[
            TargetPlatform::Wasm,
            TargetPlatform::Macos,
            TargetPlatform::Linux,
            TargetPlatform::Windows,
        ]
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        &[EngineKind::Iced, EngineKind::Gpui]
    }
}

struct MockWebPlugin {
    seen_events: Arc<Mutex<Vec<String>>>,
}

impl DrakiPlugin for MockWebPlugin {
    fn name(&self) -> &'static str {
        "mock-web"
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        &[EngineKind::Web]
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        &[
            TargetPlatform::Wasm,
            TargetPlatform::Macos,
            TargetPlatform::Linux,
            TargetPlatform::Windows,
        ]
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        if let SystemEvent::Plugin(ev) = event
            && ev.plugin == "mock-web"
            && ev.kind == "ping"
        {
            self.seen_events
                .lock()
                .expect("seen_events lock")
                .push(ev.payload.clone());
            let _ = ctx
                .handle()
                .emit_plugin_event("mock-web", "pong", format!("ack:{}", ev.payload));
        }
    }
}

#[derive(Default)]
struct WebWorld {
    driver: Option<WebTestDriver<InteractiveApp>>,
    async_release: Option<mpsc::SyncSender<()>>,
    desktop_err: Option<WebError>,
    shutdown_count: Arc<AtomicUsize>,
    motion_manager: Option<WebMotionManager>,
    motion_spec: Option<WebMotionSpec>,
    motion_active_style: Option<WebStyle>,
    motion_mounted_after_exit: Option<bool>,
    chart_static_svg: Option<String>,
    chart_live_svg: Option<String>,
    markdown_html: Option<String>,
    document_html: Option<String>,
}

fn exec_web_step(world: &mut WebWorld, step: &Step) {
    let text_step = step.text.as_str();
    match text_step {
        "a mounted WebTestDriver for an interactive counter and form WebApplication" => {
            world.driver = Some(WebTestDriver::mount(InteractiveApp::new()).expect("mount driver"));
        }
        "click, input, toggle, slide, select, and key_down events are dispatched by test ID" => {
            let d = world.driver.as_mut().expect("driver");
            assert!(d.click("inc-btn"));
            assert!(d.click("inc-btn"));
            assert!(d.input("search-input", "draki web"));
            assert!(d.toggle("flag-check", true));
            assert!(d.slide("vol-slider", 72.5));
            assert!(d.select("theme-select", "light"));
            assert!(d.key_down(
                "search-input",
                WebKeyEvent {
                    key: "Enter".into(),
                    ctrl: false,
                    alt: false,
                    shift: false,
                    meta: false,
                },
            ));
        }
        "the application state and rendered HTML reflect every interactive update" => {
            let d = world.driver.as_ref().expect("driver");
            assert_eq!(d.app().count, 2);
            assert_eq!(d.app().query, "draki web");
            assert!(d.app().enabled);
            assert!((d.app().volume - 72.5).abs() < f32::EPSILON);
            assert_eq!(d.app().theme_choice, "light");
            assert_eq!(d.app().last_key, "Enter");
            assert!(d.html().contains("Count: 2"));
            assert!(d.html().contains("Query: draki web"));
        }
        "a mounted WebTestDriver with a mock Web plugin registered" => {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let (tx, rx) = mpsc::sync_channel(1);
            let driver = WebAppBuilder::new(InteractiveApp::with_async_gate(rx))
                .title("Initial Web App")
                .target_platform(TargetPlatform::Wasm)
                .plugin(MockWebPlugin { seen_events: seen })
                .into_driver()
                .expect("mount with mock web plugin");
            world.async_release = Some(tx);
            world.driver = Some(driver);
        }
        "WebEffect Batch runs ClipboardWrite, ClipboardRead, SetTitle, Navigate, PluginEffect, and Spawn" => {
            let d = world.driver.as_mut().expect("driver");
            d.dispatch(InteractiveMsg::RunEffectBatch);
            d.pump();
            if let Some(tx) = world.async_release.take() {
                tx.send(()).expect("release async spawn gate");
            }
            assert!(
                d.wait_for_async(Duration::from_secs(2)),
                "async WebEffect::Spawn must resolve"
            );
            d.pump();
        }
        "clipboard read receives the written text, document title updates, navigation records the new path, plugin result callback fires, and async spawn resolves via wait_for_async" => {
            let d = world.driver.as_ref().expect("driver");
            assert_eq!(d.app().clipboard_read.as_deref(), Some("copied-token"));
            assert_eq!(d.title(), "Batch Title");
            assert_eq!(d.app().pathname, "/workspace");
            assert_eq!(d.app().plugin_reply.as_deref(), Some("ack:hello"));
            assert_eq!(d.app().async_reply.as_deref(), Some("spawn-done"));
        }
        "WebAppBuilder registers a desktop-only plugin on EngineKind::Web" => {
            let res = WebAppBuilder::new(InteractiveApp::new())
                .target_platform(TargetPlatform::Wasm)
                .plugin(DesktopOnlyPlugin)
                .build();
            world.desktop_err = res.err();
        }
        "build fails with UnsupportedEngine for EngineKind::Web" => {
            let err = world.desktop_err.as_ref().expect("expected WebError");
            assert!(matches!(
                err,
                WebError::Lifecycle(PluginError::UnsupportedEngine {
                    engine: EngineKind::Web,
                    ..
                })
            ));
        }
        "WebAppBuilder uses plugin_if_supported for the desktop-only plugin and registers a Web-compatible plugin" => {
            let shutdown_count = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&shutdown_count);
            let driver = WebAppBuilder::new(InteractiveApp::new())
                .target_platform(TargetPlatform::Wasm)
                .plugin_if_supported(DesktopOnlyPlugin)
                .plugin(MockWebPlugin {
                    seen_events: Arc::new(Mutex::new(Vec::new())),
                })
                .on_shutdown(move |_ctx| {
                    counter.fetch_add(1, Ordering::SeqCst);
                })
                .into_driver()
                .expect("plugin_if_supported skips desktop-only cleanly");
            world.shutdown_count = shutdown_count;
            world.driver = Some(driver);
        }
        "build succeeds, opens and closes a secondary window via AppHandle, and runs shutdown hooks exactly once even when shutdown is called repeatedly" => {
            let mut driver = world.driver.take().expect("driver");
            assert_eq!(driver.lifecycle_metadata().len(), 1);
            assert_eq!(driver.lifecycle_metadata()[0].name, "mock-web");

            let handle = driver.handle().expect("AppHandle");
            handle
                .window(WindowCommand::Open(
                    WindowOpenOptions::new("inspector").title("Inspector"),
                ))
                .expect("open secondary");
            driver.pump();
            assert!(driver.secondary_windows().contains_key("inspector"));

            handle
                .window(WindowCommand::for_window("inspector", WindowCommand::Close))
                .expect("close secondary");
            driver.pump();
            assert!(!driver.secondary_windows().contains_key("inspector"));

            driver.shutdown();
            driver.shutdown();
            drop(driver);
            assert_eq!(world.shutdown_count.load(Ordering::SeqCst), 1);
        }
        "a WebMotionManager with an enter-exit motion spec configured with unmount_on_exit" => {
            let cfg = MotionConfig {
                initial: MotionPose {
                    y: 20.0,
                    opacity: 0.0,
                    ..MotionPose::default()
                },
                animate: MotionPose::default(),
                exit: Some(MotionPose {
                    y: -16.0,
                    opacity: 0.0,
                    ..MotionPose::default()
                }),
                unmount_on_exit: true,
                ..MotionConfig::default()
            };
            world.motion_manager = Some(WebMotionManager::new());
            world.motion_spec = Some(WebMotionSpec::new("toast-1", cfg, true));
        }
        "the motion spec evaluates active, ticks to settle, toggles inactive, and ticks through exit" => {
            let mgr = world.motion_manager.as_mut().expect("motion_manager");
            let mut spec = world.motion_spec.clone().expect("motion_spec");
            let (mounted_initial, style_initial) = mgr.evaluate(&spec);
            assert!(mounted_initial);
            world.motion_active_style = Some(style_initial);

            for _ in 0..180 {
                if !mgr.tick(1.0 / 60.0) {
                    break;
                }
            }
            spec.when = false;
            let _ = mgr.evaluate(&spec);
            for _ in 0..180 {
                if !mgr.tick(1.0 / 60.0) {
                    break;
                }
            }
            let (mounted_after, _) = mgr.evaluate(&spec);
            world.motion_mounted_after_exit = Some(mounted_after);
        }
        "the element transitions from mounted with CSS transform to unmounted after exit completes" => {
            let css = world
                .motion_active_style
                .as_ref()
                .expect("motion_active_style")
                .to_inline_css();
            assert!(css.contains("translate3d("));
            assert_eq!(world.motion_mounted_after_exit, Some(false));
        }
        "render_static_chart_svg and render_chart_svg render a ChartSpec" => {
            let spec = ChartSpec {
                kind: ChartKind::Area,
                labels: vec!["Q1".into(), "Q2".into(), "Q3".into()],
                series: vec![ChartSeries {
                    label: "ARR".into(),
                    values: vec![10.0, 22.0, 35.0],
                    ..ChartSeries::default()
                }],
                ..ChartSpec::default()
            };
            world.chart_static_svg = Some(render_static_chart_svg(&spec, 480.0, 260.0, true));
            let mut state = ChartState::default();
            world.chart_live_svg = Some(render_chart_svg(&spec, &mut state, 480.0, 260.0, false));
        }
        "both return valid SVG markup containing svg root and chart geometry" => {
            for svg in [
                world.chart_static_svg.as_deref().expect("static svg"),
                world.chart_live_svg.as_deref().expect("live svg"),
            ] {
                assert!(svg.starts_with("<svg"));
                assert!(svg.contains("</svg>"));
                assert!(svg.contains("<path") || svg.contains("<rect") || svg.contains("<line"));
            }
        }
        "parse_markdown parses headings, fenced Rust code, blockquote, list item, link, and inline styles" => {
            let md = "# Hello Web\n\n> Quoted **bold** *italic* `code`\n\n- List item\n\n[Draki](https://draki.dev)\n\n```rust\nfn main() {}\n```";
            let node: WebNode<()> = parse_markdown(md);
            let tree = render_tree(&node, None);
            world.markdown_html = Some(tree.html);
        }
        "the rendered HTML contains semantic h1, pre/code with data-lang, blockquote, li, and anchor tags" => {
            let html = world.markdown_html.as_deref().expect("markdown_html");
            assert!(html.contains("<h1"));
            assert!(html.contains("<blockquote"));
            assert!(html.contains("<li"));
            assert!(html.contains("<a "));
            assert!(html.contains("data-lang=\"rust\""));
            assert!(html.contains("<pre"));
            assert!(html.contains("<code"));
        }
        "render_document_html wraps a tree containing hover/focus styles and malicious XSS payloads in title, text, and mount_id" => {
            let node: WebNode<()> = button(text("<script>alert(1)</script>"))
                .hover_style(WebStyle::new().bg(WebColor::rgb(59, 130, 246)))
                .focus_style(
                    WebStyle::new()
                        .border(2.0, WebColor::rgb(96, 165, 250))
                        .custom_prop("outline", "2px solid </style><script>x()</script>"),
                );
            let tree = render_tree(&node, None);
            let doc = render_document_html(
                &tree,
                "<title></title><script>evil()</script>",
                ThemeMode::Dark,
                "root\" onclick=\"alert(1)",
            );
            world.document_html = Some(doc);
        }
        "scoped CSS contains :hover and :focus rules and all HTML/script/style-closing injections are escaped" => {
            let doc = world.document_html.as_deref().expect("document_html");
            assert!(doc.contains(":hover {"));
            assert!(doc.contains(":focus {"));
            assert!(doc.contains("border: 2px solid #60a5fa"));
            assert!(!doc.contains("<script>alert(1)</script>"));
            assert!(!doc.contains("<script>evil()</script>"));
            assert!(!doc.contains("</style><script>x()</script>"));
            assert!(!doc.contains("<script>x()</script>"));
            assert!(!doc.contains("outline:"));
            assert!(!doc.contains(r#"onclick="alert(1)""#));
            assert!(doc.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        }
        other => panic!("Unrecognized @web-rs BDD step (line {}): {other}", step.line),
    }
}

#[test]
fn bdd_web_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<WebWorld>(&feature, "@web-rs", exec_web_step);
    assert_eq!(executed, 5);
}

#[cfg(feature = "devtools")]
#[test]
fn bdd_web_devtools_scenarios() {
    use draki_web_core::draki_devtools::{DevToolsCommand, StyleOverride};

    #[derive(Default)]
    struct DevToolsWorld {
        driver: Option<WebTestDriver<InteractiveApp>>,
    }

    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<DevToolsWorld>(&feature, "@web-rs-devtools", |w, step| {
        match step.text.as_str() {
            "a mounted WebTestDriver with DevTools enabled for an interactive WebApplication" => {
                let driver = WebAppBuilder::new(InteractiveApp::new())
                    .target_platform(TargetPlatform::Wasm)
                    .devtools(true)
                    .into_driver()
                    .expect("mount devtools driver");
                w.driver = Some(driver);
            }
            "DevTools commands toggle layout_explain, apply style overrides, click_node, focus_input, and type_into" => {
                let driver = w.driver.as_mut().expect("driver");
                driver
                    .devtools_command(DevToolsCommand::ToggleLayoutExplain { enabled: true })
                    .expect("layout explain");
                driver
                    .devtools_command(DevToolsCommand::SetStyleOverride {
                        node_id: "count-label".into(),
                        patch: StyleOverride {
                            bg: Some("#1e293b".into()),
                            ..Default::default()
                        },
                    })
                    .expect("style override");
                driver
                    .devtools_command(DevToolsCommand::ClickNode {
                        test_id: "inc-btn".into(),
                        button: None,
                        window_label: Some("main".into()),
                    })
                    .expect("click_node");
                driver
                    .devtools_command(DevToolsCommand::FocusInput {
                        id: "search-input".into(),
                        window_label: None,
                    })
                    .expect("focus_input");
                // Verify FocusInput takes effect independently before TypeInto runs.
                assert_eq!(driver.focused_id(), Some("search-input"));
                driver
                    .devtools_command(DevToolsCommand::TypeInto {
                        test_id: "search-input".into(),
                        text: "stale-prefix".into(),
                        clear: Some(true),
                        window_label: None,
                    })
                    .expect("seed text");
                driver
                    .devtools_command(DevToolsCommand::TypeInto {
                        test_id: "search-input".into(),
                        text: "+tail".into(),
                        clear: Some(false),
                        window_label: None,
                    })
                    .expect("append text");
                assert_eq!(driver.app().query, "stale-prefix+tail");
                driver
                    .devtools_command(DevToolsCommand::TypeInto {
                        test_id: "search-input".into(),
                        text: "你好 web".into(),
                        clear: None,
                        window_label: None,
                    })
                    .expect("default clear replace");
            }
            "WebTestDriver exposes matching DevTools snapshot, live nodes, windows, scoped override CSS, and updated UI state" => {
                let driver = w.driver.as_ref().expect("driver");
                let snap = driver.devtools_snapshot().expect("snapshot");
                assert_eq!(snap.engine, "web");
                assert!(snap.layout_explain);
                assert_eq!(
                    snap.style_overrides
                        .get("count-label")
                        .and_then(|ov| ov.bg.as_deref()),
                    Some("#1e293b")
                );
                let wins = driver.devtools_windows().expect("windows");
                assert_eq!(wins.focused_window.as_deref(), Some("main"));
                assert_eq!(wins.windows.len(), 1);
                assert_eq!(wins.windows[0].label, "main");
                let nodes = driver.devtools_nodes().expect("nodes");
                assert!(nodes.frame_seq >= 1);
                assert!(nodes.nodes.iter().any(|n| n.test_id.as_deref() == Some("count-label")));
                assert!(driver.scoped_css().contains("background-color: #1e293b !important;"));
                assert!(driver.scoped_css().contains("outline: 1px solid rgba(56, 189, 248, 0.35)"));
                assert_eq!(driver.app().count, 1);
                assert_eq!(driver.app().query, "你好 web");
                assert_eq!(driver.focused_id(), Some("search-input"));
            }
            other => panic!(
                "Unrecognized @web-rs-devtools step (line {}): {other}",
                step.line
            ),
        }
    });
    assert_eq!(executed, 1);
}
