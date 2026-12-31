# Draki

Compile-time partial evaluation **TSX-to-Native** declarative routing & view framework with pluggable Rust UI engines (**Iced 0.14** via `@draki/iced-core`, **GPUI 0.3 + `gpui-component` 1.1** via `@draki/gpui-core` & `@draki/gpui-kit`, and **Web / DOM / WebAssembly** via `@draki/web-core`).

Write UI components in TSX using standard styling libraries (`class-variance-authority`, `tailwind-merge`, Tailwind `data-[...]:` variants), keep business data & actions in pure GUI-free Rust (`#[draki_model]` / `#[draki_actions]`), derive view values via typed 1-to-1 `draki_ops` expressions, and compile ahead-of-time via the native Rust CLI (`draki` / `cargo draki`) into **100% pure Rust native apps** with **zero JS runtime** and **no `build.rs` npm hooks**.

See [docs/frontend-backend-separation.md](./docs/frontend-backend-separation.md) for the full architecture design.

## Declarative Project Config (`draki.json`)

Each Draki app pins its native rendering engine in `draki.json` using a flat layout (`app/`, `src/main.rs`, `Cargo.toml`, `package.json`, `draki.json` — no `build.rs`):

```json
{
  "engine": "gpui",
  "appDir": "./app",
  "outDir": "./src/generated",
  "defaultTheme": "light"
}
```

Switching engines (`"iced"`, `"gpui"`, `"web"`) only requires swapping the engine field and target UI package (`@draki/iced-core` + `@draki/ui`, `@draki/gpui-core` + `@draki/gpui-kit`, or `@draki/web-core`), while your `#[draki_model]` / `#[draki_actions]` Rust business logic stays GUI-free.

## Rust CLI (`draki` / `cargo draki`) & Package Crate Manifest Protocol

The CLI (`crates/draki-cli`) is written in pure Rust and ships both `draki` and `cargo-draki` binaries:

```bash
# Scaffold a new flat project (without build.rs)
draki init my-app --engine gpui   # or --engine iced | web

# Install JS/TS packages AND auto-sync required Rust crates into Cargo.toml
draki add @draki/gpui-kit
cargo draki add @acme/draki-webview

# Re-sync Cargo.toml dependencies from Draki-prefixed npm packages
draki sync            # alias: draki update

# Compile TSX -> src/generated/mod.rs and build/run Rust binary
draki build           # or: cargo draki build --codegen-only
draki run
draki dev             # watch app/, src/, components/, and draki.json css
draki eval --entry app/page.tsx --xml

# List engine targets and package native/WASM bundles
draki targets
draki bundle --bundles app,dmg
```

During `draki build`, `draki run`, `draki dev`, and `draki bundle`, the CLI automatically injects `rustc` `--cfg` and `--check-cfg` flags for the active `draki.json` engine via `CARGO_ENCODED_RUSTFLAGS` (preserving any existing `RUSTFLAGS`/`CARGO_ENCODED_RUSTFLAGS`), so Rust code can branch cleanly using either `#[cfg(engine = "iced")]` / `#[cfg(engine = "gpui")]` / `#[cfg(engine = "web")]` or the shorthand `#[cfg(iced)]` / `#[cfg(gpui)]` / `#[cfg(web)]` (as well as `cfg!(...)`) without `unexpected_cfgs` warnings.

To avoid scanning all of `node_modules`, `draki add` / `draki sync` inspects **only** Draki-prefixed packages (`@draki/*` official packages, `draki-*` unscoped third-party packages, and `@<scope>/draki-*` scoped third-party packages) for a `"draki"` manifest in their `package.json`:

```json
{
  "name": "@draki/gpui-core",
  "draki": {
    "engine": "gpui",
    "crates": {
      "gpui": "=0.3.0",
      "gpui-component": "1.1",
      "draki-gpui-core": "0.1"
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
   cva, twMerge, batch)        desugar + Proxy guards + router)            ├──▶ @draki/iced-core ──▶ src/generated/mod.rs (Iced 0.14)
                                                                           ├──▶ @draki/gpui-core ──▶ src/generated/mod.rs (GPUI 0.3 + gpui-component 1.1)
                                                                           └──▶ @draki/web-core  ──▶ src/generated/mod.rs (Web / DOM / WebAssembly)
```

## Workspace Structure

