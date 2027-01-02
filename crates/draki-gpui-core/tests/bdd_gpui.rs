use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_gpui_core::devtools::{
    GpuiDevTools, GpuiDevToolsAction, NodeDebugMeta, active_hub, apply_node_devtools_style,
    apply_stateful_devtools_style, clear_active_hub, extract_manifest_routes, map_command,
    normalize_debug_node_id, parse_node_debug_index, resolve_node_meta_from_id_path,
};

static GPUI_GLOBAL_LOCK: Mutex<()> = Mutex::new(());

struct GpuiGlobalGuard {
    _lock: MutexGuard<'static, ()>,
}

impl GpuiGlobalGuard {
    fn acquire() -> Self {
        let lock = GPUI_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Self::reset_globals();
        Self { _lock: lock }
    }

    fn reset_globals() {
        clear_active_hub();
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
        draki_runtime::chart_debug::reset_chart_debug_active();
    }
}

impl Drop for GpuiGlobalGuard {
    fn drop(&mut self) {
        Self::reset_globals();
    }
}
use draki_gpui_core::draki_devtools::{DevToolsCommand, DevToolsHub, PointerButton, StyleOverride};
use draki_gpui_core::gpui::{
    AbsoluteLength, DefiniteLength, ImageFormat, InteractiveElement as _, Modifiers, MouseButton,
    NavigationDirection, Rgba, Styled as _, TestAppContext, Visibility, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point, px, size,
};
use draki_gpui_core::recorder::{
    format_gpui_modifiers, map_gpui_mouse_button, select_target_window,
};
use draki_gpui_core::{
    HostWindowConfig, Location, MarkdownBlock, RouterMessage, TextBuffer, ThemeMessage, ThemeMode,
    WindowConfig, WindowOpenOptions, build_window_options, draki_lerp_color, from_gpui_theme_mode,
    from_window_appearance, image_from_bytes, parse_markdown_blocks, rgb_u8, rgba_f32, rgba_u32,
    to_gpui_theme_mode,
};

const SAMPLE_MANIFEST: &str = r#"{
  "engine": "gpui",
  "routes": [
    { "variant": "Home", "pattern": "/", "params": [], "source": "app/page.tsx" },
    { "variant": "Docs", "pattern": "/docs/[slug]", "params": ["slug"], "source": "app/docs/[slug]/page.tsx" }
  ],
  "elements": [
    {
      "id": "page:Home#0",
      "scope": "page:Home",
      "tag": "Container",
      "componentStack": ["HomePage", "Container"],
      "source": { "file": "app/page.tsx", "absFile": "/repo/app/page.tsx", "line": 10, "col": 4 },
      "className": "w-full h-full",
      "children": [
        {
          "id": "page:Home#1",
          "scope": "page:Home",
          "tag": "Button",
          "componentStack": ["HomePage", "GlassSidebar", "KitButton"],
          "source": { "file": "app/page.tsx", "line": 22, "col": 8 },
          "className": "px-4 py-2 rounded-lg bg-blue-600",
          "children": []
        }
      ]
    }
  ]
}"#;

#[derive(Default)]
struct GpuiWorld {
    cfg_transparent: Option<WindowConfig>,
    cfg_opaque: Option<WindowConfig>,
    cfg_frameless: Option<WindowConfig>,
    cfg_positioned: Option<WindowConfig>,
    opts_transparent: Option<WindowOptions>,
    opts_opaque: Option<WindowOptions>,
    opts_frameless: Option<WindowOptions>,
    opts_positioned: Option<WindowOptions>,
    theme_roundtrips: Vec<(ThemeMode, ThemeMode)>,
    appearance_modes: Vec<ThemeMode>,
    lerp_samples: Vec<Rgba>,
    text_buffer: Option<TextBuffer>,
    markdown_blocks: Vec<MarkdownBlock>,
    manifest_json: Option<serde_json::Value>,
    node_index: HashMap<String, NodeDebugMeta>,
    mapped_buttons: Vec<PointerButton>,
    formatted_mods: Vec<String>,
    selected_windows: Vec<Option<u32>>,
}

