@bdd @headless @plugin @global-hotkey
Feature: Global Hotkey Plugin
  As a Draki desktop and web developer
  I want validated global shortcut registration with transactional rollback, clean event delivery, and deterministic teardown
  So that shortcuts behave predictably across OS backends and web runtimes

  @rust
  Scenario: Staged registration validates IDs, duplicate IDs, and conflicting shortcuts
    Given a GlobalHotkeyPlugin backed by a mock hotkey backend
    Then staging hotkey id "   " with "Shift+A" fails with InvalidShortcut
    And staging hotkey id "blank" with "   " fails with EmptyShortcut
    When I stage hotkey id "capture" with "Ctrl+Shift+S" for target "Linux"
    Then staging duplicate hotkey id "capture" with "Ctrl+Shift+K" fails with DuplicateShortcut
    And staging conflicting shortcut id "alias" with "Control+Shift+S" fails with DuplicateShortcut

  @rust
  Scenario: Transactional on_boot rolls back previously registered hotkeys in reverse order on partial failure
    Given a mock hotkey backend configured to fail on key "KeyC"
    When I stage hotkeys for target "Linux":
      | id     | shortcut |
      | first  | Ctrl+A   |
      | second | Ctrl+B   |
      | third  | Ctrl+C   |
    And I attempt to boot GlobalHotkeyPlugin on engine "Iced" and target "Linux"
    Then hotkey boot fails with InitFailed
    And the mock backend rolled back the 2 registered hotkeys in reverse order

  @rust
  Scenario: ChannelHotkeyEventSource delivers Pressed and Released events and tears down pump before unregistering in reverse order
    Given a GlobalHotkeyPlugin backed by a mock hotkey backend
    When I stage hotkeys for target "Macos":
      | id         | shortcut    |
      | screenshot | Cmd+Shift+S |
      | refresh    | Alt+F5      |
    And I boot GlobalHotkeyPlugin on engine "Gpui" and target "Macos"
    And raw hotkey events arrive including an unknown native ID:
      | target     | state    |
      | unknown    | pressed  |
      | screenshot | pressed  |
      | refresh    | released |
    Then both HotkeyListener and AppHandle receive 2 triggered HotkeyEvents in order
    When the hotkey lifecycle is dropped
    Then teardown stopped the hotkey pump strictly before unregistering hotkeys in reverse order

  @rust
  Scenario: unregister_by_id preserves registry on backend failure and supports retry
    Given a GlobalHotkeyPlugin backed by a mock hotkey backend
    When I stage hotkeys for target "Linux":
      | id    | shortcut |
      | alpha | Ctrl+A   |
    Then unregister_by_id "missing" fails with NotRegistered
    When I boot GlobalHotkeyPlugin directly on engine "Iced" and target "Linux"
    And the mock backend is set to fail unregister for "alpha"
    Then unregister_by_id "alpha" fails with RegistrationFailed while keeping the registry intact
    When the mock backend unregister failure is cleared
    Then unregister_by_id "alpha" succeeds and subsequent unregister fails with NotRegistered
    And re-staging "alpha" with "Ctrl+A" succeeds without double-unregister on shutdown

  @rust
  Scenario: WebHotkeyBackend dispatches shortcuts inline on TargetPlatform::Wasm without spawning a pump thread
    Given a GlobalHotkeyPlugin backed by WebHotkeyBackend
    When I stage hotkeys for target "Wasm":
      | id      | shortcut     |
      | save    | Ctrl+Shift+S |
      | palette | Meta+K       |
    And I boot GlobalHotkeyPlugin directly on engine "Gpui" and target "Wasm"
    Then the hotkey plugin has no active OS pump thread
    When WebHotkeyBackend dispatches key "KeyS" with ctrl=true alt=false shift=true meta=false
    Then inline dispatch_raw_event notifies HotkeyListener and AppHandle with hotkey "save"
    When the direct hotkey plugin shuts down
    Then WebHotkeyBackend has 0 registered shortcuts remaining

  @rust
  Scenario: GlobalHotkeyPlugin enforces GUI_ENGINES on web and NATIVE_GUI_ENGINES on native backends
    Then GlobalHotkeyPlugin accepts engines "Iced" and "Gpui" across desktop and Wasm and rejects Wasm on native backends
