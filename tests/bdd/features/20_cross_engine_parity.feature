@showcase @iced @gpui
Feature: Cross-Engine Widget and Layout Parity

  Scenario: VirtualList initialOffset survives frames, chart empty-space clicks bubble, and Stack Show fallback swaps arms identically
    Given the showcase application is running
    When I click "nav-parity"
    Then the current route should be "/parity"
    And "parity-vlist-offset" should have text "Offset: 360"
    And "parity-vlist-row" should have text "Parity Row 10"
    When I click "parity-frame-advance-btn"
    Then "parity-frame-tick" should have text "Frame tick: 1"
    And "parity-vlist-offset" should have text "Offset: 360"
    And "parity-vlist-row" should have text "Parity Row 10"
    When I click "parity-frame-advance-btn"
    Then "parity-frame-tick" should have text "Frame tick: 2"
    And "parity-vlist-offset" should have text "Offset: 360"
    And "parity-vlist-row" should have text "Parity Row 10"
    And "parity-chart-parent-clicks" should have text "Parent clicks: 0"
    And "parity-chart-point-clicks" should have text "Point clicks: 0"
    When I click "parity-chart"
    Then "parity-chart-parent-clicks" should have text "Parent clicks: 1"
    And "parity-chart-point-clicks" should have text "Point clicks: 0"
    And "parity-stack-base" should be visible
    And "parity-stack-fallback" should be visible
    And "parity-stack-primary" should not be visible
    And "parity-stack-arm" should have text "Overlay: fallback"
    When I click "parity-stack-toggle-btn"
    Then "parity-stack-base" should be visible
    And "parity-stack-primary" should be visible
    And "parity-stack-fallback" should not be visible
    And "parity-stack-arm" should have text "Overlay: primary"
    When I click "parity-stack-toggle-btn"
    Then "parity-stack-base" should be visible
    And "parity-stack-fallback" should be visible
    And "parity-stack-primary" should not be visible
    And "parity-stack-arm" should have text "Overlay: fallback"
