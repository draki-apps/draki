@headless @iced @gpui @tui @web
Feature: Native MenuBar & ContextMenu Plugin
  As a Draki application developer
  I want to define declarative application menu bars and right-click context menus via an external plugin
  So that desktop, terminal, and web apps get native or web menus, strict shortcut validation, dynamic state updates, and clean RAII teardown across engines

  @ts
  Scenario: Define and validate a declarative menu bar with nested submenus, check items, predefined items, and separators
    Given a menu bar containing a "File" submenu with "Save" ("CmdOrCtrl+S"), a "Word Wrap" check item, a separator, and a predefined "Quit" item
    And a context menu "editor-context" with a "Format Document" action ("Ctrl+Shift+P")
    When the menu configuration is validated and serialized
    Then validation succeeds and produces wire-compatible JSON for draki-plugin-menu
    And duplicate item IDs across the menu bar, nested submenus, or context menus are rejected
    And empty IDs or blank labels are rejected with typed validation errors

  @rust @ts
  Scenario: Parse and validate cross-platform keyboard accelerators
    Given menu accelerator definitions "CmdOrCtrl+S", "Ctrl+Shift+P", "Alt+F4", "Meta+K", and "F12"
    When accelerators are parsed for macOS, Linux, and Windows targets
    Then "CmdOrCtrl+S" resolves to "Meta+S" on macOS and "Ctrl+S" on Linux and Windows
    And malformed inputs with duplicate modifiers, modifier-after-key, empty tokens, or unknown keys are rejected

  @ts
  Scenario: Right-click ContextMenu and cross-engine MenuBar lower cleanly into standard Draki IR
    Given a TSX page using <MenuBar config={...} onItemClick={...} /> and <ContextMenu menuId="editor-context">
    When the page is evaluated and lowered via @draki/core
    Then <ContextMenu> lowers to a <MouseArea> carrying the "menu-context" debug attribute and on_right_press bound to plugin_effect("menu", "popup", ["editor-context"])
    And <MenuBar> lowers purely into standard <Container>, <Row>, <Button>, and <Text> IR nodes compatible with Iced, GPUI, and TUI

  @rust
  Scenario: Mutate menu item enabled, checked, and label state dynamically at runtime
    Given a booted MenuPlugin using InMemoryMenuBackend with item "file.save" and check item "view.wrap"
    When set_enabled("file.save", false), set_checked("view.wrap", true), and set_label("file.save", "Save Changes") are dispatched via SystemEvent::Plugin
    Then "file.save" becomes disabled with label "Save Changes" and ignores subsequent click triggers
    And "view.wrap" reflects checked state true
    And calling set_checked on a non-checkable action item emits a structured menu "error" plugin event

  @rust
  Scenario: Propagate menu click, check toggle, and context menu popup events to listener and AppHandle
    Given a booted MenuPlugin with a registered MenuEventListener on AppLifecycle
    When action item "file.save" is triggered, check item "view.wrap" is toggled, and context menu "editor-context" is popped up at (120.5, 240.0)
    Then both the MenuEventListener and AppHandle command receiver receive ItemClicked, CheckToggled, and ContextMenuOpened events in order

  @rust
  Scenario: Support Web/WASM menu backend inline draining and guarantee RAII desktop teardown ordering
    Given a MenuPlugin registered on a Web engine and WASM target platform with WebMenuBackend
    When a keyboard accelerator and plugin command are dispatched on the web menu
    Then the web menu drains events inline without a background thread and matches keyboard shortcuts
    When a booted desktop MenuPlugin is dropped or shut down
    Then the bounded background event pump stops completely before the underlying menu handle is released
