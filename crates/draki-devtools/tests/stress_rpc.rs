//! Headless DevTools JSON-RPC 2.0 concurrent client, `watch_inspect` stream backpressure,
//! abrupt mid-stream disconnect, malformed/oversized frame flood, and clean shutdown stress suite.

#![cfg(all(not(target_arch = "wasm32"), feature = "server"))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use draki_devtools::rpc::{InspectSnapshotDto, StateApi, StateApiClient};
use draki_devtools::xidl_jsonrpc::{Error as RpcError, ErrorCode};
use draki_devtools::{
    CapabilityMode, DEFAULT_CLIENT_MAX_FRAME_LEN, DEFAULT_DEVTOOLS_MAX_FRAME_LEN, DevToolsHub,
    DevToolsServer, ERR_WINDOW_NOT_FOUND, LiveNodeBounds, LiveWindowInfo, default_ipc_endpoint,
};
use draki_runtime::{Location, Router};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

static RPC_STRESS_LOCK: Mutex<()> = Mutex::new(());
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct StressEnvGuard {
    _lock: MutexGuard<'static, ()>,
}

impl StressEnvGuard {
    fn acquire() -> Self {
        let lock = RPC_STRESS_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
        Self { _lock: lock }
    }
}

impl Drop for StressEnvGuard {
    fn drop(&mut self) {
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
    }
}

struct ProducerThreadGuard {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<u64>>,
}

impl ProducerThreadGuard {
    fn spawn(hub: Arc<DevToolsHub>, barrier: Arc<Barrier>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            barrier.wait();
            let mut seq = 2u64;
            while !thread_stop.load(Ordering::Acquire) {
                commit_synthetic_frame(&hub, seq);
                seq += 1;
                if seq.is_multiple_of(8) {
                    thread::yield_now();
                }
            }
            seq
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }

    fn stop_and_join(&mut self) -> u64 {
        self.stop.store(true, Ordering::Release);
        self.handle
            .take()
            .expect("producer thread already joined")
            .join()
            .expect("UI frame producer panicked")
    }
}

impl Drop for ProducerThreadGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "draki-devtools-stress-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp stress dir");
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

#[derive(Debug, Clone, Copy)]
struct LatencyStats {
    samples: usize,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    mean_us: f64,
}

impl LatencyStats {
    fn from_nanos(mut samples_ns: Vec<u64>) -> Self {
        assert!(
            !samples_ns.is_empty(),
            "RPC latency samples must not be empty"
        );
        samples_ns.sort_unstable();
        let len = samples_ns.len();
        let sum_ns: u128 = samples_ns.iter().map(|&n| u128::from(n)).sum();
        let pct = |q: f64| -> f64 {
            let rank = ((len as f64) * q).ceil() as usize;
            let idx = rank.saturating_sub(1).min(len - 1);
            (samples_ns[idx] as f64) / 1_000.0
        };
        Self {
            samples: len,
            p50_us: pct(0.50),
            p95_us: pct(0.95),
            p99_us: pct(0.99),
            max_us: (samples_ns[len - 1] as f64) / 1_000.0,
            mean_us: (sum_ns as f64) / (len as f64) / 1_000.0,
        }
    }
}

fn is_heavy_mode() -> bool {
    std::env::var("DRAKI_STRESS_HEAVY")
        .ok()
        .is_none_or(|v| !matches!(v.trim(), "0" | "false" | "FALSE" | "no"))
}