fn exec_gpui_step(world: &mut GpuiWorld, step: &Step) {
    let text = step.text.as_str();
    match text {
        "WindowConfig converts HostWindowConfig and WindowOpenOptions presets" => {
            let transparent_host = HostWindowConfig {
                title: Some("Draki Studio".into()),
                width: 1440.0,
                height: 900.0,
                min_size: Some((720.0, 480.0)),
                decorations: true,
                transparent_titlebar: true,
                blurred_background: true,
                resizable: false,
                always_on_top: true,
            };
            world.cfg_transparent = Some(
                WindowConfig::from_host_config(&transparent_host, "Fallback")
                    .app_id("dev.draki.studio")
                    .default_theme(ThemeMode::Light),
            );

            let opaque_host = HostWindowConfig {
                title: Some("Opaque Window".into()),
                decorations: true,
                transparent_titlebar: false,
                blurred_background: false,
                always_on_top: false,
                ..Default::default()
            };
            world.cfg_opaque = Some(WindowConfig::from_host_config(&opaque_host, "Unused"));

            let frameless_host = HostWindowConfig {
                title: None,
                decorations: false,
                transparent_titlebar: true,
                blurred_background: false,
                ..Default::default()
            };
            world.cfg_frameless =
                Some(WindowConfig::from_host_config(&frameless_host, "Frameless"));

            let open_opts = WindowOpenOptions::new("inspector")
                .title("Inspector Pane")
                .size(540.0, 420.0)
                .position(150.0, 95.0)
                .decorations(true)
                .transparent_titlebar(false);
            world.cfg_positioned = Some(WindowConfig::from_open_options(&open_opts, "Fallback"));
        }
        "transparent, opaque, frameless, and positioned configs preserve dimensions, min_size, chrome, and traffic light coordinates" =>
        {
            let t = world.cfg_transparent.as_ref().expect("cfg_transparent");
            assert_eq!(t.title, "Draki Studio");
            assert_eq!(t.app_id.as_deref(), Some("dev.draki.studio"));
            assert_eq!(t.width, 1440.0);
            assert_eq!(t.height, 900.0);
            assert_eq!(t.min_size, Some((720.0, 480.0)));
            assert_eq!(t.traffic_light_position, Some((14.0, 14.0)));
            assert_eq!(t.default_theme, ThemeMode::Light);

            let o = world.cfg_opaque.as_ref().expect("cfg_opaque");
            assert_eq!(o.title, "Opaque Window");
            assert_eq!(o.traffic_light_position, None);

            let f = world.cfg_frameless.as_ref().expect("cfg_frameless");
            assert_eq!(f.title, "Frameless");
            assert!(!f.decorations);
            assert_eq!(f.traffic_light_position, None);

            let p = world.cfg_positioned.as_ref().expect("cfg_positioned");
            assert_eq!(p.position, Some((150.0, 95.0)));
            assert_eq!((p.width, p.height), (540.0, 420.0));
        }
        "build_window_options evaluates each WindowConfig against a headless GPUI App context" => {
            let cx = TestAppContext::single();
            cx.update(|app| {
                world.opts_transparent = Some(build_window_options(
                    world.cfg_transparent.as_ref().expect("cfg_transparent"),
                    app,
                ));
                world.opts_opaque = Some(build_window_options(
                    world.cfg_opaque.as_ref().expect("cfg_opaque"),
                    app,
                ));
                world.opts_frameless = Some(build_window_options(
                    world.cfg_frameless.as_ref().expect("cfg_frameless"),
                    app,
                ));
                world.opts_positioned = Some(build_window_options(
                    world.cfg_positioned.as_ref().expect("cfg_positioned"),
                    app,
                ));
            });
        }
        "the resulting GPUI WindowOptions match PopUp vs Normal kind, Blurred vs Opaque background, and TitlebarOptions" =>
        {
            let t = world.opts_transparent.as_ref().expect("opts_transparent");
            #[cfg(target_os = "linux")]
            assert_eq!(t.kind, WindowKind::Floating);
            #[cfg(not(target_os = "linux"))]
            assert_eq!(t.kind, WindowKind::PopUp);
            assert!(!t.is_resizable);
            assert_eq!(t.window_background, WindowBackgroundAppearance::Blurred);
            assert_eq!(t.window_min_size, Some(size(px(720.0), px(480.0))));
            let tbar = t.titlebar.as_ref().expect("transparent titlebar");
            assert!(tbar.appears_transparent);
            assert!(tbar.title.is_none());
            assert_eq!(tbar.traffic_light_position, Some(point(px(14.0), px(14.0))));

            let o = world.opts_opaque.as_ref().expect("opts_opaque");
            assert_eq!(o.kind, WindowKind::Normal);
            assert_eq!(o.window_background, WindowBackgroundAppearance::Opaque);
            let obar = o.titlebar.as_ref().expect("opaque titlebar");
            assert_eq!(obar.title.as_deref(), Some("Opaque Window"));
            assert!(!obar.appears_transparent);

            let f = world.opts_frameless.as_ref().expect("opts_frameless");
            assert!(f.titlebar.is_none());

            let p = world.opts_positioned.as_ref().expect("opts_positioned");
            assert!(matches!(
                p.window_bounds,
                Some(WindowBounds::Windowed(bounds))
                    if bounds.origin == point(px(150.0), px(95.0))
                        && bounds.size == size(px(540.0), px(420.0))
            ));
        }
        "GPUI theme mode and window appearance conversions run across light, dark, and vibrant modes" =>
        {
            world.theme_roundtrips = vec![
                (
                    ThemeMode::Light,
                    from_gpui_theme_mode(to_gpui_theme_mode(ThemeMode::Light)),
                ),
                (
                    ThemeMode::Dark,
                    from_gpui_theme_mode(to_gpui_theme_mode(ThemeMode::Dark)),
                ),
            ];
            world.appearance_modes = vec![
                from_window_appearance(WindowAppearance::Light),
                from_window_appearance(WindowAppearance::VibrantLight),
                from_window_appearance(WindowAppearance::Dark),
                from_window_appearance(WindowAppearance::VibrantDark),
            ];
        }
        "to_gpui_theme_mode and from_gpui_theme_mode roundtrip cleanly and vibrant appearances map to Light and Dark" =>
        {
            for &(expected, actual) in &world.theme_roundtrips {
                assert_eq!(actual, expected);
            }
            assert_eq!(
                world.appearance_modes,
                vec![
                    ThemeMode::Light,
                    ThemeMode::Light,
                    ThemeMode::Dark,
                    ThemeMode::Dark,
                ]
            );
        }
        "RGBA color helpers and draki_lerp_color interpolate red to blue with clamping" => {
            let opaque = Rgba::from(rgb_u8(0x12, 0x34, 0x56));
            assert!((opaque.a - 1.0).abs() < f32::EPSILON);
            let packed = Rgba::from(rgba_u32(0x12, 0x34, 0x56, 0x80));
            assert!((packed.a - 0x80 as f32 / 255.0).abs() < 0.005);

            let red = rgba_f32(255, 0, 0, 0.2);
            let blue = rgba_f32(0, 0, 255, 0.8);
            world.lerp_samples = vec![
                Rgba::from(draki_lerp_color(red, blue, -0.5)),
                Rgba::from(draki_lerp_color(red, blue, 0.25)),
                Rgba::from(draki_lerp_color(red, blue, 1.5)),
            ];
        }
        "channel values and alpha match expected RGBA linear interpolation" => {
            let start = world.lerp_samples[0];
            assert!((start.r - 1.0).abs() < 0.005 && (start.a - 0.2).abs() < 0.005);
            let quarter = world.lerp_samples[1];
            assert!((quarter.r - 0.75).abs() < 0.005);
            assert!((quarter.b - 0.25).abs() < 0.005);
            assert!((quarter.a - 0.35).abs() < 0.005);
            let end = world.lerp_samples[2];
            assert!((end.b - 1.0).abs() < 0.005 && (end.a - 0.8).abs() < 0.005);
        }
        "image_from_bytes infers PNG, JPEG, WebP, SVG, and fallback image formats from filenames" =>
        {
            assert_eq!(image_from_bytes("a.png", &[1]).format, ImageFormat::Png);
            assert_eq!(image_from_bytes("a.jpg", &[1]).format, ImageFormat::Jpeg);
            assert_eq!(image_from_bytes("a.webp", &[1]).format, ImageFormat::Webp);
            assert_eq!(image_from_bytes("a.svg", &[1]).format, ImageFormat::Svg);
            assert_eq!(image_from_bytes("noext", &[1]).format, ImageFormat::Png);
        }
        r#"a headless TextBuffer initialized with "Initial draft""# => {
            world.text_buffer = Some(TextBuffer::with_text("Initial draft"));
        }
        "the TextBuffer contents are replaced with updated Markdown text" => {
            let buf = world.text_buffer.as_mut().expect("text_buffer");
            assert_eq!(buf.text(), "Initial draft");
            buf.set_text("# Updated\n\nBody text");
        }
        "TextBuffer exposes the updated string via text, AsRef, and Display" => {
            let buf = world.text_buffer.as_ref().expect("text_buffer");
            assert_eq!(buf.text(), "# Updated\n\nBody text");
            assert_eq!(buf.as_ref(), "# Updated\n\nBody text");
            assert_eq!(buf.to_string(), "# Updated\n\nBody text");
        }
        "parse_markdown_blocks parses headings, fenced code, blockquotes, lists, dividers, and paragraphs" =>
        {
            let md = "# Title\n\n> Quote line\n\n- Bullet item\n1. Ordered item\n\n---\n\n```rust\nfn main() {}\n```\n\nFinal paragraph";
            world.markdown_blocks = parse_markdown_blocks(md);
        }
        "all expected MarkdownBlock AST variants are emitted in order" => {
            assert_eq!(
                world.markdown_blocks,
                vec![
                    MarkdownBlock::Heading {
                        level: 1,
                        text: "Title".into()
                    },
                    MarkdownBlock::Blockquote("Quote line".into()),
                    MarkdownBlock::BulletItem("Bullet item".into()),
                    MarkdownBlock::OrderedItem {
                        number: 1,
                        text: "Ordered item".into()
                    },
                    MarkdownBlock::Divider,
                    MarkdownBlock::CodeBlock {
                        lang: Some("rust".into()),
                        code: "fn main() {}".into()
                    },
                    MarkdownBlock::Paragraph("Final paragraph".into()),
                ]
            );
        }
        "a GPUI DevTools manifest with nested elements and dynamic routes" => {
            world.manifest_json =
                Some(serde_json::from_str(SAMPLE_MANIFEST).expect("parse sample manifest"));
        }
        "GpuiDevTools indexes the manifest and normalizes loop-suffixed node IDs" => {
            clear_active_hub();
            let manifest = world.manifest_json.as_ref().expect("manifest_json");
            world.node_index = parse_node_debug_index(manifest);

            // Use a dedicated IPC endpoint so ambient DRAKI_DEVTOOLS* env vars never collide.
            let ep = draki_gpui_core::draki_devtools::default_ipc_endpoint("gpui-bdd");
            let dt = GpuiDevTools::start_on_endpoint(
                &ep,
                draki_gpui_core::draki_devtools::CapabilityMode::Control,
                "GPUI BDD",
                SAMPLE_MANIFEST,
            )
            .expect("start GpuiDevTools on private IPC endpoint");
            assert!(dt.is_server_active());
            assert_eq!(dt.endpoint(), Some(ep.as_str()));
            assert_eq!(
                dt.session().map(|s| s.mode()),
                Some(draki_gpui_core::draki_devtools::CapabilityMode::Control)
            );
            assert!(
                active_hub().is_some_and(|h| std::sync::Arc::ptr_eq(&h, dt.hub())),
                "active_hub() must reference the same Arc as dt.hub()"
            );
            assert_eq!(
                dt.node_meta("page:Home#1[4]").map(|m| m.tag.as_str()),
                Some("Button")
            );
            assert_eq!(
                dt.node_meta("page:Home#1-2").map(|m| m.tag.as_str()),
                Some("Button")
            );
            assert!(dt.node_meta("page:Missing#99").is_none());
            drop(dt);
            assert!(active_hub().is_none());
            clear_active_hub();
        }
        "node metadata resolves in O(1) for direct IDs, bracket/dash/underscore loop suffixes, and dot-separated ID paths" =>
        {
            assert_eq!(normalize_debug_node_id("page:Home#1[0]"), "page:Home#1");
            assert_eq!(normalize_debug_node_id("page:Home#1[2,3]"), "page:Home#1");
            assert_eq!(normalize_debug_node_id("page:Home#1-4"), "page:Home#1");
            assert_eq!(normalize_debug_node_id("page:Home#1_0_1"), "page:Home#1");

            let resolved = resolve_node_meta_from_id_path(
                "view-1.page:Home#0.page:Home#1-3.inner",
                &world.node_index,
            )
            .expect("resolve button");
            assert_eq!(resolved.id, "page:Home#1");
            assert_eq!(
                resolved.component_stack_display(),
                "HomePage > GlassSidebar > KitButton"
            );

            let root = world.node_index.get("page:Home#0").expect("root meta");
            assert_eq!(root.source_display().as_deref(), Some("app/page.tsx:10:4"));
            assert_eq!(
                root.source_href().as_deref(),
                Some("file:///repo/app/page.tsx:10")
            );
        }
        "extract_manifest_routes builds concrete navigable URLs for dynamic route parameters" => {
            let routes =
                extract_manifest_routes(world.manifest_json.as_ref().expect("manifest_json"));
            assert_eq!(routes.len(), 2);
            assert_eq!(routes[0].navigable_url(), "/");
            assert_eq!(routes[1].navigable_url(), "/docs/default");
        }
        "map_command translates router, theme, and recording commands into GpuiDevToolsAction" => {
            assert_eq!(
                map_command(DevToolsCommand::RouterPush {
                    url: "/docs/intro".into()
                }),
                GpuiDevToolsAction::Router(RouterMessage::Push(Location::parse("/docs/intro")))
            );
            assert_eq!(
                map_command(DevToolsCommand::ThemeSet {
                    mode: "light".into()
                }),
                GpuiDevToolsAction::Theme(ThemeMessage::SetLight)
            );
            assert_eq!(
                map_command(DevToolsCommand::RecordStart {
                    fps: Some(30),
                    show_overlay: Some(true)
                }),
                GpuiDevToolsAction::Refresh
            );
        }
        "apply_node_devtools_style and apply_stateful_devtools_style apply overrides, highlight ring, and layout-explain outlines" =>
        {
            let hub = DevToolsHub::new("gpui", "Style BDD", SAMPLE_MANIFEST);
            hub.apply_command(DevToolsCommand::SetStyleOverride {
                node_id: "page:Home#1".into(),
                patch: StyleOverride {
                    bg: Some("#112233".into()),
                    color: Some("#abcdef".into()),
                    border_color: Some("#ff00aa".into()),
                    border_width: Some(3.0),
                    padding: Some(12.0),
                    radius: Some(8.0),
                    opacity: Some(0.65),
                    hidden: Some(true),
                },
            });

            let mut styled_div = apply_node_devtools_style(div(), "page:Home#1", &hub);
            let st = styled_div.style();
            assert_eq!(st.opacity, Some(0.65));
            assert_eq!(st.visibility, Some(Visibility::Hidden));
            assert_eq!(
                st.padding.top,
                Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(px(12.0))))
            );
            assert_eq!(
                st.corner_radii.top_left,
                Some(AbsoluteLength::Pixels(px(8.0)))
            );
            assert_eq!(st.border_widths.top, Some(AbsoluteLength::Pixels(px(3.0))));

            hub.apply_command(DevToolsCommand::SelectElement {
                node_id: Some("page:Home#1".into()),
            });
            let mut highlighted =
                apply_stateful_devtools_style(div().id("page:Home#1"), "page:Home#1", &hub);
            assert_eq!(
                highlighted.style().border_widths.top,
                Some(AbsoluteLength::Pixels(px(2.0)))
            );

            hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
            let mut explained = apply_node_devtools_style(div(), "page:Home#0", &hub);
            assert_eq!(
                explained.style().border_widths.top,
                Some(AbsoluteLength::Pixels(px(1.0)))
            );
        }
        "map_gpui_mouse_button and format_gpui_modifiers evaluate pointer and modifier inputs" => {
            world.mapped_buttons = vec![
                map_gpui_mouse_button(MouseButton::Left),
                map_gpui_mouse_button(MouseButton::Right),
                map_gpui_mouse_button(MouseButton::Middle),
                map_gpui_mouse_button(MouseButton::Navigate(NavigationDirection::Back)),
            ];
            let mods = Modifiers {
                control: true,
                alt: true,
                shift: true,
                platform: true,
                function: true,
            };
            world.formatted_mods = format_gpui_modifiers(&mods);
        }
        "mouse buttons map to Left, Right, Middle, and Other and modifiers format in Ctrl, Alt, Shift, Cmd, Fn order" =>
        {
            assert_eq!(
                world.mapped_buttons,
                vec![
                    PointerButton::Left,
                    PointerButton::Right,
                    PointerButton::Middle,
                    PointerButton::Other,
                ]
            );
            assert_eq!(
                world.formatted_mods,
                vec!["Ctrl", "Alt", "Shift", "Cmd", "Fn"]
            );
        }
        "select_target_window matches exact, case-insensitive, partial, app-name, zero-dimension, and unmatched candidates" =>
        {
            use draki_gpui_core::recorder::WindowCaptureInfo;

            let windows = vec![
                WindowCaptureInfo {
                    id: 10,
                    title: "Exact Match".into(),
                    app_name: "ZeroApp".into(),
                    width: 0,
                    height: 0,
                },
                WindowCaptureInfo {
                    id: 11,
                    title: "Hidden Zero Only".into(),
                    app_name: "HiddenApp".into(),
                    width: 0,
                    height: 0,
                },
                WindowCaptureInfo {
                    id: 20,
                    title: "Draki Notes — Workspace".into(),
                    app_name: "draki-notes".into(),
                    width: 1280,
                    height: 800,
                },
                WindowCaptureInfo {
                    id: 30,
                    title: "Exact Match".into(),
                    app_name: "other".into(),
                    width: 800,
                    height: 600,
                },
            ];
            world.selected_windows = vec![
                select_target_window(&windows, "Exact Match"),
                select_target_window(&windows, "exact match"),
                select_target_window(&windows, "Draki Notes"),
                select_target_window(&windows, "draki-notes"),
                select_target_window(&windows, "Hidden Zero Only"),
                select_target_window(&windows, "unrelated-title"),
            ];
        }
        "non-zero matching windows win over zero-dimension duplicates, zero-only matches still resolve, and unmatched titles return None" =>
        {
            assert_eq!(
                world.selected_windows,
                vec![Some(30), Some(30), Some(20), Some(20), Some(11), None]
            );
        }
        other => panic!(
            "Unrecognized @gpui-rs BDD step (line {}): {other}",
            step.line
        ),
    }
}

