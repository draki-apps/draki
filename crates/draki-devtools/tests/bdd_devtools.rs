//! Executable Gherkin BDD runner for `draki-devtools` (`@devtools-rs` scenarios in
//! `tests/bdd/specs/core_devtools.feature`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_devtools::rpc::{
    ControlApi, ControlApiClient, HealthInfo, LiveNodesSnapshotDto, SnapshotDto, StateApi,
    StateApiClient,
};
use draki_devtools::{
    COMMAND_CHANNEL_CAPACITY, ClickRipple, DevToolsCommand, DevToolsHub, DevToolsServer,
    DrakiTraceBundle, LiveNodeBounds, LivePointerTrailState, MAX_ACTION_LOG_ENTRIES, PointerButton,
    RecordedInputKind, RecorderConfig, RetainPolicy, StyleOverride, TestRecordOptions,
    TestRecorderGuard, TrailPoint, composite_pointer_overlay, decode_png_to_rgba,
    default_ipc_endpoint, downsample_rgba, encode_rgba_to_png, parse_hex_rgba,
};
use draki_runtime::{Location, Router, ThemeMode, ThemePreference};

static GLOBAL_DEBUG_LOCK: Mutex<()> = Mutex::new(());
static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct DebugResetGuard {
    _lock: MutexGuard<'static, ()>,
}

impl DebugResetGuard {
    fn lock() -> Self {
        let lock = GLOBAL_DEBUG_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
        Self { _lock: lock }
    }
}