fn count_open_fds() -> Option<usize> {
    #[cfg(target_os = "macos")]
    {
        std::fs::read_dir("/dev/fd").ok().map(Iterator::count)
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_dir("/proc/self/fd").ok().map(Iterator::count)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build current_thread tokio runtime")
}

fn seed_hub_with_codemap(dir: &Path) -> Arc<DevToolsHub> {
    let build_id: u64 = 0x572E_5500_2027_CAFE;
    let hub = DevToolsHub::with_build_id("gpui", "DevTools Stress Target", build_id);

    let codemap_path = dir.join("stress.draki-codemap.json");
    let codemap_json = serde_json::json!({
        "version": 1,
        "buildId": "572e55002027cafe",
        "engine": "gpui",
        "routes": [
            {
                "variant": "Dashboard",
                "pattern": "/dashboard",
                "params": [],
                "source": "app/dashboard/page.tsx",
                "layoutIds": ["Root"],
                "slots": []
            }
        ],
        "nodes": [
            {
                "uid": 1,
                "id": "page:Dashboard#0",
                "scope": "page:Dashboard",
                "tag": "Container",
                "componentStack": ["DashboardPage"],
                "source": { "file": "app/dashboard/page.tsx", "line": 12, "col": 5 },
                "className": "w-64 h-64 overflow-hidden",
                "props": {},
                "clipChildren": true,
                "hasDark": true,
                "hasHover": false,
                "dataAttrs": []
            },
            {
                "uid": 2,
                "id": "page:Dashboard#1",
                "parentUid": 1,
                "testId": "overflow-card",
                "scope": "page:Dashboard",
                "tag": "Row",
                "componentStack": ["DashboardPage", "MetricCard"],
                "source": { "file": "app/dashboard/page.tsx", "line": 24, "col": 9 },
                "className": "w-96 h-12",
                "props": {},
                "clipChildren": false,
                "hasDark": false,
                "hasHover": true,
                "dataAttrs": []
            },
            {
                "uid": 3,
                "id": "page:Dashboard#2",
                "parentUid": 1,
                "testId": "zero-badge",
                "scope": "page:Dashboard",
                "tag": "Box",
                "componentStack": ["DashboardPage"],
                "clipChildren": false,
                "props": {},
                "hasDark": false,
                "hasHover": false,
                "dataAttrs": []
            }
        ]
    });
    std::fs::write(&codemap_path, codemap_json.to_string()).expect("write stress codemap");
    hub.load_codemap_from_path(&codemap_path)
        .expect("attach valid stress codemap");

    let mut router = Router::new(Location::parse("/dashboard?view=metrics"));
    router.push(Location::parse("/dashboard?view=live#top"));
    hub.update_router(
        &router,
        Some("Dashboard".into()),
        vec!["Root".into()],
        vec![],
    );
    hub.upsert_window_info(LiveWindowInfo {
        label: "main".into(),
        title: "DevTools Stress Target".into(),
        route: "/dashboard?view=live#top".into(),
        visible: true,
        focused: true,
        viewport_width: 1280.0,
        viewport_height: 800.0,
        frame_seq: 1,
        page_state_debug: "DashboardState { active: true }".into(),
    });

    commit_synthetic_frame(&hub, 1);
    hub
}

fn commit_synthetic_frame(hub: &DevToolsHub, frame_idx: u64) {
    let dynamic_overflow = 260.0 + ((frame_idx % 40) as f32) * 3.0;
    hub.begin_frame_nodes_for("main", 1280.0, 800.0);
    {
        let _root = hub.push_node_bounds(LiveNodeBounds {
            uid: 1,
            loop_key: None,
            parent_idx: None,
            node_id: String::new(),
            test_id: None,
            tag: None,
            text: None,
            window_label: "main".into(),
            x: 0.0,
            y: 0.0,
            width: 240.0,
            height: 300.0,
            clip_children: true,
        });
        // Direct sibling children under `_root` use `record_node_bounds` so they share `parent_idx = Some(0)`.
        hub.record_node_bounds(LiveNodeBounds {
            uid: 2,
            loop_key: Some("0".into()),
            parent_idx: None,
            node_id: String::new(),
            test_id: Some("overflow-card".into()),
            tag: None,
            text: Some(format!("Frame #{frame_idx}")),
            window_label: "main".into(),
            x: 16.0,
            y: 20.0,
            width: dynamic_overflow,
            height: 40.0,
            clip_children: false,
        });
        hub.record_node_bounds(LiveNodeBounds {
            uid: 3,
            loop_key: None,
            parent_idx: None,
            node_id: String::new(),
            test_id: Some("zero-badge".into()),
            tag: None,
            text: None,
            window_label: "main".into(),
            x: 16.0,
            y: 80.0,
            width: 0.0,
            height: 18.0,
            clip_children: false,
        });
        for extra in 0..12u32 {
            hub.record_node_bounds(LiveNodeBounds {
                uid: 100 + extra,
                loop_key: None,
                parent_idx: None,
                node_id: format!("page:Dashboard#leaf-{extra}"),
                test_id: None,
                tag: Some("Text".into()),
                text: Some(format!("Metric {extra}")),
                window_label: "main".into(),
                x: 16.0,
                y: 100.0 + (extra as f32) * 14.0,
                width: 180.0,
                height: 12.0,
                clip_children: false,
            });
        }
    }
    hub.commit_frame_nodes_for("main");
    hub.record_frame_duration_us(if frame_idx.is_multiple_of(12) {
        22_000
    } else {
        7_500
    });
    hub.record_action(
        "tick",
        format!("Frame::{frame_idx}"),
        120 + (frame_idx % 80),
        "/dashboard".into(),
        "/dashboard".into(),
    );
}

fn warmup_fd_baseline(dir: &Path) {
    let hub = seed_hub_with_codemap(dir);
    let ep = default_ipc_endpoint("fd-warmup");
    let server = DevToolsServer::start_with_mode(&ep, hub, CapabilityMode::Control)
        .expect("start warmup server");
    let bound = server.endpoint().to_string();
    let rt = build_runtime();
    rt.block_on(async {
        let client = StateApiClient::builder()
            .with_endpoint(&bound)
            .build()
            .await
            .expect("connect warmup client");
        let health = client.health().await.expect("warmup health");
        assert!(health.ok);
        let _ = client.close().await;
    });
    drop(server);
}

async fn exercise_raw_malformed_and_oversized_on_stream<S>(mut stream: S, worker_id: usize)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let malformed_frames: &[&[u8]] = &[
        b"{not valid json at all\n",
        b"[\x80\xff\xfe invalid utf8]\n",
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":12345}\n",
        b"{\"jsonrpc\":\"1.0\",\"id\":2,\"method\":\"StateApi.health\"}\n",
    ];

    let (reader_half, mut writer_half) = tokio::io::split(&mut stream);
    let mut reader = BufReader::new(reader_half);
    let mut reply_line = String::new();

    for &bad in malformed_frames {
        writer_half
            .write_all(bad)
            .await
            .expect("write malformed frame");
        writer_half.flush().await.expect("flush malformed frame");

        reply_line.clear();
        let n = reader
            .read_line(&mut reply_line)
            .await
            .expect("read error response for malformed frame");
        assert!(
            n > 0,
            "server must stay open after recoverable malformed JSON line"
        );
        let parsed: serde_json::Value =
            serde_json::from_str(reply_line.trim()).expect("valid JSON-RPC error envelope");
        let code = parsed["error"]["code"]
            .as_i64()
            .expect("error.code present");
        assert!(
            code == ErrorCode::ParseError.code() || code == ErrorCode::InvalidRequest.code(),
            "expected ParseError (-32700) or InvalidRequest (-32600), got {code} ({reply_line})"
        );
    }

    // Recoverable oversized line (> 16 MiB DEFAULT_DEVTOOLS_MAX_FRAME_LEN, terminated by `\n`).
    if worker_id == 0 {
        let oversized_len = DEFAULT_DEVTOOLS_MAX_FRAME_LEN + 32 * 1024;
        let mut big_line = vec![b'a'; oversized_len];
        big_line[0] = b'"';
        big_line[oversized_len - 1] = b'"';
        big_line.push(b'\n');
        writer_half
            .write_all(&big_line)
            .await
            .expect("write recoverable oversized line");
        writer_half
            .flush()
            .await
            .expect("flush recoverable oversized line");

        reply_line.clear();
        let n = reader
            .read_line(&mut reply_line)
            .await
            .expect("read oversized frame error reply");
        assert!(
            n > 0,
            "server must respond to recoverable oversized newline frame"
        );
        let parsed: serde_json::Value =
            serde_json::from_str(reply_line.trim()).expect("valid JSON-RPC oversized error");
        assert_eq!(
            parsed["error"]["code"].as_i64(),
            Some(ErrorCode::ParseError.code())
        );
    }

    // Connection must remain synchronized and answer a valid request right after the flood!
    let valid_req = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"StateApi.health\",\"params\":{{}}}}\n",
        9_000 + worker_id
    );
    writer_half
        .write_all(valid_req.as_bytes())
        .await
        .expect("write recovery health request");
    writer_half.flush().await.expect("flush recovery health");

    reply_line.clear();
    let n = reader
        .read_line(&mut reply_line)
        .await
        .expect("read recovery health response");
    assert!(n > 0);
    let ok_val: serde_json::Value =
        serde_json::from_str(reply_line.trim()).expect("parse recovery health JSON");
    assert_eq!(ok_val["id"].as_u64(), Some((9_000 + worker_id) as u64));
    assert_eq!(ok_val["result"]["return"]["ok"].as_bool(), Some(true));
}

