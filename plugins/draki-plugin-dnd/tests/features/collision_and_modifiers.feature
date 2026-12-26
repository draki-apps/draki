Feature: Pluggable Collision Detection and Coordinate Transform Modifiers

  Scenario: rectIntersection chooses the droppable with the highest overlap ratio
    Given a DnD context "board" using collision "rect_intersection"
    And a draggable "card" at rect 0,0,100,100
    And a droppable "left" at rect 0,0,100,100
    And a droppable "right" at rect 90,0,100,100
    When the pointer presses at 50,50 at time 0ms
    And the pointer moves to 120,50 at time 16ms
    Then the over target should be "right"
    When the pointer moves to 400,400 at time 32ms
    Then there should be no over target

  Scenario: closestCenter selects nearest target center even without overlap
    Given a DnD context "board" using collision "closest_center"
    And a draggable "card" at rect 0,0,40,40
    And a droppable "near" at rect 100,0,40,40
    And a droppable "far" at rect 400,0,40,40
    When the pointer presses at 20,20 at time 0ms
    And the pointer moves to 60,20 at time 16ms
    Then the over target should be "near"

  Scenario: closestCorners selects the container with lowest average corner distance
    Given a DnD context "kanban" using collision "closest_corners"
    And a draggable "card" at rect 0,0,100,50
    And a droppable "col-a" at rect 0,0,120,300
    And a droppable "col-b" at rect 140,0,120,300
    When the pointer presses at 50,25 at time 0ms
    And the pointer moves to 180,25 at time 16ms
    Then the over target should be "col-b"

  Scenario: pointerWithin prefers the innermost nested droppable under the pointer
    Given a DnD context "nested" using collision "pointer_within"
    And a draggable "card" at rect 0,0,40,40
    And a droppable "outer" at rect 0,0,300,300
    And a droppable "inner" at rect 80,80,80,80
    When the pointer presses at 20,20 at time 0ms
    And the pointer moves to 110,110 at time 16ms
    Then the over target should be "inner"
    When the pointer moves to 20,200 at time 32ms
    Then the over target should be "outer"

  Scenario: pointerThenClosestCorners falls back to closestCorners outside targets
    Given a DnD context "hybrid" using collision "pointer_then_closest_corners"
    And a draggable "card" at rect 0,0,40,40
    And a droppable "zone-a" at rect 100,100,80,80
    And a droppable "zone-b" at rect 300,100,80,80
    When the pointer presses at 20,20 at time 0ms
    And the pointer moves to 130,130 at time 16ms
    Then the over target should be "zone-a"
    When the pointer moves to 360,250 at time 32ms
    Then the over target should be "zone-b"

  Scenario: Custom CollisionDetector trait extension overrides built-in detection
    Given a DnD context "extensible" using a custom always-pick-last collision detector
    And a draggable "card" at rect 0,0,40,40
    And a droppable "first" at rect 0,0,40,40
    And a droppable "last" at rect 500,500,40,40
    When the pointer presses at 20,20 at time 0ms
    And the pointer moves to 25,25 at time 16ms
    Then the over target should be "last"

  Scenario Outline: Axis and grid modifiers transform drag deltas deterministically
    Given a DnD context "mod" with modifier "<modifier>"
    And a draggable "card" at rect 100,100,60,40
    When the pointer presses at 110,110 at time 0ms
    And the pointer moves to 147,163 at time 16ms
    Then the active transform delta should be <expected_x>,<expected_y>

    Examples:
      | modifier                    | expected_x | expected_y |
      | restrict_to_vertical_axis   | 0          | 53         |
      | restrict_to_horizontal_axis | 37         | 0          |
      | snap_to_grid_20             | 40         | 60         |
      | snap_center_to_cursor       | 17         | 43         |

  Scenario: Parent boundary modifier clamps dragging rect inside context bounds
    Given a DnD context "bounded-parent" with context bounds 0,0,200,200 and modifier "restrict_to_parent_element"
    And a draggable "card" at rect 50,50,60,40
    When the pointer presses at 80,70 at time 0ms
    And the pointer moves to 400,400 at time 16ms
    Then the active transform delta should be 90,110
    When the pointer moves to -200,-200 at time 32ms
    Then the active transform delta should be -50,-50

  Scenario: Window boundary modifier clamps dragging rect inside viewport bounds
    Given a DnD context "bounded-window" with viewport bounds 0,0,300,250 and modifier "restrict_to_window_edges"
    And a draggable "card" at rect 50,50,60,40
    When the pointer presses at 80,70 at time 0ms
    And the pointer moves to 500,500 at time 16ms
    Then the active transform delta should be 190,160
    When the pointer moves to -100,-100 at time 32ms
    Then the active transform delta should be -50,-50

  Scenario: Chained modifiers execute in declaration order (snap then clamp)
    Given a DnD context "snap-then-clamp" with context bounds 0,0,200,200 and modifiers "restrict_to_vertical_axis,snap_to_grid_25,restrict_to_parent_element"
    And a draggable "card" at rect 20,20,60,40
    When the pointer presses at 40,40 at time 0ms
    And the pointer moves to 120,188 at time 16ms
    Then the active transform delta should be 0,140

  Scenario: Reversing chained modifier order produces a distinct result (clamp then snap)
    Given a DnD context "clamp-then-snap" with context bounds 0,0,200,200 and modifiers "restrict_to_vertical_axis,restrict_to_parent_element,snap_to_grid_25"
    And a draggable "card" at rect 20,20,60,40
    When the pointer presses at 40,40 at time 0ms
    And the pointer moves to 120,188 at time 16ms
    Then the active transform delta should be 0,150
