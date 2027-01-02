# Draki

Compile-time partial evaluation **TSX-to-Native** declarative routing & view framework with pluggable Rust UI engines (**Iced 0.14** via `@draki/iced-core` and **GPUI 0.3 + `gpui-component` 1.1** via `@draki/gpui-core` & `@draki/gpui-kit`), compiling to native desktop (`macOS`, `Linux`, `Windows`) and `wasm32-unknown-unknown` WebAssembly.

Write UI components in TSX using standard styling libraries (`class-variance-authority`, `tailwind-merge`, Tailwind `data-[...]:` variants), keep business data & actions in pure GUI-free Rust (`#[draki_model]` / `#[draki_actions]`), derive view values via zero-copy 1-to-1 `draki_ops` expressions, and compile ahead-of-time via the native Rust CLI (`draki` / `cargo draki`) into **100% pure Rust native apps** with **zero JS runtime** and **no `build.rs` npm hooks**.

- Architecture & Orthogonal Dual-State Design: [docs/frontend-backend-separation.md](./docs/frontend-backend-separation.md)
- First-Class External Locale-File i18n Guide: [docs/i18n.md](./docs/i18n.md)
- Production Release DevTools & Sidecar CodeMap Guide: [docs/devtools-release.md](./docs/devtools-release.md)

## Declarative Project Config (`draki.json`)

Each Draki app pins its native rendering engine in `draki.json` using a flat layout (`app/`, `src/main.rs`, `Cargo.toml`, `package.json`, `draki.json` — no `build.rs`):

```json
{
  "engine": "gpui",
  "appDir": "./app",
  "outDir": "./src/generated",
  "defaultTheme": "light",
  "devtools": {
    "enabled": false,
    "codemap": true,
    "stripAbsPaths": true
  }
}
```

Switching engines (`"iced"`, `"gpui"`)—or targeting both in one repository via `"targets": { "gpui": ..., "iced": ... }`—only swaps the engine target package (`@draki/iced-core` + `@draki/ui` or `@draki/gpui-core` + `@draki/gpui-kit`), while your `#[draki_model]` / `#[draki_actions]` Rust business logic stays 100% GUI-free.

## Rust CLI (`draki` / `cargo draki`) & Package Crate Manifest Protocol

The CLI (`crates/draki-cli`) is written in pure Rust and ships both `draki` and `cargo-draki` binaries:

```bash
# Scaffold a new flat project (without build.rs)
draki init my-app --engine gpui   # or --engine iced

# Install JS/TS packages AND auto-sync required Rust crates into Cargo.toml
draki add @draki/gpui-kit
cargo draki add @acme/draki-webview

# Re-sync Cargo.toml dependencies from Draki-prefixed npm packages
draki sync            # alias: draki update

# Compile TSX -> src/generated/mod.rs and build/run Rust binary
draki build           # or: cargo draki build --codegen-only
draki build --release --devtools
draki run
draki dev             # persistent warm TS runner daemon watching app/, src/, components/, locales/, and css
draki eval --entry app/page.tsx --xml

# List engine targets and package native/WASM bundles (+ rsyncable updater blockmaps & sidecar symbols/)
draki targets
draki bundle --bundles app,app-tar-gz,dmg --updater
draki bundle --devtools --codemap .draki/gpui/my-app.draki-codemap.json

# Inspect live running Draki apps over local JSON-RPC 2.0 IPC & verify sidecar CodeMaps
draki inspect ps
draki inspect health
draki inspect tree --codemap ./symbols/my-app.draki-codemap.json
draki inspect anomalies --fail-on-anomalies
draki inspect screenshot --out ./capture.png
draki codemap verify --require-stripped ./symbols/my-app.draki-codemap.json
```

During `draki build`, `draki run`, `draki dev`, and `draki bundle`, the CLI automatically injects `rustc` `--cfg` and `--check-cfg` flags for the active `draki.json` engine via `CARGO_ENCODED_RUSTFLAGS` (preserving any existing `RUSTFLAGS`/`CARGO_ENCODED_RUSTFLAGS`), so Rust code can branch cleanly using either `#[cfg(engine = "iced")]` / `#[cfg(engine = "gpui")]` or the shorthand `#[cfg(iced)]` / `#[cfg(gpui)]` (as well as `cfg!(...)`) without `unexpected_cfgs` warnings.

