@showcase
Feature: DevTools Live Inspection, Recording, and Engine-Specific Capabilities

  @iced @gpui
  Scenario: DevTools layout explain, style overrides, animation time scale, and video recording work
    Given the showcase application is running
    When I enable DevTools layout explain
    Then the DevTools snapshot should report layout_explain as true
    When I set DevTools style override on "overview-heading" with bg "#1e293b"
    Then the DevTools snapshot should have style override bg "#1e293b" on "overview-heading"
    When I set DevTools animation time scale to 0.5
    Then the DevTools snapshot should report anim_debug time_scale as 0.5
    When I clear DevTools style overrides
    Then the DevTools snapshot should have no style overrides
    When I reset DevTools animation debug
    Then the DevTools snapshot should report anim_debug time_scale as 1.0
    When I disable DevTools layout explain
    Then the DevTools snapshot should report layout_explain as false
    And the DevTools recorder should have captured frames

  @iced @skip-gpui
  Scenario: Iced native GPU charts render and switch datasets with live DevTools telemetry
    Given the showcase application is running
    When I click "nav-charts"
    Then the current route should be "/charts"
    And "chart-line" should be visible
    And "chart-bar" should be visible
    And "chart-donut" should be visible
    And "chart-dataset-label" should have text "Dataset A"
    And the DevTools snapshot should report at least 3 live chart
    When I click "chart-toggle-btn"
    Then "chart-dataset-label" should have text "Dataset B"
    And "chart-line" should be visible

  @gpui @skip-iced
  Scenario: GPUI Liquid Glass resizable split-pane studio loads and updates Markdown
    Given the showcase application is running
    When I click "nav-charts"
    Then the current route should be "/charts"
    And "gpui-studio-heading" should have text "GPUI Liquid Glass & Resizable Studio"
    And "gpui-studio-split" should be visible
    And "gpui-md-editor" should be visible
    And "gpui-md-preview" should be visible
    And "gpui-studio-mode" should have text "initial"
    And the DevTools snapshot page state should contain "GPUI Liquid Glass Studio"
    When I click "gpui-studio-preset-btn"
    Then "gpui-studio-mode" should have text "alt"
    And the DevTools snapshot page state should contain "Updated GPUI Preview"
    When I click "gpui-studio-reset-btn"
    Then "gpui-studio-mode" should have text "initial"
    And the DevTools snapshot page state should contain "GPUI Liquid Glass Studio"
