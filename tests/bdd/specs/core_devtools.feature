@headless
Feature: DevTools Hub, Trace Recorder, Compositor, Embedded Server, and Manifest Collector
  As a Draki developer and QA engineer
  I want live inspection snapshots, bounded telemetry, trace recording with retain policies, pointer compositing, and deterministic TSX debug manifests
  So that native apps are debuggable and testable end-to-end without flaky ports or leaks

  @devtools-rs
  Scenario: DevToolsHub updates router, theme, debug state, and atomic live node snapshots
    Given a fresh DevToolsHub for engine "gpui" and app "DevTools BDD"
    When router state, theme state, debug strings, and staged live node bounds are committed
    Then snapshot() reflects updated router, theme, and debug strings while live_nodes() exposes committed finite node bounds with incremented frame_seq

  @devtools-rs
  Scenario: DevToolsHub maintains a 300-entry action ring buffer with avg, p95, and max latency metrics
    Given a fresh DevToolsHub
    When 320 action entries with deterministic durations are recorded
    Then the ring buffer retains only the latest 300 entries starting at seq 21
    And PerfSummary computes exact total_actions, avg_us, p95_us, and max_us and ClearLogs resets all counters

  @devtools-rs
  Scenario: DevToolsHub bounds its host command channel to 256 entries without blocking producers
    Given a fresh DevToolsHub
    When 300 commands are applied without draining
    Then apply_command never blocks and drain_commands returns exactly 256 buffered commands

  @devtools-rs
  Scenario: StyleOverride merges, clamps, clears empty color strings, rejects non-finite numbers, and parses hex RGBA
    Given an empty StyleOverride and hex color inputs
    When valid fields, non-finite numbers, out-of-range clamps, and blank color strings are merged
    Then non-finite inputs are ignored, geometry clamps >= 0, opacity clamps to [0.0, 1.0], blank colors clear fields, and parse_hex_rgba handles 3/4/6/8-digit hex

  @devtools-rs
  Scenario: DrakiTraceBundle saves and loads traces with pointer move throttling, click indexing, and overlay reconstruction
    Given a recording DevToolsHub and an isolated temporary directory
    When rapid pointer moves, sequential pointer clicks, and an RGBA frame are recorded and saved to disk
    Then rapid pointer moves within the throttle window are coalesced, clicks receive sequential click_index values, and DrakiTraceBundle::load_from_path roundtrips with overlay_at_time

  @devtools-rs
  Scenario: TestRecorderGuard enforces Always, Never, and OnFailure retain policies
    Given isolated temporary output directories for Always, Never, OnFailure-pass, OnFailure-marked, and OnFailure-panic runs
    When each TestRecorderGuard records pointer input and finishes or unwinds via panic
    Then Always, OnFailure-marked, and OnFailure-panic persist trace files while Never and OnFailure-pass discard artifacts cleanly

  @devtools-rs
  Scenario: PNG codec and software compositor encode/decode RGBA, downsample images, and draw pointer overlays
    Given a solid RGBA8888 image buffer and a pointer overlay with trail, click ripple, and cursor
    When the buffer is encoded to PNG, decoded back to RGBA, downsampled 2x, and composited with the pointer overlay
    Then PNG roundtrip preserves exact pixels, 2x downsampling averages blocks accurately, and compositing modifies pixels at the cursor and trail

  @devtools-rs
  Scenario: Live DevToolsServer serves HTTP API endpoints on ephemeral port 0 and shuts down cleanly on Drop
    Given a DevToolsHub started on DevToolsServer ephemeral port 0
    When HTTP requests hit GET /api/health, GET /api/snapshot, POST /api/command, GET /api/nodes, and GET /api/trace
    Then every endpoint returns HTTP 200 with valid JSON reflecting live commands and dropping the server closes the listening port cleanly

  @devtools-ts
  Scenario: assignDebugNodeIds assigns deterministic and idempotent IDs across layouts, pages, and parallel slots
    Given an AppIrTree with root layout, home page, and parallel inspector slot with fallback
    When assignDebugNodeIds runs twice on the tree
    Then deterministic IDs are assigned across all scopes and repeat execution leaves every ID unchanged

  @devtools-ts
  Scenario: collectDevToolsManifest extracts routes, layouts, slots, elements, motions, lotties, charts, and CSS animations
    Given an AppIrTree containing nested components, Motion, Lottie, Chart, Svg animations, Show branches, Table, PaneGrid, and duplicate slot names
    When collectDevToolsManifest runs on the tree
    Then the JSON-serializable manifest captures routes, layouts, disambiguated parallel slots, elements, motions, lotties, charts, and CSS animations accurately

  @devtools-ts
  Scenario: Debug metadata captures nested component stacks, displayName, anonymous fallback, throw unwinding, and JSX source locations
    Given nested named, displayName-annotated, anonymous, and throwing JSX components plus explicit jsxDEV source locations
    When components are evaluated and lowered to IR
    Then component stacks unwind cleanly after throws, record exact nesting with Anonymous fallback, and preserve explicit and stack-derived source locations

  @devtools-ts
  Scenario: draki.json devtools configuration parses defaults, explicit booleans, rejects invalid values, and honors --devtools CLI flag
    Given temporary draki.json configs and a probe build target
    When parseDrakiJson parses default, explicit false/true, and invalid devtools configs and runRunner executes with and without --devtools
    Then default devtools is false, explicit booleans are preserved, non-boolean values throw StaticEvalError, and --devtools overrides devtools to true