async fn flood_unterminated_fatal_oversized_stream<S>(mut stream: S)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    // Exceeds `max_frame_len + max_drain_len` (2 * 16 MiB = 32 MiB) without any `\n`, forcing
    // the server codec to terminate this abusive connection rather than buffering indefinitely.
    let chunk = vec![b'X'; 1024 * 1024];
    let mut write_broken = false;
    for _ in 0..34 {
        if stream.write_all(&chunk).await.is_err() {
            write_broken = true;
            break;
        }
    }
    let _ = stream.flush().await;
    if !write_broken {
        let mut drain_buf = [0u8; 4096];
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match stream.read(&mut drain_buf).await {
                    Ok(0) | Err(_) => return true,
                    Ok(_) => continue,
                }
            }
        })
        .await
        .unwrap_or(false);
        assert!(
            closed,
            "server must terminate unterminated >32 MiB stream rather than buffering indefinitely"
        );
    }
}

struct StormReport {
    endpoint_kind: &'static str,
    total_unary_calls: usize,
    stream_events_received: usize,
    abrupt_stream_drops: usize,
    malformed_flood_cycles: usize,
    rpc_latency: LatencyStats,
    shutdown_ms: f64,
    fds_before: Option<usize>,
    fds_after: Option<usize>,
}

fn execute_endpoint_storm(
    endpoint_kind: &'static str,
    requested_endpoint: String,
    calls_per_client: usize,
    stream_cycles_per_worker: usize,
) -> StormReport {
    let dir = TempDirGuard::new(endpoint_kind);
    warmup_fd_baseline(dir.path());
    let fds_before = count_open_fds();

    let hub = seed_hub_with_codemap(dir.path());
    let server = DevToolsServer::start_with_mode(
        &requested_endpoint,
        Arc::clone(&hub),
        CapabilityMode::Control,
    )
    .expect("start DevToolsServer for stress storm");
    let endpoint = server.endpoint().to_string();
    assert!(
        hub.is_active(),
        "hub must become active while DevToolsServer runs"
    );

    let client_count = 16usize;
    let stream_workers = 6usize;
    let flood_workers = 3usize;
    let start_barrier = Arc::new(Barrier::new(
        client_count + stream_workers + flood_workers + 1,
    ));
    let stream_events = Arc::new(AtomicUsize::new(0));
    let abrupt_drops = Arc::new(AtomicUsize::new(0));
    let flood_cycles = Arc::new(AtomicUsize::new(0));

    let mut producer_guard =
        ProducerThreadGuard::spawn(Arc::clone(&hub), Arc::clone(&start_barrier));

    // 16 concurrent unary JSON-RPC 2.0 client threads firing 1,000+ (4,800+ heavy) calls.
    let mut unary_handles = Vec::with_capacity(client_count);
    for client_idx in 0..client_count {
        let ep = endpoint.clone();
        let barrier = Arc::clone(&start_barrier);
        unary_handles.push(thread::spawn(move || -> Vec<u64> {
            let rt = build_runtime();
            rt.block_on(async move {
                let client = StateApiClient::builder()
                    .with_endpoint(&ep)
                    .with_max_frame_len(DEFAULT_CLIENT_MAX_FRAME_LEN)
                    .with_request_timeout(Duration::from_secs(10))
                    .build()
                    .await
                    .expect("connect concurrent StateApiClient");

                barrier.wait();

                let mut samples_ns = Vec::with_capacity(calls_per_client);
                for iter in 0..calls_per_client {
                    let t0 = Instant::now();
                    match (client_idx + iter) % 5 {
                        0 | 1 => {
                            let snap = client
                                .inspect(Some("main".into()), Some(true))
                                .await
                                .expect("StateApi.inspect strict call");
                            assert!(snap.symbolized, "CodeMap-backed inspect must be symbolized");
                            assert_eq!(snap.codemap_status, "loaded");
                            assert_eq!(snap.anomaly_count, 2);
                            assert_eq!(snap.nodes.len(), 15);
                            assert_eq!(snap.nodes[0].children.len(), 14);

                            let overflow = &snap.nodes[1];
                            assert_eq!(overflow.parent_idx, Some(0));
                            assert_eq!(overflow.depth, 1);
                            assert_eq!(overflow.test_id.as_deref(), Some("overflow-card"));
                            assert_eq!(
                                overflow.source.as_ref().map(|s| (s.file.as_str(), s.line)),
                                Some(("app/dashboard/page.tsx", 24))
                            );
                            assert!(
                                overflow.anomalies.clipped && overflow.anomalies.overflow_x > 0.0
                            );

                            let zero = &snap.nodes[2];
                            assert_eq!(zero.parent_idx, Some(0));
                            assert_eq!(zero.depth, 1);
                            assert!(zero.anomalies.zero_size);
                        }
                        2 => {
                            let tree_nodes = client
                                .nodes(Some("main".into()))
                                .await
                                .expect("StateApi.nodes tree call");
                            assert_eq!(tree_nodes.nodes.len(), 15);
                            assert!(tree_nodes.frame_seq >= 1);
                        }
                        3 => {
                            let diag = client
                                .diagnostics()
                                .await
                                .expect("StateApi.diagnostics call");
                            assert_eq!(diag.total_live_nodes, 15);
                            assert!(diag.window_count >= 1);
                        }
                        _ => {
                            // Also exercise raw `StateApi.tree` (non-existent method -> -32601)
                            // and missing window (`ERR_WINDOW_NOT_FOUND` -> -32001) without breaking session.
                            if iter & 1 == 0 {
                                let err = client
                                    .raw_client()
                                    .call::<_, serde_json::Value>(
                                        "StateApi.tree",
                                        serde_json::json!({}),
                                    )
                                    .await
                                    .expect_err("unregistered StateApi.tree must return MethodNotFound");
                                assert!(matches!(
                                    err,
                                    RpcError::Rpc {
                                        code: ErrorCode::MethodNotFound,
                                        ..
                                    }
                                ));
                            } else {
                                let err = client
                                    .inspect(Some("ghost-window".into()), Some(false))
                                    .await
                                    .expect_err("missing window must return ERR_WINDOW_NOT_FOUND");
                                assert!(matches!(
                                    err,
                                    RpcError::Rpc { code, .. } if code == ErrorCode::from(ERR_WINDOW_NOT_FOUND)
                                ));
                            }
                        }
                    }
                    samples_ns.push(t0.elapsed().as_nanos() as u64);
                }

                let _ = client.close().await;
                samples_ns
            })
        }));
    }

    // 6 concurrent `watch_inspect` stream storm workers (rapid subscribe/unsubscribe, backpressure, abrupt drop).
    let mut stream_handles = Vec::with_capacity(stream_workers);
    for worker_idx in 0..stream_workers {
        let ep = endpoint.clone();
        let barrier = Arc::clone(&start_barrier);
        let events_counter = Arc::clone(&stream_events);
        let drops_counter = Arc::clone(&abrupt_drops);
        stream_handles.push(thread::spawn(move || {
            let rt = build_runtime();
            rt.block_on(async move {
                let client = StateApiClient::builder()
                    .with_endpoint(&ep)
                    .with_max_frame_len(DEFAULT_CLIENT_MAX_FRAME_LEN)
                    .with_request_timeout(Duration::from_secs(10))
                    .build()
                    .await
                    .expect("connect stream worker StateApiClient");

                barrier.wait();

                for cycle in 0..stream_cycles_per_worker {
                    let anomalies_only = (worker_idx + cycle).is_multiple_of(2);
                    let mut reader = StateApiClient::watch_inspect(
                        &client,
                        Some("main".into()),
                        Some(anomalies_only),
                        Some(50),
                    )
                    .await
                    .expect("open watch_inspect stream");

                    // Always read the initial snapshot emitted on stream open.
                    let first: InspectSnapshotDto = reader
                        .read()
                        .await
                        .expect("initial watch_inspect frame present")
                        .expect("initial watch_inspect frame valid");
                    assert_eq!(first.anomaly_count, 2);
                    if anomalies_only {
                        assert_eq!(first.nodes.len(), 2);
                    } else {
                        assert_eq!(first.nodes.len(), 15);
                    }
                    events_counter.fetch_add(1, Ordering::Relaxed);

                    match cycle % 3 {
                        0 => {
                            // Abrupt mid-stream disconnect right after initial frame.
                            drop(reader);
                            drops_counter.fetch_add(1, Ordering::Relaxed);
                        }
                        1 => {
                            // Hold the reader unread across the 50ms min_interval while the producer
                            // commits new frames, then require a strictly newer coalesced frame.
                            tokio::time::sleep(Duration::from_millis(60)).await;
                            let next = tokio::time::timeout(Duration::from_secs(2), reader.read())
                                .await
                                .expect("timed out waiting for coalesced watch_inspect update")
                                .expect(
                                    "watch_inspect stream closed prematurely during backpressure",
                                )
                                .expect("watch_inspect returned RPC error during backpressure");
                            assert!(
                                next.frame_seq > first.frame_seq,
                                "coalesced watch_inspect frame_seq must advance: first={}, next={}",
                                first.frame_seq,
                                next.frame_seq
                            );
                            events_counter.fetch_add(1, Ordering::Relaxed);
                            drop(reader);
                        }
                        _ => {
                            drop(reader);
                            let bad_err = match StateApiClient::watch_inspect(
                                &client,
                                Some("nonexistent".into()),
                                Some(false),
                                Some(50),
                            )
                            .await
                            {
                                Err(err) => err,
                                Ok(mut err_reader) => tokio::time::timeout(
                                    Duration::from_secs(2),
                                    err_reader.read(),
                                )
                                .await
                                .expect("timed out reading invalid-window watch_inspect error")
                                .expect("invalid-window watch_inspect returned None without error")
                                .expect_err("nonexistent window must yield ERR_WINDOW_NOT_FOUND"),
                            };
                            match bad_err {
                                RpcError::Rpc { code, message, .. } => {
                                    assert_eq!(code.code(), ERR_WINDOW_NOT_FOUND);
                                    assert!(
                                        message.contains("nonexistent"),
                                        "unexpected error message: {message}"
                                    );
                                }
                                other => {
                                    panic!("expected ERR_WINDOW_NOT_FOUND RpcError, got {other:?}")
                                }
                            }
                        }
                    }
                }
                let _ = client.close().await;
            });
        }));
    }

    // 3 raw malformed JSON & oversized (> 16 MiB) frame flooder threads.
    let mut flood_handles = Vec::with_capacity(flood_workers);
    for flood_idx in 0..flood_workers {
        let ep = endpoint.clone();
        let barrier = Arc::clone(&start_barrier);
        let flood_counter = Arc::clone(&flood_cycles);
        flood_handles.push(thread::spawn(move || {
            let rt = build_runtime();
            rt.block_on(async move {
                barrier.wait();
                let rounds = if flood_idx == 0 { 2 } else { 4 };
                for round in 0..rounds {
                    if let Some(sock_path) = ep.strip_prefix("ipc://") {
                        #[cfg(unix)]
                        {
                            let stream = tokio::net::UnixStream::connect(sock_path)
                                .await
                                .expect("connect raw unix flood socket");
                            exercise_raw_malformed_and_oversized_on_stream(
                                stream,
                                flood_idx + round,
                            )
                            .await;
                            if flood_idx == 1 && round == 0 {
                                let fatal_stream = tokio::net::UnixStream::connect(sock_path)
                                    .await
                                    .expect("connect fatal oversized unix socket");
                                flood_unterminated_fatal_oversized_stream(fatal_stream).await;
                            }
                            if flood_idx == 2 {
                                // Abrupt mid-request half-JSON disconnect!
                                let mut half = tokio::net::UnixStream::connect(sock_path)
                                    .await
                                    .expect("connect abrupt-drop unix socket");
                                let _ = half
                                    .write_all(
                                        b"{\"jsonrpc\":\"2.0\",\"id\":77,\"method\":\"StateApi.ins",
                                    )
                                    .await;
                                drop(half);
                            }
                        }
                    } else if let Some(addr) = ep.strip_prefix("tcp://") {
                        let stream = tokio::net::TcpStream::connect(addr)
                            .await
                            .expect("connect raw tcp flood socket");
                        exercise_raw_malformed_and_oversized_on_stream(stream, flood_idx + round)
                            .await;
                        if flood_idx == 1 && round == 0 {
                            let fatal_stream = tokio::net::TcpStream::connect(addr)
                                .await
                                .expect("connect fatal oversized tcp socket");
                            flood_unterminated_fatal_oversized_stream(fatal_stream).await;
                        }
                        if flood_idx == 2 {
                            let mut half = tokio::net::TcpStream::connect(addr)
                                .await
                                .expect("connect abrupt-drop tcp socket");
                            let _ = half
                                .write_all(
                                    b"{\"jsonrpc\":\"2.0\",\"id\":88,\"method\":\"StateApi.dia",
                                )
                                .await;
                            drop(half);
                        }
                    }
                    flood_counter.fetch_add(1, Ordering::Relaxed);
                }
            });
        }));
    }

    let mut all_latencies_ns = Vec::with_capacity(client_count * calls_per_client);
    for handle in unary_handles {
        let client_samples = handle.join().expect("unary RPC client thread panicked");
        all_latencies_ns.extend(client_samples);
    }
    for handle in stream_handles {
        handle
            .join()
            .expect("watch_inspect stream worker thread panicked");
    }
    for handle in flood_handles {
        handle
            .join()
            .expect("malformed/oversized flood thread panicked");
    }

    // Open 2 live `watch_inspect` streams that remain idle/stalled while we shut down `DevToolsServer`,
    // proving `serve_with_shutdown` drains and closes active server streams within bounded grace timeout!
    let linger_rt = build_runtime();
    let linger_holder = linger_rt.block_on(async {
        let c = StateApiClient::builder()
            .with_endpoint(&endpoint)
            .build()
            .await
            .expect("connect lingering stream client");
        let mut s1 = StateApiClient::watch_inspect(&c, Some("main".into()), Some(false), Some(50))
            .await
            .expect("open lingering watch_inspect #1");
        let mut s2 = StateApiClient::watch_inspect(&c, Some("main".into()), Some(true), Some(50))
            .await
            .expect("open lingering watch_inspect #2");
        assert!(s1.read().await.is_some());
        assert!(s2.read().await.is_some());
        (c, s1, s2)
    });
    assert!(
        hub.active_subscribers() >= 2,
        "expected lingering subscribers to be registered before shutdown"
    );

    let committed_frames = producer_guard.stop_and_join();
    assert!(committed_frames > 2);

    let shutdown_start = Instant::now();
    drop(server);
    let shutdown_ms = shutdown_start.elapsed().as_secs_f64() * 1_000.0;

    assert!(
        shutdown_ms < 2_500.0,
        "DevToolsServer serve_with_shutdown must drain within bounded timeout (< 2500ms), took {shutdown_ms:.2}ms"
    );
    assert_eq!(
        hub.active_subscribers(),
        0,
        "all watch_inspect subscribers must be cleaned up on server shutdown (zero zombie subscribers)"
    );
    assert!(
        !hub.is_active(),
        "DevToolsHub must return to dormant fast path after server shutdown"
    );

    // Drop lingering client handles and verify endpoint is closed & Unix socket file is unlinked.
    drop(linger_holder);
    drop(linger_rt);

    let verify_rt = build_runtime();
    let reconnect_res = verify_rt.block_on(draki_devtools::xidl_jsonrpc::connect(&endpoint));
    assert!(
        reconnect_res.is_err(),
        "closed endpoint {endpoint} must refuse post-shutdown connections"
    );
    #[cfg(unix)]
    if let Some(sock_path) = endpoint.strip_prefix("ipc://") {
        assert!(
            !Path::new(sock_path).exists(),
            "Unix socket file {sock_path} leaked after DevToolsServer::drop"
        );
    }
    drop(verify_rt);
    drop(hub);

    // Allow kernel socket close accounting to settle briefly before asserting zero FD leaks.
    let mut fds_after = count_open_fds();
    if let (Some(before), Some(mut after)) = (fds_before, fds_after) {
        let settle_deadline = Instant::now() + Duration::from_millis(250);
        while after > before && Instant::now() < settle_deadline {
            thread::sleep(Duration::from_millis(10));
            if let Some(cur) = count_open_fds() {
                after = cur;
            }
        }
        fds_after = Some(after);
        assert!(
            after <= before + 2,
            "file descriptor leak detected in {endpoint_kind} storm: fds_before={before}, fds_after={after}"
        );
    }

    let rpc_latency = LatencyStats::from_nanos(all_latencies_ns);
    println!(
        "[STRESS][devtools-rpc] transport={endpoint_kind} unary_calls={} stream_events={} abrupt_drops={} malformed_floods={} | rpc_us: p50={:.1} p95={:.1} p99={:.1} max={:.1} mean={:.1} | shutdown={:.2}ms | fds={:?}->{:?}",
        rpc_latency.samples,
        stream_events.load(Ordering::Relaxed),
        abrupt_drops.load(Ordering::Relaxed),
        flood_cycles.load(Ordering::Relaxed),
        rpc_latency.p50_us,
        rpc_latency.p95_us,
        rpc_latency.p99_us,
        rpc_latency.max_us,
        rpc_latency.mean_us,
        shutdown_ms,
        fds_before,
        fds_after,
    );

    StormReport {
        endpoint_kind,
        total_unary_calls: rpc_latency.samples,
        stream_events_received: stream_events.load(Ordering::Relaxed),
        abrupt_stream_drops: abrupt_drops.load(Ordering::Relaxed),
        malformed_flood_cycles: flood_cycles.load(Ordering::Relaxed),
        rpc_latency,
        shutdown_ms,
        fds_before,
        fds_after,
    }
}

