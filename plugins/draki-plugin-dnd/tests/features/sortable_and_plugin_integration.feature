Feature: Sortable Mechanisms, Cross-Container Transfers, Auto-Scroll, and DrakiPlugin Integration

  Scenario: VerticalList sorting displaces intermediate items and reorders via array_move
    Given a DnD context "list" using collision "closest_center"
    And a vertical sortable container "tasks" with items:
      | id | x | y   | w   | h  |
      | t1 | 0 | 0   | 200 | 40 |
      | t2 | 0 | 48  | 200 | 40 |
      | t3 | 0 | 96  | 200 | 40 |
      | t4 | 0 | 144 | 200 | 40 |
    When the pointer presses at 100,20 at time 0ms
    And the pointer moves to 100,116 at time 16ms
    Then the over target should be "t3"
    And sortable item "t2" should have displacement 0,-48
    And sortable item "t3" should have displacement 0,-48
    And sortable item "t4" should have displacement 0,0
    When the pointer releases at 100,116
    Then the last DragEnd indices should be active 0 and over 2
    And applying array_move to "tasks" should yield "t2,t3,t1,t4"

  Scenario: HorizontalList sorting shifts tabs rightward when dragging backward
    Given a DnD context "tabs" using collision "closest_center"
    And a horizontal sortable container "tab-bar" with items:
      | id   | x   | y | w  | h  |
      | tab1 | 0   | 0 | 80 | 32 |
      | tab2 | 88  | 0 | 80 | 32 |
      | tab3 | 176 | 0 | 80 | 32 |
    When the pointer presses at 216,16 at time 0ms
    And the pointer moves to 40,16 at time 16ms
    Then the over target should be "tab1"
    And sortable item "tab1" should have displacement 88,0
    And sortable item "tab2" should have displacement 88,0
    When the pointer releases at 40,16
    Then applying array_move to "tab-bar" should yield "tab3,tab1,tab2"

  Scenario: GridSorting computes exact 2D slot displacements across rows
    Given a DnD context "grid" using collision "closest_center"
    And a grid sortable container "cards" with items:
      | id | x   | y   | w   | h  |
      | g1 | 0   | 0   | 100 | 80 |
      | g2 | 110 | 0   | 100 | 80 |
      | g3 | 0   | 90  | 100 | 80 |
      | g4 | 110 | 90  | 100 | 80 |
    When the pointer presses at 50,40 at time 0ms
    And the pointer moves to 50,130 at time 16ms
    Then the over target should be "g3"
    And sortable item "g2" should have displacement -110,0
    And sortable item "g3" should have displacement 110,-90
    And sortable item "g4" should have displacement 0,0

  Scenario: array_move returns false on no-op, out-of-bounds, and empty list inputs
    Then array_move boundary checks on "a,b,c" should leave list unchanged for same-index and out-of-bounds

  Scenario: Cross-container Kanban drag reports source and destination containers
    Given a DnD context "kanban" using collision "closest_corners"
    And a vertical sortable container "todo" with items:
      | id     | x  | y  | w   | h  |
      | task-a | 10 | 10 | 150 | 40 |
    And a vertical sortable container "done" with items:
      | id     | x   | y  | w   | h  |
      | task-b | 220 | 10 | 150 | 40 |
    When the pointer presses at 80,30 at time 0ms
    And the pointer moves to 290,30 at time 16ms
    And the pointer releases at 290,30
    Then the last DragEnd event should have active "task-a" and over "task-b"
    And the last DragEnd containers should be active "todo" and over "done"

  Scenario: Auto-scroll computes directional edge velocity inside a scrollable context
    Given a DnD context "scroll" with context bounds 0,0,300,300 and auto-scroll threshold 50 speed 400
    And a draggable "card" at rect 100,100,80,40
    When the pointer presses at 140,120 at time 0ms
    And the pointer moves to 140,150 at time 16ms
    Then the auto-scroll velocity should be 0,0
    When the pointer moves to 140,275 at time 32ms
    Then the auto-scroll velocity should be 0,200
    When the pointer moves to 25,25 at time 48ms
    Then the auto-scroll velocity should be -200,-200

  Scenario: DndPlugin integrates with AppLifecycle event bus, typed commands, error handling, reset, and shutdown
    Given a booted AppLifecycle with DndPlugin registered
    And a registry context "board" with draggable "card-1" at rect 10,10,100,40
    When the registry context "board" starts a drag at 50,25
    Then the AppLifecycle command channel should receive a typed drag_start for "card-1"
    When the host sends plugin event "dnd" kind "query_state" payload ""
    Then the AppLifecycle query_state_result should report context "board" with active "card-1"
    When the host sends plugin event "dnd" kind "cancel" payload "board"
    Then the AppLifecycle command channel should receive a typed drag_cancel for "card-1" with reason "programmatic"
    And the registry context "board" should have no active drag
    And cancelling missing registry context "nonexistent" should return ContextNotFound
    When the registry context "board" starts a drag at 50,25
    And the host sends plugin event "dnd" kind "reset" payload "board"
    Then the AppLifecycle command channel should receive a typed drag_cancel for "card-1" with reason "context_reset"
    And the DndPlugin registry should have 0 contexts
    When the AppLifecycle shuts down
    Then the DndPlugin registry should have 0 contexts
