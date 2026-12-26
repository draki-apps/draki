@showcase @iced @gpui
Feature: Compile-Time MDX, Shiki Dual-Theme Code Blocks, and Embedded TSX Components

  Scenario: Compile-time MDX renders Shiki code, embedded reactive counter, and internal links
    Given the showcase application is running
    When I click "nav-mdx"
    Then the current route should be "/mdx"
    And "mdx-counter-btn" should be visible
    And "mdx-counter-value" should have text "MDX Clicks: 0"
    When I click "mdx-counter-btn"
    And I click "mdx-counter-btn"
    Then "mdx-counter-value" should have text "MDX Clicks: 2"
    When I click "theme-toggle-btn"
    Then the current theme should be "dark"
    And "mdx-counter-value" should have text "MDX Clicks: 2"
    When I click "mdx-internal-link"
    Then the current route should be "/items/from-mdx"
    And "dynamic-item-id" should have text "ID: from-mdx"
    And "dynamic-item-query" should have text "Tab: source"