#[test]
#[ignore = "stress test — run on CI via -- --ignored"]
fn stress_devtools_ipc_16_clients_watch_inspect_storm_and_malformed_flood() {
    let _guard = StressEnvGuard::acquire();
    let heavy = is_heavy_mode();
    let calls_per_client = if heavy { 300 } else { 80 };
    let stream_cycles = if heavy { 24 } else { 8 };

    let ipc_ep = default_ipc_endpoint("stress-ipc");
    let report = execute_endpoint_storm("ipc", ipc_ep, calls_per_client, stream_cycles);

    assert_eq!(report.endpoint_kind, "ipc");
    assert!(
        report.total_unary_calls >= 1_280,
        "expected >= 1,000 concurrent RPC calls across 16 clients, got {}",
        report.total_unary_calls
    );
    let expected_followups = 6 * ((stream_cycles + 1) / 3);
    assert!(report.stream_events_received >= 6 * stream_cycles + expected_followups);
    assert!(report.abrupt_stream_drops >= 12);
    assert!(report.malformed_flood_cycles >= 10);
    assert!(report.rpc_latency.p99_us < 250_000.0);
    assert!(report.shutdown_ms < 2_500.0);
    if let (Some(before), Some(after)) = (report.fds_before, report.fds_after) {
        assert!(after <= before + 2);
    }
}

