//! Production DevTools inspection (`draki inspect`) and sidecar CodeMap verification (`draki codemap`).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use clap::{Args, Subcommand, ValueEnum};
use draki_devtools::rpc::{
    DiagnosticsDto, HealthInfo, LiveNodesSnapshotDto, LiveWindowsSnapshotDto, ScreenshotResult,
    SnapshotDto, StateApi, StateApiClient,
};
use draki_devtools::{
    CodeMap, DEFAULT_CLIENT_MAX_FRAME_LEN, InspectNode, InspectSnapshot, InstanceDescriptor,
    OPENRPC_SPEC_JSON, inspect_from_dto, list_live_instances, live_nodes_from_dto,
    parse_build_id_hex, read_safe_codemap_file,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const PS_PROBE_TIMEOUT: Duration = Duration::from_millis(500);

type RpcTransport =
    Box<dyn draki_devtools::xidl_jsonrpc::transport::Stream + Unpin + Send + 'static>;
type RpcClient = StateApiClient<RpcTransport>;

/// CLI options and subcommands for `draki inspect`.
#[derive(Debug, Clone, Args)]
pub struct InspectCli {
    /// Explicit DevTools JSON-RPC endpoint URI (e.g. `ipc:///tmp/...`).
    #[arg(long, global = true, conflicts_with = "pid")]
    pub endpoint: Option<String>,
    /// Attach to the running Draki DevTools instance matching `<PID>`.
    #[arg(long, global = true, conflicts_with = "endpoint")]
    pub pid: Option<u32>,
    /// Emit structured JSON (or newline-delimited JSON for `watch`).
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: InspectCommand,
}

/// Streaming mode for `draki inspect watch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum WatchMode {
    /// Stream layout/symbolized UI tree updates via `StateApi.watch_inspect`.
    #[default]
    Inspect,
    /// Stream full state/router/theme updates via `StateApi.watch_snapshots`.
    Snapshots,
}

#[derive(Debug, Clone, Subcommand)]
pub enum InspectCommand {
    /// List running local Draki DevTools instances and probe `StateApi.health()`.
    #[command(visible_alias = "list")]
    Ps,

    /// Query server identity, capability mode, build ID, CodeMap status, and capabilities.
    Health,

    /// Render the live UI element hierarchy (online or symbolized offline via `--codemap`).
    Tree {
        /// Filter to a specific window label.
        #[arg(long)]
        window: Option<String>,
        /// Offline sidecar `.draki-codemap.json` path used to symbolize raw `StateApi.nodes()` in the CLI.
        #[arg(long)]
        codemap: Option<PathBuf>,
        /// Fail on missing/corrupt/mismatched server CodeMap instead of degrading to unsymbolized UIDs.
        #[arg(long)]
        strict: bool,
        /// Show only nodes flagged with layout anomalies (`clipped`, `overflow`, `zero_size`).
        #[arg(long)]
        anomalies_only: bool,
        /// Maximum 0-based tree depth to display.
        #[arg(long)]
        depth: Option<u32>,
    },

    /// List only UI nodes with layout anomalies (`clipped`, `overflow`, or `zero_size`).
    Anomalies {
        /// Filter to a specific window label.
        #[arg(long)]
        window: Option<String>,
        /// Offline sidecar `.draki-codemap.json` path used to symbolize raw `StateApi.nodes()` in the CLI.
        #[arg(long)]
        codemap: Option<PathBuf>,
        /// Fail on missing/corrupt/mismatched server CodeMap instead of degrading to unsymbolized UIDs.
        #[arg(long)]
        strict: bool,
        /// Return a non-zero exit code if any layout anomaly is present (for CI / QA gates).
        #[arg(long)]
        fail_on_anomalies: bool,
    },

    /// Query frame timings, jank count, live node/window counts, and recorder memory metrics.
    Diagnostics,

    /// List registered application windows, routes, focus state, and viewports.
    Windows,

    /// Query raw tracked live UI node geometry bounds.
    Nodes {
        /// Filter to a specific window label.
        #[arg(long)]
        window: Option<String>,
    },

    /// Query the current application router, theme, action log, and recorder snapshot.
    Snapshot,

    /// Capture an inline PNG screenshot (works in Release `ReadOnly` mode) and optionally save to `--out`.
    Screenshot {
        /// Target window label (defaults to primary/focused window).
        #[arg(long)]
        window: Option<String>,
        /// Local file path where the decoded PNG will be written.
        #[arg(long)]
        out: Option<PathBuf>,
    },

    /// Stream live `watch_inspect` or `watch_snapshots` updates until `--limit`, EOF, or Ctrl-C.
    Watch {
        /// Stream mode (`inspect` or `snapshots`).
        #[arg(long, value_enum, default_value_t = WatchMode::Inspect)]
        mode: WatchMode,
        /// Filter `inspect` watch stream to a specific window label.
        #[arg(long)]
        window: Option<String>,
        /// Only emit anomalous nodes in `inspect` watch frames.
        #[arg(long)]
        anomalies_only: bool,
        /// Minimum interval between `inspect` frames in milliseconds (`50..=10000`, default `250`).
        #[arg(long)]
        interval_ms: Option<u32>,
        /// Stop cleanly after receiving `<LIMIT>` frames.
        #[arg(long)]
        limit: Option<usize>,
    },

    /// Fetch the recorded input/frame trace bundle from `StateApi.trace()`.
    Trace {
        /// Write trace JSON to `<OUT>` instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
    },

    /// Invoke an arbitrary JSON-RPC method on the DevTools endpoint.
    Call {
        /// JSON-RPC method name (e.g. `StateApi.health`, `ControlApi.theme_set`).
        method: String,
        /// Optional positional JSON params payload (alternative to `--params`).
        #[arg(value_name = "PARAMS_JSON", conflicts_with = "params")]
        positional_params: Option<String>,
        /// JSON params payload (defaults to `{}`).
        #[arg(long)]
        params: Option<String>,
    },

