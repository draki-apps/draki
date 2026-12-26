@headless @plugin @window
Feature: Window State Persistence, Controller Commands, and Vibrancy
  As a Draki application developer
  I want reliable window geometry restoration, validated controller commands, and safe vibrancy fallback
  So that desktop and web GUI apps preserve user layout without corrupting state

  Scenario: Restore saved window state on boot from an in-memory store
    Given an in-memory window state store seeded with:
      | width  | height | x   | y   | maximized | always_on_top | decorations | vibrancy |
      | 1440.0 | 900.0  | 80  | 40  | true      | true          | false       | none     |
    When a window plugin boots on engine "Iced" and target "Macos"
    Then the runtime receives window commands in exact order:
      | command            | detail       |
      | SetSize            | 1440x900     |
      | SetPosition        | 80,40        |
      | SetDecorations     | false        |
      | SetAlwaysOnTop     | true         |
      | SetMaximized       | true         |

  Scenario: Persist window state atomically via FileWindowStateStore without stray temp files
    Given a fresh temporary file window state store
    When I save a valid window state of size 1280x720 at position -120,-40 with vibrancy "hud-window"
    And I attempt to save an invalid window state with NaN width
    Then the last window operation fails with error variant "InvalidDimensions"
    And reloading the file window state store returns size 1280x720 at position -120,-40 with vibrancy "hud-window"
    When I save a valid window state of size 1920x1080 at position 0,24 with vibrancy "blur"
    Then reloading the file window state store returns size 1920x1080 at position 0,24 with vibrancy "blur"
    And the store directory contains only the file "window-state.json"
    When a window plugin backed by the file store boots on engine "Iced" and target "Linux"
    Then the tracker snapshot has size 1920x1080
    When the live tracker updates size to 1680x1050
    And the host is dropped without calling shutdown
    Then reloading the file window state store returns size 1680x1050 at position 0,24 with vibrancy "blur"

  Scenario: Persist and restore window state through WebWindowStateStore on Web engine
    Given a web window state store for app id "dev.draki.web-studio"
    Then the web store key equals "draki:window:dev.draki.web-studio"
    When I save a valid window state of size 1366x768 at position 12,24 with vibrancy "none" to the web store
    And a window plugin backed by the web store boots on engine "Web" and target "Wasm"
    Then the tracker snapshot has size 1366x768
    When the live tracker updates size to 1600x900
    And the host shuts down
    Then reloading the web store returns size 1600x900
    And applying web window title "Draki Studio" succeeds

  Scenario: Dispatch validated commands and tray transitions via WindowController
    Given a headless host with command capacity 16 and a WindowController
    When I dispatch the following WindowController commands:
      | action            | arg        |
      | set_title         | Workspace  |
      | set_size          | 1024x768   |
      | set_position      | 100,50     |
      | minimize          |            |
      | unminimize        |            |
      | maximize          |            |
      | unmaximize        |            |
      | focus             |            |
      | hide_to_tray      |            |
      | restore_from_tray |            |
    Then the runtime receives window commands in exact order:
      | command        | detail    |
      | SetTitle       | Workspace |
      | SetSize        | 1024x768  |
      | SetPosition    | 100,50    |
      | SetMinimized   | true      |
      | SetMinimized   | false     |
      | SetMaximized   | true      |
      | SetMaximized   | false     |
      | Focus          |           |
      | SetVisible     | false     |
      | SetVisible     | true      |
      | SetMinimized   | false     |
      | Focus          |           |
    When I invoke WindowController set_size with 0.0 and 500.0
    Then the last window operation fails with error variant "InvalidDimensions"
    When I invoke WindowController set_position with NaN and 10.0
    Then the last window operation fails with error variant "InvalidPosition"

  Scenario: Reject invalid tracker dimensions, positions, and unsafe application identifiers
    Given a live WindowStateTracker initialized with size 1000x700
    When I update the tracker with invalid geometry cases:
      | case                | expected_error     |
      | zero_width          | InvalidDimensions  |
      | negative_height     | InvalidDimensions  |
      | nan_width           | InvalidDimensions  |
      | inf_position        | InvalidPosition    |
      | incomplete_x_only   | IncompletePosition |
      | incomplete_y_only   | IncompletePosition |
    Then every invalid tracker update is rejected and snapshot stays 1000x700
    When I validate unsafe application ids for file and web stores:
      | app_id    |
      | empty     |
      | spaces    |
      | dotdot    |
      | traversal |
      | slash     |
      | backslash |
      | colon     |
      | pipe_char |
      | nul_char  |
    Then every unsafe application id is rejected with "InvalidAppId"

  Scenario: Handle vibrancy degradation in non-strict mode versus failure in strict mode
    Given an in-memory window state store seeded with:
      | width  | height | x  | y  | maximized | always_on_top | decorations | vibrancy |
      | 1280.0 | 820.0  |    |    | false     | false         | true        | sidebar  |
    When a window plugin with strict vibrancy "false" boots on engine "Iced" and target "Macos"
    And the host notifies headless window "main" is ready
    Then window ready succeeds and emits plugin event "window" / "vibrancy_unavailable" containing "no native handle"

  Scenario: Fail window ready under strict vibrancy when native handle is absent
    Given an in-memory window state store seeded with:
      | width  | height | x  | y  | maximized | always_on_top | decorations | vibrancy |
      | 1280.0 | 820.0  |    |    | false     | false         | true        | mica     |
    When a window plugin with strict vibrancy "true" boots on engine "Gpui" and target "Windows"
    And the host notifies headless window "main" is ready
    Then window ready fails with plugin error "OperationFailed" containing "no native handle"

  Scenario: Allow VibrancyEffect None silently even when strict vibrancy is enabled
    Given an in-memory window state store seeded with:
      | width  | height | x  | y  | maximized | always_on_top | decorations | vibrancy |
      | 1280.0 | 820.0  |    |    | false     | false         | true        | none     |
    When a window plugin with strict vibrancy "true" boots on engine "Gpui" and target "Linux"
    And the host notifies headless window "main" is ready
    Then window ready succeeds and emits no plugin events

  Scenario: Persist idempotently across shutdown and RAII Drop, and skip saving when boot fails
    Given a counting window state store
    When a window plugin backed by the counting store boots on engine "Gpui" and target "Linux"
    And the live tracker updates size to 1500x920
    And the host shuts down explicitly and is dropped
    Then the counting store recorded exactly 1 save with size 1500x920
    Given a temporary file window state store containing corrupt JSON "{corrupt"
    When a window plugin backed by the corrupt file attempts to boot and is dropped
    Then boot fails with plugin error "InitFailed"
    And the corrupt file still contains "{corrupt"

  Scenario Outline: Enforce GUI_ENGINES compatibility for WindowPlugin
    When I register WindowPlugin on engine "<engine>" and target "<target>"
    Then plugin registration result is "<outcome>"

    Examples:
      | engine | target  | outcome           |
      | Iced   | Macos   | ok                |
      | Gpui   | Linux   | ok                |
      | Web    | Wasm    | ok                |
      | Tui    | Linux   | UnsupportedEngine |
