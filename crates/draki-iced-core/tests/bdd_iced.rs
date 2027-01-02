use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_iced_core::lifecycle::{
    AppCommand, AppLifecycle, EngineKind, HostWindowConfig, IcedLifecycleHost, IcedWindowState,
    PRIMARY_WINDOW_LABEL, PluginError, PluginEvent, SystemEvent, SystemEventListener,
    TargetPlatform, WindowCommand, WindowOpenOptions, window_command_to_task,
    window_settings_from_host, window_settings_from_open_options,
};
use draki_runtime::{Location, ThemeMessage};

static ICED_GLOBAL_LOCK: Mutex<()> = Mutex::new(());

struct IcedGlobalGuard {
    _lock: MutexGuard<'static, ()>,
}

impl IcedGlobalGuard {
    fn acquire() -> Self {
        let lock = ICED_GLOBAL_LOCK
            .lock()
            .expect("ICED_GLOBAL_LOCK mutex poisoned");
        Self::reset_globals();
        Self { _lock: lock }
    }

    fn reset_globals() {
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
    }
}

impl Drop for IcedGlobalGuard {
    fn drop(&mut self) {
        Self::reset_globals();
    }
}

struct EventRecorder(Arc<Mutex<Vec<SystemEvent>>>);

impl SystemEventListener for EventRecorder {
    fn on_system_event(&self, event: &SystemEvent) {
        self.0
            .lock()
            .expect("event recorder mutex poisoned")
            .push(event.clone());
    }
}

#[derive(Default)]
struct IcedWorld {
    host: Option<IcedLifecycleHost>,
    events: Arc<Mutex<Vec<SystemEvent>>>,
    shutdown_count: Arc<AtomicUsize>,
    primary_id: Option<iced::window::Id>,
    secondary_id: Option<iced::window::Id>,
    settings_default: Option<iced::window::Settings>,
    settings_titlebar: Option<iced::window::Settings>,
    settings_blur: Option<iced::window::Settings>,
    settings_open: Option<iced::window::Settings>,
    window_state: Option<IcedWindowState>,
    preview_id: Option<iced::window::Id>,
    ephemeral_removed_first: Option<bool>,
    ephemeral_removed_second: Option<bool>,
    ephemeral_id_after_remove: Option<iced::window::Id>,
    missing_close_units: Option<usize>,
    redundant_title_changed: Option<bool>,
    redundant_toggle_changed: Option<bool>,
    redundant_toggle_units: Option<usize>,
}

