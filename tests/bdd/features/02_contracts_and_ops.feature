@showcase @iced @gpui
Feature: Rust Contracts, Async Actions, Typed Enums, and draki_ops

  Scenario: Rust contract counter, typed enum cycling, and async future action update UI
    Given the showcase application is running
    Then "contract-count" should have text "Count: 0"
    And "contract-priority" should have text "Priority: Normal"
    And "async-status" should have text "Idle"
    When I click "contract-inc-btn"
    And I click "contract-inc-btn"
    Then "contract-count" should have text "Count: 2"
    When I click "contract-dec-btn"
    Then "contract-count" should have text "Count: 1"
    When I click "contract-priority-btn"
    Then "contract-priority" should have text "Priority: High"
    When I click "contract-priority-btn"
    Then "contract-priority" should have text "Priority: Low"
    When I click "async-sync-btn"
    Then "async-status" should have text "Synced #1"
    When I click "contract-reset-btn"
    Then "contract-count" should have text "Count: 0"

  Scenario: Mixed batch() adds tasks and draki_ops filters them case-insensitively
    Given the showcase application is running
    Then "task-count-badge" should have text "Showing 3 items"
    And there should be 3 visible "task-row" elements
    When I type "Ship video review dashboard" into "task-input"
    And I click "task-add-btn"
    Then "task-input" should have empty text
    And "task-count-badge" should have text "Showing 4 items"
    And there should be 4 visible "task-row" elements
    When I type "VIDEO" into "task-search-input"
    Then "task-count-badge" should have text "Showing 2 items"
    And there should be 2 visible "task-row" elements
    When I clear "task-search-input"
    Then "task-count-badge" should have text "Showing 4 items"
    When I click "task-pop-btn"
    Then "task-count-badge" should have text "Showing 3 items"