#[test]
fn bdd_gpui_scenarios() {
    let _guard = GpuiGlobalGuard::acquire();
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<GpuiWorld>(&feature, "@gpui-rs", exec_gpui_step);
    assert_eq!(executed, 5);
}

#[cfg(feature = "motion")]
#[test]
fn bdd_gpui_motion_scenarios() {
    let _guard = GpuiGlobalGuard::acquire();
    use draki_gpui_core::motion::{MotionConfig, MotionController, MotionPose};

    #[derive(Default)]
    struct GpuiMotionWorld {
        config: MotionConfig,
        controller: Option<MotionController>,
        settled_enter: Option<MotionPose>,
        mounted_after_exit: Option<bool>,
    }

    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<GpuiMotionWorld>(
        &feature,
        "@gpui-rs-motion",
        |w, step| match step.text.as_str() {
            "a GPUI MotionController with initial, animate, and exit poses" => {
                w.config = MotionConfig {
                    initial: MotionPose {
                        y: 16.0,
                        opacity: 0.0,
                        ..MotionPose::default()
                    },
                    animate: MotionPose::default(),
                    exit: Some(MotionPose {
                        y: -12.0,
                        opacity: 0.0,
                        ..MotionPose::default()
                    }),
                    unmount_on_exit: true,
                    ..MotionConfig::default()
                };
                w.controller = Some(MotionController::new(w.config, true));
            }
            "the controller ticks through enter and then transitions to exit with unmount_on_exit" =>
            {
                let ctrl = w.controller.as_mut().expect("controller");
                for _ in 0..180 {
                    if !ctrl.tick(w.config, 1.0 / 60.0) {
                        break;
                    }
                }
                w.settled_enter = Some(ctrl.current_pose());

                ctrl.set_active_when(w.config, false);
                for _ in 0..180 {
                    if !ctrl.tick(w.config, 1.0 / 60.0) {
                        break;
                    }
                }
                w.mounted_after_exit = Some(ctrl.is_mounted(w.config));
            }
            "the pose settles at animate and unmounts once the exit transition completes" => {
                let pose = w.settled_enter.expect("settled_enter");
                assert!(pose.y.abs() < 0.5);
                assert!((pose.opacity - 1.0).abs() < 0.05);
                assert_eq!(w.mounted_after_exit, Some(false));
            }
            other => panic!(
                "Unrecognized @gpui-rs-motion step (line {}): {other}",
                step.line
            ),
        },
    );
    assert_eq!(executed, 1);
}

