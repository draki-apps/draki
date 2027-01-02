# draki

Top-level npm umbrella package for **Draki** — a compile-time partial evaluation **TSX-to-Native** declarative routing & view framework targeting Rust UI engines (**Iced**, **GPUI**, and **Web / WebAssembly**).

This package re-exports `@draki/core` (including its JSX runtime, evaluator, and runner entrypoints) and `@draki/i18n` (both at the root `"draki"` entry and via `"draki/i18n"`).

## Installation

```bash
pnpm add draki
# or install scoped official packages directly:
pnpm add @draki/core @draki/i18n @draki/tailwind @draki/gpui-core
```

Install the native Rust CLI (`draki` / `cargo draki`):

```bash
cargo install draki-cli
```

## Links

- Documentation: https://draki-apps.github.io/draki/
- Repository: https://github.com/draki-apps/draki