fn exec_iced_step(world: &mut IcedWorld, step: &Step) {
    let text = step.text.as_str();
    match text {
        "an IcedLifecycleHost with command capacity 3 and a shutdown counter" => {
            let events = Arc::new(Mutex::new(Vec::new()));
            let shutdown_count = Arc::new(AtomicUsize::new(0));
            let shutdown_counter = Arc::clone(&shutdown_count);

            let mut lc = AppLifecycle::with_target_and_capacity(
                "Draki Iced BDD",
                "dev.draki.iced.bdd",
                EngineKind::Iced,
                TargetPlatform::current(),
                3,
            );
            lc.add_listener(Arc::new(EventRecorder(Arc::clone(&events))));
            lc.on_shutdown(move |_ctx| {
                shutdown_counter.fetch_add(1, Ordering::SeqCst);
            });

            world.events = events;
            world.shutdown_count = shutdown_count;
            world.host = Some(IcedLifecycleHost::new(lc, HostWindowConfig::default()));
        }
        r#"the host boots and registers primary window "main" and secondary window "inspector""# => {
            let host = world.host.as_mut().expect("host initialized");
            host.boot().expect("host boot succeeds");
            let main_id = iced::window::Id::unique();
            host.window_state_mut().set_primary_window(main_id);

            let sec_opts = WindowOpenOptions::new("inspector")
                .title("Inspector")
                .decorations(true);
            let _task: iced::Task<()> =
                host.handle_window_command(WindowCommand::Open(sec_opts), None);
            let sec_id = host
                .window_state()
                .window_id_for("inspector")
                .expect("secondary window id tracked");

            world.primary_id = Some(main_id);
            world.secondary_id = Some(sec_id);
        }
        r#"window label and ID mappings resolve bidirectionally for "main" and "inspector""# => {
            let host = world.host.as_ref().expect("host");
            let main_id = world.primary_id.expect("primary_id");
            let sec_id = world.secondary_id.expect("secondary_id");
            assert_eq!(
                host.window_state().window_id_for(PRIMARY_WINDOW_LABEL),
                Some(main_id)
            );
            assert_eq!(
                host.window_state().label_for_window(main_id),
                Some(PRIMARY_WINDOW_LABEL)
            );
            assert_eq!(host.window_state().window_id_for("inspector"), Some(sec_id));
            assert_eq!(
                host.window_state().label_for_window(sec_id),
                Some("inspector")
            );
        }
        "SetTitle and SetDecorations state transitions are idempotent for both windows" => {
            let host = world.host.as_mut().expect("host");
            assert!(host.window_state_mut().set_title("Main Title".to_string()));
            assert!(!host.window_state_mut().set_title("Main Title".to_string()));
            assert!(!host.window_state_mut().apply_decorations(true));
            assert!(host.window_state_mut().apply_decorations(false));
            assert!(!host.window_state_mut().apply_decorations(false));

            assert!(
                host.window_state_mut()
                    .set_title_for("inspector", "Live Inspector".to_string())
            );
            assert!(
                !host
                    .window_state_mut()
                    .set_title_for("inspector", "Live Inspector".to_string())
            );
            assert!(
                !host
                    .window_state_mut()
                    .apply_decorations_for("inspector", true)
            );
            assert!(
                host.window_state_mut()
                    .apply_decorations_for("inspector", false)
            );
            assert!(
                !host
                    .window_state_mut()
                    .apply_decorations_for("inspector", false)
            );
        }
        "mark_window_ready fires at most once per window" => {
            let host = world.host.as_mut().expect("host");
            assert!(host.window_state_mut().mark_window_ready());
            assert!(!host.window_state_mut().mark_window_ready());
            assert!(host.window_state_mut().mark_window_ready_for("inspector"));
            assert!(!host.window_state_mut().mark_window_ready_for("inspector"));
        }
        "the bounded command queue preserves FIFO order and rejects overflow at capacity 3" => {
            let host = world.host.as_ref().expect("host");
            let handle = host.handle();
            handle.navigate("/settings").expect("enqueue 1");
            handle.set_theme(ThemeMessage::Toggle).expect("enqueue 2");
            handle
                .emit_plugin_event("opener", "open_url", "https://draki.dev")
                .expect("enqueue 3");
            assert!(matches!(handle.exit(), Err(PluginError::CommandQueueFull)));

            let rx = host.command_receiver();
            assert_eq!(
                rx.try_recv().expect("recv 1"),
                AppCommand::Navigate(Location::parse("/settings"))
            );
            assert_eq!(
                rx.try_recv().expect("recv 2"),
                AppCommand::Theme(ThemeMessage::Toggle)
            );
            assert_eq!(
                rx.try_recv().expect("recv 3"),
                AppCommand::Plugin(PluginEvent::new("opener", "open_url", "https://draki.dev"))
            );
        }
        "shutdown is called twice and the host drops" => {
            let host = world.host.take().expect("host");
            host.shutdown();
            host.shutdown();
            drop(host);
        }
        "shutdown hooks execute exactly once and system events record Booted and ShuttingDown" => {
            assert_eq!(world.shutdown_count.load(Ordering::SeqCst), 1);
            let recorded = world.events.lock().expect("events lock");
            assert_eq!(
                *recorded,
                vec![SystemEvent::Booted, SystemEvent::ShuttingDown]
            );
        }
        "window_settings_from_host converts default, transparent-titlebar, and blurred-frameless configs" =>
        {
            world.settings_default = Some(window_settings_from_host(&HostWindowConfig::default()));
            world.settings_titlebar = Some(window_settings_from_host(&HostWindowConfig {
                transparent_titlebar: true,
                blurred_background: false,
                ..Default::default()
            }));
            world.settings_blur = Some(window_settings_from_host(&HostWindowConfig {
                width: 1440.0,
                height: 900.0,
                min_size: Some((800.0, 600.0)),
                decorations: false,
                resizable: false,
                always_on_top: true,
                transparent_titlebar: false,
                blurred_background: true,
                ..Default::default()
            }));
        }
        "default settings use 1280x820 normal decorated resizable non-blurred geometry" => {
            let s = world.settings_default.as_ref().expect("default settings");
            assert_eq!(s.size, iced::Size::new(1280.0, 820.0));
            assert_eq!(s.min_size, None);
            assert!(s.decorations);
            assert!(s.resizable);
            assert!(!s.transparent);
            assert!(!s.blur);
            assert_eq!(s.level, iced::window::Level::Normal);
        }
        "transparent-titlebar config keeps blur disabled while enabling frameless chrome where supported" =>
        {
            let s = world.settings_titlebar.as_ref().expect("titlebar settings");
            assert!(!s.transparent);
            assert!(!s.blur);
            #[cfg(target_os = "macos")]
            {
                assert!(s.platform_specific.title_hidden);
                assert!(s.platform_specific.titlebar_transparent);
                assert!(s.platform_specific.fullsize_content_view);
            }
        }
        "blurred-frameless config sets transparent, blur, non-decorated, non-resizable, AlwaysOnTop, and min_size" =>
        {
            let s = world.settings_blur.as_ref().expect("blur settings");
            assert_eq!(s.size, iced::Size::new(1440.0, 900.0));
            assert_eq!(s.min_size, Some(iced::Size::new(800.0, 600.0)));
            assert!(!s.decorations);
            assert!(!s.resizable);
            assert!(s.transparent);
            assert!(s.blur);
            assert_eq!(s.level, iced::window::Level::AlwaysOnTop);
        }
        "window_settings_from_open_options converts a secondary window at position (160, 90)" => {
            let opts = WindowOpenOptions::new("palette")
                .size(500.0, 320.0)
                .position(160.0, 90.0);
            world.settings_open = Some(window_settings_from_open_options(&opts));
        }
        "the resulting Iced Settings position is Specific(160, 90)" => {
            let s = world.settings_open.as_ref().expect("open settings");
            assert_eq!(s.size, iced::Size::new(500.0, 320.0));
            assert!(matches!(
                s.position,
                iced::window::Position::Specific(pt) if pt == iced::Point::new(160.0, 90.0)
            ));
        }
        r#"an IcedWindowState with tracked primary window "main""# => {
            let mut state = IcedWindowState::from_config(&HostWindowConfig::default());
            state.set_primary_window(iced::window::Id::unique());
            world.window_state = Some(state);
        }
        "window_command_to_task dispatches Open, Target SetTitle, Target SetDecorations, Resize, Position, Visibility, AlwaysOnTop, Focus, Screenshot, and Close commands" =>
        {
            fn on_shot(id: u64, _shot: iced::window::Screenshot) -> u64 {
                id
            }

            let state = world.window_state.as_mut().expect("window_state");
            let main_id = state.primary_window().expect("primary window registered");

            // 1. Open secondary window "preview" and verify initial tracking state.
            let preview_opts = WindowOpenOptions::new("preview")
                .title("Preview")
                .decorations(true);
            let open_task: iced::Task<u64> =
                window_command_to_task(state, WindowCommand::Open(preview_opts), Some(on_shot));
            assert!(open_task.units() > 0, "Open must produce a non-empty task");
            let preview_id = state
                .window_id_for("preview")
                .expect("preview window id tracked");
            assert_eq!(state.label_for_window(preview_id), Some("preview"));
            assert_eq!(state.title_override_for("preview"), Some("Preview"));
            assert_eq!(state.decorations_enabled_for("preview"), Some(true));
            world.preview_id = Some(preview_id);

            // 2. Targeted SetTitle updates "preview" only and is idempotent.
            let set_title_task: iced::Task<u64> = window_command_to_task(
                state,
                WindowCommand::for_window("preview", WindowCommand::SetTitle("Preview v2".into())),
                Some(on_shot),
            );
            assert_eq!(set_title_task.units(), 0, "SetTitle updates state only");
            assert_eq!(state.title_override_for("preview"), Some("Preview v2"));
            assert_eq!(state.title_override(), None);
            world.redundant_title_changed =
                Some(state.set_title_for("preview", "Preview v2".into()));

            // 3. Targeted SetDecorations toggles once and suppresses redundant toggles.
            let toggle_task: iced::Task<u64> = window_command_to_task(
                state,
                WindowCommand::for_window("preview", WindowCommand::SetDecorations(false)),
                Some(on_shot),
            );
            assert!(
                toggle_task.units() > 0,
                "first SetDecorations change must schedule toggle task"
            );
            assert_eq!(state.decorations_enabled_for("preview"), Some(false));
            assert!(state.decorations_enabled());

            let redundant_task: iced::Task<u64> = window_command_to_task(
                state,
                WindowCommand::for_window("preview", WindowCommand::SetDecorations(false)),
                Some(on_shot),
            );
            world.redundant_toggle_units = Some(redundant_task.units());
            world.redundant_toggle_changed = Some(state.apply_decorations_for("preview", false));

            // 4. Primary window geometry, visibility, level, focus, and screenshot commands produce tasks
            // without corrupting tracked window mappings.
            for cmd in [
                WindowCommand::SetSize {
                    width: 960.0,
                    height: 640.0,
                },
                WindowCommand::SetPosition { x: 40.0, y: 50.0 },
                WindowCommand::SetMinimized(false),
                WindowCommand::SetMaximized(false),
                WindowCommand::SetVisible(true),
                WindowCommand::SetAlwaysOnTop(true),
                WindowCommand::Focus,
                WindowCommand::RequestScreenshot { request_id: 7 },
            ] {
                let task: iced::Task<u64> = window_command_to_task(state, cmd, Some(on_shot));
                assert!(task.units() > 0, "window action must emit an Iced task");
            }
            let no_cb_shot: iced::Task<u64> = window_command_to_task(
                state,
                WindowCommand::RequestScreenshot { request_id: 8 },
                None,
            );
            assert_eq!(
                no_cb_shot.units(),
                0,
                "RequestScreenshot without callback must return Task::none"
            );

            // 5. Close on an open secondary window schedules close and cleans up cleanly on removal.
            let ephemeral_opts = WindowOpenOptions::new("ephemeral").title("Ephemeral");
            let _open_eph: iced::Task<u64> =
                window_command_to_task(state, WindowCommand::Open(ephemeral_opts), None);
            let eph_id = state
                .window_id_for("ephemeral")
                .expect("ephemeral window registered");
            let close_eph: iced::Task<u64> = window_command_to_task(
                state,
                WindowCommand::for_window("ephemeral", WindowCommand::Close),
                None,
            );
            assert!(
                close_eph.units() > 0,
                "Close on tracked secondary window must schedule close task"
            );
            world.ephemeral_removed_first = Some(state.remove_secondary_window("ephemeral"));
            world.ephemeral_removed_second = Some(state.remove_secondary_window("ephemeral"));
            world.ephemeral_id_after_remove = state.window_id_for("ephemeral");
            assert_eq!(state.label_for_window(eph_id), None);

            // 6. Close and updates targeting a missing window return Task::none gracefully without side effects.
            let close_missing: iced::Task<u64> = window_command_to_task(
                state,
                WindowCommand::for_window("nonexistent", WindowCommand::Close),
                None,
            );
            world.missing_close_units = Some(close_missing.units());
            let _missing_title: iced::Task<u64> = window_command_to_task(
                state,
                WindowCommand::for_window("nonexistent", WindowCommand::SetTitle("Ghost".into())),
                None,
            );
            assert_eq!(state.title_override_for("nonexistent"), None);
            assert_eq!(state.decorations_enabled_for("nonexistent"), None);

            // 7. Primary Close produces a task while preserving primary/preview tracking until close completes.
            let close_primary: iced::Task<u64> =
                window_command_to_task(state, WindowCommand::Close, None);
            assert!(close_primary.units() > 0);
            assert_eq!(state.primary_window(), Some(main_id));
        }
        r#"the secondary window "preview" is registered with its updated title and toggled decorations"# =>
        {
            let state = world.window_state.as_ref().expect("window_state");
            let preview_id = world.preview_id.expect("preview_id");
            assert_eq!(state.window_id_for("preview"), Some(preview_id));
            assert_eq!(state.label_for_window(preview_id), Some("preview"));
            assert_eq!(state.title_override_for("preview"), Some("Preview v2"));
            assert_eq!(state.decorations_enabled_for("preview"), Some(false));
            assert_eq!(world.redundant_title_changed, Some(false));
            assert_eq!(world.ephemeral_removed_first, Some(true));
            assert_eq!(world.ephemeral_removed_second, Some(false));
            assert_eq!(world.ephemeral_id_after_remove, None);
            assert_eq!(world.missing_close_units, Some(0));
        }
        "repeated SetDecorations with the same value performs no redundant toggle" => {
            assert_eq!(world.redundant_toggle_changed, Some(false));
            assert_eq!(world.redundant_toggle_units, Some(0));
        }
        other => panic!(
            "Unrecognized @iced-rs BDD step (line {}): {other}",
            step.line
        ),
    }
}

