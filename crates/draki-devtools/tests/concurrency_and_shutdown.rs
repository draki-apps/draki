//! Deterministic regression tests for Wave B2a architectural invariants:
//! 1. Non-blocking bounded `DevToolsServer::drop` under wedged `spawn_blocking`, active streams,
//!    and cancelled `ffmpeg` / export workloads.
//! 2. Unified `ExportCoordinator` concurrency enforcement without raw thread bursts across
//!    Inspector commands, `ControlApi.record_export`, and `StateApi.screenshot` file exports.
//! 3. Zero phantom shadow-state mutation in `apply_command_tracked` and `ControlApi.*` when the
//!    host command channel is full or closed.

#![cfg(all(not(target_arch = "wasm32"), feature = "server"))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use draki_devtools::rpc::{ControlApi, ControlApiClient, StateApi, StateApiClient};
use draki_devtools::xidl_jsonrpc::{self, Error as RpcError};
use draki_devtools::{
    COMMAND_CHANNEL_CAPACITY, CapabilityMode, CommandDispatchError, DevToolsCommand, DevToolsHub,
    DevToolsServer, DrakiTraceBundle, ERR_COMMAND_QUEUE_CLOSED, ERR_COMMAND_QUEUE_FULL,
    ERR_EXPORT_FAILED, ExportCancelToken, LiveNodeBounds, PointerButton, RecorderConfig,
    StyleOverride, VideoFormat, default_ipc_endpoint, encode_rgba_to_png,
    export_video_with_ffmpeg_cancellable, is_ffmpeg_available,
};
use draki_runtime::{ChartOverride, Location, Router, ThemeMode, ThemePreference};

static GLOBAL_RUNTIME_LOCK: Mutex<()> = Mutex::new(());
static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct RuntimeDebugResetGuard {
    _lock: MutexGuard<'static, ()>,
}

impl RuntimeDebugResetGuard {
    fn acquire() -> Self {
        let lock = GLOBAL_RUNTIME_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reset_runtime_debug();
        Self { _lock: lock }
    }
}

impl Drop for RuntimeDebugResetGuard {
    fn drop(&mut self) {
        reset_runtime_debug();
    }
}

fn reset_runtime_debug() {
    draki_runtime::anim_debug::reset_anim_debug();
    draki_runtime::chart_debug::clear_chart_override(None);
    draki_runtime::chart_debug::clear_live_charts();
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let raw = std::env::temp_dir().join(format!(
            "draki-devtools-b2a-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&raw);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&raw)
                .expect("create 0o700 temp test dir");
        }
        #[cfg(not(unix))]
        {
            std::fs::create_dir_all(&raw).expect("create temp test dir");
        }
        let path = std::fs::canonicalize(&raw).unwrap_or(raw);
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

struct ReleaseOnDrop(flume::Sender<()>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        let _ = self.0.try_send(());
    }
}

fn build_tokio_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build current_thread tokio runtime")
}