    /// Print the embedded DevTools OpenRPC 1.3.2 method summary or raw specification.
    Openrpc,
}

/// CLI options and subcommands for `draki codemap`.
#[derive(Debug, Clone, Args)]
pub struct CodemapCli {
    #[command(subcommand)]
    pub command: CodemapCommand,
}

#[derive(Debug, Clone, Subcommand)]
pub enum CodemapCommand {
    /// Validate a sidecar `.draki-codemap.json` file against schema, path stripping, and build ID.
    Verify {
        /// Path to the sidecar `.draki-codemap.json` file.
        path: PathBuf,
        /// Live DevTools endpoint URI to verify `buildId` against via `StateApi.health()`.
        #[arg(long, conflicts_with = "pid")]
        endpoint: Option<String>,
        /// Running Draki process PID to verify `buildId` against via `StateApi.health()`.
        #[arg(long, conflicts_with = "endpoint")]
        pid: Option<u32>,
        /// Expected 64-bit `buildId` hex string (16 hex chars, optional `0x` prefix).
        #[arg(long)]
        build_id: Option<String>,
        /// Fail verification if any `absFile` key is present anywhere in the CodeMap JSON.
        #[arg(long)]
        require_stripped: bool,
        /// Emit machine-readable JSON summary.
        #[arg(long)]
        json: bool,
    },
}

