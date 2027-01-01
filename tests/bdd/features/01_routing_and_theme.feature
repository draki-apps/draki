@showcase @iced @gpui
Feature: App Router, Collapsible Sidebar, Parallel Slot, and Theme Switching

  Scenario: App boots on Overview with parallel inspector slot and toggles theme
    Given the showcase application is running
    Then the current route should be "/"
    And "overview-heading" should have text "Draki Full-Feature Showcase"
    And "current-route-badge" should have text "/"
    And "inspector-slot-label" should have text "Home Inspector Slot"
    And the current theme should be "light"
    And "theme-badge" should have text "light"
    When I click "theme-toggle-btn"
    Then the current theme should be "dark"
    And "theme-badge" should have text "dark"
    When I click "toggle-inspector-btn"
    Then "parallel-inspector" should not be visible
    When I click "toggle-inspector-btn"
    Then "parallel-inspector" should be visible
    And "inspector-slot-label" should have text "Home Inspector Slot"
    And the DevTools recorder should have captured frames

  Scenario: Sidebar collapses and expands with smooth Collapsible animation
    Given the showcase application is running
    When I record the width of "sidebar-panel"
    And I click "toggle-sidebar-btn"
    Then the width of "sidebar-panel" should be smaller than recorded
    And "sidebar-collapsed-badge" should be visible
    When I wait for the layout to stabilize
    And I record the width of "sidebar-panel"
    And I click "toggle-sidebar-btn"
    Then the width of "sidebar-panel" should be larger than recorded
    And "sidebar-collapsed-badge" should not be visible
    And "nav-forms" should be visible
    When I wait for the layout to stabilize

  Scenario: Dynamic route params, query strings, and DevTools history navigation work
    Given the showcase application is running
    When I click "nav-items"
    Then the current route should be "/items/alpha"
    And "dynamic-item-id" should have text "ID: alpha"
    And "dynamic-item-query" should have text "Tab: details"
    And "inspector-slot-label" should have text "Default Inspector Slot"
    When I click "link-item-beta"
    Then the current route should be "/items/beta"
    And "dynamic-item-id" should have text "ID: beta"
    And "dynamic-item-query" should have text "Tab: metrics"
    When I click "link-item-gamma"
    Then the current route should be "/items/gamma"
    And "dynamic-item-id" should have text "ID: gamma"
    And "dynamic-item-query" should have text "Tab: logs"
    When I send DevTools router back
    Then the current route should be "/items/beta"
    And "dynamic-item-id" should have text "ID: beta"
    When I send DevTools router forward
    Then the current route should be "/items/gamma"
    And "dynamic-item-id" should have text "ID: gamma"
