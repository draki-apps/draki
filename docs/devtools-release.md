# Draki Production Release DevTools Guide

Draki DevTools ships safely in production Release builds as a **dormant, zero-manifest, read-only-by-default** diagnostics bridge over local IPC. It exposes live UI tree, router, frame-timing, anomaly, and screenshot diagnostics via `xidl` + JSON-RPC 2.0 (`xidl-jsonrpc` + OpenRPC) while keeping source-map metadata outside the shipped binary in an external sidecar CodeMap.

---

## 1. Overview & Architecture

### Compile-Time Zero-Manifest Binaries

Release binaries never embed component manifests, source file paths, or OpenRPC specs:

- **Build ID only**: Codegen emits a deterministic 64-bit constant (`const DRAKI_DEVTOOLS_BUILD_ID: u64 = 0x<16-hex>_u64;`) into the generated router (`packages/gpui-core/src/router_emit.ts`, `packages/iced-core/src/router_emit.ts`) and initializes `GpuiDevTools::with_build_id(..., DRAKI_DEVTOOLS_BUILD_ID)` or `IcedDevTools::with_build_id(..., DRAKI_DEVTOOLS_BUILD_ID)`.
- **External sidecar CodeMap**: Component/source mapping lives strictly outside the app binary in `.draki/<engine>/<app>.draki-codemap.json` (and in `<out_dir>/symbols/` when bundled). Clients can load the sidecar offline via `--codemap` to symbolize live node trees without restarting the app.
- **No embedded OpenRPC spec in app binaries**: `OPENRPC_SPEC_JSON` (`crates/draki-devtools/openrpc.json`) is gated behind `#[cfg(feature = "client")]` so Release app binaries omit it.

### Zero-Overhead Dormant Fast Path

When DevTools is compiled in (`--release --devtools`) but not enabled at runtime (`DRAKI_DEVTOOLS` unset), the runtime stays completely dormant behind a single `AtomicBool::load(Ordering::Relaxed)` gate (`DevToolsHub::is_active()`):

| Subsystem | Dormant Behavior (`is_active() == false`) |
| --- | --- |
| **Node tracking** | `track_node_if_active()` returns the child element untouched—no `loop_key`/`text` closure evaluation, no `Arc<DevToolsHub>` clone, no mutex locks, no wrapper allocations. |
| **Visual overrides** | `apply_devtools_style_uid()` short-circuits when `!active \|\| !hub.has_visual_state() \|\| uid == 0`. |
| **CodeMap & capture** | Zero sidecar disk I/O; `GpuiFrameCapturer` is lazily initialized via `OnceLock` and never constructed while dormant. |
| **Frame timing & screenshots** | `record_frame_duration_us()` exits immediately without locking; `has_pending_screenshot_requests()` checks `AtomicUsize` before acquiring any lock. |
| **Chart snapshots** | `chart_debug` refcount increments only when `active` transitions to `true`, avoiding snapshot allocations in dormant mode. |
| **Live node index** | `live_nodes()` rebuilds the merged snapshot lazily on read rather than eagerly on every `commit_frame_nodes()`. |

`is_active()` remains `false` unless an IPC server, recorder, pointer overlay, visual override/highlight/layout-explain, open in-app inspector (`InspectorActiveGuard`), or explicit forcing is active (`LivePollerGuard` alone does not activate tracking).

### Protocol Transport

When activated (`DRAKI_DEVTOOLS=1`), the runtime starts `DevToolsServer` over local IPC (`ipc://`) speaking JSON-RPC 2.0 generated from `crates/draki-devtools/idl/devtools.idl` via `xidl-jsonrpc`.

```text
+-----------------------------------+        local IPC (Unix 0o700 / Win DACL)        +---------------------------+
| Release App Binary                | <=============================================> | draki inspect / RPC client|
|  - DRAKI_DEVTOOLS_BUILD_ID: u64   |             JSON-RPC 2.0 (xidl-jsonrpc)         |  - Auto-discovers IPC via |
|  - DevToolsHub (atomic dormant)   |                                                 |    instances/*.instance   |
|  - StateApiServer (ReadOnly)      |                                                 |  - Optional --codemap     |
+-----------------------------------+                                                 +---------------------------+
                                                                                                    ^
                                                                                                    | offline symbolization
                                                                                      +---------------------------+
                                                                                      | Sidecar CodeMap (.json)   |
                                                                                      |  (archived in symbols/)   |
                                                                                      +---------------------------+
```