#[test]
fn devtools_server_drop_completes_within_bounded_time_despite_wedged_spawn_blocking_and_streams() {
    let _rt_guard = RuntimeDebugResetGuard::acquire();
    let export_dir = TempDirGuard::new("server-drop-bounded");
    let hub = DevToolsHub::with_build_id("gpui", "Bounded Server Drop", 0xABCD_EF01)
        .with_allowed_export_dir(export_dir.path());

    hub.begin_frame_nodes(640.0, 480.0);
    hub.record_node_bounds(LiveNodeBounds {
        uid: 1,
        loop_key: None,
        parent_idx: None,
        node_id: "page:Main#0".into(),
        test_id: Some("root".into()),
        tag: Some("Box".into()),
        text: None,
        window_label: "main".into(),
        x: 0.0,
        y: 0.0,
        width: 640.0,
        height: 480.0,
        clip_children: false,
    });
    hub.commit_frame_nodes();

    // Register a fallback screenshot handler that blocks inside `tokio::task::spawn_blocking`
    // for 15 seconds unless explicitly released on test exit.
    let (handler_entered_tx, handler_entered_rx) = flume::bounded(1);
    let (handler_release_tx, handler_release_rx) = flume::bounded(1);
    let _release_handler = ReleaseOnDrop(handler_release_tx);
    hub.set_screenshot_handler(Arc::new(move |_win| {
        let _ = handler_entered_tx.try_send(());
        let _ = handler_release_rx.recv_timeout(Duration::from_secs(15));
        Err("screenshot capture aborted".to_string())
    }));

    let endpoint = default_ipc_endpoint("b2a-drop");
    let server =
        DevToolsServer::start_with_mode(&endpoint, Arc::clone(&hub), CapabilityMode::Control)
            .expect("start DevToolsServer");
    let bound_endpoint = server.endpoint().to_string();
    let lease_path = server
        .instance_registry_path()
        .expect("ipc server publishes instance lease")
        .to_path_buf();
    assert!(lease_path.is_file());

    // Drive a client connection on a background runtime holding live streams AND triggering the
    // wedged `spawn_blocking` screenshot handler.
    let client_ep = bound_endpoint.clone();
    let (streams_ready_tx, streams_ready_rx) = flume::bounded(1);
    let client_thread = std::thread::spawn(move || {
        let rt = build_tokio_runtime();
        rt.block_on(async move {
            let state_client = StateApiClient::builder()
                .with_endpoint(&client_ep)
                .build()
                .await
                .expect("connect StateApiClient");
            let mut snap_stream = state_client
                .watch_snapshots()
                .await
                .expect("open watch_snapshots");
            let _ = snap_stream.read().await;
            let mut inspect_stream = state_client
                .watch_inspect(None, Some(false), Some(50))
                .await
                .expect("open watch_inspect");
            let _ = inspect_stream.read().await;
            let _ = streams_ready_tx.try_send(());

            // Enters `tokio::task::spawn_blocking` on the server's Tokio runtime and wedges there.
            let _ = state_client
                .screenshot(Some("main".into()), None, Some(true))
                .await;
        });
    });

    streams_ready_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("live watch streams established");
    handler_entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("wedged screenshot_handler entered spawn_blocking");
    assert_eq!(hub.active_subscribers(), 2);

    // Dropping the server must NOT wait 15s for the wedged `spawn_blocking` thread.
    let drop_start = Instant::now();
    drop(server);
    let drop_elapsed = drop_start.elapsed();

    assert!(
        drop_elapsed < Duration::from_millis(1200),
        "DevToolsServer::drop must finish within bounded shutdown timeout, took {drop_elapsed:?}"
    );
    assert!(
        !lease_path.exists(),
        "InstanceLease descriptor file must be removed immediately on DevToolsServer::drop"
    );
    assert_eq!(hub.active_subscribers(), 0);

    let reconnect_rt = build_tokio_runtime();
    let connect_err = reconnect_rt
        .block_on(async { xidl_jsonrpc::connect(&bound_endpoint).await })
        .err()
        .expect("IPC endpoint must be closed after DevToolsServer::drop");
    assert!(
        is_closed_ipc_connect_error(&connect_err),
        "unexpected IPC connect error immediately after DevToolsServer::drop: {connect_err:?}"
    );

    client_thread
        .join()
        .expect("client thread exited after server drop");

    // Once the disconnected client thread has also dropped its peer handle, every platform
    // (including Windows `npfs.sys`) must report the pipe/socket endpoint as absent/refused.
    let post_join_err = reconnect_rt
        .block_on(async { xidl_jsonrpc::connect(&bound_endpoint).await })
        .err()
        .expect("IPC endpoint must remain closed after client thread joins");
    assert!(
        matches!(
            post_join_err.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
        ),
        "unexpected IPC connect error after client handle teardown: {post_join_err:?}"
    );
}