#[test]
fn bdd_iced_scenarios() {
    let _guard = IcedGlobalGuard::acquire();
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<IcedWorld>(&feature, "@iced-rs", exec_iced_step);
    assert_eq!(executed, 3);
}

#[cfg(feature = "motion")]
#[test]
fn bdd_iced_motion_scenarios() {
    let _guard = IcedGlobalGuard::acquire();
    use draki_iced_core::motion::{
        LayoutDelta, MotionConfig, MotionController, MotionPose, pose_to_transform,
    };

    #[derive(Default)]
    struct MotionWorld {
        config: MotionConfig,
        controller: Option<MotionController>,
        transform: Option<iced::Transformation>,
    }

    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<MotionWorld>(&feature, "@iced-rs-motion", |w, step| {
        match step.text.as_str() {
            "an Iced MotionController configured with enter offset and layout delta" => {
                w.config = MotionConfig {
                    initial: MotionPose {
                        y: 24.0,
                        opacity: 0.0,
                        ..MotionPose::default()
                    },
                    animate: MotionPose::default(),
                    ..MotionConfig::default()
                };
                w.controller = Some(MotionController::new(w.config, true));
            }
            "pose_to_transform computes the Iced 2D affine transform and the controller ticks forward" =>
            {
                let ctrl = w.controller.as_mut().expect("controller");
                let bounds =
                    iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(200.0, 80.0));
                let flip = LayoutDelta {
                    dx: 10.0,
                    dy: -4.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                };
                w.transform = Some(pose_to_transform(ctrl.current_pose(), flip, bounds));
                for _ in 0..180 {
                    if !ctrl.tick(w.config, 1.0 / 60.0) {
                        break;
                    }
                }
            }
            "the animation progresses toward the target pose and settles cleanly" => {
                assert!(w.transform.is_some());
                let pose = w.controller.as_ref().expect("controller").current_pose();
                assert!(
                    pose.y.abs() < 0.5,
                    "expected settled y near 0, got {}",
                    pose.y
                );
                assert!(
                    (pose.opacity - 1.0).abs() < 0.05,
                    "expected settled opacity near 1, got {}",
                    pose.opacity
                );
            }
            other => panic!(
                "Unrecognized @iced-rs-motion step (line {}): {other}",
                step.line
            ),
        }
    });
    assert_eq!(executed, 1);
}

