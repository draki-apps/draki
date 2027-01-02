use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clap::Parser;
use draki_bundler::BundleConfig;
use draki_cli::bundle::{
    BundleCliArgs, CliBuildRunner, cmd_bundle, format_dry_run_plan, resolve_bundle_execution,
};
use draki_cli::cli::{Cli, Commands};
use draki_cli::inspect::{
    CodemapCli, CodemapVerifyReport, InspectCli, InspectCommand, PsInstanceEntry, WatchMode,
    probe_instances_async, render_ps_entries, resolve_target_endpoint_from, run_codemap_to,
    run_inspect_to,
};
use draki_cli::normalize_argv;
use draki_devtools::{
    CapabilityMode, DevToolsHub, DevToolsServer, InstanceDescriptor, LiveNodeBounds,
    LiveWindowInfo, OPENRPC_SPEC_JSON, PointerButton, RecorderConfig, default_ipc_endpoint,
    encode_rgba_to_png,
};
use draki_runtime::BundleFormat;
use serde_json::Value;
use tempfile::TempDir;

static IPC_TEST_LOCK: Mutex<()> = Mutex::new(());

fn parse_inspect(args: &[&str]) -> InspectCli {
    let normalized = normalize_argv(args.iter().map(std::ffi::OsString::from));
    let cli = Cli::try_parse_from(normalized).expect("parse inspect CLI");
    match cli.command {
        Commands::Inspect(inspect_cli) => inspect_cli,
        other => panic!("expected Commands::Inspect, got {other:?}"),
    }
}

fn parse_codemap(args: &[&str]) -> CodemapCli {
    let normalized = normalize_argv(args.iter().map(std::ffi::OsString::from));
    let cli = Cli::try_parse_from(normalized).expect("parse codemap CLI");
    match cli.command {
        Commands::Codemap(codemap_cli) => codemap_cli,
        other => panic!("expected Commands::Codemap, got {other:?}"),
    }
}

fn run_inspect_str(args: &[&str]) -> Result<String, anyhow::Error> {
    let cli = parse_inspect(args);
    let mut buf = Vec::new();
    run_inspect_to(&cli, &mut buf)?;
    Ok(String::from_utf8(buf).expect("valid utf8 output"))
}

fn run_codemap_str(args: &[&str]) -> Result<String, anyhow::Error> {
    let cli = parse_codemap(args);
    let mut buf = Vec::new();
    run_codemap_to(&cli, &mut buf)?;
    Ok(String::from_utf8(buf).expect("valid utf8 output"))
}

fn sample_codemap_payload(build_id_hex: &str, with_abs_file: bool) -> String {
    let src_root = if with_abs_file {
        serde_json::json!({
            "file": "app/page.tsx",
            "absFile": "/opt/secret-build/secret-project/app/page.tsx",
            "line": 10,
            "col": 5
        })
    } else {
        serde_json::json!({
            "file": "app/page.tsx",
            "line": 10,
            "col": 5
        })
    };
    let src_btn = if with_abs_file {
        serde_json::json!({
            "file": "app/page.tsx",
            "absFile": "/opt/secret-build/secret-project/app/page.tsx",
            "line": 18,
            "col": 9
        })
    } else {
        serde_json::json!({
            "file": "app/page.tsx",
            "line": 18,
            "col": 9
        })
    };

    serde_json::json!({
        "version": 1,
        "buildId": build_id_hex,
        "engine": "gpui",
        "routes": [
            {
                "variant": "Home",
                "pattern": "/",
                "params": [],
                "source": "app/page.tsx",
                "layoutIds": ["Root"],
                "slots": []
            }
        ],
        "nodes": [
            {
                "uid": 1,
                "id": "page:Home#0",
                "scope": "page:Home",
                "tag": "Container",
                "componentStack": ["HomePage"],
                "source": src_root,
                "className": "overflow-hidden w-24",
                "props": { "clip": "true" },
                "clipChildren": true,
                "hasDark": false,
                "hasHover": false,
                "dataAttrs": []
            },
            {
                "uid": 2,
                "id": "page:Home#1",
                "parentUid": 1,
                "testId": "cta-btn",
                "scope": "page:Home",
                "tag": "Button",
                "componentStack": ["HomePage", "HeroButton"],
                "source": src_btn,
                "className": "px-4 py-2",
                "props": { "on_press": "action:Launch" },
                "clipChildren": false,
                "hasDark": true,
                "hasHover": true,
                "dataAttrs": []
            },
            {
                "uid": 3,
                "id": "page:Home#2",
                "parentUid": 1,
                "testId": "hidden-spacer",
                "scope": "page:Home",
                "tag": "Box",
                "componentStack": ["HomePage"],
                "clipChildren": false,
                "props": {},
                "hasDark": false,
                "hasHover": false,
                "dataAttrs": []
            }
        ]
    })
    .to_string()
}

