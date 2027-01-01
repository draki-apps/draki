Feature: Core Rendering Engines (Iced, GPUI, and Web)
  As a Draki framework maintainer
  I want verified Rust runtimes and TypeScript codegen targets for Iced, GPUI, and Web
  So that every engine maintains lifecycle correctness, native widget primitives, and rustfmt-valid Rust emission

  @iced-rs
  Scenario: Track multi-window label mappings and idempotent state updates in IcedLifecycleHost
    Given an IcedLifecycleHost with command capacity 3 and a shutdown counter
    When the host boots and registers primary window "main" and secondary window "inspector"
    Then window label and ID mappings resolve bidirectionally for "main" and "inspector"
    And SetTitle and SetDecorations state transitions are idempotent for both windows
    And mark_window_ready fires at most once per window
    And the bounded command queue preserves FIFO order and rejects overflow at capacity 3
    When shutdown is called twice and the host drops
    Then shutdown hooks execute exactly once and system events record Booted and ShuttingDown

  @iced-rs
  Scenario: Translate HostWindowConfig and WindowOpenOptions into Iced window Settings
    When window_settings_from_host converts default, transparent-titlebar, and blurred-frameless configs
    Then default settings use 1280x820 normal decorated resizable non-blurred geometry
    And transparent-titlebar config keeps blur disabled while enabling frameless chrome where supported
    And blurred-frameless config sets transparent, blur, non-decorated, non-resizable, AlwaysOnTop, and min_size
    When window_settings_from_open_options converts a secondary window at position (160, 90)
    Then the resulting Iced Settings position is Specific(160, 90)

  @iced-rs
  Scenario: Dispatch WindowCommand variants through window_command_to_task
    Given an IcedWindowState with tracked primary window "main"
    When window_command_to_task dispatches Open, Target SetTitle, Target SetDecorations, Resize, Position, Visibility, AlwaysOnTop, Focus, Screenshot, and Close commands
    Then the secondary window "preview" is registered with its updated title and toggled decorations
    And repeated SetDecorations with the same value performs no redundant toggle

  @iced-rs-motion
  Scenario: Transform motion poses and FLIP deltas in Iced motion module
    Given an Iced MotionController configured with enter offset and layout delta
    When pose_to_transform computes the Iced 2D affine transform and the controller ticks forward
    Then the animation progresses toward the target pose and settles cleanly

  @iced-rs-chart
  Scenario: Build Iced chart program with debug ID and render chart scene
    Given a line ChartSpec with two points
    When DrakiChartProgram is configured with debug ID "iced-revenue" and rendered into a ChartScene
    Then the program stores debug ID "iced-revenue" and scene_to_svg produces a valid SVG document

  @iced-rs-lottie
  Scenario: Resolve looping and one-shot Lottie frames on timeline
    Given a static DrakiLottieSpec with 4 timeline frames at 10 fps
    When DrakiLottieProgram resolves frames in looping mode and one-shot mode
    Then looping wraps around frame indices while one-shot clamps at the final frame

  @iced-rs-devtools
  Scenario: Map DevTools router, theme, input, and refresh commands in IcedDevTools
    When IcedDevTools maps RouterPush, RouterBack, ThemeSet, InjectInput, and RecordStart commands
    Then every DevToolsCommand translates into the expected IcedDevToolsPoll variant

  @iced-ts
  Scenario: Lower and validate Iced primitives Pin, Float, and VerticalSlider
    Given the Tailwind style plugin is active for Iced tests
    When Pin, Float, and VerticalSlider are lowered into canonical IR
    Then Pin preserves x and y coordinates with its child node
    And Float preserves scale, translate_x, and translate_y with its child node
    And VerticalSlider preserves min, max, value state binding, and on_change contract action
    And integer useUiState bound to VerticalSlider is promoted to float
    And invalid VerticalSlider children, negative Float scale, and disallowed Pin class props throw StaticEvalError

  @iced-ts
  Scenario: Generate rustfmt-valid Iced Rust code for routes, state, batch, ops, theme, and plugins
    Given the Tailwind style plugin is active for Iced tests
    When the iced() target emits a multi-route app with local state, batch, ops, theme variants, and plugins
    Then the generated Iced Rust code contains route enum variants, state updates, clipboard and plugin ops, and dark theme branches
    And the generated Iced Rust code passes rustfmt --edition 2024 validation

  @gpui-rs
  Scenario: Build GPUI WindowConfig and WindowOptions for transparent, opaque, frameless, and positioned windows
    When WindowConfig converts HostWindowConfig and WindowOpenOptions presets
    Then transparent, opaque, frameless, and positioned configs preserve dimensions, min_size, chrome, and traffic light coordinates
    When build_window_options evaluates each WindowConfig against a headless GPUI App context
    Then the resulting GPUI WindowOptions match PopUp vs Normal kind, Blurred vs Opaque background, and TitlebarOptions

  @gpui-rs
  Scenario: Convert theme modes, window appearances, RGBA colors, color interpolation, and images
    When GPUI theme mode and window appearance conversions run across light, dark, and vibrant modes
    Then to_gpui_theme_mode and from_gpui_theme_mode roundtrip cleanly and vibrant appearances map to Light and Dark
    When RGBA color helpers and draki_lerp_color interpolate red to blue with clamping
    Then channel values and alpha match expected RGBA linear interpolation
    And image_from_bytes infers PNG, JPEG, WebP, SVG, and fallback image formats from filenames

  @gpui-rs
  Scenario: Edit headless TextBuffer and parse Markdown blocks
    Given a headless TextBuffer initialized with "Initial draft"
    When the TextBuffer contents are replaced with updated Markdown text
    Then TextBuffer exposes the updated string via text, AsRef, and Display
    When parse_markdown_blocks parses headings, fenced code, blockquotes, lists, dividers, and paragraphs
    Then all expected MarkdownBlock AST variants are emitted in order

  @gpui-rs
  Scenario: Index GPUI DevTools node metadata, normalize loop IDs, map commands, and apply style overrides
    Given a GPUI DevTools manifest with nested elements and dynamic routes
    When GpuiDevTools indexes the manifest and normalizes loop-suffixed node IDs
    Then node metadata resolves in O(1) for direct IDs, bracket/dash/underscore loop suffixes, and dot-separated ID paths
    And extract_manifest_routes builds concrete navigable URLs for dynamic route parameters
    And map_command translates router, theme, and recording commands into GpuiDevToolsAction
    And apply_node_devtools_style and apply_stateful_devtools_style apply overrides, highlight ring, and layout-explain outlines

  @gpui-rs
  Scenario: Map GPUI recorder mouse buttons, keyboard modifiers, and target window selection
    When map_gpui_mouse_button and format_gpui_modifiers evaluate pointer and modifier inputs
    Then mouse buttons map to Left, Right, Middle, and Other and modifiers format in Ctrl, Alt, Shift, Cmd, Fn order
    When select_target_window matches exact, case-insensitive, partial, app-name, zero-dimension, and unmatched candidates
    Then non-zero matching windows win over zero-dimension duplicates, zero-only matches still resolve, and unmatched titles return None

  @gpui-rs-motion
  Scenario: Drive GPUI motion controller transitions across enter and exit phases
    Given a GPUI MotionController with initial, animate, and exit poses
    When the controller ticks through enter and then transitions to exit with unmount_on_exit
    Then the pose settles at animate and unmounts once the exit transition completes

  @gpui-rs-chart
  Scenario: Render GPUI chart scene with dark palette and inspect geometry
    Given a bar ChartSpec with three categories
    When render_chart_scene renders the chart for GPUI in dark mode
    Then the scene contains geometry draw commands and converts cleanly to SVG

  @gpui-ts
  Scenario: Lower and emit all 11 GPUI primitives into valid GPUI Rust
    Given the Tailwind style plugin is active for GPUI tests
    When all 11 GPUI primitives are lowered and emitted via emitGpuiNode
    Then the emitted GPUI Rust includes GpuiGlass, GpuiSurface, GpuiSidebar, GpuiTabBar, GpuiTab, GpuiResizable, GpuiInput, GpuiButton, GpuiBadge, GpuiSwitch, and GpuiMarkdown bindings

  @gpui-ts
  Scenario: Generate rustfmt-valid GPUI Rust code for routes, state, batch, theme, ops, and window config
    Given the Tailwind style plugin is active for GPUI tests
    When the gpui() target emits a multi-route app with local state, batch, theme, ops, plugins, and window config
    Then the generated GPUI Rust code contains route enum variants, window config, state handlers, and theme wiring
    And the generated GPUI Rust code passes rustfmt --edition 2024 validation

  @web-rs
  Scenario: Drive interactive click, input, toggle, slide, select, and keyboard events in WebTestDriver
    Given a mounted WebTestDriver for an interactive counter and form WebApplication
    When click, input, toggle, slide, select, and key_down events are dispatched by test ID
    Then the application state and rendered HTML reflect every interactive update

  @web-rs
  Scenario: Execute WebEffect clipboard, navigation, title, plugin, spawn, and batch effects
    Given a mounted WebTestDriver with a mock Web plugin registered
    When WebEffect Batch runs ClipboardWrite, ClipboardRead, SetTitle, Navigate, PluginEffect, and Spawn
    Then clipboard read receives the written text, document title updates, navigation records the new path, plugin result callback fires, and async spawn resolves via wait_for_async

  @web-rs
  Scenario: Validate plugin engine compatibility, secondary windows, and idempotent shutdown in WebAppBuilder
    When WebAppBuilder registers a desktop-only plugin on EngineKind::Web
    Then build fails with UnsupportedEngine for EngineKind::Web
    When WebAppBuilder uses plugin_if_supported for the desktop-only plugin and registers a Web-compatible plugin
    Then build succeeds, opens and closes a secondary window via AppHandle, and runs shutdown hooks exactly once even when shutdown is called repeatedly

  @web-rs
  Scenario: Manage WebMotionManager enter, exit, and unmount lifecycle and chart SVG rendering
    Given a WebMotionManager with an enter-exit motion spec configured with unmount_on_exit
    When the motion spec evaluates active, ticks to settle, toggles inactive, and ticks through exit
    Then the element transitions from mounted with CSS transform to unmounted after exit completes
    When render_static_chart_svg and render_chart_svg render a ChartSpec
    Then both return valid SVG markup containing svg root and chart geometry

  @web-rs
  Scenario: Parse Markdown to semantic WebNodes and render scoped CSS and XSS-safe HTML5 documents
    When parse_markdown parses headings, fenced Rust code, blockquote, list item, link, and inline styles
    Then the rendered HTML contains semantic h1, pre/code with data-lang, blockquote, li, and anchor tags
    When render_document_html wraps a tree containing hover/focus styles and malicious XSS payloads in title, text, and mount_id
    Then scoped CSS contains :hover and :focus rules and all HTML/script/style-closing injections are escaped

  @web-rs-devtools
  Scenario: Drive WebDevTools snapshots, live nodes, windows, style overrides, layout explain, and high-level commands
    Given a mounted WebTestDriver with DevTools enabled for an interactive WebApplication
    When DevTools commands toggle layout_explain, apply style overrides, click_node, focus_input, and type_into
    Then WebTestDriver exposes matching DevTools snapshot, live nodes, windows, scoped override CSS, and updated UI state

  @web-ts
  Scenario: Lower all 4 Web primitives with ARIA and data attributes and reject invalid props
    Given the Tailwind style plugin is active for Web tests
    When WebHtml, WebCanvas, WebAnchor, and WebPortal are lowered with ARIA, testId, tabIndex, and data-* attributes
    Then all 4 primitives produce canonical IR with semantic attributes and event handlers
    And invalid WebHtml tag names, empty WebAnchor href, negative WebCanvas dimensions, and empty WebPortal targets throw StaticEvalError

  @web-ts
  Scenario: Generate rustfmt-valid Web Rust code for routes, contracts, motion, charts, and plugins
    Given the Tailwind style plugin is active for Web tests
    When the web() target emits a multi-route app with contracts, motion, charts, Web primitives, and plugins
    Then the generated Web Rust code contains WebApplication impl, route handling, motion specs, chart rendering, and plugin calls
    And the generated Web Rust code passes rustfmt --edition 2024 validation