#[cfg(feature = "tcp")]
#[test]
#[ignore = "stress test — run on CI via -- --ignored"]
fn stress_devtools_tcp_16_clients_watch_inspect_storm_and_malformed_flood() {
    let _guard = StressEnvGuard::acquire();
    let heavy = is_heavy_mode();
    let calls_per_client = if heavy { 250 } else { 70 };
    let stream_cycles = if heavy { 18 } else { 6 };

    let report = execute_endpoint_storm(
        "tcp",
        "tcp://127.0.0.1:0".to_string(),
        calls_per_client,
        stream_cycles,
    );

    assert_eq!(report.endpoint_kind, "tcp");
    assert!(
        report.total_unary_calls >= 1_120,
        "expected >= 1,000 concurrent TCP RPC calls across 16 clients, got {}",
        report.total_unary_calls
    );
    let expected_followups = 6 * ((stream_cycles + 1) / 3);
    assert!(report.stream_events_received >= 6 * stream_cycles + expected_followups);
    assert!(report.abrupt_stream_drops >= 12);
    assert!(report.malformed_flood_cycles >= 10);
    assert!(report.rpc_latency.p99_us < 250_000.0);
    assert!(report.shutdown_ms < 2_500.0);
    if let (Some(before), Some(after)) = (report.fds_before, report.fds_after) {
        assert!(after <= before + 2);
    }
}