To avoid scanning all of `node_modules`, `draki add` / `draki sync` inspects **only** Draki-prefixed packages (`@draki/*` official packages, `draki-*` unscoped third-party packages, and `@<scope>/draki-*` scoped third-party packages) for a `"draki"` manifest in their `package.json`:

```json
{
  "name": "@draki/gpui-core",
  "draki": {
    "engine": "gpui",
    "crates": {
      "gpui": "=0.3.0",
      "gpui-component": "1.1",
      "draki-gpui-core": "0.3"
    }
  }
}
```

Incompatible engine packages (e.g. installing a GPUI-only package into an `"engine": "iced"` project) fail fast during sync.

## Architecture

```text
app/**/{page,layout}.rs  ──▶  [@draki/core Contract Parser]  ──▶  app/**/.draki/*.gen.ts (model, actions)
                                                                           │
app/** + components/**   ──▶  [@draki/core Partial Eval]     ──▶  Canonical H-Tree IR (IrDocument)
  (TSX, useUiState, draki_ops,  (JSX flatten + Tailwind data-*               │
   cva, twMerge, batch)        desugar + Proxy guards + router)            ├──▶ @draki/iced-core ──▶ src/generated/mod.rs (Iced 0.14 · Desktop & WASM)
                                                                           └──▶ @draki/gpui-core ──▶ src/generated/mod.rs (GPUI 0.3 + gpui-component 1.1 · Desktop & WASM)
```

### Runtime, Compiler & QA Highlights

- **Zero-Copy `draki_ops` & Stack-Only Unicode Case Folding**: `draki_ops::filter_ref` borrows matching slice items (`Vec<&'a T>`) without requiring `T: Clone`. Both `@draki/gpui-core` and `@draki/iced-core` automatically emit and CSE-hoist `filter_ref` across read-only chains (`<For each={list.filter(...)}>`, `.filter(...).len()`, `.isEmpty()`, `.any()`, `.all()`, `.count()`), paired with zero-heap-allocation ASCII/Unicode case-folding (`str_contains_ci`, `str_eq_ci`, `str_starts_with_ci`).
- **Production Release DevTools (`xidl` + JSON-RPC 2.0 + OpenRPC)**: Dormant zero-manifest IPC bridge gated by a single relaxed atomic load (`DevToolsHub::is_active()`), `ReadOnly` capability fences & automatic PII redaction in Release, external `.draki-codemap.json` sidecar symbolization, and 13 `draki inspect` CLI subcommands (`ps`, `health`, `tree`, `anomalies`, `diagnostics`, `windows`, `nodes`, `snapshot`, `screenshot`, `watch`, `trace`, `call`, `openrpc`) plus `draki codemap verify`.
- **Debug Stack Outlining & Allocation Budgets**: Both code generators automatically outline heavy subtrees (`<Show>`, `<For>`, overlays, long MDX pages, deep wrapper chains, and `match_shortcut` chunks) into `#[inline(never)]` helpers, emit compact `#[inline(never)]` zero-copy SVG/image builders (`render_svg_icon` / `render_img_compact`), and heap-box large route `State` structs and oversized futures (`BOX_FUTURE_THRESHOLD`) so unoptimized Debug builds stay within ~30–80 KiB per stack frame on 1 MiB Windows and 8 MiB macOS stacks.
- **First-Class External Locale-File i18n (`@draki/i18n` & `draki-plugin-i18n`)**: Keeps translations in standalone `locales/*.json`, `locales/*.yml` / `.yaml`, `locales/*.toml`, or namespaced `locales/<locale>/<ns>.*` files loaded via `defineI18n` / `loadLocalesDir` (or convention-based zero-arg `useI18n()`), configured via `draki.json`'s `"i18n"` block with optional `typesOutFile` / `rustOutFile` codegen, Rust-bound `useI18n(..., { locale: model.effective_locale })` sharing active locale with `#[draki_model]`, compile-time `include_locales!` embedding, and BCP-47 / POSIX locale negotiation (`negotiateLocale` / `negotiate_locale`).
- **Rsyncable `updater-plus` Differential Updates & `bundle.inlineAssetMaxBytes`**: `draki-bundler` emits macOS `.app.tar.gz` (`BundleFormat::AppTarGz`) as the primary signed-bundle updater artifact alongside `.dmg`, `.deb`, `.rpm`, `.AppImage`, NSIS/MSI, and `.zip`, ordering static resources first and changing binaries/signatures last inside content-defined Gear `RsyncableGzipWriter` / `RsyncableDeflateWriter` streams. `draki-plugin-updater` reconstructs updates via streaming 64 KiB file I/O (`download_and_install_differential_file`) against a verified baseline cache without `2×` RAM spikes, while optional `bundle.inlineAssetMaxBytes` externalizes large desktop assets into `draki-assets/**` resolved via `draki_runtime::resource_path`.
- **Fault-Isolated Runtime, `ClosePolicy` & Off-Thread Plugin Workers**: `draki-runtime` hardens host execution with poison-recovering synchronization (`lock_or_recover`, `read_or_recover`, `write_or_recover`), `catch_unwind` plugin lifecycle isolation and FIFO re-entrant event dispatch, configurable `ClosePolicy` (`QuitOnLastWindow` vs `KeepRunningOnLastWindow`), and lazy bounded `PluginTaskWorker` threads offloading blocking OS I/O plugins off UI threads while preserving scoped `MockIoHub` context.
- **Deterministic `MockIoHub`, 3-OS Dual-Engine BDD & Headless Stress Suites**: `draki_runtime::mock_io::MockIoHub` provides seeded, monotonic-journaled, zero-OS-side-effect testing across all 19 official `draki-plugin-*` crates, verified in CI across a 6-job matrix (`Linux`, `macOS`, `Windows` × `Iced`, `GPUI`) with `.mp4` scenario recordings plus dedicated release-mode `#[ignore]` stress suites (`stress_virtual`, `stress_rpc`, `stress_runtime`, `stress_warm_runner`).

