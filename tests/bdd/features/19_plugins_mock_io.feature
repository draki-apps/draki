@showcase @mock-io @iced @gpui
Feature: Deterministic Cross-Engine OS Plugins via Mock IO Harness

  Scenario: Deterministic Mock IO clipboard, notification, dialog, opener, and screenshot behave identically
    Given the showcase application is running with mock IO seed
      """
      {
        "clipboard": {
          "text": "seeded-clip-token"
        },
        "dialog": {
          "pick_file": ["/mock/workspace/design.md", null],
          "save_file": ["/mock/workspace/out.md"]
        },
        "opener": {
          "existing_paths": ["/mock/workspace/readme.md"]
        }
      }
      """
    When I click "nav-plugins"
    Then the current route should be "/plugins"
    When I click "plugin-paste-btn"
    Then "plugin-pasted-text" should have text "seeded-clip-token"
    And the mock IO journal should record plugin "clipboard" op "read" containing "seeded-clip-token"
    When I click "plugin-copy-btn"
    Then the mock IO journal should record plugin "clipboard" op "write" containing "draki-clipboard-ok"
    When I click "plugin-paste-btn"
    Then "plugin-pasted-text" should have text "draki-clipboard-ok"
    When I click "plugin-notify-btn"
    Then "plugin-notify-count" should have text "Sent: 1"
    And the mock IO journal should record plugin "notification" op "send" containing "Draki Showcase Alert"
    When I click "plugin-dialog-pick-btn"
    Then "plugin-dialog-result" should have text "/mock/workspace/design.md"
    And the mock IO journal should record plugin "dialog" op "pick_file" containing "/mock/workspace/design.md"
    When I click "plugin-dialog-pick-btn"
    Then the mock IO journal should record plugin "dialog" op "pick_file" containing "null"
    And "plugin-dialog-result" should have text "/mock/workspace/design.md"
    When I click "plugin-dialog-save-btn"
    Then "plugin-dialog-save-result" should have text "/mock/workspace/out.md"
    And the mock IO journal should record plugin "dialog" op "save_file" containing "/mock/workspace/out.md"
    When I click "plugin-open-url-btn"
    And I click "plugin-open-path-btn"
    Then "plugin-opener-count" should have text "Opened: 2"
    And the mock IO journal should record plugin "opener" op "open_url" containing "https://draki.dev/docs"
    And the mock IO journal should record plugin "opener" op "open_path" containing "/mock/workspace/readme.md"
    When I click "plugin-screenshot-btn"
    Then "plugin-screenshot-result" should contain text "capture-0001.png"
    And the mock IO journal should record plugin "screenshot" op "capture"

  Scenario: Deterministic Mock IO secret-store, autostart, a11y, tray, hotkey, and deep-link behave identically
    Given the showcase application is running with mock IO seed
      """
      {
        "secret_store": {
          "api_token": "seeded-secret"
        },
        "autostart": {
          "enabled": false
        }
      }
      """
    When I click "nav-plugins"
    Then the current route should be "/plugins"
    And "plugin-hotkey-status" should have text "Hotkey: idle"
    When I click "plugin-secret-get-btn"
    Then "plugin-secret-result" should have text "seeded-secret"
    And the mock IO journal should record plugin "secret_store" op "get"
    And the mock IO journal for plugin "secret_store" op "get" should not contain "seeded-secret"
    When I click "plugin-secret-set-btn"
    Then the mock IO journal should record plugin "secret_store" op "set"
    And the mock IO journal for plugin "secret_store" op "set" should not contain "draki-secret-42"
    When I click "plugin-secret-get-btn"
    Then "plugin-secret-result" should have text "draki-secret-42"
    And the mock IO journal for plugin "secret_store" op "get" should not contain "draki-secret-42"
    When I click "plugin-secret-delete-btn"
    Then "plugin-secret-result" should have text "true"
    And the mock IO journal should record plugin "secret_store" op "delete" containing "true"
    When I click "plugin-secret-get-btn"
    Then "plugin-secret-result" should have text "(not found)"
    And the mock IO journal should record plugin "secret_store" op "get" containing "false"
    When I click "plugin-autostart-enable-btn"
    Then "plugin-autostart-result" should contain text "true"
    And the mock IO journal should record plugin "autostart" op "enable"
    When I click "plugin-autostart-disable-btn"
    Then "plugin-autostart-result" should contain text "false"
    And the mock IO journal should record plugin "autostart" op "disable"
    When I click "plugin-a11y-btn"
    Then "plugin-a11y-count" should have text "Announced: 1"
    And the mock IO journal should record plugin "a11y" op "announce"
    When I click "plugin-tray-tooltip-btn"
    Then the mock IO journal should record plugin "tray" op "set_tooltip" containing "Draki Ready"
    When I click "plugin-hotkey-sim-btn"
    Then "plugin-hotkey-status" should have text "Hotkey: quick-open"
    And the mock IO journal should record plugin "global_hotkey" op "register" containing "Shift+K"
    When I click "plugin-deeplink-sim-btn"
    Then the current route should be "/items/beta"
    And "dynamic-item-id" should have text "ID: beta"
    And "dynamic-item-query" should have text "Tab: metrics"
    And the mock IO journal should record plugin "deep_link" op "opened" containing "draki://items/beta?tab=metrics"
