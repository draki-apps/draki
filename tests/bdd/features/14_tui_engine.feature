@headless @tui
Feature: TUI Rendering Engine Plugin (Ratatui + Crossterm)
  As a Draki developer
  I want an external TUI rendering engine plugin (`@draki/tui-core` + `draki-tui-core`)
  So that Draki TSX applications compile to native terminal UIs with Ratatui, keyboard focus, routing, plugins, and headless testability

  @ts
  Scenario: Compile TSX application with @draki/tui-core target plugin
    Given a Draki TSX App Router tree using core primitives, useUiState, batch, draki_ops, and TUI primitives
    When I emit Rust code with `tui()` from "@draki/tui-core"
    Then the target produces a formatted Rust module targeting `draki_tui_core`, `draki_runtime`, and `draki_ops`
    And the generated module exposes `App`, `AppBuilder`, `AppMessage`, `Route`, `App::builder()`, `App::run()`, and `App::test_driver()`
    And the generated Rust code compiles cleanly without warnings

  @rust
  Scenario: Render layouts, borders, text, and controls headlessly with TestBackend
    Given a TUI application rendered via `TuiTestDriver` at 80x24
    When the frame renders containers, columns, rows, borders, text, rich text, table, markdown, and charts
    Then `buffer_text()` contains the rendered box borders, headings, labels, table headers, and rows without requiring a real TTY

  @rust
  Scenario: Cycle focus with Tab and Shift+Tab and activate buttons updating state and batch()
    Given a TUI screen with focusable buttons wired to `useUiState` and `batch()` updates
    When I send `Tab` to focus the action button and press `Enter`
    Then the button activates and applies the batched state mutations atomically
    And pressing `Shift+Tab` moves focus backward cleanly through the focus ring

  @rust
  Scenario: Edit focused Input and TextEditor without triggering quit shortcut
    Given a TUI screen with an editable `<Input>` and a submit handler
    When I focus the input, type "query", press `Backspace`, type "!" and press `Enter`
    Then the input value updates to "quer!" even though the character "q" was typed
    And pressing `Enter` dispatches the input's `onSubmit` handler
    And pressing `q` after blurring focus or pressing `Ctrl+C` exits cleanly

  @rust
  Scenario: Navigate App Router routes via Link, Back, Forward, dynamic params, and parallel slots
    Given a routed TUI application with home `/`, dynamic `/items/[id]`, nested layout, and `@sidebar` slot
    When I activate `<Link href="/items/42">`
    Then the router transitions to `/items/42` with `params.id == "42"` and updates the layout and slot views
    When I activate `<Link back>` and then `<Link forward>`
    Then the router restores `/` and moves forward to `/items/42`

  @rust
  Scenario: Render Modal overlay with Clear and opaque hit barrier
    Given a `<Stack>` containing a base view and a `<Modal open={showModal} onClose={close}>`
    When `showModal` becomes true and the frame renders
    Then the modal card renders centered over a cleared region so base text does not bleed through
    And clicking inside the modal card does not dismiss the modal
    And clicking the backdrop outside the card dispatches `onClose`

  @rust
  Scenario: Toggle theme with useTheme and update dark and data-* styles
    Given a TUI view using `useTheme()` with `dark:` and `data-*` conditional styles
    When the user activates the theme toggle button
    Then `theme_mode` toggles between Dark and Light and `SystemEvent::ThemeChanged` is emitted to registered plugins

  @rust @ts
  Scenario: Render TUI-specific primitives TuiBox, TuiList, TuiGauge, TuiSparkline, and TuiStatusBar
    Given a screen composed of `<TuiBox>`, `<TuiList>`, `<TuiGauge>`, `<TuiSparkline>`, and `<TuiStatusBar>`
    When rendered in `TuiTestDriver`
    Then the buffer displays the titled border box, selectable list items with highlight symbol, labeled gauge ratio, sparkline blocks, and three-column status bar
    And pressing `Down` on the focused `TuiList` advances the selection

  @rust
  Scenario: Restore terminal cleanly via RAII TerminalGuard even on panic
    Given a `RawModeGuard` entering raw mode, alternate screen, mouse capture, and hidden cursor
    When the guard drops normally or unwinds during a panic
    Then cursor visibility, mouse capture, alternate screen, and raw mode are restored in exact reverse order exactly once

  @rust
  Scenario: Integrate AppLifecycle plugins, TuiEventListener, and host AppCommand dispatch
    Given a `TuiAppBuilder` with a `DrakiPlugin`, `TuiEventListener`, and `AppHandle`
    When a host `AppCommand` or `pluginEffect` is dispatched through `TuiTestDriver`
    Then lifecycle boot/event/shutdown hooks and plugin result callbacks execute cleanly without deadlocks