## Workspace Structure

- `crates/draki`: Top-level Rust facade re-exporting `draki-contract`, `draki-ops`, `draki-runtime`, and `draki::prelude`.
- `crates/draki-cli`: Pure-Rust dual-binary CLI (`draki` & `cargo-draki`) providing `init`, `add`, `sync`/`update`, `build`, `run`, `dev`, `targets`, `bundle`, `inspect`, `codemap`, and `eval`.
- `crates/draki-bundler`: Cross-platform packager for `.app`/`.app.tar.gz`/`.dmg`, `.deb`/`.rpm`/AppImage, NSIS/MSI/zip, and WASM, static-first / changing-last rsyncable archive writers (`RsyncableGzipWriter` / `RsyncableDeflateWriter`), fail-closed `.draki` resource denylist, sanitized `<out_dir>/symbols/` sidecar CodeMap packaging, and Ed25519/SHA-256 `updater-plus` `.blockmap` manifests.
- `crates/draki-contract`: Zero-dependency proc-macros (`#[draki_model]`, `#[draki_actions]`, `#[draki_enum]`) stripping `#[draki(set|toggle|then|on_mount)]` helper attributes while keeping Rust business modules 100% GUI-free and unit-testable.
- `crates/draki-ops`: Zero-dependency pure Rust view operator library (`filter`, `filter_ref`, `map`, `reduce`, `str_contains_ci`, `str_eq_ci`, `str_starts_with_ci`, `select_str`, etc.) mapped 1-to-1 from TypeScript fluent `Expr<T>` handles with automatic CSE hoisting.
- `crates/draki-runtime`: Target-agnostic Rust core runtime (`Location`, `Router`, `DrakiRoute`, `RouteEvent`, theme, panic-isolated `AppLifecycle`, `ClosePolicy`, off-thread `PluginTaskWorker`, poison-safe `sync` helpers, `resource_path`, shortcuts, `AnimClock`, `MockIoHub`, and `BOX_FUTURE_THRESHOLD` stack helpers) shared across Iced and GPUI (desktop & WebAssembly).
- `crates/draki-devtools`: Embedded JSON-RPC 2.0 over IPC DevTools runtime (`xidl-jsonrpc` + OpenRPC 1.3.2), `ReadOnly`/`Control` capability isolation, live instance discovery registry, sidecar `CodeMap` loader, and frame/trace recorder.
- `crates/draki-motion`: Engine-agnostic physics & animation kernel (analytical springs, decay, FLIP layout tracking, keyframe tracks) shared by Iced and GPUI.
- `crates/draki-chart`: Engine-agnostic pure-Rust chart engine (DisplayList scene graph, scales with negative/log support, 12 chart types, interactive legend toggling, zoom/pan, click hit-testing, smooth data transitions, and SVG export).
- `crates/draki-iced-core`: Feature-gated Iced 0.14 companion runtime (`default = ["host"]`; optional `motion`, `chart`, `lottie`, `devtools` features).
- `crates/draki-gpui-core`: GPUI 0.3 + `gpui-component` 1.1 companion runtime (unified glass window bootstrap, single-threaded `wasm32` WebGPU/WebGL2 init, compact `render_svg_icon` / `render_img_compact` builders, persistent input/textarea host, markdown rendering, motion & chart element adapters, and zero-permission `devtools` feature).
- `plugins/draki-plugin-*`: 19 official cross-engine plugins (`window`, `multi-window`, `clipboard`, `dialog`, `opener`, `screenshot`, `tray`, `menu`, `global-hotkey`, `notification`, `updater`, `single-instance`, `deep-link`, `autostart`, `secret-store`, `dnd`, `virtual`, `a11y`, `i18n`) wired into `MockIoHub`.
- `packages/draki` (`draki`), `packages/core` (`@draki/core`), `packages/tailwind` (`@draki/tailwind`), `packages/iced-core` (`@draki/iced-core`), `packages/gpui-core` (`@draki/gpui-core`), `packages/gpui-kit` (`@draki/gpui-kit`), `packages/ui` (`@draki/ui`), `packages/motion` (`@draki/motion`), `packages/chart` (`@draki/chart`), `packages/virtual` (`@draki/virtual`), `packages/dnd` (`@draki/dnd`), `packages/a11y` (`@draki/a11y`), `packages/i18n` (`@draki/i18n`), `packages/menu` (`@draki/menu`), and `packages/mdx` (`@draki/mdx`).
- `examples/*`: 11 desktop and GPUI WASM examples (`profile-demo`, `app-router-demo`, `markdown-editor`, `markdown-editor-gpui`, `multi-window-iced`, `multi-window-gpui`, `showcase-iced`, `showcase-gpui`, `gpui-wasm-counter`, `gpui-wasm-charts`, `gpui-wasm-studio`).