---

## 2. Security Model & Capability Boundaries

### Capability Modes (`ReadOnly` vs. `Control`)

Truthiness for boolean env vars (`is_truthy_env`) accepts case-insensitive `1`, `true`, or `yes`.

| Mode | Wire Label | Default In | Mounted RPC Services | Calls to `ControlApi.*` |
| --- | --- | --- | --- | --- |
| `CapabilityMode::ReadOnly` | `"read_only"` | Release (`!cfg!(debug_assertions)`) | `StateApiServer` only | Rejected with `-32601` (`Method not found`) |
| `CapabilityMode::Control` | `"control"` | Debug (`cfg!(debug_assertions)`), or Release with `DRAKI_DEVTOOLS_CONTROL=1` | `StateApiServer` + `ControlApiServer` | Allowed |

### Transport Isolation

Release builds enforce local-only, same-user transport boundaries (`crates/draki-devtools/src/security.rs`, `server.rs`):

- **IPC required by default in Release**: Release builds require `ipc://` endpoints. Non-IPC schemes (`ws://`, `http://`, `inproc://`) are always refused in Release.
- **Unix domain sockets**:
  - Default directory resolution (`default_ipc_dir()`): `$XDG_RUNTIME_DIR/draki-ipc-<uid>` → `$TMPDIR/draki-ipc-<uid>` (when path length `<= 60` bytes) → `/tmp/draki-ipc-<uid>`, created and verified as a non-symlink, owner-only (`0o700`) directory owned by `geteuid()`. Sockets are named `draki-<engine>-<pid>-<seq>.sock`.
  - Custom `ipc://` paths must be absolute, contain no `.`/`..` components or control characters, fit within `SUN_PATH_MAX` (108 bytes on Linux/Android, 104 bytes on macOS/BSD), not be symlinks or directories, and reside inside a verified `(dev, ino)` owner-only (`0o700`) directory (group/world-writable `0o022` rejected).
  - **Peer authentication**: `with_accept_filter` (`allow_peer`) verifies `peer_cred()` UID equals `current_uid()`.
- **macOS App Sandbox**: When `APP_SANDBOX_CONTAINER_ID` is set on macOS, sockets are placed under `<container $TMPDIR>/d/s<pid>-<seq>.sock` to avoid Seatbelt `EPERM` on `/tmp` while staying within the 104-byte `sun_path` limit.
- **Windows named pipes**: Uses `ipc://draki-<engine>-<pid>-<seq>` with an owner-only `D:P(A;;GA;;;<sid>)` DACL and `PIPE_REJECT_REMOTE_CLIENTS` enforced by `xidl-jsonrpc` (`transport-ipc`).
- **TCP opt-in (loopback only)**: `tcp://` is refused in Release unless `DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP=1` is set **and** the host is strictly loopback (`127.0.0.1`, `::1`, `[::1]`, or `localhost`), with `accept_filter` verifying `addr.ip().is_loopback()`. Wildcards (`0.0.0.0`, `[::]`), non-standard loopback aliases (`127.0.0.2`), and remote hosts are unconditionally refused in Release.

### Release `ReadOnly` Fences & PII Redaction

- **Blocked side effects in `ReadOnly`**:
  - `DRAKI_DEVTOOLS_RECORD`, `DRAKI_DEVTOOLS_RECORD_OUT`, and `DRAKI_DEVTOOLS_OVERLAY` are ignored in Release `ReadOnly` (require `DRAKI_DEVTOOLS_CONTROL=1`).
  - `StateApi.screenshot` with `output_path` returns `-32003` (`screenshot file export requires control mode`). Inline capture (`inline_base64: true`) remains available.
  - When file exports are enabled in `Control` mode, `resolve_safe_export_path()` confines writes to `DRAKI_DEVTOOLS_EXPORT_DIR` (default: `<temp>/draki-traces-uid-<uid>` on Unix, `<temp>/draki-traces` on Windows), rejects `..`, leading `-`, control characters, and symlinks, and uses atomic staging (`0o600` on Unix) + rename.
