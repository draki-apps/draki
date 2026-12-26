@showcase @iced @gpui
Feature: Native OS Plugins (Clipboard and Desktop Notifications)

  Scenario: Native clipboard write/read and desktop notification plugin work end-to-end
    Given the showcase application is running
    When I click "nav-plugins"
    Then the current route should be "/plugins"
    And "plugin-pasted-text" should have text "(empty)"
    And "plugin-notify-count" should have text "Sent: 0"
    When I write "sentinel-before-copy" to the system clipboard
    And I click "plugin-copy-btn"
    Then the system clipboard should equal "draki-clipboard-ok"
    When I write "external-clipboard-payload" to the system clipboard
    And I click "plugin-paste-btn"
    Then "plugin-pasted-text" should have text "external-clipboard-payload"
    When I click "plugin-notify-btn"
    Then "plugin-notify-count" should have text "Sent: 1"
    And a desktop notification with summary "Draki Showcase Alert" should be recorded