#[test]
fn parses_inspect_codemap_and_bundle_flags_across_draki_and_cargo_draki() {
    // Global flags work both before and after every `draki inspect` subcommand.
    let before = parse_inspect(&[
        "cargo-draki",
        "draki",
        "inspect",
        "--endpoint",
        "ipc:///tmp/a.sock",
        "--json",
        "tree",
        "--window",
        "main",
        "--codemap",
        "symbols/app.draki-codemap.json",
        "--strict",
        "--anomalies-only",
        "--depth",
        "2",
    ]);
    assert_eq!(before.endpoint.as_deref(), Some("ipc:///tmp/a.sock"));
    assert_eq!(before.pid, None);
    assert!(before.json);
    assert!(matches!(
        before.command,
        InspectCommand::Tree {
            ref window,
            ref codemap,
            strict: true,
            anomalies_only: true,
            depth: Some(2),
        } if window.as_deref() == Some("main")
            && codemap.as_deref() == Some(std::path::Path::new("symbols/app.draki-codemap.json"))
    ));

    let after = parse_inspect(&[
        "draki",
        "inspect",
        "watch",
        "--pid",
        "4242",
        "--json",
        "--mode",
        "snapshots",
        "--limit",
        "3",
    ]);
    assert_eq!(after.pid, Some(4242));
    assert!(after.json);
    assert!(matches!(
        after.command,
        InspectCommand::Watch {
            mode: WatchMode::Snapshots,
            limit: Some(3),
            ..
        }
    ));

    // `list` alias maps to `InspectCommand::Ps`.
    let list_alias = parse_inspect(&["draki", "inspect", "list", "--json"]);
    assert!(list_alias.json);
    assert!(matches!(list_alias.command, InspectCommand::Ps));

    // Conflicting `--endpoint` + `--pid` rejected by clap.
    let conflict = Cli::try_parse_from([
        "draki",
        "inspect",
        "--endpoint",
        "ipc:///tmp/a.sock",
        "--pid",
        "123",
        "health",
    ])
    .expect_err("conflicting --endpoint and --pid must fail");
    assert_eq!(conflict.kind(), clap::error::ErrorKind::ArgumentConflict);

    // `draki codemap verify` parses all flags.
    let cm = parse_codemap(&[
        "cargo-draki",
        "draki",
        "codemap",
        "verify",
        "dist/symbols/app.draki-codemap.json",
        "--build-id",
        "0123456789abcdef",
        "--require-stripped",
        "--json",
    ]);
    match cm.command {
        draki_cli::inspect::CodemapCommand::Verify {
            path,
            endpoint,
            pid,
            build_id,
            require_stripped,
            json,
        } => {
            assert_eq!(path, PathBuf::from("dist/symbols/app.draki-codemap.json"));
            assert_eq!(endpoint, None);
            assert_eq!(pid, None);
            assert_eq!(build_id.as_deref(), Some("0123456789abcdef"));
            assert!(require_stripped);
            assert!(json);
        }
    }

    // `draki bundle --devtools --codemap <path>` parses cleanly.
    let bundle_cli = Cli::try_parse_from(normalize_argv(
        [
            "cargo-draki",
            "draki",
            "bundle",
            "--devtools",
            "--codemap",
            ".draki/gpui/app.draki-codemap.json",
            "--dry-run",
        ]
        .into_iter()
        .map(std::ffi::OsString::from),
    ))
    .expect("bundle --devtools --codemap parses");
    match bundle_cli.command {
        Commands::Bundle {
            devtools,
            codemap,
            dry_run,
            ..
        } => {
            assert!(devtools);
            assert_eq!(
                codemap,
                Some(PathBuf::from(".draki/gpui/app.draki-codemap.json"))
            );
            assert!(dry_run);
        }
        other => panic!("expected Commands::Bundle, got {other:?}"),
    }
}