#[cfg(feature = "chart")]
#[test]
fn bdd_iced_chart_scenarios() {
    let _guard = IcedGlobalGuard::acquire();
    use draki_iced_core::chart::{
        ChartKind, ChartSeries, ChartSpec, ChartState, DrakiChartProgram, Size,
        default_dark_palette, render_chart_scene, scene_to_svg,
    };

    #[derive(Default)]
    struct ChartWorld {
        spec: Option<ChartSpec>,
        program: Option<DrakiChartProgram<()>>,
        svg: Option<String>,
    }

    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<ChartWorld>(&feature, "@iced-rs-chart", |w, step| {
        match step.text.as_str() {
            "a line ChartSpec with two points" => {
                w.spec = Some(ChartSpec {
                    kind: ChartKind::Line,
                    labels: vec!["Jan".into(), "Feb".into()],
                    series: vec![ChartSeries {
                        label: "Revenue".into(),
                        values: vec![10.0, 25.0],
                        ..ChartSeries::default()
                    }],
                    animate: false,
                    ..ChartSpec::default()
                });
            }
            r#"DrakiChartProgram is configured with debug ID "iced-revenue" and rendered into a ChartScene"# =>
            {
                let spec = w.spec.clone().expect("spec");
                let mut state = ChartState::default();
                state.sync_spec(&spec);
                let scene = render_chart_scene(&spec, &state, Size::new(400.0, 240.0), true);
                w.svg = Some(scene_to_svg(&scene));
                w.program = Some(DrakiChartProgram::new(spec).with_debug_id("iced-revenue"));
            }
            r#"the program stores debug ID "iced-revenue" and scene_to_svg produces a valid SVG document"# =>
            {
                let prog = w.program.as_ref().expect("program");
                assert_eq!(prog.debug_id.as_deref(), Some("iced-revenue"));
                let svg = w.svg.as_deref().expect("svg");
                assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
                assert!(!svg.contains("NaN") && !svg.contains("inf"));
                assert!(
                    svg.contains("<path ") || svg.contains("<rect "),
                    "expected chart <path or <rect geometry in SVG: {svg}"
                );
                let dark_stroke = default_dark_palette()[0].to_css_rgba();
                assert!(
                    svg.contains(&dark_stroke),
                    "expected dark series color {dark_stroke} in SVG"
                );
                assert!(svg.contains(">Jan<") && svg.contains(">Feb<"));
            }
            other => panic!(
                "Unrecognized @iced-rs-chart step (line {}): {other}",
                step.line
            ),
        }
    });
    assert_eq!(executed, 1);
}