- **Automatic PII redaction**: Enabled by default in Release `ReadOnly` (opt out via `DRAKI_DEVTOOLS_EXPOSE_STATE=1`):
  - Non-empty `page_state_debug`, `layouts_state_debug`, and `slots_state_debug` (in `SnapshotDto` and `LiveWindowInfoDto`) are replaced with `"[redacted in release read_only mode]"`.
  - Router query values (keys preserved), router `hash`, and URL query values / `#hash` fragments in `current_url`, `history`, `actions`, `windows`, and `trace` are replaced with `"[redacted]"`.
  - `KeyDown` (key string, with modifiers cleared) and `KeyUp` events in `StateApi.trace` are replaced with `"[redacted]"`.

### Fault & Resource Isolation

DevTools failures never crash or starve the host application (`sync.rs`, `hub.rs`, `server.rs`, `recorder.rs`, `codemap.rs`):

- **Poison-recovering locks**: All internal `Mutex`, `RwLock`, and `Condvar` waits use `lock_or_recover` / `read_or_recover` / `write_or_recover` / `wait_timeout_or_recover` so a panic on one thread never poisons UI or RPC threads.
- **Handler panic & oversized-response isolation**: `xidl-jsonrpc` isolates handler panics into JSON-RPC `-32603` (`Internal error`) responses and recovers cleanly from oversized frames. `StateApi.trace` automatically truncates oldest frames to stay within `max_frame_len - 1 MiB`.
- **Timeouts & concurrency bounds**:

| Resource / Limit | Constant / Setting | Value |
| --- | --- | --- |
| Server read / write / shutdown timeout | `SERVER_READ_TIMEOUT` / `SERVER_WRITE_TIMEOUT` / `SERVER_SHUTDOWN_GRACE_PERIOD` | `30s` / `15s` / `500ms` |
| Concurrent connections | `MAX_CONCURRENT_CONNECTIONS` | `64` |
| Screenshot concurrency & timeout | `MAX_CONCURRENT_SCREENSHOTS` / `DEFAULT_SCREENSHOT_TIMEOUT` | `4` / `2s` |
| Export concurrency | `MAX_CONCURRENT_EXPORTS` (+ `export_in_progress` atomic guard) | `1` |
| Recorder memory / frames / events | `MAX_RECORDER_TOTAL_BYTES` / `DEFAULT_MAX_FRAMES` / `DEFAULT_MAX_EVENTS` | `64 MiB` / `900` / `20,000` |
| Live nodes per window | `MAX_LIVE_NODES_PER_WINDOW` | `16,384` |
| Stream subscribers | `MAX_SUBSCRIBERS` (prunes closed first, then evicts oldest) | `64` |
| Max RPC frame length | `DEFAULT_DEVTOOLS_MAX_FRAME_LEN` (`DRAKI_DEVTOOLS_MAX_FRAME_MB`, clamped `1..=64`) | `16 MiB` |
| Max injected input text | `MAX_INPUT_TEXT_BYTES` | `64 KiB` |
| Max sidecar CodeMap size | `MAX_CODEMAP_BYTES` | `32 MiB` |
| Action log / style overrides / router history | `MAX_ACTION_LOG_ENTRIES` / `MAX_STYLE_OVERRIDES` / `MAX_DEVTOOLS_ROUTER_HISTORY` | `300` / `1,024` / `512` |
| Command channel / frame timing window | `COMMAND_CHANNEL_CAPACITY` / `FRAME_TIMING_WINDOW` (`JANK_THRESHOLD_MS` = `16.67 ms`) | `256` / `240` frames |

---

## 3. Sidecar CodeMap Lifecycle & Bundling

### Codegen Emission & `absFile` Stripping

During code generation (`packages/core/src/devtools.ts`), Draki writes the sidecar CodeMap to:

```text
.draki/<engine>/<app>.draki-codemap.json
```

- **Deterministic `buildId`**: Computed as the first 8 bytes of SHA-256 over the canonical sorted JSON excluding `absFile` and `buildId` (encoded as 16 lowercase hex characters; `0` is remapped to `1`). This exact `u64` is compiled into the binary as `DRAKI_DEVTOOLS_BUILD_ID`.
- **Automatic path stripping**: `absFile` is stripped by default unless `DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS=1` is set in a non-release build. Whenever `DRAKI_RELEASE=1` or `NODE_ENV=production` is set, `absFile` is **unconditionally stripped** (and MDX compilation disables `jsxDEV`).

