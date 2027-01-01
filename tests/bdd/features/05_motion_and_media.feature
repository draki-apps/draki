@showcase @iced @gpui
Feature: Motion Springs, Collapsible Accordion, Gestures, and Stagger Choreography

  Scenario: Spring transition, gesture tap, collapsible accordion, and stagger toggle work
    Given the showcase application is running
    When I click "nav-motion"
    Then the current route should be "/motion"
    And "motion-spring-state" should have text "shifted:off"
    And "motion-spring-box" should be visible
    And "motion-lottie" should be visible
    And "motion-accordion-body" should not be visible
    And "motion-gesture-count" should have text "Taps: 0"
    And there should be 3 visible "motion-stagger-card" elements
    When I click "motion-spring-btn"
    Then "motion-spring-state" should have text "shifted:on"
    When I wait for the layout to stabilize
    And I hover "motion-gesture-btn"
    And I click "motion-gesture-btn"
    And I click "motion-gesture-btn"
    Then "motion-gesture-count" should have text "Taps: 2"
    When I click "motion-accordion-btn"
    Then "motion-accordion-body" should be visible
    When I wait for the layout to stabilize
    And I click "motion-accordion-btn"
    Then "motion-accordion-body" should not be visible
    When I wait for the layout to stabilize
    And I click "motion-stagger-btn"
    Then "motion-stagger-card" should not be visible
    When I click "motion-stagger-btn"
    Then there should be 3 visible "motion-stagger-card" elements
    When I wait for the layout to stabilize