#[cfg(feature = "lottie")]
#[test]
fn bdd_iced_lottie_scenarios() {
    let _guard = IcedGlobalGuard::acquire();
    use draki_iced_core::lottie::{DrakiLottieProgram, DrakiLottieSpec};

    static TIMELINE: [usize; 4] = [0, 1, 2, 3];
    static SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 64.0,
        height: 64.0,
        fps: 10.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[],
        timeline: &TIMELINE,
    };

    #[derive(Default)]
    struct LottieWorld {
        loop_frame: Option<(usize, bool)>,
        oneshot_frame: Option<(usize, bool)>,
    }

    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<LottieWorld>(&feature, "@iced-rs-lottie", |w, step| {
        match step.text.as_str() {
            "a static DrakiLottieSpec with 4 timeline frames at 10 fps" => {}
            "DrakiLottieProgram resolves frames in looping mode and one-shot mode" => {
                let looping = DrakiLottieProgram {
                    spec: &SPEC,
                    speed: 1.0,
                    looping: true,
                    playing: true,
                };
                let oneshot = DrakiLottieProgram {
                    spec: &SPEC,
                    speed: 1.0,
                    looping: false,
                    playing: true,
                };
                w.loop_frame = Some(looping.resolve_frame(0.55));
                w.oneshot_frame = Some(oneshot.resolve_frame(0.55));
            }
            "looping wraps around frame indices while one-shot clamps at the final frame" => {
                assert_eq!(w.loop_frame, Some((1, true)));
                assert_eq!(w.oneshot_frame, Some((3, false)));
            }
            other => panic!(
                "Unrecognized @iced-rs-lottie step (line {}): {other}",
                step.line
            ),
        }
    });
    assert_eq!(executed, 1);
}