fn is_closed_ipc_connect_error(err: &std::io::Error) -> bool {
    if matches!(
        err.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
    ) {
        return true;
    }
    #[cfg(windows)]
    {
        // On Windows `npfs.sys`, if all server `NamedPipeServer` handles are closed while the
        // aborted peer thread is still unwinding its `NamedPipeClient` handle, `CreateFileW`
        // reports `ERROR_PIPE_BUSY` (231) or `ERROR_ACCESS_DENIED` (5) until the last peer
        // handle closes, after which it reports `ERROR_FILE_NOT_FOUND` (`ErrorKind::NotFound`).
        const ERROR_ACCESS_DENIED: i32 = 5;
        const ERROR_PIPE_BUSY: i32 = 231;
        if matches!(
            err.raw_os_error(),
            Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
        ) {
            return true;
        }
    }
    false
}

#[test]
fn export_coordinator_unifies_inspector_rpc_and_screenshot_exports_without_thread_bursts() {
    let _rt_guard = RuntimeDebugResetGuard::acquire();
    let export_dir = TempDirGuard::new("unified-export-coord");
    let hub = DevToolsHub::with_build_id("gpui", "Unified Export Hub", 0x2222)
        .with_allowed_export_dir(export_dir.path());

    // Dormant hub spawns zero export worker threads.
    assert_eq!(hub.export_coordinator().spawned_worker_count(), 0);

    let png = encode_rgba_to_png(4, 4, &[0x66u8; 4 * 4 * 4]).expect("encode png");
    hub.set_window_screenshot_png("main", png.clone());
    hub.start_recording(RecorderConfig::default());
    hub.record_pointer_down(12.0, 18.0, PointerButton::Left, Some("btn".into()));
    hub.record_frame_png(4, 4, &png);
    let _ = hub.stop_recording();

    let endpoint = default_ipc_endpoint("b2a-export");
    let server =
        DevToolsServer::start_with_mode(&endpoint, Arc::clone(&hub), CapabilityMode::Control)
            .expect("start control server");
    let bound = server.endpoint().to_string();

    // Occupy the single unified ExportCoordinator slot.
    let (entered_tx, entered_rx) = flume::bounded(1);
    let (release_tx, release_rx) = flume::bounded(1);
    let _unblock = ReleaseOnDrop(release_tx.clone());
    let active_ticket = hub
        .export_coordinator()
        .submit_exclusive(None, move |_cancel| {
            let _ = entered_tx.try_send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
            Ok(())
        })
        .expect("occupy unified export coordinator");
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("export worker active");

    let rt = build_tokio_runtime();
    rt.block_on(async {
        let state_client = StateApiClient::builder()
            .with_endpoint(&bound)
            .build()
            .await
            .expect("connect state client");
        let control_client = ControlApiClient::builder()
            .with_endpoint(&bound)
            .build()
            .await
            .expect("connect control client");

        // 1. JSON-RPC `ControlApi.record_export` shares the coordinator guard and rejects with ERR_EXPORT_FAILED.
        match control_client
            .record_export(
                "trace".into(),
                Some("rpc-blocked.draki-trace.json".into()),
                Some(true),
            )
            .await
            .expect_err("concurrent RPC record_export must fail while coordinator is busy")
        {
            RpcError::Rpc { code, message, .. } => {
                assert_eq!(code.code(), ERR_EXPORT_FAILED);
                assert!(
                    message.contains("already in progress"),
                    "expected busy diagnostic, got: {message}"
                );
            }
            other => panic!("expected ERR_EXPORT_FAILED, got {other:?}"),
        }

        // 2. Inspector command `DevToolsCommand::RecordExport` (video & trace) hits the exact same guard.
        let _ = hub.apply_command(DevToolsCommand::RecordExport {
            format: "mp4".into(),
            path: Some("inspector-blocked.mp4".into()),
            draw_cursor: Some(true),
        });
        assert_eq!(
            hub.recorder_status().last_export_error.as_deref(),
            Some("another recording export is already in progress")
        );
        let sync_err = hub
            .export_recording(
                "trace",
                Some(Path::new("sync-blocked.draki-trace.json")),
                true,
            )
            .expect_err("direct export_recording must also honor coordinator guard");
        assert!(sync_err.contains("already in progress"));

        // 3. Concurrent screenshot file exports serialize behind the active slot without spawning extra threads.
        let poller = hub.register_live_poller();
        let c1 = state_client.clone();
        let c2 = state_client.clone();
        let c3 = state_client.clone();
        let s1 = tokio::spawn(async move {
            c1.screenshot(None, Some("shot-1.png".into()), Some(false))
                .await
        });
        let s2 = tokio::spawn(async move {
            c2.screenshot(None, Some("shot-2.png".into()), Some(false))
                .await
        });
        let s3 = tokio::spawn(async move {
            c3.screenshot(None, Some("shot-3.png".into()), Some(false))
                .await
        });

        let mut pending_reqs = Vec::with_capacity(3);
        let queue_deadline = Instant::now() + Duration::from_secs(2);
        while pending_reqs.len() < 3 {
            assert!(
                Instant::now() < queue_deadline,
                "timed out waiting for 3 concurrent screenshot RPCs (got {})",
                pending_reqs.len()
            );
            pending_reqs.extend(hub.drain_screenshot_requests_for_window("main"));
            if pending_reqs.len() < 3 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        }
        for req in pending_reqs {
            req.respond(Ok(png.clone()));
        }
        drop(poller);

        // Flush one round-trip on the server's single-threaded runtime so all 3 woken screenshot
        // handlers have executed `ExportCoordinator::submit_queued` behind `active_ticket`.
        let _ = state_client.health().await.expect("flush server turn");
        for idx in 1..=3 {
            assert!(
                !export_dir.path().join(format!("shot-{idx}.png")).exists(),
                "shot-{idx}.png must remain queued while active_ticket holds the worker"
            );
        }

        let _ = release_tx.try_send(());
        let (r1, r2, r3) = tokio::join!(s1, s2, s3);
        for (idx, joined) in [(1, r1), (2, r2), (3, r3)] {
            let res = joined
                .expect("join screenshot task")
                .expect("serialized screenshot export succeeds");
            let expected_file = export_dir.path().join(format!("shot-{idx}.png"));
            assert_eq!(
                res.path.as_deref(),
                Some(expected_file.to_string_lossy().as_ref())
            );
            assert_eq!(std::fs::read(&expected_file).expect("read saved png"), png);
        }

        // Now that the coordinator is idle, RPC record_export succeeds on the reused single worker.
        let exported = control_client
            .record_export(
                "trace".into(),
                Some("after-idle.draki-trace.json".into()),
                Some(true),
            )
            .await
            .expect("record_export succeeds once idle");
        assert!(exported.ok);
        let loaded = DrakiTraceBundle::load_from_path(
            &export_dir.path().join("after-idle.draki-trace.json"),
        )
        .expect("load exported trace");
        assert_eq!(loaded.events.len(), 1);
    });

    active_ticket.wait().expect("initial ticket completed");
    assert_eq!(
        hub.export_coordinator().peak_active_count(),
        1,
        "unified ExportCoordinator must serialize all exports to concurrency <= 1"
    );
    assert_eq!(
        hub.export_coordinator().spawned_worker_count(),
        1,
        "unified ExportCoordinator must reuse its single worker thread without raw thread bursts"
    );
    server.close();
}

