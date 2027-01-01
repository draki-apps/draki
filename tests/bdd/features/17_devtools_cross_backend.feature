@showcase @devtools @iced @gpui @web
Feature: Cross-Backend DevTools Protocol Consistency (Iced, GPUI, Web)

  Scenario: DevTools health, windows, live nodes, and on-demand PNG screenshot are consistent across backends
    Given the showcase application is running
    Then DevTools health should report ok for the active engine
    And DevTools windows should report the primary main window with valid viewport
    And DevTools live nodes should report visible tracked nodes on window main
    When I stop DevTools recording
    Then DevTools screenshot should return a valid PNG image
    And DevTools screenshot for window "main" should return a valid PNG image
    And DevTools screenshot for unknown window "nonexistent-window" should return not found

  Scenario: DevTools theme, layout explain, style overrides, element selection, and animation debug stay consistent across backends
    Given the showcase application is running
    When I send DevTools theme "light"
    Then the current theme should be "light"
    When I send DevTools theme "dark"
    Then the current theme should be "dark"
    When I enable DevTools layout explain
    Then the DevTools snapshot should report layout_explain as true
    When I set DevTools style override on the backend primary heading with bg "#1e293b"
    Then the DevTools snapshot should have style override bg "#1e293b" on the backend primary heading
    When I select the backend primary heading in DevTools
    Then the DevTools snapshot should report the backend primary heading as selected
    When I pause DevTools animations
    And I set DevTools animation time scale to 0.5
    Then the DevTools snapshot should report anim_debug paused as true
    And the DevTools snapshot should report anim_debug time_scale as 0.5
    When I clear DevTools style overrides
    And I clear DevTools selected element
    And I reset DevTools animation debug
    And I disable DevTools layout explain
    Then the DevTools snapshot should have no style overrides
    And the DevTools snapshot should report no selected element
    And the DevTools snapshot should report anim_debug paused as false
    And the DevTools snapshot should report anim_debug time_scale as 1.0
    And the DevTools snapshot should report layout_explain as false

  Scenario: DevTools high-level click_node, focus_input, and type_into drive real UI state across backends
    Given the showcase application is running
    When I send DevTools click_node on the backend primary counter button
    Then the backend primary counter should reflect the DevTools click
    When I send DevTools focus_input on the backend editable input
    And I send DevTools type_into the backend editable input with "你好 Draki 123"
    Then the backend editable input should have text "你好 Draki 123"
    When I send DevTools type_into the backend editable input with "clean-reset"
    Then the backend editable input should have text "clean-reset"
