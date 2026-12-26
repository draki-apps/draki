Feature: DevTools Live Inspection, Recording, and Engine-Specific Capabilities

  @iced @gpui
  Scenario: DevTools layout explain, style overrides, animation time scale, and video recording work
    Given the showcase application is running
    When I enable DevTools layout explain
    Then the DevTools snapshot should report layout_explain as true
    When I set DevTools style override on "overview-heading" with bg "#1e293b"
    And I set DevTools animation time scale to 0.5
    And I wait 250 ms
    And I clear DevTools style overrides
    And I reset DevTools animation debug
    And I disable DevTools layout explain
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
    And "gpui-studio-mode" should have text "initial"
    When I click "gpui-studio-preset-btn"
    Then "gpui-studio-mode" should have text "alt"
    When I click "gpui-studio-reset-btn"
    Then "gpui-studio-mode" should have text "initial"