#[test]
fn apply_command_tracked_and_rpc_never_mutate_shadow_state_when_queue_is_full_or_closed() {
    let _rt_guard = RuntimeDebugResetGuard::acquire();
    let export_dir = TempDirGuard::new("cmd-atomicity");
    let hub = DevToolsHub::with_build_id("iced", "Atomic Commands", 0x3333)
        .with_allowed_export_dir(export_dir.path());

    // Establish a rich non-default baseline across every shadow-state subsystem.
    let mut router = Router::new(Location::parse("/"));
    router.push(Location::parse("/baseline"));
    hub.update_router(
        &router,
        Some("Baseline".into()),
        vec!["Root".into()],
        vec![],
    );
    hub.update_theme(ThemeMode::Dark, ThemePreference::Dark);
    hub.record_action(
        "click",
        "SeedAction".into(),
        250,
        "/".into(),
        "/baseline".into(),
    );
    hub.set_focused_window_label("main");

    hub.apply_command_tracked(DevToolsCommand::SetStyleOverride {
        node_id: "baseline-node".into(),
        patch: StyleOverride {
            bg: Some("#123456".into()),
            ..StyleOverride::default()
        },
    })
    .expect("seed style override");
    hub.apply_command_tracked(DevToolsCommand::SelectElement {
        node_id: Some("baseline-sel".into()),
    })
    .expect("seed selection");
    hub.apply_command_tracked(DevToolsCommand::HoverElement {
        node_id: Some("baseline-hov".into()),
    })
    .expect("seed hover");
    assert_eq!(hub.drain_commands().len(), 3);

    // Park 100 primary-window commands into `deferred` via a secondary window drain, then fill the
    // remaining 156 slots in `cmd_tx` to hit exact `COMMAND_CHANNEL_CAPACITY` (256).
    for i in 0..100 {
        hub.apply_command_tracked(DevToolsCommand::FocusWindow {
            label: "main".into(),
        })
        .unwrap_or_else(|e| panic!("enqueue deferred #{i}: {e}"));
    }
    assert!(hub.drain_commands_for_window("secondary").is_empty());
    for i in 100..COMMAND_CHANNEL_CAPACITY {
        hub.apply_command_tracked(DevToolsCommand::FocusWindow {
            label: "main".into(),
        })
        .unwrap_or_else(|e| panic!("enqueue live #{i}: {e}"));
    }
    assert_eq!(
        hub.diagnostics_snapshot().pending_commands,
        COMMAND_CHANNEL_CAPACITY as u64
    );

    let baseline_snap = hub.snapshot();
    let baseline_focused = hub.focused_window_label();
    let baseline_visual_gen = hub.visual_generation();

    let mutating_commands = vec![
        DevToolsCommand::RouterPush {
            url: "/phantom-push".into(),
        },
        DevToolsCommand::RouterReplace {
            url: "/phantom-replace".into(),
        },
        DevToolsCommand::RouterBack,
        DevToolsCommand::ThemeSet {
            mode: "light".into(),
        },
        DevToolsCommand::SetStyleOverride {
            node_id: "phantom-node".into(),
            patch: StyleOverride {
                bg: Some("#ff0000".into()),
                ..StyleOverride::default()
            },
        },
        DevToolsCommand::ClearStyleOverride { node_id: None },
        DevToolsCommand::SelectElement {
            node_id: Some("phantom-sel".into()),
        },
        DevToolsCommand::HoverElement {
            node_id: Some("phantom-hov".into()),
        },
        DevToolsCommand::ToggleLayoutExplain { enabled: true },
        DevToolsCommand::ClearLogs,
        DevToolsCommand::AnimSetPaused { paused: true },
        DevToolsCommand::ChartSetOverride {
            chart_id: "phantom-chart".into(),
            patch: ChartOverride {
                smooth: Some(true),
                ..ChartOverride::default()
            },
        },
        DevToolsCommand::RecordStart {
            fps: Some(60),
            show_overlay: Some(true),
        },
        DevToolsCommand::RecordExport {
            format: "trace".into(),
            path: Some("phantom.draki-trace.json".into()),
            draw_cursor: Some(false),
        },
        DevToolsCommand::FocusWindow {
            label: "phantom-window".into(),
        },
    ];

    for cmd in &mutating_commands {
        assert_eq!(
            hub.apply_command_tracked(cmd.clone()),
            Err(CommandDispatchError::QueueFull {
                capacity: COMMAND_CHANNEL_CAPACITY
            }),
            "expected QueueFull for {cmd:?}"
        );
    }

    assert_eq!(hub.snapshot(), baseline_snap);
    assert_eq!(hub.focused_window_label(), baseline_focused);
    assert_eq!(hub.visual_generation(), baseline_visual_gen);
    assert!(!export_dir.path().join("phantom.draki-trace.json").exists());

    // Verify end-to-end over JSON-RPC `ControlApi`: clients observe ERR_COMMAND_QUEUE_FULL and
    // zero phantom state divergence in `StateApi.snapshot`.
    let endpoint = default_ipc_endpoint("b2a-cmd-rpc");
    let server =
        DevToolsServer::start_with_mode(&endpoint, Arc::clone(&hub), CapabilityMode::Control)
            .expect("start control server");
    let bound = server.endpoint().to_string();
    let rt = build_tokio_runtime();

    rt.block_on(async {
        let state_client = StateApiClient::builder()
            .with_endpoint(&bound)
            .build()
            .await
            .expect("connect state client");
        let control_client = ControlApiClient::builder()
            .with_endpoint(&bound)
            .build()
            .await
            .expect("connect control client");

        match control_client
            .router_push("/rpc-phantom".into(), None)
            .await
            .expect_err("RPC router_push must fail when host queue is full")
        {
            RpcError::Rpc {
                code,
                message,
                data,
            } => {
                assert_eq!(code.code(), ERR_COMMAND_QUEUE_FULL);
                assert!(message.contains("full"));
                let payload = data.expect("structured error data");
                assert_eq!(payload["reason"], "queue_full");
                assert_eq!(payload["capacity"], COMMAND_CHANNEL_CAPACITY);
            }
            other => panic!("expected ERR_COMMAND_QUEUE_FULL, got {other:?}"),
        }

        let rpc_snap = state_client
            .snapshot()
            .await
            .expect("snapshot after QueueFull");
        assert_eq!(rpc_snap.router.current_url, "/baseline");
        assert_eq!(rpc_snap.theme.mode, "dark");

        // Drain the full queue, verify one command succeeds, then close the command channel and
        // verify QueueClosed / ERR_COMMAND_QUEUE_CLOSED also prevents any shadow-state mutation.
        assert_eq!(hub.drain_commands().len(), COMMAND_CHANNEL_CAPACITY);
        let updated = control_client
            .theme_set("light".into(), None)
            .await
            .expect("theme_set succeeds after draining host queue");
        assert_eq!(updated.theme.mode, "light");
        assert_eq!(hub.drain_commands().len(), 1);

        hub.close_command_channel();
        assert!(hub.is_command_channel_closed());
        let pre_closed_snap = hub.snapshot();

        for cmd in &mutating_commands {
            assert_eq!(
                hub.apply_command_tracked(cmd.clone()),
                Err(CommandDispatchError::QueueClosed),
                "expected QueueClosed for {cmd:?}"
            );
        }
        assert_eq!(hub.snapshot(), pre_closed_snap);

        match control_client
            .theme_set("dark".into(), None)
            .await
            .expect_err("RPC theme_set must fail when host queue is closed")
        {
            RpcError::Rpc { code, data, .. } => {
                assert_eq!(code.code(), ERR_COMMAND_QUEUE_CLOSED);
                assert_eq!(data.expect("error data")["reason"], "queue_closed");
            }
            other => panic!("expected ERR_COMMAND_QUEUE_CLOSED, got {other:?}"),
        }

        let post_closed_rpc_snap = state_client
            .snapshot()
            .await
            .expect("snapshot after QueueClosed");
        assert_eq!(post_closed_rpc_snap.theme.mode, "light");
    });

    rt.block_on(server.close_async());
}

