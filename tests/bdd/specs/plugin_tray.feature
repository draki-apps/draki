@bdd @headless @plugin @tray
Feature: System Tray Plugin
  As a Draki desktop developer
  I want validated system tray icons and menus with deterministic event delivery and RAII teardown
  So that tray interactions reach listeners safely and never outlive native handles

  @rust
  Scenario: TrayConfig validates tray ID, nested menu IDs, submenu labels, and RGBA icons
    Then TrayConfig rejects blank tray IDs with EmptyTrayId
    And TrayConfig rejects blank menu item IDs with EmptyMenuItemId
    And TrayConfig rejects duplicate menu item IDs across nested submenus with DuplicateMenuItemId "quit"
    And TrayConfig rejects empty submenu labels with EmptySubmenuLabel
    And TrayIconData rejects invalid and overflowing icon dimensions:
      | width      | height     | byte_len | expected_error        |
      | 0          | 4          | 0        | InvalidIconDimensions |
      | 4          | 0          | 0        | InvalidIconDimensions |
      | 2          | 2          | 12       | InvalidIconDimensions |
      | 2          | 2          | 20       | InvalidIconDimensions |
      | 4294967295 | 4294967295 | 0        | IconDimensionsOverflow |
    And a valid nested TrayConfig collects menu item IDs "open,capture"

  @rust
  Scenario: Event pump delivers all tray interactions to listener and AppHandle with strict RAII teardown order
    Given a mock tray backend with ChannelTrayEventSource and valid config "app-tray"
    When the tray lifecycle boots on engine "Iced" and target "Macos"
    And the tray emits events:
      | kind              | menu_id |
      | left_click        |         |
      | right_click       |         |
      | double_click      |         |
      | menu_item_clicked | show    |
    Then both TrayEventListener and AppHandle receive all 4 tray events in order
    When the tray lifecycle is dropped
    Then teardown stops the event pump strictly before dropping TrayInstance

  @rust
  Scenario: Direct TrayPlugin drop stops the event pump before dropping TrayInstance
    Given a mock tray backend with ChannelTrayEventSource and valid config "direct-tray"
    When TrayPlugin is booted directly and dropped without explicit shutdown
    Then teardown stops the event pump strictly before dropping TrayInstance

  @rust
  Scenario: Backend initialization failure propagates cleanly on boot
    Given a failing mock tray backend with message "status bar unavailable"
    When the tray lifecycle attempts to boot on engine "Iced" and target "Linux"
    Then boot fails with InitFailed containing "status bar unavailable"

  @rust
  Scenario: TrayPlugin enforces NATIVE_GUI_ENGINES and DESKTOP_TARGETS
    Then TrayPlugin accepts native desktop GUI engines "Iced" and "Gpui"
    And TrayPlugin rejects target "Wasm" with UnsupportedPlatform
    And TrayPlugin rejects engine "Web" with UnsupportedEngine
    And TrayPlugin rejects engine "Tui" with UnsupportedEngine