- `crates/draki-cli`: Pure-Rust dual-binary CLI (`draki` & `cargo-draki`) providing `init`, `add`, `sync`/`update`, `build`, `run`, `dev`, `eval`, `targets`, and `bundle`.
- `crates/draki-bundler`: Cross-platform packager for `.app`/`.dmg`, `.deb`/`.rpm`/AppImage, NSIS/MSI/zip, and WASM, plus Ed25519 updater manifests.
- `crates/draki-contract`: Zero-dependency proc-macros (`#[draki_model]`, `#[draki_actions]`, `#[draki_enum]`) stripping `#[draki(set|toggle|then|on_mount)]` helper attributes while keeping Rust business modules 100% GUI-free and unit-testable.
- `crates/draki-ops`: Zero-dependency pure Rust view operator library (`filter`, `map`, `reduce`, `contains_ci`, `select_str`, etc.) mapped 1-to-1 from TypeScript fluent `Expr<T>` handles with automatic CSE hoisting.
- `crates/draki-runtime`: Target-agnostic Rust core runtime (`Location`, `Router`, `DrakiRoute`, `RouteEvent`, theme, lifecycle, plugins, shortcuts, and `AnimClock`) shared across Iced, GPUI, and Web.
- `crates/draki-motion`: Engine-agnostic physics & animation kernel (analytical springs, decay, FLIP layout tracking, keyframe tracks) shared by Iced and GPUI.
- `crates/draki-chart`: Engine-agnostic pure-Rust chart engine (DisplayList scene graph, scales with negative/log support, Line/Area/Bar/Stacked/Horizontal/Combo/Donut/Scatter/Radar/Radial/Sparkline, interactive legend toggling, zoom/pan, click hit-testing, smooth data transitions, and SVG export).
- `crates/draki-iced-core`: Feature-gated Iced 0.14 companion widgets (`default = ["host"]`; optional `motion`, `chart`, `lottie`, `devtools` features).
- `crates/draki-gpui-core`: GPUI 0.3 + `gpui-component` 1.1 companion runtime (unified glass window bootstrap, theme sync, persistent input/textarea host, markdown rendering, motion & chart element adapters).
- `crates/draki-web-core`: Web / DOM / WebAssembly companion runtime (declarative `WebNode` virtual DOM, CSS style engine, SSR/HTML renderer, `web-sys` browser DOM mount with RAII listener cleanup, `draki-motion` and `draki-chart` SVG adapters, and headless `WebTestDriver`).
- `packages/draki` (`draki`): Umbrella npm facade that re-exports `@draki/core` and runs `src/runner.ts` when invoked directly.
- `packages/core` (`@draki/core`): Target-agnostic compiler core, standard cross-backend UI primitives, contract parser, `draki_ops` fluent IR, `useUiState` & `batch()`, Tailwind + `data-[...]:` desugaring, App Router scanner, and minimal internal TSX runner.
- `packages/chart` (`@draki/chart`): Engine-agnostic TSX chart component kit (`LineChart`, `AreaChart`, `BarChart`, `StackedBarChart`, `HorizontalBarChart`, `ComboChart`, `DonutChart`, `PieChart`, `ScatterChart`, `RadarChart`, `RadialChart`, `Sparkline`, palettes & formatters) with automatic `draki-chart` + engine adapter manifest syncing.
- `packages/ui` (`@draki/ui`): Target-agnostic shadcn-style native component library built purely on `@draki/core`.
- `packages/iced-core` (`@draki/iced-core`): Iced 0.14 backend codegen (`iced()` / `icedTarget()`) + Iced-specific primitives (`Pin`, `Float`, `VerticalSlider`).
- `packages/gpui-core` (`@draki/gpui-core`): GPUI 0.3 + `gpui-component` 1.1 backend codegen (`gpui()` / `gpuiTarget()`) + GPUI primitives (`GpuiGlass`, `GpuiSurface`, `GpuiSidebar`, `GpuiTabBar`, `GpuiResizable`, `GpuiInput`, `GpuiButton`, `GpuiBadge`, `GpuiSwitch`, `GpuiMarkdown`).
- `packages/gpui-kit` (`@draki/gpui-kit`): High-craft Liquid Glass & Typora TSX component kit built on `@draki/gpui-core` (`GlassSidebar`, `GlassCapsule`, `KitButton`, `KitTabs`, `KitMarkdownEditor`, `KitMarkdownView`, `KitResizableSplit`, `KitDialog`, etc.).
- `packages/web-core` (`@draki/web-core`): Web / DOM / WebAssembly backend codegen (`web()` / `webTarget()`) + Web primitives (`WebHtml`, `WebCanvas`, `WebAnchor`, `WebPortal`).
- `examples/profile-demo`: Minimal single-page `#[draki_model]` + `useUiState` + `batch()` demo (`engine: "iced"`).
- `examples/app-router-demo`: Multi-page App Router demo with nested layouts, dynamic `[section]` route, parallel `@inspector` slot, animations, Fontsource, and React Icons (`engine: "iced"`).
- `examples/markdown-editor`: **DrakiMark** native Markdown Studio redesigned with an **iOS 26 Liquid Glass × Typora** aesthetic (`engine: "iced"`).
- `examples/markdown-editor-gpui`: **DrakiMark GPUI** native Markdown Studio built on GPUI 0.3 + `@draki/gpui-kit` with iOS 26 Liquid Glass floating chrome and Typora editorial canvas (`engine: "gpui"`).
- `examples/multi-window-iced`, `examples/multi-window-gpui`, `examples/showcase-iced`, `examples/showcase-gpui`, `examples/showcase-web`, `examples/gpui-wasm-counter`, `examples/gpui-wasm-charts`, and `examples/gpui-wasm-studio`: additional desktop, web, and GPUI WASM examples (12 examples total).

## Quickstart

```bash
# 1. Install JS workspace dependencies
pnpm install

# 2. Run all TypeScript compiler & component kit tests
pnpm test:ts

# 3. Generate Rust UI code for all 12 examples via the Rust CLI (no build.rs)
pnpm build:demos

# 4. Run full Rust workspace tests & clippy
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 5. Launch native desktop demos
cargo run -p draki-cli --bin draki -- run --config examples/markdown-editor/draki.json
cargo run -p draki-cli --bin draki -- run --config examples/markdown-editor-gpui/draki.json
cargo run -p draki-cli --bin draki -- run --config examples/profile-demo/draki.json
cargo run -p draki-cli --bin draki -- run --config examples/app-router-demo/draki.json
```