## Quickstart & Verification

```bash
# 1. Install JS workspace dependencies
pnpm install

# 2. Run all TypeScript compiler & component kit tests
pnpm test:ts

# 3. Generate Rust UI code for all 11 examples via the Rust CLI (no build.rs)
pnpm build:demos

# 4. Run full Rust workspace tests, deterministic perf allocation gates & clippy
cargo test --workspace
pnpm test:perf
cargo clippy --workspace --all-targets -- -D warnings

# 5. Run Rust & TypeScript compiler throughput benchmarks
pnpm bench:rust
pnpm bench:ts --quick

# 6. Run CI-only headless release stress suites (set DRAKI_STRESS_HEAVY=1 for extended load)
cargo test --release -p draki-plugin-virtual --test stress_virtual -- --ignored --nocapture
cargo test --release -p draki-devtools --test stress_rpc -- --ignored --nocapture
cargo test --release -p draki-runtime --test stress_runtime -- --ignored --nocapture
cargo test --release -p draki-cli --test stress_warm_runner -- --ignored --nocapture

# 7. Launch native desktop demos
cargo run -p draki-cli --bin draki -- run --config examples/markdown-editor/draki.json
cargo run -p draki-cli --bin draki -- run --config examples/markdown-editor-gpui/draki.json
cargo run -p draki-cli --bin draki -- run --config examples/showcase-gpui/draki.json
cargo run -p draki-cli --bin draki -- run --config examples/showcase-iced/draki.json
```