#[test]
fn target_resolution_auto_attaches_single_errors_on_zero_and_disambiguates_multiple() {
    let err_zero = resolve_target_endpoint_from(None, None, &[])
        .expect_err("0 instances must fail with actionable launch message");
    assert_eq!(
        err_zero.to_string(),
        "no running Draki DevTools instances found; launch an app with DRAKI_DEVTOOLS=1"
    );

    let inst_a = InstanceDescriptor {
        pid: 1001,
        engine: "gpui".into(),
        app_title: "Alpha Studio".into(),
        endpoint: "ipc:///tmp/draki-alpha.sock".into(),
        mode: "read_only".into(),
        build_id: 0x1111,
        build_id_hex: "0000000000001111".into(),
        protocol_version: "1.0.0".into(),
        started_at_ms: 10,
    };
    let inst_b = InstanceDescriptor {
        pid: 2002,
        engine: "iced".into(),
        app_title: "Beta Notes".into(),
        endpoint: "ipc:///tmp/draki-beta.sock".into(),
        mode: "control".into(),
        build_id: 0x2222,
        build_id_hex: "0000000000002222".into(),
        protocol_version: "1.0.0".into(),
        started_at_ms: 20,
    };

    // Single live instance -> attaches automatically.
    assert_eq!(
        resolve_target_endpoint_from(None, None, std::slice::from_ref(&inst_a)).unwrap(),
        "ipc:///tmp/draki-alpha.sock"
    );

    // >1 live instances -> disambiguation table + instructions for --pid or --endpoint.
    let err_many = resolve_target_endpoint_from(None, None, &[inst_a.clone(), inst_b.clone()])
        .expect_err(">1 instances must request disambiguation");
    let many_msg = err_many.to_string();
    assert!(many_msg.contains("1001") && many_msg.contains("Alpha Studio"));
    assert!(many_msg.contains("2002") && many_msg.contains("Beta Notes"));
    assert!(many_msg.contains("--pid") && many_msg.contains("--endpoint"));

    // `--pid` selects matching instance or reports missing PID.
    assert_eq!(
        resolve_target_endpoint_from(None, Some(2002), &[inst_a.clone(), inst_b.clone()]).unwrap(),
        "ipc:///tmp/draki-beta.sock"
    );
    let err_pid = resolve_target_endpoint_from(None, Some(9999), &[inst_a, inst_b])
        .expect_err("unknown PID must fail");
    assert!(err_pid.to_string().contains("9999"));

    // Explicit `--endpoint` bypasses registry lookup.
    assert_eq!(
        resolve_target_endpoint_from(Some("ipc:///tmp/direct.sock"), None, &[]).unwrap(),
        "ipc:///tmp/direct.sock"
    );
}

