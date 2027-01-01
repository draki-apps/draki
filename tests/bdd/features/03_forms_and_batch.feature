@showcase @iced @gpui
Feature: Interactive Form Controls, useUiState, data-active, and batch()

  Scenario: Interactive form controls update state, data-active pill, and batch preset
    Given the showcase application is running
    When I click "nav-forms"
    Then the current route should be "/forms"
    And "forms-heading" should have text "Forms, useUiState & batch()"
    And "form-ready-pill" should have text "Incomplete"
    When I type "Ada Lovelace" into "form-name-input"
    Then "form-greeting" should have text "Hello, Ada Lovelace"
    When I click "form-notifications-switch"
    Then "form-notifications-status" should have text "alerts:on"
    When I click "form-terms-checkbox"
    Then "form-terms-status" should have text "terms:accepted"
    And "form-ready-pill" should have text "Ready"
    When I click "form-plan-pro"
    Then "form-plan-status" should have text "Plan: Pro"
    And "form-volume-value" should have text "40%"
    When I drag slider "form-volume-slider" to 75%
    Then "form-volume-value" should not have text "40%"
    And "form-volume-value" percentage should be between 55% and 95%
    When I click "form-preset-btn"
    Then "form-greeting" should have text "Hello, Draki User"
    And "form-volume-value" should have text "85%"
    And "form-submit-count" should have text "Batches: 1"
    When I click "form-reset-btn"
    Then "form-ready-pill" should have text "Incomplete"
    And "form-plan-status" should have text "Plan: Standard"
    And "form-volume-value" should have text "40%"