### Bundler Denylist & Sidecar Symbol Packaging

`crates/draki-bundler/src/codemap.rs` enforces strict separation between user-shipped installers and internal DevTools symbols:

1. **Fail-closed resource denylist**: `validate_bundle_resources()` scans `resources`, `macos.frameworks`, and `wasm.public_dir` across **macOS, Linux, Windows, and WASM** targets and fails the bundle if any path (including symlinks) contains a `.draki` segment or ends with `.draki-codemap.json` / `.draki-codemap.json.sha256` (case-insensitive).
2. **Sanitized sidecar symbol output**: `bundle_project_with_codemap()` / `package_codemap_sidecar()` validates schema `version == 1`, non-zero 64-bit `buildId`, `<= 32 MiB`, and no symlinks or `..` traversal; strips any remaining `absFile` fields; canonicalizes JSON with sorted keys and a trailing newline; and atomically writes (`0o644` on Unix):
   ```text
   <out_dir>/symbols/<product>-<version>-<triple>-<build_id_hex>.draki-codemap.json
   <out_dir>/symbols/<product>-<version>-<triple>-<build_id_hex>.draki-codemap.json.sha256
   ```
3. **Excluded from auto-updater**: `write_update_manifest()` receives only installer artifacts—sidecar symbol files are never listed in `update-manifest.json`. Archive `<out_dir>/symbols/` in your CI artifact store or symbol server alongside dSYMs/PDBs.

### Building & Bundling Release Apps

```bash
# 1. Build a Release binary with dormant DevTools compiled in (sets DRAKI_RELEASE=1 automatically)
draki build --release --devtools

# 2. Bundle installers + emit sanitized sidecar symbols under <out_dir>/symbols/
draki bundle --devtools

# Optional: specify an explicit CodeMap path when bundling
draki bundle --devtools --codemap .draki/gpui/my-app.draki-codemap.json
```

`draki.json` accepts either a boolean (`"devtools": true`) or an object (`"devtools": { "enabled": true, "codemap": true, "stripAbsPaths": true }`) at the top level or per target under `targets.<engine>`.

### Cargo Feature Flags

| Crate | Feature | Default | Purpose |
| --- | --- | --- | --- |
| `draki-devtools` | `server` | Yes | Tokio + `xidl-jsonrpc/transport-ipc` server runtime |
| `draki-devtools` | `tcp` | Yes | Enables `xidl-jsonrpc/transport-tcp` (still gated in Release by `DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP=1`) |
| `draki-devtools` | `client` | No | CLI/tooling client support; embeds `OPENRPC_SPEC_JSON` (omit from app binaries) |
| `draki-devtools` | `input-injection` | Yes | OS input injection support (`objc2` on macOS; only reachable in `Control` mode) |
| `draki-gpui-core` | `devtools` | No | Zero-permission IPC DevTools bridge—**does not trigger macOS ScreenCaptureKit TCC prompts** |
| `draki-gpui-core` | `devtools-xcap` | No | Opt-in OS window capture (`draki-plugin-screenshot`); triggers OS screen-recording permissions |
| `draki-gpui-core` | `inspector` | No | Debug-only GPUI in-app inspector (`gpui/inspector`); **not** enabled by `draki build --release --devtools` |
| `draki-gpui-core` | `devtools-capture` | No | Test-support capture (`devtools-xcap` + `gpui/test-support`) |
| `draki-iced-core` | `devtools` | No | Iced DevTools bridge (`host`, `iced/advanced`, `iced/canvas`, `draki-devtools`, `raw-window-handle`) |

---

## 4. Live Inspection & CLI Reference (`draki inspect` & `draki codemap`)

### Live Instance Discovery Registry

Every `ipc://` `DevToolsServer` publishes a `0o600` (Unix) JSON lease descriptor (`InstanceLease`, removed automatically on graceful drop; TCP servers do not register):