#[cfg(feature = "devtools")]
#[test]
fn bdd_iced_devtools_scenarios() {
    let _guard = IcedGlobalGuard::acquire();
    use draki_iced_core::devtools::{IcedDevToolsPoll, map_command};
    use draki_iced_core::draki_devtools::{DevToolsCommand, DevToolsInputEvent};
    use draki_runtime::RouterMessage;

    #[derive(Default)]
    struct DevToolsWorld {
        mapped: Vec<IcedDevToolsPoll>,
    }

    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<DevToolsWorld>(
        &feature,
        "@iced-rs-devtools",
        |w, step| match step.text.as_str() {
            "IcedDevTools maps RouterPush, RouterBack, ThemeSet, InjectInput, and RecordStart commands" =>
            {
                w.mapped = vec![
                    map_command(DevToolsCommand::RouterPush {
                        url: "/docs".into(),
                    }),
                    map_command(DevToolsCommand::RouterBack),
                    map_command(DevToolsCommand::ThemeSet {
                        mode: "light".into(),
                    }),
                    map_command(DevToolsCommand::InjectInput {
                        event: DevToolsInputEvent::MouseMove { x: 120.0, y: 80.0 },
                        window_label: None,
                        test_id: None,
                    }),
                    map_command(DevToolsCommand::RecordStart {
                        fps: Some(15),
                        show_overlay: Some(true),
                    }),
                    map_command(DevToolsCommand::FocusWindow {
                        label: "inspector".into(),
                    }),
                    map_command(DevToolsCommand::CloseWindow {
                        label: "notes".into(),
                    }),
                    map_command(DevToolsCommand::FocusInput {
                        id: "search".into(),
                        window_label: None,
                    }),
                    map_command(DevToolsCommand::ClickNode {
                        test_id: "save-btn".into(),
                        button: Some("right".into()),
                        window_label: Some("main".into()),
                    }),
                    map_command(DevToolsCommand::TypeInto {
                        test_id: "search".into(),
                        text: "hello".into(),
                        clear: None,
                        window_label: None,
                    }),
                    map_command(DevToolsCommand::ClickNode {
                        test_id: "default-btn".into(),
                        button: None,
                        window_label: None,
                    }),
                ];
            }
            "every DevToolsCommand translates into the expected IcedDevToolsPoll variant" => {
                use draki_iced_core::draki_devtools::PointerButton;

                assert_eq!(
                    w.mapped[0],
                    IcedDevToolsPoll::Router(RouterMessage::Push(Location::parse("/docs")))
                );
                assert_eq!(w.mapped[1], IcedDevToolsPoll::Router(RouterMessage::Back));
                assert_eq!(w.mapped[2], IcedDevToolsPoll::Theme(ThemeMessage::SetLight));
                assert_eq!(
                    w.mapped[3],
                    IcedDevToolsPoll::Input {
                        event: DevToolsInputEvent::MouseMove { x: 120.0, y: 80.0 },
                        window_label: None,
                        test_id: None,
                    }
                );
                assert_eq!(w.mapped[4], IcedDevToolsPoll::Refresh);
                assert_eq!(
                    w.mapped[5],
                    IcedDevToolsPoll::FocusWindow {
                        label: "inspector".into(),
                    }
                );
                assert_eq!(
                    w.mapped[6],
                    IcedDevToolsPoll::CloseWindow {
                        label: "notes".into(),
                    }
                );
                assert_eq!(
                    w.mapped[7],
                    IcedDevToolsPoll::FocusInput {
                        id: "search".into(),
                        window_label: None,
                    }
                );
                assert_eq!(
                    w.mapped[8],
                    IcedDevToolsPoll::ClickNode {
                        test_id: "save-btn".into(),
                        button: PointerButton::Right,
                        window_label: Some("main".into()),
                    }
                );
                assert_eq!(
                    w.mapped[9],
                    IcedDevToolsPoll::TypeInto {
                        test_id: "search".into(),
                        text: "hello".into(),
                        clear: true,
                        window_label: None,
                    }
                );
                assert_eq!(
                    w.mapped[10],
                    IcedDevToolsPoll::ClickNode {
                        test_id: "default-btn".into(),
                        button: PointerButton::Left,
                        window_label: None,
                    }
                );
            }
            other => panic!(
                "Unrecognized @iced-rs-devtools step (line {}): {other}",
                step.line
            ),
        },
    );
    assert_eq!(executed, 1);
}