#[test]
fn cancellable_ffmpeg_video_export_aborts_cleanly_without_leaving_staging_files() {
    let dir = TempDirGuard::new("ffmpeg-cancel");
    let hub = DevToolsHub::new("gpui", "Cancel Video", "{}");
    hub.start_recording(RecorderConfig {
        fps: 60,
        ..RecorderConfig::default()
    });
    // Deterministic high-entropy 512x512 frame: forces >32 KiB compressed output right after
    // libx264 lookahead (flushing ffmpeg's AVIO buffer into the staging file early) while 3,600
    // ticks (3.6 GiB rawvideo) cannot finish before mid-flight cancellation triggers.
    let mut noisy_rgba = vec![0u8; 512 * 512 * 4];
    let mut lcg = 0x9E37_79B9_u32;
    for px in noisy_rgba.as_chunks_mut::<4>().0 {
        lcg ^= lcg << 13;
        lcg ^= lcg >> 17;
        lcg ^= lcg << 5;
        let [r, g, b, _] = lcg.to_le_bytes();
        *px = [r, g, b, 0xFF];
    }
    let png = encode_rgba_to_png(512, 512, &noisy_rgba).expect("encode 512x512 png");
    hub.record_frame_png(512, 512, &png);
    let mut bundle = hub.stop_recording();
    bundle.duration_ms = 60_000;

    // 1. Pre-cancelled token aborts before spawning or touching the filesystem even without ffmpeg.
    let pre_cancelled = ExportCancelToken::new();
    pre_cancelled.cancel();
    let pre_out = dir.path().join("pre-cancelled.mp4");
    let pre_err = export_video_with_ffmpeg_cancellable(
        &bundle,
        &pre_out,
        VideoFormat::Mp4,
        true,
        Some(&pre_cancelled),
    )
    .expect_err("pre-cancelled token must abort immediately");
    assert!(pre_err.contains("cancelled"), "got: {pre_err}");
    assert!(!pre_out.exists());

    // 2. When `ffmpeg` is installed, cancel mid-flight once `ffmpeg` has flushed active encoded
    // bytes into the `.draki-export-tmp-*` staging file and verify bounded termination + zero
    // leftover staging artifacts.
    if !is_ffmpeg_available() {
        return;
    }

    let live_out = dir.path().join("midflight-cancelled.mp4");
    let token = ExportCancelToken::new();
    let watch_dir = dir.path().to_path_buf();
    let cancel_clone = token.clone();
    let canceller = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let active_staging = std::fs::read_dir(&watch_dir)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .any(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| n.starts_with(".draki-export-tmp-"))
                        && e.metadata().is_ok_and(|m| m.len() > 0)
                });
            if active_staging {
                cancel_clone.cancel();
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        cancel_clone.cancel();
        false
    });

    let start = Instant::now();
    let res = export_video_with_ffmpeg_cancellable(
        &bundle,
        &live_out,
        VideoFormat::Mp4,
        true,
        Some(&token),
    );
    let saw_active_staging = canceller.join().expect("join canceller");
    assert!(
        saw_active_staging,
        "ffmpeg must begin writing to staging file before mid-flight cancellation fires"
    );
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "mid-flight ffmpeg cancellation must terminate promptly"
    );
    let mid_err = res.expect_err("mid-flight cancelled ffmpeg export must return Err");
    assert!(
        mid_err.contains("cancelled"),
        "expected cancellation diagnostic, got: {mid_err}"
    );
    assert!(!live_out.exists());
    let leftover_staging: Vec<_> = std::fs::read_dir(dir.path())
        .expect("read export dir")
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(".draki-export-tmp-"))
        })
        .collect();
    assert!(
        leftover_staging.is_empty(),
        "staging files must always be cleaned up after cancellation: {leftover_staging:?}"
    );
}