/// Probed live instance status row emitted by `draki inspect ps`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PsInstanceEntry {
    pub pid: u32,
    pub engine: String,
    pub app_title: String,
    pub mode: String,
    pub build_id: u64,
    pub build_id_hex: String,
    pub codemap_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uptime_ms: Option<u64>,
    pub protocol_version: String,
    pub endpoint: String,
    pub responsive: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Verification summary emitted by `draki codemap verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodemapVerifyReport {
    pub status: String,
    pub path: String,
    pub version: u32,
    #[serde(rename = "buildId")]
    pub build_id: String,
    pub engine: String,
    pub route_count: usize,
    pub node_count: usize,
    pub abs_paths_present: bool,
    pub abs_path_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified_endpoint: Option<String>,
}

/// Entrypoint for `draki inspect`, writing output to stdout.
pub fn cmd_inspect(cli: &InspectCli) -> Result<()> {
    let mut stdout = io::stdout();
    run_inspect_to(cli, &mut stdout)
}

/// Entrypoint for `draki codemap`, writing output to stdout.
pub fn cmd_codemap(cli: &CodemapCli) -> Result<()> {
    let mut stdout = io::stdout();
    run_codemap_to(cli, &mut stdout)
}

/// Executes `draki inspect` writing rendered output into `out` (used by CLI and integration tests).
pub fn run_inspect_to(cli: &InspectCli, out: &mut dyn Write) -> Result<()> {
    let rt = build_current_thread_runtime()?;
    rt.block_on(run_inspect_async(cli, out))
}

/// Executes `draki codemap` writing rendered output into `out` (used by CLI and integration tests).
pub fn run_codemap_to(cli: &CodemapCli, out: &mut dyn Write) -> Result<()> {
    let rt = build_current_thread_runtime()?;
    rt.block_on(run_codemap_async(cli, out))
}

fn build_current_thread_runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to initialize Tokio runtime for DevTools client")
}

/// Resolves the target JSON-RPC endpoint URI from explicit `--endpoint`, `--pid`, or auto-discovery.
pub fn resolve_target_endpoint(endpoint: Option<&str>, pid: Option<u32>) -> Result<String> {
    if let Some(raw_ep) = endpoint {
        let trimmed = raw_ep.trim();
        if trimmed.is_empty() {
            bail!("`--endpoint` must not be empty");
        }
        return Ok(trimmed.to_string());
    }
    let instances = list_live_instances();
    resolve_target_endpoint_from(endpoint, pid, &instances)
}

/// Pure target-resolution logic over a discovered slice of [`InstanceDescriptor`]s.
pub fn resolve_target_endpoint_from(
    endpoint: Option<&str>,
    pid: Option<u32>,
    instances: &[InstanceDescriptor],
) -> Result<String> {
    if let Some(raw_ep) = endpoint {
        let trimmed = raw_ep.trim();
        if trimmed.is_empty() {
            bail!("`--endpoint` must not be empty");
        }
        return Ok(trimmed.to_string());
    }

    if let Some(target_pid) = pid {
        let matches: Vec<&InstanceDescriptor> = instances
            .iter()
            .filter(|inst| inst.pid == target_pid)
            .collect();
        return match matches.as_slice() {
            [] => bail!(
                "no running Draki DevTools instance found for PID {target_pid}; run `draki inspect ps` to list active instances"
            ),
            [single] => Ok(single.endpoint.clone()),
            many => {
                let owned: Vec<InstanceDescriptor> = many.iter().map(|d| (*d).clone()).collect();
                let table = format_disambiguation_table(&owned);
                bail!(
                    "multiple Draki DevTools endpoints found for PID {target_pid}:\n{table}\nPass `--endpoint <URI>` to select a specific endpoint."
                )
            }
        };
    }

    match instances {
        [] => bail!(
            "no running Draki DevTools instances found; launch an app with DRAKI_DEVTOOLS=1"
        ),
        [single] => Ok(single.endpoint.clone()),
        many => {
            let table = format_disambiguation_table(many);
            bail!(
                "multiple running Draki DevTools instances found:\n{table}\nPass `--pid <PID>` or `--endpoint <URI>` to select an instance."
            )
        }
    }
}

fn format_disambiguation_table(instances: &[InstanceDescriptor]) -> String {
    let mut rows = Vec::with_capacity(instances.len());
    for inst in instances {
        rows.push([
            inst.pid.to_string(),
            inst.engine.clone(),
            inst.app_title.clone(),
            inst.mode.clone(),
            inst.endpoint.clone(),
        ]);
    }
    render_aligned_table(&["PID", "ENGINE", "APP", "MODE", "ENDPOINT"], &rows)
}

async fn connect_client(endpoint: &str) -> Result<RpcClient> {
    StateApiClient::builder()
        .with_endpoint(endpoint)
        .with_max_frame_len(DEFAULT_CLIENT_MAX_FRAME_LEN)
        .build()
        .await
        .map_err(|err| anyhow!("failed to connect to DevTools endpoint `{endpoint}`: {err}"))
}

async fn run_inspect_async(cli: &InspectCli, out: &mut dyn Write) -> Result<()> {
    match &cli.command {
        InspectCommand::Openrpc => render_openrpc(cli.json, out),
        InspectCommand::Ps => {
            let instances = list_live_instances();
            let entries = probe_instances_async(&instances).await;
            render_ps_entries(&entries, cli.json, out)
        }
        InspectCommand::Health => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client.health().await;
            let _ = client.close().await;
            let health = res.map_err(|e| anyhow!("StateApi.health failed: {e}"))?;
            render_health(&health, cli.json, out)
        }
        InspectCommand::Tree {
            window,
            codemap,
            strict,
            anomalies_only,
            depth,
        } => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let snap_res = fetch_inspect_snapshot(
                &client,
                window.clone(),
                codemap.as_deref(),
                *strict,
            )
            .await;
            let _ = client.close().await;
            let snapshot = snap_res?;
            render_inspect_tree(&snapshot, *anomalies_only, *depth, cli.json, out)
        }
        InspectCommand::Anomalies {
            window,
            codemap,
            strict,
            fail_on_anomalies,
        } => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let snap_res = fetch_inspect_snapshot(
                &client,
                window.clone(),
                codemap.as_deref(),
                *strict,
            )
            .await;
            let _ = client.close().await;
            let snapshot = snap_res?;
            let anomalous_count = render_anomalies(&snapshot, cli.json, out)?;
            if *fail_on_anomalies && anomalous_count > 0 {
                bail!(
                    "detected {anomalous_count} layout {} (--fail-on-anomalies)",
                    if anomalous_count == 1 {
                        "anomaly"
                    } else {
                        "anomalies"
                    }
                );
            }
            Ok(())
        }
        InspectCommand::Diagnostics => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client.diagnostics().await;
            let _ = client.close().await;
            let diag = res.map_err(|e| anyhow!("StateApi.diagnostics failed: {e}"))?;
            render_diagnostics(&diag, cli.json, out)
        }
        InspectCommand::Windows => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client.windows().await;
            let _ = client.close().await;
            let windows = res.map_err(|e| anyhow!("StateApi.windows failed: {e}"))?;
            render_windows(&windows, cli.json, out)
        }
        InspectCommand::Nodes { window } => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client.nodes(window.clone()).await;
            let _ = client.close().await;
            let nodes = res.map_err(|e| anyhow!("StateApi.nodes failed: {e}"))?;
            render_nodes(&nodes, cli.json, out)
        }
        InspectCommand::Snapshot => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client.snapshot().await;
            let _ = client.close().await;
            let snap = res.map_err(|e| anyhow!("StateApi.snapshot failed: {e}"))?;
            render_snapshot(&snap, cli.json, out)
        }
        InspectCommand::Screenshot { window, out: out_path } => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client.screenshot(window.clone(), None, Some(true)).await;
            let _ = client.close().await;
            let shot = res.map_err(|e| anyhow!("StateApi.screenshot failed: {e}"))?;
            handle_screenshot(shot, out_path.as_deref(), cli.json, out)
        }
        InspectCommand::Watch {
            mode,
            window,
            anomalies_only,
            interval_ms,
            limit,
        } => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = run_watch_stream(
                &client,
                *mode,
                window.clone(),
                *anomalies_only,
                *interval_ms,
                *limit,
                cli.json,
                out,
            )
            .await;
            let _ = client.close().await;
            res
        }
        InspectCommand::Trace { out: out_path } => {
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client.trace().await;
            let _ = client.close().await;
            let trace = res.map_err(|e| anyhow!("StateApi.trace failed: {e}"))?;
            handle_trace(&trace, out_path.as_deref(), cli.json, out)
        }
        InspectCommand::Call {
            method,
            positional_params,
            params,
        } => {
            let raw_params = params
                .as_deref()
                .or(positional_params.as_deref())
                .unwrap_or("{}");
            let parsed_params: Value = serde_json::from_str(raw_params).with_context(|| {
                format!("invalid JSON passed to `draki inspect call {method}`: `{raw_params}`")
            })?;
            let endpoint = resolve_target_endpoint(cli.endpoint.as_deref(), cli.pid)?;
            let client = connect_client(&endpoint).await?;
            let res = client
                .raw_client()
                .call::<Value, Value>(method, parsed_params)
                .await;
            let _ = client.close().await;
            let value = res.map_err(|e| anyhow!("RPC call `{method}` failed: {e}"))?;
            writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
            Ok(())
        }
    }
}

/// Probes each discovered [`InstanceDescriptor`] via `StateApi.health()` with a 500ms timeout.
pub async fn probe_instances_async(instances: &[InstanceDescriptor]) -> Vec<PsInstanceEntry> {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            let mut handles = Vec::with_capacity(instances.len());
            for desc in instances.iter().cloned() {
                handles.push(tokio::task::spawn_local(async move {
                    probe_single_instance(desc).await
                }));
            }

            let mut out = Vec::with_capacity(handles.len());
            for handle in handles {
                if let Ok(entry) = handle.await {
                    out.push(entry);
                }
            }
            out
        })
        .await
}

async fn probe_single_instance(desc: InstanceDescriptor) -> PsInstanceEntry {
    let probe = tokio::time::timeout(PS_PROBE_TIMEOUT, async {
        let client = StateApiClient::builder()
            .with_endpoint(&desc.endpoint)
            .with_request_timeout(PS_PROBE_TIMEOUT)
            .with_handshake_timeout(PS_PROBE_TIMEOUT)
            .with_max_frame_len(DEFAULT_CLIENT_MAX_FRAME_LEN)
            .build()
            .await?;
        let health = client.health().await;
        let _ = client.close().await;
        health
    })
    .await;

    match probe {
        Ok(Ok(health)) => PsInstanceEntry {
            pid: health.pid,
            engine: health.engine,
            app_title: health.app_title,
            mode: health.mode,
            build_id: health.build_id,
            build_id_hex: health.build_id_hex,
            codemap_status: health.codemap_status,
            window_count: Some(health.window_count),
            uptime_ms: Some(health.uptime_ms),
            protocol_version: health.protocol_version,
            endpoint: health.endpoint,
            responsive: true,
            error: None,
        },
        Ok(Err(err)) => PsInstanceEntry {
            pid: desc.pid,
            engine: desc.engine,
            app_title: desc.app_title,
            mode: desc.mode,
            build_id: desc.build_id,
            build_id_hex: desc.build_id_hex,
            codemap_status: "unresponsive".to_string(),
            window_count: None,
            uptime_ms: None,
            protocol_version: desc.protocol_version,
            endpoint: desc.endpoint,
            responsive: false,
            error: Some(err.to_string()),
        },
        Err(_) => PsInstanceEntry {
            pid: desc.pid,
            engine: desc.engine,
            app_title: desc.app_title,
            mode: desc.mode,
            build_id: desc.build_id,
            build_id_hex: desc.build_id_hex,
            codemap_status: "unresponsive".to_string(),
            window_count: None,
            uptime_ms: None,
            protocol_version: desc.protocol_version,
            endpoint: desc.endpoint,
            responsive: false,
            error: Some("health probe timed out after 500ms".to_string()),
        },
    }
}

pub fn render_ps_entries(
    entries: &[PsInstanceEntry],
    as_json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(entries)?)?;
        return Ok(());
    }
    if entries.is_empty() {
        writeln!(out, "No running Draki DevTools instances found.")?;
        return Ok(());
    }
    let rows: Vec<[String; 8]> = entries
        .iter()
        .map(|e| {
            [
                e.pid.to_string(),
                e.engine.clone(),
                e.app_title.clone(),
                if e.responsive {
                    e.mode.clone()
                } else {
                    format!("{} (stale)", e.mode)
                },
                e.build_id_hex.clone(),
                e.codemap_status.clone(),
                e.window_count
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                e.endpoint.clone(),
            ]
        })
        .collect();
    let rendered = render_aligned_table(
        &[
            "PID", "ENGINE", "APP", "MODE", "BUILD_ID", "CODEMAP", "WINDOWS", "ENDPOINT",
        ],
        &rows,
    );
    writeln!(out, "{rendered}")?;
    Ok(())
}

fn render_health(health: &HealthInfo, as_json: bool, out: &mut dyn Write) -> Result<()> {
    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(health)?)?;
        return Ok(());
    }
    writeln!(
        out,
        "Draki DevTools Health ({})",
        if health.ok { "ok" } else { "unhealthy" }
    )?;
    writeln!(out, "  app_title:        {}", health.app_title)?;
    writeln!(out, "  engine:           {}", health.engine)?;
    writeln!(out, "  pid:              {}", health.pid)?;
    writeln!(out, "  protocol_version: {}", health.protocol_version)?;
    writeln!(out, "  mode:             {}", health.mode)?;
    writeln!(out, "  build_id:         {}", health.build_id_hex)?;
    writeln!(out, "  codemap_status:   {}", health.codemap_status)?;
    writeln!(out, "  uptime_ms:        {}", health.uptime_ms)?;
    writeln!(out, "  window_count:     {}", health.window_count)?;
    writeln!(
        out,
        "  capabilities:     {}",
        health.capabilities.join(", ")
    )?;
    writeln!(out, "  endpoint:         {}", health.endpoint)?;
    Ok(())
}

async fn fetch_inspect_snapshot(
    client: &RpcClient,
    window_label: Option<String>,
    offline_codemap: Option<&Path>,
    strict: bool,
) -> Result<InspectSnapshot> {
    if let Some(codemap_path) = offline_codemap {
        let health = client
            .health()
            .await
            .map_err(|e| anyhow!("StateApi.health failed: {e}"))?;
        let nodes_dto = client
            .nodes(window_label.clone())
            .await
            .map_err(|e| anyhow!("StateApi.nodes failed: {e}"))?;
        if let Some(ref wanted_win) = window_label
            && nodes_dto.nodes.is_empty()
        {
            let wins = client
                .windows()
                .await
                .map_err(|e| anyhow!("StateApi.windows failed: {e}"))?;
            if !wins.windows.iter().any(|w| w.label == *wanted_win) {
                bail!("window `{wanted_win}` not found");
            }
        }
        let live_nodes = live_nodes_from_dto(&nodes_dto);
        let codemap = CodeMap::load_from_path(codemap_path, Some(health.build_id))
            .with_context(|| format!("failed to load sidecar CodeMap `{}`", codemap_path.display()))?;
        let symbolized = codemap
            .symbolize_live_nodes(&health.engine, &live_nodes, window_label.as_deref())
            .with_context(|| {
                format!(
                    "failed to symbolize live nodes with sidecar CodeMap `{}`",
                    codemap_path.display()
                )
            })?;
        return Ok(symbolized);
    }

    let dto = client
        .inspect(window_label, Some(strict))
        .await
        .map_err(|e| anyhow!("StateApi.inspect failed: {e}"))?;
    Ok(inspect_from_dto(&dto))
}

fn filter_snapshot_for_view(
    snapshot: &InspectSnapshot,
    anomalies_only: bool,
    max_depth: Option<u32>,
) -> InspectSnapshot {
    if !anomalies_only && max_depth.is_none() {
        return snapshot.clone();
    }
    let nodes: Vec<InspectNode> = snapshot
        .nodes
        .iter()
        .filter(|node| {
            (!anomalies_only || node.anomalies.has_any())
                && max_depth.is_none_or(|limit| node.depth <= limit)
        })
        .cloned()
        .collect();
    let anomaly_count = nodes.iter().filter(|n| n.anomalies.has_any()).count() as u32;
    InspectSnapshot {
        anomaly_count,
        nodes,
        ..snapshot.clone()
    }
}

pub fn render_inspect_tree(
    snapshot: &InspectSnapshot,
    anomalies_only: bool,
    max_depth: Option<u32>,
    as_json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    if as_json {
        let filtered = filter_snapshot_for_view(snapshot, anomalies_only, max_depth);
        writeln!(out, "{}", serde_json::to_string_pretty(&filtered)?)?;
        return Ok(());
    }

    writeln!(
        out,
        "Inspect Tree: engine={} build_id={} symbolized={} codemap={} frame={} viewport={}×{} nodes={} anomalies={}",
        snapshot.engine,
        snapshot.build_id_hex,
        snapshot.symbolized,
        snapshot.codemap_status,
        snapshot.frame_seq,
        fmt_num(f64::from(snapshot.viewport_width)),
        fmt_num(f64::from(snapshot.viewport_height)),
        snapshot.nodes.len(),
        snapshot.anomaly_count
    )?;
    if let Some(ref err) = snapshot.codemap_error {
        writeln!(out, "  codemap_error: {err}")?;
    }

    let ordered_indices = collect_tree_order(&snapshot.nodes);
    let mut printed = 0usize;
    for idx in ordered_indices {
        let node = &snapshot.nodes[idx];
        if let Some(limit) = max_depth
            && node.depth > limit
        {
            continue;
        }
        if anomalies_only && !node.anomalies.has_any() {
            continue;
        }
        writeln!(out, "{}", format_inspect_node_line(node, true))?;
        printed += 1;
    }

    if printed == 0 {
        if anomalies_only {
            writeln!(out, "  (no layout anomalies detected)")?;
        } else {
            writeln!(out, "  (no live UI nodes)")?;
        }
    }
    Ok(())
}

fn render_anomalies(
    snapshot: &InspectSnapshot,
    as_json: bool,
    out: &mut dyn Write,
) -> Result<usize> {
    let filtered = filter_snapshot_for_view(snapshot, true, None);
    let count = filtered.nodes.len();

    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(&filtered)?)?;
        return Ok(count);
    }

    writeln!(
        out,
        "Layout Anomalies: engine={} build_id={} symbolized={} frame={} anomalies={}",
        snapshot.engine,
        snapshot.build_id_hex,
        snapshot.symbolized,
        snapshot.frame_seq,
        count
    )?;
    if filtered.nodes.is_empty() {
        writeln!(out, "  (no layout anomalies detected)")?;
    } else {
        for node in &filtered.nodes {
            writeln!(out, "  {}", format_inspect_node_line(node, false))?;
        }
    }
    Ok(count)
}

fn collect_tree_order(nodes: &[InspectNode]) -> Vec<usize> {
    let mut index_to_pos = std::collections::HashMap::with_capacity(nodes.len());
    for (pos, node) in nodes.iter().enumerate() {
        index_to_pos.insert(node.index, pos);
    }

    let mut visited = vec![false; nodes.len()];
    let mut order = Vec::with_capacity(nodes.len());

    fn visit(
        pos: usize,
        nodes: &[InspectNode],
        index_to_pos: &std::collections::HashMap<u32, usize>,
        visited: &mut [bool],
        order: &mut Vec<usize>,
    ) {
        if visited[pos] {
            return;
        }
        visited[pos] = true;
        order.push(pos);
        for &child_idx in &nodes[pos].children {
            if let Some(&child_pos) = index_to_pos.get(&child_idx) {
                visit(child_pos, nodes, index_to_pos, visited, order);
            }
        }
    }

    for (pos, node) in nodes.iter().enumerate() {
        let is_root = match node.parent_idx {
            None => true,
            Some(parent) => !index_to_pos.contains_key(&parent),
        };
        if is_root {
            visit(pos, nodes, &index_to_pos, &mut visited, &mut order);
        }
    }
    for pos in 0..nodes.len() {
        if !visited[pos] {
            visit(pos, nodes, &index_to_pos, &mut visited, &mut order);
        }
    }
    order
}

fn format_inspect_node_line(node: &InspectNode, indent_by_depth: bool) -> String {
    let indent = if indent_by_depth {
        "  ".repeat(node.depth as usize + 1)
    } else {
        String::new()
    };
    let tag = node.tag.as_deref().unwrap_or("Node");
    let mut line = format!("{indent}<{tag}> {}", node.node_id);
    if let Some(ref tid) = node.test_id
        && !tid.is_empty()
    {
        line.push_str(&format!(" test_id=\"{tid}\""));
    }
    line.push_str(&format!(
        " [{},{} {}×{}]",
        fmt_num(f64::from(node.x)),
        fmt_num(f64::from(node.y)),
        fmt_num(f64::from(node.width)),
        fmt_num(f64::from(node.height))
    ));
    if let Some(ref src) = node.source {
        line.push_str(&format!(" {}:{}", src.file, src.line));
    }
    if node.anomalies.clipped {
        line.push_str(" [CLIPPED]");
    }
    if node.anomalies.overflow_x > 0.0 || node.anomalies.overflow_y > 0.0 {
        line.push_str(&format!(
            " [OVERFLOW {},{}]",
            fmt_num(f64::from(node.anomalies.overflow_x)),
            fmt_num(f64::from(node.anomalies.overflow_y))
        ));
    }
    if node.anomalies.zero_size {
        line.push_str(" [ZERO_SIZE]");
    }
    line
}

fn render_diagnostics(diag: &DiagnosticsDto, as_json: bool, out: &mut dyn Write) -> Result<()> {
    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(diag)?)?;
        return Ok(());
    }
    writeln!(out, "Draki DevTools Diagnostics")?;
    writeln!(out, "  fps:                {:.2}", diag.fps)?;
    writeln!(out, "  frame_count:        {}", diag.frame_count)?;
    writeln!(
        out,
        "  frame_ms (avg/p95/max): {:.2} / {:.2} / {:.2} ms",
        diag.avg_frame_ms, diag.p95_frame_ms, diag.max_frame_ms
    )?;
    writeln!(
        out,
        "  slow_frames:        {} (> {:.2} ms)",
        diag.slow_frame_count, diag.jank_threshold_ms
    )?;
    writeln!(out, "  live_nodes:         {}", diag.total_live_nodes)?;
    writeln!(out, "  windows:            {}", diag.window_count)?;
    writeln!(out, "  subscribers:        {}", diag.active_subscribers)?;
    writeln!(out, "  pending_commands:   {}", diag.pending_commands)?;
    writeln!(out, "  recorder_bytes:     {}", diag.recorder_bytes)?;
    writeln!(out, "  uptime_ms:          {}", diag.uptime_ms)?;
    Ok(())
}

fn render_windows(
    windows: &LiveWindowsSnapshotDto,
    as_json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(windows)?)?;
        return Ok(());
    }
    if windows.windows.is_empty() {
        writeln!(out, "No registered live windows.")?;
        return Ok(());
    }
    let rows: Vec<[String; 7]> = windows
        .windows
        .iter()
        .map(|w| {
            [
                w.label.clone(),
                w.title.clone(),
                w.route.clone(),
                w.visible.to_string(),
                w.focused.to_string(),
                format!(
                    "{}×{}",
                    fmt_num(w.viewport_width),
                    fmt_num(w.viewport_height)
                ),
                w.frame_seq.to_string(),
            ]
        })
        .collect();
    let table = render_aligned_table(
        &[
            "LABEL",
            "TITLE",
            "ROUTE",
            "VISIBLE",
            "FOCUSED",
            "VIEWPORT",
            "FRAME_SEQ",
        ],
        &rows,
    );
    writeln!(out, "{table}")?;
    Ok(())
}

fn render_nodes(nodes: &LiveNodesSnapshotDto, as_json: bool, out: &mut dyn Write) -> Result<()> {
    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(nodes)?)?;
        return Ok(());
    }
    writeln!(
        out,
        "Live Nodes: build_id={} frame={} viewport={}×{} count={}",
        nodes.build_id_hex,
        nodes.frame_seq,
        fmt_num(nodes.viewport_width),
        fmt_num(nodes.viewport_height),
        nodes.nodes.len()
    )?;
    if nodes.nodes.is_empty() {
        writeln!(out, "  (no live nodes)")?;
        return Ok(());
    }
    let rows: Vec<[String; 7]> = nodes
        .nodes
        .iter()
        .map(|n| {
            let id = if !n.node_id.is_empty() {
                n.node_id.clone()
            } else {
                draki_devtools::format_fallback_node_id(n.uid, n.loop_key.as_deref())
            };
            [
                n.uid.to_string(),
                id,
                n.tag.clone().unwrap_or_else(|| "-".to_string()),
                n.test_id.clone().unwrap_or_else(|| "-".to_string()),
                n.window_label.clone(),
                format!(
                    "{},{} {}×{}",
                    fmt_num(n.x),
                    fmt_num(n.y),
                    fmt_num(n.width),
                    fmt_num(n.height)
                ),
                n.clip_children.to_string(),
            ]
        })
        .collect();
    let table = render_aligned_table(
        &["UID", "NODE_ID", "TAG", "TEST_ID", "WINDOW", "BOUNDS", "CLIP"],
        &rows,
    );
    writeln!(out, "{table}")?;
    Ok(())
}

fn render_snapshot(snap: &SnapshotDto, as_json: bool, out: &mut dyn Write) -> Result<()> {
    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(snap)?)?;
        return Ok(());
    }
    writeln!(
        out,
        "Draki Snapshot: {} ({}) build_id={} codemap={}",
        snap.app_title, snap.engine, snap.build_id_hex, snap.codemap_status
    )?;
    writeln!(
        out,
        "  route:           {} (matched={}, history={}, cursor={})",
        snap.router.current_url,
        snap.router.matched_route.as_deref().unwrap_or("-"),
        snap.router.history.len(),
        snap.router.cursor
    )?;
    writeln!(
        out,
        "  theme:           {} (preference={})",
        snap.theme.mode, snap.theme.preference
    )?;
    writeln!(
        out,
        "  actions:         {} logged (total={}, avg={:.1}us, p95={}us, max={}us)",
        snap.actions.len(),
        snap.perf.total_actions,
        snap.perf.avg_us,
        snap.perf.p95_us,
        snap.perf.max_us
    )?;
    writeln!(
        out,
        "  inspector:       selected={} hovered={} layout_explain={} overrides={}",
        snap.selected_node.as_deref().unwrap_or("-"),
        snap.hovered_node.as_deref().unwrap_or("-"),
        snap.layout_explain,
        snap.style_overrides.len()
    )?;
    writeln!(
        out,
        "  recorder:        recording={} frames={} events={} overlay={}",
        snap.recorder.recording,
        snap.recorder.frame_count,
        snap.recorder.event_count,
        snap.recorder.overlay_enabled
    )?;
    Ok(())
}

fn handle_screenshot(
    mut shot: ScreenshotResult,
    out_path: Option<&Path>,
    as_json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    let b64 = shot
        .png_base64
        .as_deref()
        .ok_or_else(|| anyhow!("StateApi.screenshot did not return inline `png_base64` data"))?;
    let png_bytes = BASE64_STANDARD
        .decode(b64)
        .context("failed to decode base64 PNG payload from StateApi.screenshot")?;
    shot.byte_len = png_bytes.len() as u64;

    if let Some(dest) = out_path {
        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create parent directory {}", parent.display())
            })?;
        }
        fs::write(dest, &png_bytes)
            .with_context(|| format!("failed to write screenshot PNG to {}", dest.display()))?;
        shot.path = Some(dest.display().to_string());
        shot.png_base64 = None;
    }

    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(&shot)?)?;
        return Ok(());
    }

    match &shot.path {
        Some(saved) => writeln!(
            out,
            "Captured screenshot: {}×{} ({} bytes) -> {}",
            shot.width, shot.height, shot.byte_len, saved
        )?,
        None => writeln!(
            out,
            "Captured screenshot: {}×{} ({} bytes, inline PNG verified; pass `--out <file.png>` to save)",
            shot.width, shot.height, shot.byte_len
        )?,
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_watch_stream(
    client: &RpcClient,
    mode: WatchMode,
    window_label: Option<String>,
    anomalies_only: bool,
    interval_ms: Option<u32>,
    limit: Option<usize>,
    as_json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    if limit == Some(0) {
        return Ok(());
    }

    match mode {
        WatchMode::Inspect => {
            let mut stream = client
                .watch_inspect(window_label, Some(anomalies_only), interval_ms)
                .await
                .map_err(|e| anyhow!("StateApi.watch_inspect failed: {e}"))?;
            let mut emitted = 0usize;
            loop {
                let next = tokio::select! {
                    item = stream.read() => item,
                    _ = tokio::signal::ctrl_c() => None,
                };
                let Some(item) = next else {
                    break;
                };
                let dto = item.map_err(|e| anyhow!("watch_inspect stream error: {e}"))?;
                if as_json {
                    writeln!(out, "{}", serde_json::to_string(&dto)?)?;
                } else {
                    writeln!(
                        out,
                        "[inspect] frame={} engine={} build_id={} codemap={} nodes={} anomalies={}",
                        dto.frame_seq,
                        dto.engine,
                        dto.build_id_hex,
                        dto.codemap_status,
                        dto.nodes.len(),
                        dto.anomaly_count
                    )?;
                }
                out.flush()?;
                emitted += 1;
                if limit.is_some_and(|max| emitted >= max) {
                    break;
                }
            }
        }
        WatchMode::Snapshots => {
            let mut stream = client
                .watch_snapshots()
                .await
                .map_err(|e| anyhow!("StateApi.watch_snapshots failed: {e}"))?;
            let mut emitted = 0usize;
            loop {
                let next = tokio::select! {
                    item = stream.read() => item,
                    _ = tokio::signal::ctrl_c() => None,
                };
                let Some(item) = next else {
                    break;
                };
                let frame = item.map_err(|e| anyhow!("watch_snapshots stream error: {e}"))?;
                let snap = frame.snapshot;
                if as_json {
                    writeln!(out, "{}", serde_json::to_string(&snap)?)?;
                } else {
                    writeln!(
                        out,
                        "[snapshot] engine={} app=\"{}\" url={} theme={} actions={} recording={}",
                        snap.engine,
                        snap.app_title,
                        snap.router.current_url,
                        snap.theme.mode,
                        snap.actions.len(),
                        snap.recorder.recording
                    )?;
                }
                out.flush()?;
                emitted += 1;
                if limit.is_some_and(|max| emitted >= max) {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn handle_trace(
    trace: &Value,
    out_path: Option<&Path>,
    as_json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    let pretty = serde_json::to_string_pretty(trace)?;
    if let Some(dest) = out_path {
        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create parent directory {}", parent.display())
            })?;
        }
        fs::write(dest, format!("{pretty}\n"))
            .with_context(|| format!("failed to write trace JSON to {}", dest.display()))?;
        if as_json {
            let report = serde_json::json!({
                "ok": true,
                "path": dest.display().to_string(),
                "byte_len": pretty.len() + 1,
            });
            writeln!(out, "{}", serde_json::to_string_pretty(&report)?)?;
        } else {
            writeln!(
                out,
                "Saved DevTools trace ({} bytes) -> {}",
                pretty.len() + 1,
                dest.display()
            )?;
        }
        return Ok(());
    }

    writeln!(out, "{pretty}")?;
    Ok(())
}

fn render_openrpc(as_json: bool, out: &mut dyn Write) -> Result<()> {
    if as_json {
        writeln!(out, "{}", OPENRPC_SPEC_JSON.trim_end())?;
        return Ok(());
    }

    let parsed: Value =
        serde_json::from_str(OPENRPC_SPEC_JSON).context("failed to parse embedded OPENRPC_SPEC_JSON")?;
    let openrpc_ver = parsed
        .get("openrpc")
        .and_then(Value::as_str)
        .unwrap_or("1.3.2");
    let title = parsed
        .pointer("/info/title")
        .and_then(Value::as_str)
        .unwrap_or("Draki DevTools");
    let version = parsed
        .pointer("/info/version")
        .and_then(Value::as_str)
        .unwrap_or("v1.0.0");

    let methods = parsed
        .get("methods")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    writeln!(
        out,
        "{title} {version} (OpenRPC {openrpc_ver}, {} methods)",
        methods.len()
    )?;

    let rows: Vec<[String; 3]> = methods
        .iter()
        .map(|m| {
            let name = m
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("<unnamed>")
                .to_string();
            let kind = if m.get("x-xidl-stream").is_some() {
                "server_stream".to_string()
            } else {
                "unary".to_string()
            };
            let params = m
                .get("params")
                .and_then(Value::as_array)
                .map(|arr| {
                    if arr.is_empty() {
                        "-".to_string()
                    } else {
                        arr.iter()
                            .filter_map(|p| {
                                let pname = p.get("name")?.as_str()?;
                                let req = p.get("required").and_then(Value::as_bool).unwrap_or(false);
                                Some(if req {
                                    pname.to_string()
                                } else {
                                    format!("{pname}?")
                                })
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                })
                .unwrap_or_else(|| "-".to_string());
            [name, kind, params]
        })
        .collect();

    let table = render_aligned_table(&["METHOD", "KIND", "PARAMS"], &rows);
    writeln!(out, "{table}")?;
    Ok(())
}

async fn run_codemap_async(cli: &CodemapCli, out: &mut dyn Write) -> Result<()> {
    match &cli.command {
        CodemapCommand::Verify {
            path,
            endpoint,
            pid,
            build_id,
            require_stripped,
            json,
        } => {
            let explicit_expected = match build_id.as_deref() {
                Some(hex) => Some(
                    parse_build_id_hex(hex)
                        .with_context(|| format!("invalid `--build-id` hex value `{hex}`"))?,
                ),
                None => None,
            };

            let (live_expected, verified_endpoint) = if endpoint.is_some() || pid.is_some() {
                let resolved_ep = resolve_target_endpoint(endpoint.as_deref(), *pid)?;
                let client = connect_client(&resolved_ep).await?;
                let health_res = client.health().await;
                let _ = client.close().await;
                let health =
                    health_res.map_err(|e| anyhow!("StateApi.health failed on `{resolved_ep}`: {e}"))?;
                (Some(health.build_id), Some(resolved_ep))
            } else {
                (None, None)
            };

            if let (Some(exp_cli), Some(exp_live)) = (explicit_expected, live_expected)
                && exp_cli != exp_live
            {
                bail!(
                    "explicit `--build-id` ({:016x}) does not match live endpoint build_id ({:016x})",
                    exp_cli,
                    exp_live
                );
            }

            let expected_build_id = live_expected.or(explicit_expected);
            let codemap = CodeMap::load_from_path(path, expected_build_id)
                .with_context(|| format!("CodeMap verification failed for `{}`", path.display()))?;
            if codemap.build_id == 0 {
                bail!(
                    "CodeMap `{}` has invalid zero `buildId`",
                    path.display()
                );
            }

            let raw_text = read_safe_codemap_file(path)
                .with_context(|| format!("failed to read CodeMap `{}`", path.display()))?;
            let raw_json: Value = serde_json::from_str(&raw_text)
                .with_context(|| format!("failed to parse CodeMap JSON `{}`", path.display()))?;
            let abs_path_count = count_abs_file_keys(&raw_json);
            let abs_paths_present = abs_path_count > 0;

            if *require_stripped && abs_paths_present {
                bail!(
                    "CodeMap `{}` contains {abs_path_count} unstripped `absFile` source path(s) (`--require-stripped`)",
                    path.display()
                );
            }

            let report = CodemapVerifyReport {
                status: "ok".to_string(),
                path: path.display().to_string(),
                version: codemap.version,
                build_id: codemap.build_id_hex(),
                engine: codemap.engine.clone(),
                route_count: codemap.routes.len(),
                node_count: codemap.nodes.len(),
                abs_paths_present,
                abs_path_count,
                verified_endpoint,
            };

            if *json {
                writeln!(out, "{}", serde_json::to_string_pretty(&report)?)?;
            } else {
                writeln!(out, "CodeMap Verification: {}", report.status)?;
                writeln!(out, "  path:              {}", report.path)?;
                writeln!(out, "  buildId:           {}", report.build_id)?;
                writeln!(out, "  engine:            {}", report.engine)?;
                writeln!(out, "  route_count:       {}", report.route_count)?;
                writeln!(out, "  node_count:        {}", report.node_count)?;
                writeln!(out, "  abs_paths_present: {}", report.abs_paths_present)?;
                if let Some(ref ep) = report.verified_endpoint {
                    writeln!(out, "  verified_endpoint: {ep}")?;
                }
            }
            Ok(())
        }
    }
}

fn count_abs_file_keys(value: &Value) -> usize {
    match value {
        Value::Array(items) => items.iter().map(count_abs_file_keys).sum(),
        Value::Object(map) => {
            let here = usize::from(map.contains_key("absFile"));
            here + map.values().map(count_abs_file_keys).sum::<usize>()
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => 0,
    }
}

fn fmt_num(val: f64) -> String {
    if (val - val.round()).abs() < 1e-3 {
        format!("{:.0}", val.round())
    } else {
        format!("{val:.1}")
    }
}

fn render_aligned_table<const N: usize>(headers: &[&str; N], rows: &[[String; N]]) -> String {
    let mut widths = [0usize; N];
    for (i, h) in headers.iter().enumerate() {
        widths[i] = h.chars().count();
    }
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    let mut out = String::new();
    for (i, h) in headers.iter().enumerate() {
        if i + 1 < N {
            out.push_str(&format!("{:<width$}  ", h, width = widths[i]));
        } else {
            out.push_str(h);
        }
    }
    for row in rows {
        out.push('\n');
        for (i, cell) in row.iter().enumerate() {
            if i + 1 < N {
                out.push_str(&format!("{:<width$}  ", cell, width = widths[i]));
            } else {
                out.push_str(cell);
            }
        }
    }
    out
}
