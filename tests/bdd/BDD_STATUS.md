# Draki BDD Tracker

Last updated: 2026-12-31

Latest run: web run (6/6 passed)

Stable key: **feature path + scenario name** (line numbers omitted).

Legend: `[x]` passed · `[ ]` failing · `[?]` tagged, not run yet · `-` not tagged for engine

Scenarios: 20 total · iced 13 active · gpui 13 active · web 6 active

| #   | Feature | Scenario | iced | gpui | web |
| --- | ------- | -------- | ---- | ---- | --- |
| 1   | `features/01_routing_and_theme.feature` | App boots on Overview with parallel inspector slot and toggles theme | [x] | [x] | - |
| 2   | `features/01_routing_and_theme.feature` | Sidebar collapses and expands with smooth Collapsible animation | [x] | [x] | - |
| 3   | `features/01_routing_and_theme.feature` | Dynamic route params, query strings, and DevTools history navigation work | [x] | [x] | - |
| 4   | `features/02_contracts_and_ops.feature` | Rust contract counter, typed enum cycling, and async future action update UI | [x] | [x] | - |
| 5   | `features/02_contracts_and_ops.feature` | Mixed batch() adds tasks and draki_ops filters them case-insensitively | [x] | [x] | - |
| 6   | `features/03_forms_and_batch.feature` | Interactive form controls update state, data-active pill, and batch preset | [x] | [x] | - |
| 7   | `features/04_overlays_and_tabs.feature` | Segmented tabs switch panels and native modal dialog confirms and closes | [x] | [x] | - |
| 8   | `features/04_overlays_and_tabs.feature` | RichText, QR code, tooltip hover, and bounded ScrollArea render cleanly | [x] | [x] | - |
| 9   | `features/05_motion_and_media.feature` | Spring transition, gesture tap, collapsible accordion, and stagger toggle work | [x] | [x] | - |
| 10  | `features/06_mdx_and_shiki.feature` | Compile-time MDX renders Shiki code, embedded reactive counter, and internal links | [x] | [x] | - |
| 11  | `features/07_os_plugins.feature` | Native clipboard write/read and desktop notification plugin work end-to-end | [x] | [x] | - |
| 12  | `features/08_devtools_and_engines.feature` | DevTools layout explain, style overrides, animation time scale, and video recording work | [x] | [x] | - |
| 13  | `features/08_devtools_and_engines.feature` | Iced native GPU charts render and switch datasets with live DevTools telemetry | [x] | - | - |
| 14  | `features/08_devtools_and_engines.feature` | GPUI Liquid Glass resizable split-pane studio loads and updates Markdown | - | [x] | - |
| 15  | `features/16_web_showcase_e2e.feature` | Fresh Web WASM mount renders multi-engine badge, toggles theme, updates nested struct state, and preserves keyed For row state | - | - | [x] |
| 16  | `features/16_web_showcase_e2e.feature` | Dynamic inline transforms, hoverStyle, and darkStyle apply real computed CSS in Chromium | - | - | [x] |
| 17  | `features/16_web_showcase_e2e.feature` | Searchable ComboBox, rich Tooltip, Slider, Select, Radio, and disabled toggle work interactively | - | - | [x] |
| 18  | `features/16_web_showcase_e2e.feature` | Markdown link interception, draggable PaneGrid splitters, and syntax-highlighted TextEditor work live | - | - | [x] |
| 19  | `features/16_web_showcase_e2e.feature` | Auto-measured VirtualList windows 200 variable-height items and reacts to scroll and ResizeObserver | - | - | [x] |
| 20  | `features/16_web_showcase_e2e.feature` | SSR Hydration attaches live WASM reactivity to pre-rendered DOM nodes in place | - | - | [x] |
