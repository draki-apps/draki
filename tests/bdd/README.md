# Draki BDD Suite

Cross-backend BDD harness for Draki (`iced`, `gpui`, `web`), built around
object-oriented drivers, thin step glue, isolated scenarios, and a persistent status tracker.

## Architecture

```text
tests/bdd/
├── features/                         # Gherkin features + thin Behave step glue
│   ├── 01..08_*.feature              # Native showcase E2E (@showcase @iced @gpui)
│   ├── 09..15_*.feature              # Headless specs (@headless, executed by Rust/TS tests)
│   ├── 16_web_showcase_e2e.feature   # Web WASM showcase E2E (@showcase @web)
│   ├── 17_devtools_cross_backend.feature  # Unified DevTools contract (@showcase @devtools @iced @gpui @web)
│   ├── 18_multi_window_devtools.feature   # Multi-window DevTools E2E (@multi-window @iced @gpui)
│   ├── environment.py                # Per-scenario driver lifecycle, artifacts, BDD_STATUS.md update
│   └── steps/                        # Thin step glue delegating strictly to drivers/screens
├── specs/                            # 22 headless Gherkin specs executed by Rust/TS runners
├── src/draki_bdd/
│   ├── devtools_client.py            # BaseDevToolsClient + DevToolsClient (HTTP) + WebDevToolsClient (WASM bridge)
│   ├── drivers/
│   │   ├── base.py                   # BaseAppDriver ABC (cross-backend contract & polling waits)
│   │   ├── native.py                 # NativeAppDriver (Iced / GPUI via DevTools + OS backend)
│   │   ├── multi_window.py           # MultiWindowAppDriver (cross-OS multi-window via DevTools)
│   │   ├── web.py                    # WebAppDriver (Playwright + window.__drakiDevTools)
│   │   └── screens/                  # Page/Screen objects (BaseScreen, DevToolsScreen, MultiWindowScreen)
│   ├── artifacts.py                  # Per-scenario videos, traces, failure PNGs, 3-engine review.html
│   └── status_tracker.py             # Updates BDD_STATUS.md keyed by (feature, scenario)
├── scripts/
│   ├── run_bdd.py                    # Unified runner (--engine iced|gpui|web --suite showcase|devtools|multi-window|all)
│   ├── list_scenarios.py             # Lists scenario file:line locations with optional --tag filter
│   └── ci_summary.py                 # GitHub Actions Markdown summary generator
├── tests/                            # Python unit tests for drivers, clients, artifacts, and tracker
└── BDD_STATUS.md                     # Scenario tracker updated after every local run
```

## Cross-Backend DevTools Contract

All three backends (`iced`, `gpui`, `web`) implement the same `draki-devtools` wire types:

- **Health**: `health()` -> `{"ok": true, "engine": "iced"|"gpui"|"web", "port": <u16>}`
- **Snapshot**: `snapshot()` -> `DevToolsSnapshot` (`router`, `theme`, `page_state_debug`, `layouts_state_debug`, `slots_state_debug`, `style_overrides`, `selected_node`, `hovered_node`, `layout_explain`, `anim_debug`, `live_charts`, `chart_overrides`, `recorder`)
- **Live Nodes**: `nodes()` -> `LiveNodesSnapshot` (`frame_seq`, `viewport_width`, `viewport_height`, per-window `window_label` bounds & text)
- **Live Windows**: `windows()` -> `LiveWindowsSnapshot` (`focused_window`, `windows[]` with `label`, `title`, `route`, `visible`, `focused`, `viewport_width/height`, `frame_seq`, `page_state_debug`)
- **On-Demand Screenshot**: `screenshot(window_label=...)` -> valid PNG bytes (`404` / `DevToolsWindowNotFoundError` for unknown window)
- **Commands (`await_frame=True`)**: `router_*`, `theme_set`, `set_style_override`, `clear_style_override`, `select_element`, `hover_element`, `toggle_layout_explain`, `clear_logs`, `anim_*`, `chart_*`, `record_*`, `inject_input`, `focus_window`, `close_window`, `focus_input`, `click_node`, `type_into`

Native engines (`iced`, `gpui`) serve this protocol over loopback HTTP/WS (`DevToolsServer`).
Web WASM (`draki-web-core` with feature `devtools`) exposes the exact same JSON protocol via
`window.__drakiDevTools` backed by `draki_devtools::DevToolsHub`.

## Commands

```bash
cd tests/bdd
just venv                             # Bootstrap .venv (Python >= 3.11) + Playwright Chromium
just lint                             # Run unittest + ruff check
just list-scenarios                   # List all scenario locations
just test-devtools --native           # Run cross-backend DevTools consistency suite (iced, gpui, web)
just test-multi-window --native       # Run multi-window DevTools suite (iced, gpui)
just test-iced --native               # Run Iced showcase + cross-backend DevTools scenarios
just test-gpui --native               # Run GPUI showcase + cross-backend DevTools scenarios
just test-web                         # Run Web WASM showcase + cross-backend DevTools scenarios
just test --native                    # Run all live E2E suites across iced, gpui, and web
```
