@showcase @iced @gpui
Feature: Overlays, Segmented Tabs, Modal Dialog, Tooltip, RichText, and ScrollArea

  Scenario: Segmented tabs switch panels and native modal dialog confirms and closes
    Given the showcase application is running
    When I click "nav-overlays"
    Then the current route should be "/overlays"
    And "tab-panel-title" should have text "General Settings Panel"
    When I click "tab-security"
    Then "tab-panel-title" should have text "Security & Passkeys Panel"
    When I click "tab-billing"
    Then "tab-panel-title" should have text "Billing & Usage Panel"
    When I record the y position of item 0 of "scroll-item"
    And I click "open-modal-btn"
    Then "modal-body-text" should be visible
    And "modal-confirm-btn" should be visible
    When I scroll down 5 ticks on "modal-body-text"
    Then item 0 of "scroll-item" should not have scrolled
    And "modal-confirm-btn" should be visible
    When I click "modal-confirm-btn"
    Then "modal-confirm-btn" should not be visible
    And "modal-confirm-count" should have text "Confirmed: 1"
    And item 0 of "scroll-item" should not have scrolled
    When I click "open-modal-btn"
    Then "modal-cancel-btn" should be visible
    When I click "modal-cancel-btn"
    Then "modal-cancel-btn" should not be visible
    And "modal-confirm-count" should have text "Confirmed: 1"

  Scenario: RichText, QR code, tooltip hover, and bounded ScrollArea render cleanly
    Given the showcase application is running
    When I click "nav-overlays"
    Then "showcase-richtext" should be visible
    And "showcase-qr" should be visible
    And "scroll-list" should be visible
    When I hover "tooltip-trigger"
    And I record the y position of item 0 of "scroll-item"
    And I scroll down 5 ticks on "scroll-list"
    Then item 0 of "scroll-item" should have scrolled upward
