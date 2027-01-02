# Draki BDD Tracker

Last updated: 2027-01-02

Latest run: gpui & iced suite (24/24 active passed)

Stable key: **feature path + scenario name** (line numbers omitted).

Legend: `[x]` passed · `[ ]` failing · `[?]` tagged, not run yet · `-` not tagged for engine

Scenarios: 24 total · iced 23 active · gpui 24 active

| #   | Feature | Scenario | iced | gpui |
| --- | ------- | -------- | ---- | ---- |
| 1   | `features/01_routing_and_theme.feature` | App boots on Overview with parallel inspector slot and toggles theme | [x] | [x] |
| 2   | `features/01_routing_and_theme.feature` | Sidebar collapses and expands with smooth Collapsible animation | [x] | [x] |
| 3   | `features/01_routing_and_theme.feature` | Dynamic route params, query strings, and DevTools history navigation work | [x] | [x] |
| 4   | `features/02_contracts_and_ops.feature` | Rust contract counter, typed enum cycling, and async future action update UI | [x] | [x] |
| 5   | `features/02_contracts_and_ops.feature` | Mixed batch() adds tasks and draki_ops filters them case-insensitively | [x] | [x] |
| 6   | `features/03_forms_and_batch.feature` | Interactive form controls update state, data-active pill, and batch preset | [x] | [x] |
| 7   | `features/04_overlays_and_tabs.feature` | Segmented tabs switch panels and native modal dialog confirms and closes | [x] | [x] |
| 8   | `features/04_overlays_and_tabs.feature` | RichText, QR code, tooltip hover, and bounded ScrollArea render cleanly | [x] | [x] |
| 9   | `features/05_motion_and_media.feature` | Spring transition, gesture tap, collapsible accordion, and stagger toggle work | [x] | [x] |
| 10  | `features/06_mdx_and_shiki.feature` | Compile-time MDX renders Shiki code, embedded reactive counter, and internal links | [x] | [x] |
| 11  | `features/07_os_plugins.feature` | Native clipboard write/read and desktop notification plugin work end-to-end | [x] | [x] |
| 12  | `features/08_devtools_and_engines.feature` | DevTools layout explain, style overrides, animation time scale, and video recording work | [x] | [x] |
| 13  | `features/08_devtools_and_engines.feature` | Native GPU charts render and switch datasets with live DevTools telemetry | [x] | [x] |
| 14  | `features/08_devtools_and_engines.feature` | GPUI Liquid Glass resizable split-pane studio loads and updates Markdown | - | [x] |
| 15  | `features/17_devtools_cross_backend.feature` | DevTools health, windows, live nodes, and on-demand PNG screenshot are consistent across backends | [x] | [x] |
| 16  | `features/17_devtools_cross_backend.feature` | DevTools theme, layout explain, style overrides, element selection, and animation debug stay consistent across backends | [x] | [x] |
| 17  | `features/17_devtools_cross_backend.feature` | DevTools high-level click_node, focus_input, and type_into drive real UI state across backends | [x] | [x] |
| 18  | `features/18_multi_window_devtools.feature` | Multi-window DevTools tracks open windows, isolates per-window nodes, and serves per-window screenshots | [x] | [x] |
| 19  | `features/18_multi_window_devtools.feature` | Multi-window DevTools focus_window, secondary click_node, navigation, rename, and close_window work identically | [x] | [x] |
| 20  | `features/18_multi_window_devtools.feature` | ExitOnPrimaryClose terminates cleanly when main window is closed via DevTools close_window | [x] | [x] |
| 21  | `features/18_multi_window_devtools.feature` | ExitWhenAllClosed keeps secondary window alive until closed via DevTools close_window | [x] | [x] |
| 22  | `features/19_plugins_mock_io.feature` | Deterministic Mock IO clipboard, notification, dialog, opener, and screenshot behave identically | [x] | [x] |
| 23  | `features/19_plugins_mock_io.feature` | Deterministic Mock IO secret-store, autostart, a11y, tray, hotkey, and deep-link behave identically | [x] | [x] |
| 24  | `features/20_cross_engine_parity.feature` | VirtualList initialOffset survives frames, chart empty-space clicks bubble, and Stack Show fallback swaps arms identically | [x] | [x] |