#[cfg(feature = "chart")]
#[test]
fn bdd_gpui_chart_scenarios() {
    let _guard = GpuiGlobalGuard::acquire();
    use draki_chart::ChartThemePalette;
    use draki_gpui_core::chart::{
        ChartKind, ChartSeries, ChartSpec, ChartState, DrawCommand, Size, default_dark_palette,
        default_light_palette, render_chart_scene, scene_to_svg,
    };

    #[derive(Default)]
    struct GpuiChartWorld {
        spec: Option<ChartSpec>,
        cmd_count: usize,
        geometry_count: usize,
        dark_svg: Option<String>,
        light_svg: Option<String>,
    }

    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<GpuiChartWorld>(&feature, "@gpui-rs-chart", |w, step| {
        match step.text.as_str() {
            "a bar ChartSpec with three categories" => {
                w.spec = Some(ChartSpec {
                    kind: ChartKind::Bar,
                    labels: vec!["A".into(), "B".into(), "C".into()],
                    series: vec![ChartSeries {
                        label: "Usage".into(),
                        values: vec![12.0, 28.0, 19.0],
                        ..ChartSeries::default()
                    }],
                    animate: false,
                    ..ChartSpec::default()
                });
            }
            "render_chart_scene renders the chart for GPUI in dark mode" => {
                let spec = w.spec.as_ref().expect("spec");
                let mut state = ChartState::default();
                state.sync_spec(spec);
                let dark_scene = render_chart_scene(spec, &state, Size::new(420.0, 240.0), true);
                let light_scene = render_chart_scene(spec, &state, Size::new(420.0, 240.0), false);
                w.cmd_count = dark_scene.commands.len();
                w.geometry_count = dark_scene
                    .commands
                    .iter()
                    .filter(|cmd| {
                        matches!(
                            cmd,
                            DrawCommand::FillRect { .. } | DrawCommand::FillPath { .. }
                        )
                    })
                    .count();
                w.dark_svg = Some(scene_to_svg(&dark_scene));
                w.light_svg = Some(scene_to_svg(&light_scene));
            }
            "the scene contains geometry draw commands and converts cleanly to SVG" => {
                assert!(w.cmd_count > 0);
                assert!(
                    w.geometry_count >= 3,
                    "expected at least 3 bar geometry commands, got {}",
                    w.geometry_count
                );
                let svg = w.dark_svg.as_deref().expect("dark svg");
                let light_svg = w.light_svg.as_deref().expect("light svg");
                assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
                assert!(!svg.contains("NaN") && !svg.contains("inf"));
                assert!(
                    svg.contains("<rect ") || svg.contains("<path "),
                    "expected bar <rect or <path geometry in SVG: {svg}"
                );
                let dark_series_fill = default_dark_palette()[0].scale_alpha(0.86).to_css_rgba();
                let light_series_fill = default_light_palette()[0].scale_alpha(0.86).to_css_rgba();
                let dark_muted = ChartThemePalette::resolve(true).muted.to_css_rgba();
                assert!(
                    svg.contains(&dark_series_fill),
                    "expected dark series color {dark_series_fill} in SVG"
                );
                assert!(
                    !svg.contains(&light_series_fill),
                    "dark mode SVG must not use light series color {light_series_fill}"
                );
                assert!(
                    light_svg.contains(&light_series_fill),
                    "expected light series color {light_series_fill} in light SVG"
                );
                assert!(
                    svg.contains(&dark_muted),
                    "expected dark axis/muted color {dark_muted} in SVG"
                );
                assert_ne!(
                    svg, light_svg,
                    "dark mode SVG must differ from light mode SVG"
                );
            }
            other => panic!(
                "Unrecognized @gpui-rs-chart step (line {}): {other}",
                step.line
            ),
        }
    });
    assert_eq!(executed, 1);
}

#[test]
fn hub_refcount_drives_chart_debug_active_gate_to_zero_on_drop() {
    use draki_runtime::chart_debug::{active_chart_debug_count, is_chart_debug_active};

    let _guard = GpuiGlobalGuard::acquire();
    assert_eq!(active_chart_debug_count(), 0);
    assert!(!is_chart_debug_active());

    let hub_a = DevToolsHub::with_build_id("gpui", "Gate A", 0x101);
    let hub_b = DevToolsHub::with_build_id("gpui", "Gate B", 0x202);
    assert_eq!(active_chart_debug_count(), 0);
    assert!(!is_chart_debug_active());

    let inspector_a = hub_a.register_inspector_active();
    assert_eq!(active_chart_debug_count(), 1);
    assert!(is_chart_debug_active());

    hub_b.set_inspection_active(true);
    assert_eq!(active_chart_debug_count(), 2);

    drop(inspector_a);
    assert_eq!(active_chart_debug_count(), 1);
    assert!(is_chart_debug_active());

    drop(hub_b);
    assert_eq!(active_chart_debug_count(), 0);
    assert!(!is_chart_debug_active());
}