#[test]
fn live_ipc_inspect_subcommands_and_offline_symbolization_end_to_end() {
    let _lock = IPC_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new().expect("tempdir");

    let build_id: u64 = 0x0123_4567_89ab_cdef;
    let hub = DevToolsHub::with_build_id("gpui", "Release Studio", build_id);
    hub.set_redact_sensitive(true);

    // Populate live window metadata, router, frame timings (with 1 slow jank frame),
    // live node tree (1 clipped/overflowing button + 1 zero-size box), screenshot PNG, and trace event.
    let mut router =
        draki_runtime::Router::new(draki_runtime::Location::parse("/dashboard?token=secret123"));
    router.push(draki_runtime::Location::parse("/editor?doc=42#private"));
    hub.update_router(&router, Some("/editor".into()), vec!["Root".into()], vec![]);
    hub.update_state(
        "EditorState { api_key: \"topsecret\" }".into(),
        String::new(),
        String::new(),
    );
    hub.upsert_window_info(LiveWindowInfo {
        label: "main".into(),
        title: "Release Studio".into(),
        route: "/editor?doc=42#private".into(),
        visible: true,
        focused: true,
        viewport_width: 320.0,
        viewport_height: 200.0,
        frame_seq: 1,
        page_state_debug: "Secret".into(),
    });

    hub.begin_frame_nodes_for("main", 320.0, 200.0);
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
            width: 100.0,
            height: 120.0,
            clip_children: true,
        });
        let _overflow_btn = hub.push_node_bounds(LiveNodeBounds {
            uid: 2,
            loop_key: Some("0".into()),
            parent_idx: None,
            node_id: String::new(),
            test_id: Some("cta-btn".into()),
            tag: None,
            text: Some("Launch Now".into()),
            window_label: "main".into(),
            x: 10.0,
            y: 12.0,
            width: 140.0, // overflows 100px clipping parent by 50px
            height: 32.0,
            clip_children: false,
        });
        let _zero_box = hub.push_node_bounds(LiveNodeBounds {
            uid: 3,
            loop_key: None,
            parent_idx: None,
            node_id: String::new(),
            test_id: Some("hidden-spacer".into()),
            tag: None,
            text: None,
            window_label: "main".into(),
            x: 10.0,
            y: 50.0,
            width: 0.0,
            height: 16.0,
            clip_children: false,
        });
    }
    hub.commit_frame_nodes_for("main");

    let expected_png = encode_rgba_to_png(12, 8, &vec![0xab_u8; 12 * 8 * 4]).expect("encode png");
    hub.set_window_screenshot_png("main", expected_png.clone());

    hub.start_recording(RecorderConfig::default());
    hub.record_pointer_down(24.0, 20.0, PointerButton::Left, Some("cta-btn".into()));
    hub.stop_recording();

    // Start in-process server in Release `CapabilityMode::ReadOnly` WITHOUT server-side CodeMap!
    let ep_uri = default_ipc_endpoint("cli-m42");
    let server =
        DevToolsServer::start_with_mode(&ep_uri, Arc::clone(&hub), CapabilityMode::ReadOnly)
            .expect("start ReadOnly DevToolsServer");
    let endpoint = server.endpoint().to_string();

    // Record frame timings while server keeps hub active.
    hub.record_frame_duration_us(8_000);
    hub.record_frame_duration_us(24_000); // > 16.67ms jank threshold

    let codemap_path = tmp.path().join("studio.draki-codemap.json");
    fs::write(
        &codemap_path,
        sample_codemap_payload("0123456789abcdef", false),
    )
    .expect("write sidecar codemap");
    let codemap_str = codemap_path.to_str().unwrap();

    // 1. `health` (text + `--json` + `--pid`)
    let health_text = run_inspect_str(&["draki", "inspect", "--endpoint", &endpoint, "health"])
        .expect("inspect health text");
    assert!(health_text.contains("Release Studio"));
    assert!(health_text.contains("read_only"));
    assert!(health_text.contains("0123456789abcdef"));

    let self_pid = std::process::id().to_string();
    let health_json_raw =
        run_inspect_str(&["draki", "inspect", "health", "--pid", &self_pid, "--json"])
            .expect("inspect health via --pid --json");
    let health_json: Value = serde_json::from_str(&health_json_raw).expect("parse health json");
    assert_eq!(health_json["ok"], true);
    assert_eq!(health_json["engine"], "gpui");
    assert_eq!(health_json["mode"], "read_only");
    assert_eq!(health_json["build_id_hex"], "0123456789abcdef");
    assert_eq!(health_json["codemap_status"], "none");

    // 2. `ps` (live discovery + unresponsive stale descriptor probing)
    let ps_json_raw = run_inspect_str(&["draki", "inspect", "ps", "--json"]).expect("inspect ps");
    let ps_entries: Vec<PsInstanceEntry> =
        serde_json::from_str(&ps_json_raw).expect("parse ps json");
    let our_ps = ps_entries
        .iter()
        .find(|e| e.endpoint == endpoint)
        .expect("live server must appear in `draki inspect ps`");
    assert!(our_ps.responsive);
    assert_eq!(our_ps.app_title, "Release Studio");
    assert_eq!(our_ps.window_count, Some(1));

    let ps_text = run_inspect_str(&["draki", "inspect", "list"]).expect("inspect list alias");
    assert!(ps_text.contains("PID") && ps_text.contains("BUILD_ID") && ps_text.contains(&endpoint));

    // Verify unresponsive instance probing completes within the 500ms timeout and flags stale status.
    let stale_desc = InstanceDescriptor {
        pid: std::process::id(),
        engine: "iced".into(),
        app_title: "Unresponsive App".into(),
        endpoint: format!("ipc://{}", tmp.path().join("missing.sock").display()),
        mode: "read_only".into(),
        build_id,
        build_id_hex: "0123456789abcdef".into(),
        protocol_version: "1.0.0".into(),
        started_at_ms: 1,
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let probed = rt.block_on(probe_instances_async(&[stale_desc]));
    assert_eq!(probed.len(), 1);
    assert!(!probed[0].responsive);
    assert_eq!(probed[0].codemap_status, "unresponsive");
    let mut stale_table = Vec::new();
    render_ps_entries(&probed, false, &mut stale_table).unwrap();
    let stale_table_str = String::from_utf8(stale_table).unwrap();
    assert!(stale_table_str.contains("unresponsive") && stale_table_str.contains("(stale)"));

    // 3. `tree`: online unsymbolized vs offline `--codemap` CLI symbolization + `--depth` + `--anomalies-only`
    let online_unsymbolized =
        run_inspect_str(&["draki", "inspect", "--endpoint", &endpoint, "tree"])
            .expect("online unsymbolized tree");
    assert!(online_unsymbolized.contains("symbolized=false"));
    assert!(online_unsymbolized.contains("uid:1"));
    assert!(online_unsymbolized.contains("uid:2[0]"));
    assert!(online_unsymbolized.contains("[CLIPPED]"));
    assert!(online_unsymbolized.contains("[OVERFLOW 50,0]"));
    assert!(online_unsymbolized.contains("[ZERO_SIZE]"));

    let offline_symbolized = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "tree",
        "--codemap",
        codemap_str,
    ])
    .expect("offline --codemap symbolized tree");
    assert!(offline_symbolized.contains("symbolized=true"));
    assert!(offline_symbolized.contains("<Container> page:Home#0"));
    assert!(offline_symbolized.contains("<Button> page:Home#1[0]"));
    assert!(offline_symbolized.contains("test_id=\"cta-btn\""));
    assert!(offline_symbolized.contains("[10,12 140×32]"));
    assert!(offline_symbolized.contains("app/page.tsx:18"));
    assert!(offline_symbolized.contains("[CLIPPED] [OVERFLOW 50,0]"));

    // `--depth 0` limits output strictly to root nodes.
    let depth_zero = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "tree",
        "--codemap",
        codemap_str,
        "--depth",
        "0",
    ])
    .expect("tree --depth 0");
    assert!(depth_zero.contains("page:Home#0"));
    assert!(!depth_zero.contains("page:Home#1"));

    // `--anomalies-only --json` emits only the 2 anomalous nodes with full offline symbolization.
    let tree_anom_json: Value = serde_json::from_str(
        &run_inspect_str(&[
            "draki",
            "inspect",
            "--endpoint",
            &endpoint,
            "tree",
            "--codemap",
            codemap_str,
            "--anomalies-only",
            "--json",
        ])
        .expect("tree --anomalies-only --json"),
    )
    .unwrap();
    assert_eq!(tree_anom_json["symbolized"], true);
    assert_eq!(tree_anom_json["anomaly_count"], 2);
    assert_eq!(tree_anom_json["nodes"].as_array().unwrap().len(), 2);

    // 4. `anomalies` + `--fail-on-anomalies` CI exit gate
    let anomalies_out = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "anomalies",
        "--codemap",
        codemap_str,
    ])
    .expect("anomalies without --fail-on-anomalies succeeds");
    assert!(anomalies_out.contains("page:Home#1[0]") && anomalies_out.contains("page:Home#2"));
    assert!(!anomalies_out.contains("page:Home#0"));

    let fail_cli = parse_inspect(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "anomalies",
        "--codemap",
        codemap_str,
        "--fail-on-anomalies",
    ]);
    let mut fail_buf = Vec::new();
    let fail_err = run_inspect_to(&fail_cli, &mut fail_buf)
        .expect_err("--fail-on-anomalies must return Err when anomalies > 0");
    assert!(fail_err.to_string().contains("detected 2 layout anomalies"));
    assert!(
        String::from_utf8_lossy(&fail_buf).contains("page:Home#1[0]"),
        "anomalies output must still be written before returning CI failure"
    );

    // 5. `diagnostics` (text + `--json`)
    let diag_text = run_inspect_str(&["draki", "inspect", "--endpoint", &endpoint, "diagnostics"])
        .expect("inspect diagnostics text");
    assert!(diag_text.contains("frame_count:        2"));
    assert!(diag_text.contains("slow_frames:        1"));
    assert!(diag_text.contains("live_nodes:         3"));

    let diag_json: Value = serde_json::from_str(
        &run_inspect_str(&[
            "draki",
            "inspect",
            "--endpoint",
            &endpoint,
            "diagnostics",
            "--json",
        ])
        .expect("inspect diagnostics json"),
    )
    .unwrap();
    assert_eq!(diag_json["frame_count"], 2);
    assert_eq!(diag_json["slow_frame_count"], 1);
    assert_eq!(diag_json["total_live_nodes"], 3);
    assert_eq!(diag_json["window_count"], 1);

    // 6. `windows` & `nodes` (text + `--json`)
    let win_text = run_inspect_str(&["draki", "inspect", "--endpoint", &endpoint, "windows"])
        .expect("inspect windows text");
    assert!(
        win_text.contains("LABEL") && win_text.contains("main") && win_text.contains("320×200")
    );
    assert!(
        !win_text.contains("private"),
        "ReadOnly window route must be redacted"
    );

    let nodes_json: Value = serde_json::from_str(
        &run_inspect_str(&[
            "draki",
            "inspect",
            "--endpoint",
            &endpoint,
            "nodes",
            "--window",
            "main",
            "--json",
        ])
        .expect("inspect nodes json"),
    )
    .unwrap();
    assert_eq!(nodes_json["nodes"].as_array().unwrap().len(), 3);

    // 7. `snapshot` (text + `--json`, verifying Release ReadOnly redaction)
    let snap_text = run_inspect_str(&["draki", "inspect", "--endpoint", &endpoint, "snapshot"])
        .expect("inspect snapshot text");
    assert!(snap_text.contains("Release Studio") && snap_text.contains("/editor"));
    assert!(!snap_text.contains("topsecret"));

    let snap_json: Value = serde_json::from_str(
        &run_inspect_str(&[
            "draki",
            "inspect",
            "--endpoint",
            &endpoint,
            "snapshot",
            "--json",
        ])
        .expect("inspect snapshot json"),
    )
    .unwrap();
    assert_eq!(
        snap_json["page_state_debug"],
        "[redacted in release read_only mode]"
    );

    // 8. `screenshot` in Release `ReadOnly` mode decoding inline `png_base64` locally to `--out`!
    let shot_file = tmp.path().join("captures/readonly-shot.png");
    let shot_json_raw = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "screenshot",
        "--window",
        "main",
        "--out",
        shot_file.to_str().unwrap(),
        "--json",
    ])
    .expect("ReadOnly screenshot --out must succeed via inline base64 decode");
    let shot_json: Value = serde_json::from_str(&shot_json_raw).unwrap();
    assert_eq!(shot_json["width"], 12);
    assert_eq!(shot_json["height"], 8);
    assert_eq!(shot_json["byte_len"], expected_png.len() as u64);
    assert_eq!(fs::read(&shot_file).expect("read saved PNG"), expected_png);

    // 9. `watch --mode inspect --limit 1` & `watch --mode snapshots --limit 1` (text + NDJSON)
    let watch_inspect_ndjson = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "watch",
        "--mode",
        "inspect",
        "--anomalies-only",
        "--limit",
        "1",
        "--json",
    ])
    .expect("watch --mode inspect --limit 1 --json");
    let watch_inspect_lines: Vec<&str> = watch_inspect_ndjson.lines().collect();
    assert_eq!(watch_inspect_lines.len(), 1);
    let wi_val: Value = serde_json::from_str(watch_inspect_lines[0]).unwrap();
    assert_eq!(wi_val["anomaly_count"], 2);
    assert_eq!(wi_val["nodes"].as_array().unwrap().len(), 2);

    let watch_snap_text = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "watch",
        "--mode",
        "snapshots",
        "--limit",
        "1",
    ])
    .expect("watch --mode snapshots --limit 1");
    assert!(watch_snap_text.contains("[snapshot] engine=gpui app=\"Release Studio\""));

    // 10. `trace` (stdout JSON + `--out` file)
    let trace_file = tmp.path().join("out.draki-trace.json");
    let trace_out = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "trace",
        "--out",
        trace_file.to_str().unwrap(),
    ])
    .expect("inspect trace --out");
    assert!(trace_out.contains("Saved DevTools trace"));
    let saved_trace: Value =
        serde_json::from_str(&fs::read_to_string(&trace_file).unwrap()).expect("valid trace json");
    assert_eq!(saved_trace["app_title"], "Release Studio");
    assert_eq!(saved_trace["events"].as_array().unwrap().len(), 1);

    // 11. `call` (both `--params` and positional JSON)
    let call_out: Value = serde_json::from_str(
        &run_inspect_str(&[
            "draki",
            "inspect",
            "--endpoint",
            &endpoint,
            "call",
            "StateApi.nodes",
            "--params",
            r#"{"window_label":"main"}"#,
        ])
        .expect("inspect call --params"),
    )
    .unwrap();
    assert_eq!(call_out["return"]["nodes"].as_array().unwrap().len(), 3);

    let call_pos_out: Value = serde_json::from_str(
        &run_inspect_str(&[
            "draki",
            "inspect",
            "--endpoint",
            &endpoint,
            "call",
            "StateApi.health",
            "{}",
        ])
        .expect("inspect call positional params"),
    )
    .unwrap();
    assert_eq!(call_pos_out["return"]["build_id_hex"], "0123456789abcdef");

    // 12. `openrpc` (compact table + raw `--json`)
    let openrpc_table = run_inspect_str(&["draki", "inspect", "openrpc"]).expect("openrpc table");
    assert!(
        openrpc_table.contains("StateApi.health")
            && openrpc_table.contains("StateApi.watch_inspect")
            && openrpc_table.contains("server_stream")
    );
    let openrpc_raw =
        run_inspect_str(&["draki", "inspect", "openrpc", "--json"]).expect("openrpc --json");
    assert_eq!(
        serde_json::from_str::<Value>(&openrpc_raw).unwrap(),
        serde_json::from_str::<Value>(OPENRPC_SPEC_JSON).unwrap()
    );

    // Verify `--fail-on-anomalies` exits 0 once layout anomalies are resolved!
    hub.begin_frame_nodes_for("main", 320.0, 200.0);
    hub.record_node_bounds(LiveNodeBounds {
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
        width: 100.0,
        height: 120.0,
        clip_children: true,
    });
    hub.commit_frame_nodes_for("main");

    let clean_anom = run_inspect_str(&[
        "draki",
        "inspect",
        "--endpoint",
        &endpoint,
        "anomalies",
        "--fail-on-anomalies",
    ])
    .expect("--fail-on-anomalies must succeed when anomaly_count == 0");
    assert!(clean_anom.contains("anomalies=0"));

    // 13. `draki codemap verify` against live `--endpoint`, `--build-id`, and `--require-stripped`!
    let verify_live_json = run_codemap_str(&[
        "draki",
        "codemap",
        "verify",
        codemap_str,
        "--endpoint",
        &endpoint,
        "--require-stripped",
        "--json",
    ])
    .expect("codemap verify matching live endpoint + stripped");
    let verify_report: CodemapVerifyReport = serde_json::from_str(&verify_live_json).unwrap();
    assert_eq!(verify_report.status, "ok");
    assert_eq!(verify_report.build_id, "0123456789abcdef");
    assert_eq!(verify_report.engine, "gpui");
    assert_eq!(verify_report.route_count, 1);
    assert_eq!(verify_report.node_count, 3);
    assert!(!verify_report.abs_paths_present);
    assert_eq!(
        verify_report.verified_endpoint.as_deref(),
        Some(endpoint.as_str())
    );

    // Unstripped CodeMap passes without `--require-stripped` (reporting `abs_paths_present: true`),
    // and FAILS when `--require-stripped` is set!
    let unstripped_path = tmp.path().join("unstripped.draki-codemap.json");
    fs::write(
        &unstripped_path,
        sample_codemap_payload("0123456789abcdef", true),
    )
    .unwrap();
    let unstripped_ok: CodemapVerifyReport = serde_json::from_str(
        &run_codemap_str(&[
            "draki",
            "codemap",
            "verify",
            unstripped_path.to_str().unwrap(),
            "--build-id",
            "0x0123456789abcdef",
            "--json",
        ])
        .expect("unstripped codemap without --require-stripped succeeds"),
    )
    .unwrap();
    assert!(unstripped_ok.abs_paths_present);
    assert_eq!(unstripped_ok.abs_path_count, 2);

    let unstripped_err = run_codemap_str(&[
        "draki",
        "codemap",
        "verify",
        unstripped_path.to_str().unwrap(),
        "--require-stripped",
    ])
    .expect_err("unstripped codemap must fail --require-stripped");
    assert!(unstripped_err.to_string().contains("absFile"));

    // Mismatched `--build-id` fails verification.
    let mismatch_id_err = run_codemap_str(&[
        "draki",
        "codemap",
        "verify",
        codemap_str,
        "--build-id",
        "deadbeefcafebabe",
    ])
    .expect_err("mismatched --build-id must fail");
    assert!(format!("{mismatch_id_err:#}").contains("mismatch"));

    // Mismatched live `--endpoint` fails verification.
    let stale_cm_path = tmp.path().join("other.draki-codemap.json");
    fs::write(
        &stale_cm_path,
        sample_codemap_payload("fedcba9876543210", false),
    )
    .unwrap();
    let mismatch_live_err = run_codemap_str(&[
        "draki",
        "codemap",
        "verify",
        stale_cm_path.to_str().unwrap(),
        "--endpoint",
        &endpoint,
    ])
    .expect_err("mismatched live --endpoint build_id must fail");
    assert!(format!("{mismatch_live_err:#}").contains("mismatch"));

    drop(server);
}