- **Unix**: `<default_ipc_dir()>/instances/draki-<pid>-<seq>.instance.json`
- **Windows**: `%LOCALAPPDATA%\draki\devtools\instances\draki-<pid>-<seq>.instance.json` (fallback: `<temp>\draki-devtools\instances\`)

Descriptors are capped at `64 KiB` (`MAX_DESCRIPTOR_BYTES`) and carry `protocol_version: "1.0.0"`, `pid`, `engine`, `app_title`, `endpoint`, `mode`, `build_id`, `build_id_hex`, and `started_at_ms`. Before listing or connecting, `sweep_stale_instances()` and `sweep_stale_unix_sockets()` automatically clean up stale leases and sockets (`draki-*-<pid>-<seq>.sock`, `s<pid>-<seq>.sock`) only after verifying the owning PID is dead (`kill(pid, 0) == ESRCH` on Unix; `OpenProcess` + `GetExitCodeProcess != STILL_ACTIVE` on Windows), skipping symlinks and non-matching files.

### Launching a Release App with DevTools Active

```bash
# Default Release ReadOnly mode over local IPC
DRAKI_DEVTOOLS=1 ./my-app

# Optional: enable Control mode for staging/QA automation
DRAKI_DEVTOOLS=1 DRAKI_DEVTOOLS_CONTROL=1 ./my-app
```

### Practical `draki inspect` & `draki codemap` Workflows

```bash
# Discover all running local Draki instances (sweeps dead PIDs automatically)
draki inspect ps

# Check server health, capability mode, build_id, and protocol version
draki inspect health

# Inspect live UI tree (online)
draki inspect tree

# Offline symbolization with archived sidecar CodeMap — no app restart required
draki inspect tree --codemap ./symbols/my-app-1.2.0-aarch64-apple-darwin-a1b2c3d4e5f60708.draki-codemap.json

# CI / QA gate: fail with non-zero exit code if layout/render anomalies are detected
draki inspect anomalies --fail-on-anomalies

# Frame timings, jank (> 16.67 ms), and diagnostic counters
draki inspect diagnostics

# List live windows, raw tracked nodes, and router/theme/action snapshot
draki inspect windows
draki inspect nodes
draki inspect snapshot

# Capture an inline base64 screenshot and write it locally from the CLI (works in ReadOnly!)
draki inspect screenshot --out ./capture.png

# Stream live updates (layout/anomaly diffs or full state snapshots)
draki inspect watch --mode inspect
draki inspect watch --mode snapshots

# Pull bounded event/frame trace (PII-redacted in Release ReadOnly)
draki inspect trace

# Invoke any raw JSON-RPC method directly or print the OpenRPC schema
draki inspect call StateApi.health '{}'
draki inspect openrpc

# Verify a sidecar CodeMap in CI (valid schema, non-zero buildId, zero absFile leaks)
draki codemap verify --require-stripped ./symbols/my-app-1.2.0-aarch64-apple-darwin-a1b2c3d4e5f60708.draki-codemap.json
```

### Complete `draki inspect` & `draki codemap` Subcommand Matrix

All `draki inspect` subcommands accept global `--endpoint <URI>`, `--pid <PID>` (mutually exclusive with `--endpoint`), and `--json` (structured JSON, or NDJSON for `watch`).

| Command | Key Flags | RPC / Action |
| --- | --- | --- |
| `draki inspect ps` *(alias: `list`)* | `--json` | Sweeps dead PIDs, lists active local leases, and probes `StateApi.health()` (500 ms timeout). |
| `draki inspect health` | `--endpoint`, `--pid`, `--json` | Queries server identity, `mode`, `build_id_hex`, `codemap_status`, `window_count`, and `capabilities`. |
| `draki inspect tree` | `--window <LABEL>`, `--codemap <PATH>`, `--strict`, `--anomalies-only`, `--depth <N>` | Renders live UI hierarchy via `StateApi.inspect()` or offline symbolization over `StateApi.nodes()`. |
| `draki inspect anomalies` | `--window <LABEL>`, `--codemap <PATH>`, `--strict`, `--fail-on-anomalies` | Filters nodes with `clipped`, `overflow`, or `zero_size`; exits non-zero when `--fail-on-anomalies` triggers. |
| `draki inspect diagnostics` | `--endpoint`, `--pid`, `--json` | Reports FPS, avg/p95/max frame ms, slow frames (`> 16.67 ms`), live node/window counts, and `recorder_bytes`. |
| `draki inspect windows` | `--endpoint`, `--pid`, `--json` | Lists registered windows (`label`, `title`, `route`, `visible`, `focused`, `viewport`, `frame_seq`). |
| `draki inspect nodes` | `--window <LABEL>` | Dumps raw tracked live UI node bounds (`uid`, `node_id`, `tag`, `test_id`, `window`, `bounds`, `clip`). |
| `draki inspect snapshot` | `--endpoint`, `--pid`, `--json` | Queries active router URL/history, theme mode/preference, action latency summary, inspector, and recorder status. |
| `draki inspect screenshot` | `--window <LABEL>`, `--out <FILE.png>` | Requests `StateApi.screenshot` (`inline_base64: true`, allowed in `ReadOnly`) and optionally writes PNG to `--out`. |
| `draki inspect watch` | `--mode inspect\|snapshots`, `--window <LABEL>`, `--anomalies-only`, `--interval-ms <50..=10000>`, `--limit <N>` | Streams `@server_stream` `StateApi.watch_inspect` or `StateApi.watch_snapshots` frames until `--limit` or Ctrl-C. |
| `draki inspect trace` | `--out <FILE.json>` | Pulls recorded input/frame trace bundle from `StateApi.trace()` (PII-redacted in Release `ReadOnly`). |
| `draki inspect call` | `<METHOD> [PARAMS_JSON]`, `--params <JSON>` | Invokes any raw JSON-RPC method (e.g. `StateApi.health`, or `ControlApi.theme_set` in `Control` mode). |
| `draki inspect openrpc` | `--json` | Prints the embedded OpenRPC 1.3.2 method table (or raw `openrpc.json` specification with `--json`). |
| `draki codemap verify` | `<PATH>`, `--endpoint <URI> \| --pid <PID>`, `--build-id <HEX>`, `--require-stripped`, `--json` | Validates schema `version == 1`, non-zero 64-bit `buildId` (against live app or `--build-id`), and zero `absFile` leaks. |

---

## 5. Protocol & OpenRPC Reference (`xidl` + JSON-RPC 2.0)

### Schema Source of Truth

All wire types, methods, streaming annotations (`@server_stream`), and OpenRPC documentation are generated from a single IDL file:

```text
crates/draki-devtools/idl/devtools.idl
  └─▶ scripts/gen-devtools-rpc.sh
        ├─▶ crates/draki-devtools/src/gen.rs       (xidlc gen rust-jsonrpc)
        └─▶ crates/draki-devtools/openrpc.json     (xidlc gen openrpc)
```

Run `./scripts/gen-devtools-rpc.sh --check` in CI to fail on any drift between `devtools.idl` and generated artifacts.

### `StateApi` Methods (Available in `ReadOnly` and `Control`)

| Method | Parameters | Kind | Summary |
| --- | --- | --- | --- |
| `StateApi.health` | *(none)* | Unary | Returns `ok`, `engine`, `endpoint`, `mode`, `build_id`, `build_id_hex`, `codemap_status`, `pid`, `app_title`, `protocol_version`, `uptime_ms`, `window_count`, and `capabilities`. |
| `StateApi.snapshot` | *(none)* | Unary | Current router URL/history, window summaries, and state debug strings (redacted in Release `ReadOnly`). |
| `StateApi.nodes` | `window_label?` | Unary | Live tracked UI node list (up to `16,384` nodes per window). |
| `StateApi.inspect` | `window_label?`, `strict?` | Unary | Structured UI tree with layout geometry, anomaly checks, and optional CodeMap symbolization. |
| `StateApi.diagnostics` | *(none)* | Unary | Frame timing stats over the last `240` frames, jank count (`> 16.67 ms`), and hub health metrics. |
| `StateApi.windows` | *(none)* | Unary | Active window metadata (`LiveWindowInfoDto`, state redacted in Release `ReadOnly`). |
| `StateApi.screenshot` | `window_label?`, `output_path?`, `inline_base64?` | Unary | Captures window PNG. `inline_base64: true` works in `ReadOnly`; `output_path` requires `Control` (`-32003` otherwise). |
| `StateApi.trace` | *(none)* | Unary | Returns recorded frame/event trace, truncated from oldest frames to fit `max_frame_len - 1 MiB` (PII-redacted in Release `ReadOnly`). |
| `StateApi.watch_snapshots` | *(none)* | `@server_stream` | Streams `SnapshotDto` updates as application state changes. |
| `StateApi.watch_inspect` | `window_label?`, `anomalies_only?`, `min_interval_ms?` | `@server_stream` | Streams inspect frames (`min_interval_ms` default `250 ms`, clamped `50..=10000 ms`). |

### Error Codes

| Code | Name | Meaning |
| --- | --- | --- |
| `-32001` | `ERR_WINDOW_NOT_FOUND` | Requested `window_label` does not match any open window. |
| `-32002` | `ERR_SCREENSHOT_UNAVAILABLE` | Frame capturer unavailable, timed out (`2s`), or backend lacks screenshot support. |
| `-32003` | `ERR_EXPORT_FAILED` | File export blocked in `ReadOnly`, path failed confinement checks, or write failed. |
| `-32004` | `ERR_CODEMAP_ERROR` | Sidecar CodeMap missing, unreadable, invalid JSON/schema, or exceeds `32 MiB`. |
| `-32005` | `ERR_CODEMAP_MISMATCH` | Sidecar CodeMap `buildId` does not match the running binary's `DRAKI_DEVTOOLS_BUILD_ID`. |
| `-32601` | `Method not found` | Standard JSON-RPC error—also returned for all `ControlApi.*` calls in `ReadOnly` mode. |
| `-32602` | `Invalid params` | Invalid request parameters (e.g., text input exceeding `MAX_INPUT_TEXT_BYTES = 64 KiB`). |
| `-32603` | `Internal error` | Internal failure, including isolated handler panics caught by `xidl-jsonrpc`. |

### Environment Variable Reference

| Variable | Default | Scope / Effect |
| --- | --- | --- |
| `DRAKI_DEVTOOLS` | Unset (dormant) | Set to `1` / `true` / `yes` to activate the DevTools IPC server at runtime. |
| `DRAKI_DEVTOOLS_ENDPOINT` | Auto `ipc://` | Explicit bind endpoint (`ipc://...` required in Release unless TCP opt-in is enabled). |
| `DRAKI_DEVTOOLS_CONTROL` | Unset (`ReadOnly` in Release) | Opt-in to `CapabilityMode::Control` in Release (mounts `ControlApi`, allows recording/overlay/file export). |
| `DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP` | Unset | Allows `tcp://` in Release **strictly** on loopback (`127.0.0.1`, `::1`, `[::1]`, `localhost`). |
| `DRAKI_DEVTOOLS_EXPOSE_STATE` | Unset (redacted) | Disables PII redaction of `*_state_debug`, URL queries/hashes, and keystrokes in Release `ReadOnly`. |
| `DRAKI_DEVTOOLS_EXPORT_DIR` | `<temp>/draki-traces[-uid-<uid>]` | Confined root directory for trace/screenshot file exports in `Control` mode. |
| `DRAKI_DEVTOOLS_MAX_FRAME_MB` | `16` | Overrides max RPC frame length in MiB (clamped `1..=64`). |
| `DRAKI_CODEMAP` | Unset | Path to sidecar `.draki-codemap.json` for runtime/CLI symbolization. |
| `DRAKI_DEVTOOLS_RECORD` | Unset | Auto-start session recording on launch (ignored in Release `ReadOnly`). |
| `DRAKI_DEVTOOLS_RECORD_OUT` | Unset | Auto-export path for recorded trace (ignored in Release `ReadOnly`). |
| `DRAKI_DEVTOOLS_RECORD_FPS` | Engine default | Target recording sample rate (ignored in Release `ReadOnly`). |
| `DRAKI_DEVTOOLS_OVERLAY` | Unset | Enable pointer/debug overlay (ignored in Release `ReadOnly`). |
| `DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS` | Unset | Retain `absFile` in CodeMap during **non-release** builds (ignored when `DRAKI_RELEASE=1` or `NODE_ENV=production`). |
| `DRAKI_RELEASE` / `NODE_ENV` | Unset | Setting `DRAKI_RELEASE=1` or `NODE_ENV=production` unconditionally strips `absFile` during codegen. |
| `APP_SANDBOX_CONTAINER_ID` | Set by macOS | Signals macOS App Sandbox; relocates IPC sockets to `<container $TMPDIR>/d/s<pid>-<seq>.sock`. |
| `XDG_RUNTIME_DIR` | OS-provided (Unix) | Preferred parent directory for Unix IPC sockets (`$XDG_RUNTIME_DIR/draki-ipc-<uid>`). |