impl Drop for DebugResetGuard {
    fn drop(&mut self) {
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "draki-devtools-bdd-{prefix}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[derive(Default)]
struct DevToolsWorld {
    debug_guard: Option<DebugResetGuard>,
    temp_dir: Option<TempDirGuard>,
    hub: Option<Arc<DevToolsHub>>,
    server: Option<DevToolsServer>,
    style_ov: StyleOverride,
    trace_path: Option<PathBuf>,
    rapid_move_count: usize,
    guard_dirs: Vec<TempDirGuard>,
    guard_paths: Vec<(String, PathBuf)>,
    rgba_buf: Vec<u8>,
    png_bytes: Vec<u8>,
    decoded_rgba: Vec<u8>,
    downsampled_rgba: Vec<u8>,
    composited_rgba: Vec<u8>,
    rpc_endpoint: String,
    rpc_health: Option<HealthInfo>,
    rpc_snap: Option<SnapshotDto>,
    rpc_cmd: Option<SnapshotDto>,
    rpc_nodes: Option<LiveNodesSnapshotDto>,
    rpc_trace: Option<DrakiTraceBundle>,
}

impl DevToolsWorld {
    fn execute(&mut self, step: &Step) {
        match step.text.as_str() {
            "a fresh DevToolsHub for engine \"gpui\" and app \"DevTools BDD\"" => {
                self.debug_guard = Some(DebugResetGuard::lock());
                self.hub = Some(DevToolsHub::new("gpui", "DevTools BDD", r#"{"version":1}"#));
            }
            "router state, theme state, debug strings, and staged live node bounds are committed" =>
            {
                let hub = self.hub.as_ref().expect("hub");
                let mut router = Router::new(Location::parse("/"));
                router.push(Location::parse("/settings?tab=audio#eq"));
                hub.update_router(
                    &router,
                    Some("Settings".to_string()),
                    vec!["Root".to_string()],
                    vec!["inspector".to_string()],
                );
                hub.update_theme(ThemeMode::Light, ThemePreference::Light);
                hub.update_state(
                    "PageState { count: 7 }".to_string(),
                    "LayoutStates {}".to_string(),
                    "Slots {}".to_string(),
                );

                hub.begin_frame_nodes(1280.0, 800.0);
                hub.record_node_bounds(LiveNodeBounds {
                    uid: 1,
                    loop_key: None,
                    parent_idx: None,
                    node_id: "page:Settings#1".into(),
                    test_id: Some("save-btn".into()),
                    tag: Some("Button".into()),
                    text: Some("Save".into()),
                    window_label: "main".into(),
                    x: 20.0,
                    y: 40.0,
                    width: 120.0,
                    height: 36.0,
                    clip_children: false,
                });
                // Non-finite bounds are safely ignored.
                hub.record_node_bounds(LiveNodeBounds {
                    uid: 2,
                    loop_key: None,
                    parent_idx: None,
                    node_id: "bad#nan".into(),
                    test_id: None,
                    tag: None,
                    text: None,
                    window_label: "main".into(),
                    x: f32::NAN,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                    clip_children: false,
                });
                hub.commit_frame_nodes();
            }
            "snapshot() reflects updated router, theme, and debug strings while live_nodes() exposes committed finite node bounds with incremented frame_seq" =>
            {
                let hub = self.hub.as_ref().expect("hub");
                let snap = hub.snapshot();
                assert_eq!(snap.engine, "gpui");
                assert_eq!(snap.app_title, "DevTools BDD");
                assert_eq!(snap.router.pathname, "/settings");
                assert_eq!(
                    snap.router.query.get("tab").map(String::as_str),
                    Some("audio")
                );
                assert_eq!(snap.router.hash.as_deref(), Some("eq"));
                assert_eq!(snap.router.matched_route.as_deref(), Some("Settings"));
                assert_eq!(snap.theme.mode, "light");
                assert_eq!(snap.theme.preference, "light");
                assert_eq!(snap.page_state_debug, "PageState { count: 7 }");

                let nodes = hub.live_nodes();
                assert_eq!(nodes.frame_seq, 1);
                assert_eq!(
                    (nodes.viewport_width, nodes.viewport_height),
                    (1280.0, 800.0)
                );
                assert_eq!(nodes.nodes.len(), 1);
                assert_eq!(nodes.nodes[0].node_id, "page:Settings#1");
                assert_eq!(nodes.nodes[0].test_id.as_deref(), Some("save-btn"));
            }
            "a fresh DevToolsHub" => {
                self.debug_guard = Some(DebugResetGuard::lock());
                self.hub = Some(DevToolsHub::new("iced", "Metrics App", "{}"));
            }
            "320 action entries with deterministic durations are recorded" => {
                let hub = self.hub.as_ref().expect("hub");
                for i in 1..=320u64 {
                    hub.record_action(
                        "action",
                        format!("Msg::{i}"),
                        i * 10,
                        "/".to_string(),
                        "/".to_string(),
                    );
                }
            }
            "the ring buffer retains only the latest 300 entries starting at seq 21" => {
                let snap = self.hub.as_ref().expect("hub").snapshot();
                assert_eq!(snap.actions.len(), MAX_ACTION_LOG_ENTRIES);
                assert_eq!(snap.actions.first().map(|a| a.seq), Some(21));
                assert_eq!(snap.actions.last().map(|a| a.seq), Some(320));
            }
            "PerfSummary computes exact total_actions, avg_us, p95_us, and max_us and ClearLogs resets all counters" =>
            {
                let hub = self.hub.as_ref().expect("hub");
                let snap = hub.snapshot();
                assert_eq!(snap.perf.total_actions, 320);
                // Average of 10, 20, ..., 3200 = 10 * (321 / 2) = 1605.0
                assert!((snap.perf.avg_us - 1605.0).abs() < 1e-6);
                assert_eq!(snap.perf.max_us, 3200);
                // Sorted retained durations: 210..=3200 (300 items), rank = ceil(300 * 0.95) = 285 -> idx 284 -> (21 + 284) * 10 = 3050
                assert_eq!(snap.perf.p95_us, 3050);

                let cleared = hub.apply_command(DevToolsCommand::ClearLogs);
                assert!(cleared.actions.is_empty());
                assert_eq!(cleared.perf.total_actions, 0);
                assert_eq!(cleared.perf.max_us, 0);
                assert_eq!(cleared.perf.p95_us, 0);
            }
            "300 commands are applied without draining" => {
                let hub = self.hub.as_ref().expect("hub");
                for i in 0..300usize {
                    let _ = hub.apply_command(DevToolsCommand::HoverElement {
                        node_id: Some(format!("node#{i}")),
                    });
                }
            }
            "apply_command never blocks and drain_commands returns exactly 256 buffered commands" =>
            {
                let hub = self.hub.as_ref().expect("hub");
                let drained = hub.drain_commands();
                assert_eq!(drained.len(), COMMAND_CHANNEL_CAPACITY);
                assert!(hub.drain_commands().is_empty());
            }
            "an empty StyleOverride and hex color inputs" => {
                self.style_ov = StyleOverride::default();
                assert!(self.style_ov.is_empty());
            }
            "valid fields, non-finite numbers, out-of-range clamps, and blank color strings are merged" =>
            {
                self.style_ov.merge_from(StyleOverride {
                    bg: Some(" #112233 ".into()),
                    color: Some("#ffffff".into()),
                    border_color: Some("#38bdf8".into()),
                    border_width: Some(2.0),
                    padding: Some(8.0),
                    radius: Some(6.0),
                    opacity: Some(0.75),
                    hidden: Some(true),
                });
                self.style_ov.merge_from(StyleOverride {
                    border_width: Some(f32::NAN),
                    padding: Some(f32::INFINITY),
                    radius: Some(f32::NEG_INFINITY),
                    opacity: Some(f32::NAN),
                    ..Default::default()
                });
                assert_eq!(self.style_ov.border_width, Some(2.0));
                assert_eq!(self.style_ov.opacity, Some(0.75));

                self.style_ov.merge_from(StyleOverride {
                    border_width: Some(-4.0),
                    padding: Some(-1.0),
                    radius: Some(-2.0),
                    opacity: Some(1.8),
                    ..Default::default()
                });
                self.style_ov.merge_from(StyleOverride {
                    bg: Some("".into()),
                    color: Some("   ".into()),
                    ..Default::default()
                });
            }
            "non-finite inputs are ignored, geometry clamps >= 0, opacity clamps to [0.0, 1.0], blank colors clear fields, and parse_hex_rgba handles 3/4/6/8-digit hex" =>
            {
                assert_eq!(self.style_ov.border_width, Some(0.0));
                assert_eq!(self.style_ov.padding, Some(0.0));
                assert_eq!(self.style_ov.radius, Some(0.0));
                assert_eq!(self.style_ov.opacity, Some(1.0));
                assert_eq!(self.style_ov.bg, None);
                assert_eq!(self.style_ov.color, None);
                assert_eq!(self.style_ov.border_color.as_deref(), Some("#38bdf8"));

                assert_eq!(parse_hex_rgba("#0f8"), Some((0, 255, 136, 1.0)));
                let (r4, g4, b4, a4) = parse_hex_rgba("#f0a8").expect("4-digit");
                assert_eq!((r4, g4, b4), (255, 0, 170));
                assert!((a4 - 136.0 / 255.0).abs() < 1e-4);
                assert_eq!(parse_hex_rgba("#ff8800"), Some((255, 136, 0, 1.0)));
                let (r8, g8, b8, a8) = parse_hex_rgba("#12345680").expect("8-digit");
                assert_eq!((r8, g8, b8), (0x12, 0x34, 0x56));
                assert!((a8 - 128.0 / 255.0).abs() < 1e-4);
                assert_eq!(parse_hex_rgba("#zzzzzz"), None);
                assert_eq!(parse_hex_rgba("#12"), None);
            }
            "a recording DevToolsHub and an isolated temporary directory" => {
                self.debug_guard = Some(DebugResetGuard::lock());
                self.temp_dir = Some(TempDirGuard::new("trace"));
                let hub = DevToolsHub::new("iced", "Trace App", "{}");
                hub.start_recording(RecorderConfig {
                    fps: 15,
                    show_overlay: true,
                    ..RecorderConfig::default()
                });
                self.hub = Some(hub);
            }
            "rapid pointer moves, sequential pointer clicks, and an RGBA frame are recorded and saved to disk" =>
            {
                let hub = self.hub.as_ref().expect("hub");
                // Deterministic clock: 19 moves spaced 0.5ms apart (0..=9ms < 12ms throttle window)
                // coalesce into 1 move, followed by 1 move at +12ms producing exactly 2 moves.
                let t0 = Instant::now();
                for i in 0..20u64 {
                    let offset = if i < 19 {
                        Duration::from_micros(i * 500)
                    } else {
                        Duration::from_millis(12)
                    };
                    hub.record_pointer_move_at(10.0 + i as f32, 20.0 + i as f32, t0 + offset);
                }
                hub.record_pointer_down(30.0, 40.0, PointerButton::Left, Some("btn-1".into()));
                hub.record_pointer_down(50.0, 60.0, PointerButton::Right, Some("btn-2".into()));
                hub.record_frame_rgba(8, 8, &vec![0x33u8; 8 * 8 * 4]);

                let bundle = hub.stop_recording();
                self.rapid_move_count = bundle
                    .events
                    .iter()
                    .filter(|e| matches!(e.event, RecordedInputKind::PointerMove { .. }))
                    .count();
                let path = self
                    .temp_dir
                    .as_ref()
                    .expect("temp dir")
                    .path()
                    .join("session.draki-trace.json");
                bundle.save_to_path(&path).expect("save trace bundle");
                self.trace_path = Some(path);
            }
            "rapid pointer moves within the throttle window are coalesced, clicks receive sequential click_index values, and DrakiTraceBundle::load_from_path roundtrips with overlay_at_time" =>
            {
                assert_eq!(
                    self.rapid_move_count, 2,
                    "expected 19 sub-12ms moves to coalesce into 1 plus 1 move at +12ms, got {}",
                    self.rapid_move_count
                );
                let path = self.trace_path.as_ref().expect("trace path");
                let loaded = DrakiTraceBundle::load_from_path(path).expect("load trace");
                assert_eq!(loaded.app_title, "Trace App");
                assert_eq!(loaded.viewport, (8, 8));
                assert_eq!(loaded.frames.len(), 1);

                let clicks: Vec<u32> = loaded
                    .events
                    .iter()
                    .filter_map(|e| match e.event {
                        RecordedInputKind::PointerDown { click_index, .. } => Some(click_index),
                        _ => None,
                    })
                    .collect();
                assert_eq!(clicks, vec![1, 2]);

                let overlay = loaded.overlay_at_time(loaded.duration_ms + 1);
                assert_eq!(overlay.cursor, Some((50.0, 60.0)));
                assert_eq!(overlay.ripples.len(), 2);
            }
            "isolated temporary output directories for Always, Never, OnFailure-pass, OnFailure-marked, and OnFailure-panic runs" =>
            {
                self.debug_guard = Some(DebugResetGuard::lock());
                self.guard_dirs.clear();
                self.guard_paths.clear();
                for label in [
                    "always",
                    "never",
                    "onfail-pass",
                    "onfail-mark",
                    "onfail-panic",
                ] {
                    self.guard_dirs.push(TempDirGuard::new(label));
                }
            }
            "each TestRecorderGuard records pointer input and finishes or unwinds via panic" => {
                // 0: Always
                {
                    let hub = DevToolsHub::new("gpui", "GuardAlways", "{}");
                    let dir = self.guard_dirs[0].path().to_path_buf();
                    let guard = TestRecorderGuard::start(
                        Arc::clone(&hub),
                        TestRecordOptions {
                            name: "always-case".into(),
                            output_dir: dir.clone(),
                            retain: RetainPolicy::Always,
                            ..TestRecordOptions::default()
                        },
                    );
                    hub.record_pointer_down(10.0, 10.0, PointerButton::Left, None);
                    let written = guard.finish();
                    assert_eq!(written.len(), 1);
                    self.guard_paths
                        .push(("always".into(), dir.join("always-case.draki-trace.json")));
                }
                // 1: Never
                {
                    let hub = DevToolsHub::new("gpui", "GuardNever", "{}");
                    let dir = self.guard_dirs[1].path().to_path_buf();
                    let mut guard = TestRecorderGuard::start(
                        Arc::clone(&hub),
                        TestRecordOptions {
                            name: "never-case".into(),
                            output_dir: dir.clone(),
                            retain: RetainPolicy::Never,
                            ..TestRecordOptions::default()
                        },
                    );
                    hub.record_pointer_down(10.0, 10.0, PointerButton::Left, None);
                    guard.mark_failed();
                    let written = guard.finish();
                    assert!(written.is_empty());
                    self.guard_paths
                        .push(("never".into(), dir.join("never-case.draki-trace.json")));
                }
                // 2: OnFailure (passing)
                {
                    let hub = DevToolsHub::new("gpui", "GuardPass", "{}");
                    let dir = self.guard_dirs[2].path().to_path_buf();
                    let guard = TestRecorderGuard::start(
                        Arc::clone(&hub),
                        TestRecordOptions {
                            name: "pass-case".into(),
                            output_dir: dir.clone(),
                            retain: RetainPolicy::OnFailure,
                            ..TestRecordOptions::default()
                        },
                    );
                    hub.record_pointer_down(10.0, 10.0, PointerButton::Left, None);
                    let written = guard.finish();
                    assert!(written.is_empty());
                    self.guard_paths
                        .push(("onfail-pass".into(), dir.join("pass-case.draki-trace.json")));
                }
                // 3: OnFailure (mark_failed)
                {
                    let hub = DevToolsHub::new("gpui", "GuardMarked", "{}");
                    let dir = self.guard_dirs[3].path().to_path_buf();
                    let mut guard = TestRecorderGuard::start(
                        Arc::clone(&hub),
                        TestRecordOptions {
                            name: "marked-case".into(),
                            output_dir: dir.clone(),
                            retain: RetainPolicy::OnFailure,
                            ..TestRecordOptions::default()
                        },
                    );
                    hub.record_pointer_down(10.0, 10.0, PointerButton::Left, None);
                    guard.mark_failed();
                    let written = guard.finish();
                    assert_eq!(written.len(), 1);
                    self.guard_paths.push((
                        "onfail-mark".into(),
                        dir.join("marked-case.draki-trace.json"),
                    ));
                }
                // 4: OnFailure (panic unwind)
                {
                    let hub = DevToolsHub::new("gpui", "GuardPanic", "{}");
                    let dir = self.guard_dirs[4].path().to_path_buf();
                    let panic_dir = dir.clone();
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                        let _guard = TestRecorderGuard::start(
                            Arc::clone(&hub),
                            TestRecordOptions {
                                name: "panic-case".into(),
                                output_dir: panic_dir,
                                retain: RetainPolicy::OnFailure,
                                ..TestRecordOptions::default()
                            },
                        );
                        hub.record_pointer_down(25.0, 35.0, PointerButton::Left, None);
                        panic!("simulated test assertion failure");
                    }));
                    let payload = res.expect_err("expected simulated assertion panic");
                    let panic_msg = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                        .unwrap_or("");
                    assert_eq!(panic_msg, "simulated test assertion failure");
                    self.guard_paths.push((
                        "onfail-panic".into(),
                        dir.join("panic-case.draki-trace.json"),
                    ));
                }
            }
            "Always, OnFailure-marked, and OnFailure-panic persist trace files while Never and OnFailure-pass discard artifacts cleanly" => {
                for (label, path) in &self.guard_paths {
                    match label.as_str() {
                        "always" | "onfail-mark" | "onfail-panic" => {
                            assert!(path.exists(), "expected retained trace for {label}");
                            let loaded =
                                DrakiTraceBundle::load_from_path(path).expect("load trace");
                            assert_eq!(loaded.events.len(), 1);
                        }
                        "never" | "onfail-pass" => {
                            assert!(!path.exists(), "expected discarded trace for {label}");
                        }
                        other => panic!("unexpected guard label {other}"),
                    }
                }
            }
            "a solid RGBA8888 image buffer and a pointer overlay with trail, click ripple, and cursor" =>
            {
                // 32x32 uniform dark slate RGBA buffer
                let mut buf = Vec::with_capacity(32 * 32 * 4);
                for _ in 0..(32 * 32) {
                    buf.extend_from_slice(&[20, 24, 32, 255]);
                }
                self.rgba_buf = buf;
            }
            "the buffer is encoded to PNG, decoded back to RGBA, downsampled 2x, and composited with the pointer overlay" =>
            {
                self.png_bytes = encode_rgba_to_png(32, 32, &self.rgba_buf).expect("encode png");
                let (dw, dh, decoded) = decode_png_to_rgba(&self.png_bytes).expect("decode png");
                assert_eq!((dw, dh), (32, 32));
                self.decoded_rgba = decoded;

                self.downsampled_rgba =
                    downsample_rgba(32, 32, &self.rgba_buf, 16, 16).expect("downsample 2x");

                let mut comp = self.rgba_buf.clone();
                let overlay = LivePointerTrailState {
                    overlay_enabled: true,
                    recording: true,
                    cursor: Some((16.0, 16.0)),
                    trail: vec![
                        TrailPoint {
                            x: 4.0,
                            y: 4.0,
                            age_ms: 100,
                        },
                        TrailPoint {
                            x: 16.0,
                            y: 16.0,
                            age_ms: 10,
                        },
                    ],
                    ripples: vec![ClickRipple {
                        x: 16.0,
                        y: 16.0,
                        button: PointerButton::Left,
                        click_index: 1,
                        age_ms: 50,
                    }],
                    recent_keys: Vec::new(),
                };
                composite_pointer_overlay(&mut comp, 32, 32, &overlay);
                self.composited_rgba = comp;
            }
            "PNG roundtrip preserves exact pixels, 2x downsampling averages blocks accurately, and compositing modifies pixels at the cursor and trail" =>
            {
                assert_eq!(self.decoded_rgba, self.rgba_buf);
                assert_eq!(self.downsampled_rgba.len(), 16 * 16 * 4);
                assert_eq!(&self.downsampled_rgba[0..4], &[20, 24, 32, 255]);
                assert_ne!(self.composited_rgba, self.rgba_buf);
                let changed_pixels = self
                    .composited_rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(self.rgba_buf.as_chunks::<4>().0.iter())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    changed_pixels > 20,
                    "expected visible overlay pixels, got {changed_pixels}"
                );
            }
            "a DevToolsHub started on DevToolsServer over a private IPC endpoint" => {
                self.debug_guard = Some(DebugResetGuard::lock());
                let hub = DevToolsHub::new("iced", "Live Server BDD", r#"{"version":1}"#);
                hub.begin_frame_nodes(800.0, 600.0);
                hub.record_node_bounds(LiveNodeBounds {
                    uid: 1,
                    loop_key: None,
                    parent_idx: None,
                    node_id: "page:Home#0".into(),
                    test_id: Some("hero".into()),
                    tag: Some("Column".into()),
                    text: Some("Welcome".into()),
                    window_label: "main".into(),
                    x: 0.0,
                    y: 0.0,
                    width: 800.0,
                    height: 600.0,
                    clip_children: false,
                });
                hub.commit_frame_nodes();
                let endpoint = default_ipc_endpoint("iced-bdd");
                let server =
                    DevToolsServer::start(&endpoint, Arc::clone(&hub)).expect("start rpc server");
                assert_eq!(server.endpoint(), endpoint);
                self.rpc_endpoint = endpoint;
                assert!(self.rpc_endpoint.starts_with("ipc://"));
                self.hub = Some(hub);
                self.server = Some(server);
            }
            "JSON-RPC requests hit StateApi.health, StateApi.snapshot, ControlApi.theme_set, StateApi.nodes, and StateApi.trace" =>
            {
                let endpoint = self.rpc_endpoint.clone();
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("bdd tokio runtime");
                let (health, snap, cmd_snap, nodes, trace_val) = rt.block_on(async move {
                    let state_client = StateApiClient::builder()
                        .with_endpoint(&endpoint)
                        .build()
                        .await
                        .expect("connect StateApiClient");
                    let control_client = ControlApiClient::builder()
                        .with_endpoint(&endpoint)
                        .build()
                        .await
                        .expect("connect ControlApiClient");
                    let health = state_client.health().await.expect("health rpc");
                    let snap = state_client.snapshot().await.expect("snapshot rpc");
                    let cmd_snap = control_client
                        .theme_set("light".to_string(), None)
                        .await
                        .expect("theme_set rpc");
                    let nodes = state_client.nodes(None).await.expect("nodes rpc");
                    let trace_val = state_client.trace().await.expect("trace rpc");
                    (health, snap, cmd_snap, nodes, trace_val)
                });
                self.rpc_health = Some(health);
                self.rpc_snap = Some(snap);
                self.rpc_cmd = Some(cmd_snap);
                self.rpc_nodes = Some(nodes);
                self.rpc_trace =
                    Some(serde_json::from_value(trace_val).expect("parse trace bundle"));
            }
            "every RPC method returns valid typed payloads reflecting live commands and dropping the server closes the IPC endpoint cleanly" =>
            {
                let health = self.rpc_health.as_ref().expect("health");
                assert!(health.ok);
                assert_eq!(health.engine, "iced");
                assert_eq!(health.endpoint, self.rpc_endpoint);
                assert_eq!(health.mode, "control");
                assert_eq!(health.pid, std::process::id());
                assert_eq!(health.app_title, "Live Server BDD");
                assert_eq!(health.protocol_version, "1.0.0");
                assert!(health.capabilities.iter().any(|c| c == "diagnostics"));
                assert!(health.capabilities.iter().any(|c| c == "watch_inspect"));
                assert!(health.capabilities.iter().any(|c| c == "control"));

                let snap = self.rpc_snap.as_ref().expect("snap");
                assert_eq!(snap.engine, "iced");
                assert_eq!(snap.app_title, "Live Server BDD");
                assert_eq!(snap.theme.mode, "dark");

                let cmd_snap = self.rpc_cmd.as_ref().expect("cmd");
                assert_eq!(cmd_snap.theme.mode, "light");
                assert_eq!(
                    self.hub.as_ref().expect("hub").snapshot().theme.mode,
                    "light"
                );

                let nodes = self.rpc_nodes.as_ref().expect("nodes");
                assert_eq!(nodes.frame_seq, 1);
                assert_eq!(
                    (nodes.viewport_width, nodes.viewport_height),
                    (800.0, 600.0)
                );
                assert_eq!(nodes.nodes.len(), 1);
                assert_eq!(nodes.nodes[0].test_id.as_deref(), Some("hero"));

                let trace = self.rpc_trace.as_ref().expect("trace");
                assert_eq!(trace.engine, "iced");
                assert_eq!(trace.app_title, "Live Server BDD");

                // Drop server -> RAII shutdown joins worker thread and closes IPC listener.
                let server = self.server.take().expect("server");
                drop(server);

                let endpoint = self.rpc_endpoint.clone();
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("bdd reconnect runtime");
                let connect_err = rt
                    .block_on(async move { xidl_jsonrpc::connect(&endpoint).await })
                    .err()
                    .unwrap_or_else(|| {
                        panic!(
                            "expected IPC endpoint {} to be closed after Drop",
                            self.rpc_endpoint
                        )
                    });
                assert!(
                    matches!(
                        connect_err.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                    ),
                    "expected NotFound/ConnectionRefused after server Drop, got {connect_err:?}"
                );
                #[cfg(unix)]
                {
                    let sock_path = self.rpc_endpoint.strip_prefix("ipc://").expect("ipc uri");
                    assert!(
                        !std::path::Path::new(sock_path).exists(),
                        "expected Unix socket file to be removed on Drop: {sock_path}"
                    );
                }
            }
            other => panic!("Unhandled BDD step on line {}: {}", step.line, other),
        }
    }
}

#[test]
fn bdd_core_devtools_rust() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_devtools.feature",
    );
    let feature = parse_feature_file(&path);
    let count = run_feature_with_tag::<DevToolsWorld>(&feature, "devtools-rs", |world, step| {
        world.execute(step);
    });
    assert_eq!(count, 8, "expected 8 @devtools-rs scenarios");
}