#[test]
fn bundle_with_explicit_codemap_emits_verified_stripped_symbols() {
    let tmp = TempDir::new().expect("tempdir");
    let project = tmp.path().join("app");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&project).unwrap();

    fs::write(
        project.join("Cargo.toml"),
        r#"[package]
name = "inspect-demo"
version = "0.4.0"
edition = "2024"
"#,
    )
    .unwrap();
    fs::write(
        project.join("draki.json"),
        serde_json::json!({
            "engine": "iced",
            "devtools": {
                "enabled": true,
                "codemap": true,
                "stripAbsPaths": true
            },
            "bundle": BundleConfig {
                product_name: Some("Inspect Demo".into()),
                version: Some("0.4.0".into()),
                ..BundleConfig::default()
            }
        })
        .to_string(),
    )
    .unwrap();

    let fake_bin = project.join("inspect-demo-bin");
    fs::write(&fake_bin, b"#!/bin/sh\necho demo\n").unwrap();

    let custom_cm = tmp.path().join("custom.draki-codemap.json");
    fs::write(&custom_cm, sample_codemap_payload("a1b2c3d4e5f60708", true)).unwrap();

    let args = BundleCliArgs {
        config: project.join("draki.json"),
        engine: None,
        target: Some("aarch64-apple-darwin".into()),
        bundles: Some(vec![BundleFormat::App]),
        runner: CliBuildRunner::Auto,
        out_dir: Some(out_dir.clone()),
        binary: Some(fake_bin),
        skip_codegen: true,
        debug: false,
        profile: None,
        devtools: false,
        codemap: Some(custom_cm.clone()),
        no_sign: true,
        updater: false,
        dry_run: false,
    };

    let resolved = resolve_bundle_execution(&args).expect("resolve bundle");
    let dry_plan = format_dry_run_plan(&resolved, &args);
    assert!(dry_plan.contains(&custom_cm.display().to_string()));
    assert!(dry_plan.contains("[dry-run] symbols:"));

    cmd_bundle(&args).expect("bundle with explicit --codemap");

    let emitted_cm = out_dir.join(
        "symbols/inspect-demo-0.4.0-aarch64-apple-darwin-a1b2c3d4e5f60708.draki-codemap.json",
    );
    let emitted_sha = out_dir.join(
        "symbols/inspect-demo-0.4.0-aarch64-apple-darwin-a1b2c3d4e5f60708.draki-codemap.json.sha256",
    );
    assert!(emitted_cm.is_file());
    assert!(emitted_sha.is_file());

    // Emitted symbol file passes `draki codemap verify --require-stripped`!
    let verify_out = run_codemap_str(&[
        "draki",
        "codemap",
        "verify",
        emitted_cm.to_str().unwrap(),
        "--build-id",
        "a1b2c3d4e5f60708",
        "--require-stripped",
    ])
    .expect("emitted symbol artifact must pass `draki codemap verify --require-stripped`");
    assert!(verify_out.contains("CodeMap Verification: ok"));
    assert!(verify_out.contains("abs_paths_present: false"));
}
