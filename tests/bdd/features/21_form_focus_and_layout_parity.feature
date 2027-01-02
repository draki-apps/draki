@showcase @iced @gpui
Feature: Cross-Engine Disabled Form Focus, Multi-Child Button, Fractional Sizing, and Motion Unmount Parity

  Scenario: Disabled controls block input and skip Tab focus, multi-child Button aligns horizontally, fractions and flex-1 size along the active axis, and unmountOnExit Motion omits flex gap
    Given the showcase application is running
    When I click "nav-parity"
    Then the current route should be "/parity"
    And "parity-lock-status" should have text "Locked"
    And "parity-inputs-summary" should have text "A / LOCKED / "
    And "parity-locked-slider-val" should have text "Slider: 40"
    When I drag slider "parity-locked-slider" to 85%
    Then "parity-locked-slider-val" should have text "Slider: 40"
    When I click "parity-input-locked"
    And I type "BLOCKED" into the focused control
    Then "parity-inputs-summary" should have text "A / LOCKED / "
    When I type "Alpha" into "parity-input-first"
    Then "parity-inputs-summary" should have text "Alpha / LOCKED / "
    When I press "Tab"
    And I type "Gamma" into the focused control
    Then "parity-inputs-summary" should have text "Alpha / LOCKED / Gamma"
    When I click "parity-lock-toggle-btn"
    Then "parity-lock-status" should have text "Unlocked"
    When I type "Open" into "parity-input-locked"
    Then "parity-inputs-summary" should have text "Alpha / Open / Gamma"
    When I drag slider "parity-locked-slider" to 85%
    Then "parity-locked-slider-val" should not have text "Slider: 40"
    And "parity-multichild-btn" should be visible
    And "parity-btn-icon" should be visible
    And "parity-btn-label" should be visible
    And "parity-btn-icon" and "parity-btn-label" should be aligned horizontally inside "parity-multichild-btn"
    When I click "parity-multichild-btn"
    Then "parity-btn-clicks" should have text "Clicks: 1"
    And "parity-unmount-banner" should not be visible
    And "parity-motion-anchor-top" should be visible
    And "parity-motion-anchor-bottom" should be visible
    And the vertical gap between "parity-motion-anchor-top" and "parity-motion-anchor-bottom" should be at most 22 px
    When I click "parity-banner-toggle-btn"
    Then "parity-unmount-banner" should be visible
    When I wait for the layout to stabilize
    Then the vertical gap between "parity-motion-anchor-top" and "parity-motion-anchor-bottom" should be at least 54 px
    When I type "VISIBLE" into "parity-motion-input"
    Then "parity-motion-anchor-bottom" should have text "Anchor Bottom · VISIBLE"
    When I click "parity-banner-toggle-btn"
    Then "parity-unmount-banner" should not be visible
    And the vertical gap between "parity-motion-anchor-top" and "parity-motion-anchor-bottom" should be at most 22 px
    When I type "LEAKED" into the focused control
    Then "parity-motion-anchor-bottom" should have text "Anchor Bottom · VISIBLE"
    And "parity-cross-full" should be visible
    And "parity-cross-half" should be visible
    And "parity-main-half-row" should be visible
    And "parity-main-half" should be visible
    And "parity-col-flex1" should be visible
    And the width of "parity-cross-half" should be approximately 50% of "parity-cross-full"
    And the width of "parity-main-half" should be approximately 50% of "parity-main-half-row"
    And the height of "parity-col-flex1" should be at least 56 px
