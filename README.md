# Draki

Compile-time partial evaluation **TSX-to-Native** declarative routing & view framework with pluggable backends (`@draki/iced-core`, future `@draki/gpui-core` + `@draki/gpui-kit`, etc.).

Write UI components in TSX using standard styling libraries (`class-variance-authority`, `tailwind-merge`, Tailwind `data-[...]:` variants), keep business data & actions in pure GUI-free Rust (`#[draki_model]` / `#[draki_actions]`), derive view values via typed 1-to-1 `draki_ops` expressions, and emit **100% pure native UI code** with **zero JS runtime** and **strictly unidirectional data flow**.

See [docs/frontend-backend-separation.md](./docs/frontend-backend-separation.md) for the full architecture design.

## Configuration (`draki.config.ts`)

```ts
import { defineConfig } from "@draki/core";
import { iced } from "@draki/iced-core";

export default defineConfig({
  appDir: "./app",
  target: iced({ outDir: "./src/generated", defaultTheme: "dark" }),
});
```

## Architecture

```text
app/**/{page,layout}.rs  ──▶  [@draki/core Contract Parser]  ──▶  app/**/.draki/*.gen.ts (model, actions)
                                                                           │
app/** + components/**   ──▶  [@draki/core Partial Eval]     ──▶  Canonical H-Tree IR (IrDocument)
  (TSX, useUiState, draki_ops,  (JSX flatten + Tailwind data-*               │
   cva, twMerge, batch)        desugar + Proxy guards + router)            ├──▶ @draki/iced-core ──▶ src/generated/mod.rs
                                                                           └──▶ (future backends: @draki/gpui-core, @draki/gpui-kit)
```

## Workspace Structure

- `crates/draki-contract`: Zero-dependency proc-macros (`#[draki_model]`, `#[draki_actions]`, `#[draki_enum]`) stripping `#[draki(set|toggle|then|on_mount)]` helper attributes while keeping Rust business modules 100% GUI-free and unit-testable.
- `crates/draki-ops`: Zero-dependency pure Rust view operator library (`filter`, `map`, `reduce`, `contains_ci`, `select_str`, etc.) mapped 1-to-1 from TypeScript fluent `Expr<T>` handles with automatic CSE hoisting.
- `crates/draki-runtime`: Zero-dependency, target-agnostic Rust core runtime (`Location`, `Router`, `DrakiRoute`, `RouteEvent`, `ThemeMode`, `ThemePreference`, `ThemeContext`, `ThemeMessage`, `AnimClock`) shared across all native targets.
- `crates/draki-iced-core`: Feature-gated Iced 0.14 companion widgets (`default = []`; optional `motion`, `chart`, `lottie` features) so generated code emits clean crate calls instead of inlined widget runtimes.
- `packages/core` (`@draki/core`): Target-agnostic compiler core & standard cross-backend UI primitives (`Container`, `Column`, `Row`, `Text`, `Button`, `Input`, `TextEditor`, `Markdown`, `PaneGrid`, `Table`, `Chart`, `Lottie`, etc.) — custom JSX runtime (`jsxImportSource: "@draki/core"`), Rust contract parser & `.draki/*.gen.ts` generator, fluent `Expr<T>`, `useUiState` & atomic `batch()`, Tailwind + `dark:`/`hover:`/`active:`/`disabled:`/`data-[...]:` desugaring, Fail-Fast Proxy guards, App Router scanner, and `draki build` CLI.
- `packages/ui` (`@draki/ui`): Target-agnostic shadcn-style native component library built purely on `@draki/core` using Tailwind `data-[...]:` dynamic styling (zero Iced dependency).
- `packages/iced-core` (`@draki/iced-core`): Iced 0.14 backend codegen (`iced()` / `icedTarget()`) emitting `rustfmt`-formatted native Rust code (`State { data, ui }`, `Message { Data, Ui, Batch }`, `view()`), paired 1-to-1 with `crates/draki-iced-core`, plus Iced-specific primitives (`Pin`, `Float`, `VerticalSlider`).
- `examples/profile-demo`: Minimal single-page `#[draki_model]` + `useUiState` + `batch()` demo.
- `examples/app-router-demo`: Multi-page App Router demo with nested persistent layouts, dynamic `[section]` route + `#[draki(on_mount, then = "...")]`, parallel `@inspector` slot, animations, Fontsource, React Icons, and native Iced widgets.
- `examples/markdown-editor`: Full DrakiMark Markdown Studio showcasing clean frontend-backend separation across Editor, Projects (charts + filters), and Settings routes.

## Quickstart

```bash
# 1. Install JS workspace dependencies
pnpm install

# 2. Run @draki/core, @draki/ui & @draki/iced-core tests
pnpm test:ts

# 3. Build all demos (TSX -> Rust codegen)
pnpm build:demos

# 4. Run Rust workspace tests & clippy
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 5. Launch native iced desktop demos
cargo run -p profile-demo
cargo run -p app-router-demo
cargo run -p markdown-editor
```
