@headless @iced @gpui
Feature: Cross-Engine In-App Keyboard Shortcuts
  As a Draki application developer
  I want declarative compile-time in-app keyboard shortcuts (`useShortcut` and `useShortcuts`)
  So that Iced and GPUI applications get platform-portable `CmdOrCtrl` resolution, input focus protection, reactive `when` guards, LIFO precedence, and scoped dispatch without manual event-loop boilerplate

  @runtime @codegen
  Scenario: Platform-portable CmdOrCtrl resolves to Meta on macOS and Ctrl on Linux and Windows
    Given a declarative shortcut "CmdOrCtrl+Shift+K"
    When resolved for target platforms:
      | platform | expected     |
      | macos    | Meta+Shift+K |
      | linux    | Ctrl+Shift+K |
      | windows  | Ctrl+Shift+K |
    Then the TypeScript IR keeps cmd_or_ctrl unresolved for target-portable codegen
    And Rust ShortcutBinding resolves each target platform identically to Shortcut::parse_for_platform

  @runtime @codegen
  Scenario: Malformed, duplicate, and conflicting shortcut strings are rejected consistently
    Given invalid shortcut strings:
      | input           |
      |                 |
      | Ctrl+Shift      |
      | Ctrl+Control+A  |
      | CmdOrCtrl+Cmd+K |
      | CmdOrCtrl+Ctrl+K |
      | Ctrl+A+B        |
      | Ctrl+A+Shift    |
      | Ctrl++A         |
      | Ctrl+UnknownKey |
    When each shortcut string is parsed
    Then every invalid shortcut fails with a structured parse error in both TypeScript and Rust

  @runtime
  Scenario: Input focus guard and captured widget events block default shortcuts while allowInInput still fires
    Given a runtime shortcut scope with bindings:
      | name        | shortcut    | allow_in_input | repeat | when |
      | open_search | CmdOrCtrl+K | false          | false  | true |
      | quick_save  | CmdOrCtrl+S | true           | false  | true |
      | step_hold   | Alt+M       | false          | true   | true |
    When I press "Ctrl+K" on "linux" with input_focused "true" and captured "false" and repeat "false"
    Then no shortcut triggers
    When I press "Ctrl+K" on "linux" with input_focused "false" and captured "true" and repeat "false"
    Then no shortcut triggers
    When I press "Ctrl+S" on "linux" with input_focused "true" and captured "false" and repeat "false"
    Then shortcut "quick_save" triggers
    When I press "Ctrl+S" on "linux" with input_focused "false" and captured "true" and repeat "false"
    Then shortcut "quick_save" triggers
    When I press "Ctrl+K" on "linux" with input_focused "false" and captured "false" and repeat "false"
    Then shortcut "open_search" triggers
    When I press "Ctrl+K" on "macos" with input_focused "false" and captured "false" and repeat "false"
    Then no shortcut triggers
    When I press "Meta+K" on "macos" with input_focused "false" and captured "false" and repeat "false"
    Then shortcut "open_search" triggers
    When I press "Meta+K" on "windows" with input_focused "false" and captured "false" and repeat "false"
    Then no shortcut triggers
    When I press "Ctrl+K" on "windows" with input_focused "false" and captured "false" and repeat "false"
    Then shortcut "open_search" triggers
    When I press "Alt+M" on "linux" with input_focused "true" and captured "false" and repeat "true"
    Then no shortcut triggers

  @runtime
  Scenario: Key repeat events are ignored by default and fire only when repeat is enabled
    Given a runtime shortcut scope with bindings:
      | name      | shortcut | allow_in_input | repeat | when |
      | step_once | Alt+N    | false          | false  | true |
      | step_hold | Alt+M    | false          | true   | true |
    When I press "Alt+N" on "linux" with input_focused "false" and captured "false" and repeat "true"
    Then no shortcut triggers
    When I press "Alt+N" on "linux" with input_focused "false" and captured "false" and repeat "false"
    Then shortcut "step_once" triggers
    When I press "Alt+M" on "linux" with input_focused "false" and captured "false" and repeat "true"
    Then shortcut "step_hold" triggers

  @runtime
  Scenario: Reactive when guards and LIFO registration order resolve overlapping Escape shortcuts
    Given a runtime shortcut scope with bindings:
      | name        | shortcut | allow_in_input | repeat | when  |
      | clear_query | Escape   | false          | false  | true  |
      | close_modal | Escape   | true           | false  | true  |
    When I press "Escape" on "macos" with input_focused "false" and captured "false" and repeat "false"
    Then shortcut "close_modal" triggers
    When binding "close_modal" condition becomes "false"
    And I press "Escape" on "macos" with input_focused "false" and captured "false" and repeat "false"
    Then shortcut "clear_query" triggers
    When binding "clear_query" condition becomes "false"
    And I press "Escape" on "macos" with input_focused "false" and captured "false" and repeat "false"
    Then no shortcut triggers

  @gpui-adapter
  Scenario: GPUI keystroke adapter maps modifiers, shifted symbols, navigation keys, and ignores dead keys, IME composition, and bare modifiers
    Given GPUI keystroke adapter test cases:
      | key        | key_char | control | shift | alt   | platform | expected_shortcut |
      | k          |          | true    | true  | false | false    | Ctrl+Shift+K      |
      | p          |          | false   | false | true  | true     | Meta+Alt+P        |
      | ?          | ?        | false   | false | false | false    | Shift+/           |
      | ?          |          | false   | false | false | true     | Meta+Shift+/      |
      | ?          | ?        | false   | true  | false | false    | Shift+/           |
      | /          | /        | false   | false | false | false    | /                 |
      | enter      |          | false   | false | false | false    | Enter             |
      | tab        |          | false   | true  | false | false    | Shift+Tab         |
      | p          | π        | false   | false | true  | false    | Alt+P             |
      | k          | K        | false   | true  | false | false    | Shift+K           |
      | left       |          | false   | false | true  | false    | Alt+ArrowLeft     |
      | dead       | /        | true    | false | false | false    | NONE              |
      | dead       | !        | false   | true  | false | false    | NONE              |
      | dead_grave | `        | false   | false | false | false    | NONE              |
      | dead_acute | ´        | true    | false | false | false    | NONE              |
      | dead_tilde | ~        | false   | true  | false | false    | NONE              |
      | a          |          | false   | false | false | false    | NONE              |
      | ?          |          | false   | false | false | false    | NONE              |
      | space      |          | false   | false | false | false    | NONE              |
      | shift      |          | false   | true  | false | false    | NONE              |
      | control    |          | true    | false | false | false    | NONE              |
      | function   |          | false   | false | false | false    | NONE              |
    When each GPUI keystroke is converted via keystroke_to_shortcut_event
    Then every keystroke produces the expected Shortcut or None

  @codegen
  Scenario: Dual-engine codegen emits layout, parallel slot, and page shortcut dispatch with focus probes and route actions
    Given a multi-route TSX app with layout, parallel slot, and page shortcuts including route navigation, router clearError, theme toggle, batch actions, and input focus guards
    When Rust code is emitted for both Iced and GPUI
    Then both generated Rust modules pass rustfmt edition 2024 syntax verification
    And both engines dispatch active page shortcuts before active parallel slots and layouts
    And both engines emit LIFO Escape ordering with reactive when guards and route.clearError support
    And Iced emits live focusable::count focus probes routed to ShortcutFocusResolved
    And GPUI emits InputHost begin_frame/end_frame, has_focused_input, intercept_keystrokes, held_shortcut_keys repeat tracking, stop_propagation, and prevent_default

  @codegen
  Scenario: Dual-engine codegen guards unmatched 404 routes and omits shortcut runtime when unused
    Given a multi-route TSX app with shortcuts on active pages and a separate zero-shortcut TSX app
    When Rust code is emitted for both Iced and GPUI
    Then the shortcut-enabled apps guard page shortcut matching with router.current_route::<Route>().is_some()
    And the zero-shortcut apps omit match_shortcut, ShortcutKeyEvent, and intercept_keystrokes completely
