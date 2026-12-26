Feature: Drag Lifecycle, Activation Sensors, Handles, and Context Isolation

  Scenario: Immediate pointer drag emits exact Start, Over, Move, Over, Move, End sequence
    Given a DnD context "board" with pointer sensor distance 0
    And a draggable "card-1" at rect 10,10,100,40
    And a droppable "col-todo" at rect 0,0,150,200
    And a droppable "col-done" at rect 200,0,150,200
    When the pointer presses at 50,30 at time 0ms
    And the pointer moves to 250,30 at time 16ms
    And the pointer releases at 250,30
    Then the emitted event sequence should be exactly Start, Over, Move, Over, Move, End
    And the last DragEnd event should have active "card-1" and over "col-done"
    And the last DragEnd delta should be 200,0
    And no drag should be active

  Scenario: Pointer distance constraint prevents accidental drags on short clicks
    Given a DnD context "board" with pointer sensor distance 8
    And a draggable "card-1" at rect 10,10,100,40
    And a droppable "col-done" at rect 200,0,150,200
    When the pointer presses at 50,30 at time 0ms
    And the pointer moves to 54,33 at time 10ms
    Then no drag should be active
    And the emitted event count should be 0
    When the pointer releases at 54,33
    Then the emitted event count should be 0
    When the pointer presses at 50,30 at time 20ms
    And the pointer moves to 60,30 at time 30ms
    Then the active draggable should be "card-1"

  Scenario: Pointer delay constraint activates only after holding within tolerance and prevents ghost drags
    Given a DnD context "board" with pointer sensor delay 200ms and tolerance 5
    And a draggable "card-1" at rect 10,10,100,40
    When the pointer presses at 50,30 at time 100ms
    And the pointer moves to 58,30 at time 150ms
    And the sensor clock ticks to 350ms
    Then no drag should be active
    When the pointer presses at 50,30 at time 360ms
    And the pointer releases at 50,30
    And the sensor clock ticks to 700ms
    Then no drag should be active
    When the pointer presses at 50,30 at time 800ms
    And the pointer moves to 53,31 at time 850ms
    And the sensor clock ticks to 950ms
    Then no drag should be active
    When the sensor clock ticks to 1000ms
    Then the active draggable should be "card-1"

  Scenario: DragHandle isolates drag activation when handle_only is enabled
    Given a DnD context "board" with pointer sensor distance 0
    And a handle-only draggable "card-1" at rect 10,10,200,50 with handle at 15,15,24,24
    When the pointer presses at 120,30 at time 0ms
    Then no drag should be active
    When the pointer presses at 25,25 at time 10ms
    Then the active draggable should be "card-1"

  Scenario: Disabled draggable cannot start and disabled droppable is ignored
    Given a DnD context "board" with pointer sensor distance 0
    And a disabled draggable "locked-card" at rect 10,10,100,40
    And a draggable "active-card" at rect 10,80,100,40
    And a disabled droppable "blocked-zone" at rect 200,0,150,200
    When the pointer presses at 50,25 at time 0ms
    Then no drag should be active
    When the pointer presses at 50,100 at time 10ms
    And the pointer moves to 250,100 at time 20ms
    And the pointer releases at 250,100
    Then the last DragEnd event should have active "active-card" and no over target

  Scenario: Droppable accepts filter only matches compatible draggable groups
    Given a DnD context "board" with pointer sensor distance 0
    And a draggable "card-1" at rect 10,10,100,40 in group "card"
    And a draggable "col-hdr" at rect 10,80,100,40 in group "column"
    And a droppable "card-drop" at rect 200,0,150,200 accepting groups "card"
    When the pointer presses at 50,100 at time 0ms
    And the pointer moves to 250,100 at time 16ms
    And the pointer releases at 250,100
    Then the last DragEnd event should have active "col-hdr" and no over target
    When the pointer presses at 50,25 at time 32ms
    And the pointer moves to 250,25 at time 48ms
    And the pointer releases at 250,25
    Then the last DragEnd event should have active "card-1" and over "card-drop"

  Scenario: Keyboard sensor picks up, jumps targets, falls back to step_px free-move, drops, and cancels on Escape
    Given a DnD context "board" with keyboard sensor step 20
    And a draggable "card-1" at rect 10,10,100,40
    And a disabled draggable "locked-1" at rect 10,120,100,40
    And a droppable "slot-a" at rect 10,10,100,40
    And a droppable "slot-b" at rect 10,70,100,40
    When the user presses key "Space" while focused on "locked-1"
    Then no drag should be active
    When the user presses key "Space" while focused on "card-1"
    Then the active draggable should be "card-1"
    When the user presses key "ArrowDown"
    Then the over target should be "slot-b"
    When the user presses key "ArrowRight"
    Then the active transform delta should be 20,60
    When the user presses key "Enter"
    Then the last DragEnd event should have active "card-1" and over "slot-b"
    When the user presses key "Space" while focused on "card-1"
    And the user presses key "Escape"
    Then the last DragCancel event should have active "card-1" and reason "keyboard_escape"
    And no drag should be active

  Scenario: Escape cancels an active pointer drag even when KeyboardSensor is not configured
    Given a DnD context "pointer-only" with pointer sensor distance 0
    And a draggable "card-1" at rect 10,10,100,40
    When the pointer presses at 50,25 at time 0ms
    Then the active draggable should be "card-1"
    When the user presses key "Escape"
    Then the last DragCancel event should have active "card-1" and reason "keyboard_escape"
    And no drag should be active

  Scenario: DragOverlay two-phase latch switches item_transform to identity and preserves active drag across measure frames
    Given a DnD context "overlay-arena" with pointer sensor distance 0
    And a draggable "card-1" at rect 10,20,100,40
    When the pointer presses at 50,30 at time 0ms
    And the pointer moves to 80,70 at time 16ms
    Then item_transform for "card-1" should be 30,40
    And overlay_position should be 40,60
    When a layout pass runs with DragOverlay present and measure frame resets
    Then item_transform for "card-1" should be 0,0
    And overlay_position should be 40,60
    And the active draggable should be "card-1"
    When a layout pass runs without DragOverlay
    Then item_transform for "card-1" should be 30,40

  Scenario: Isolated DnD contexts never leak active or over state across arenas
    Given a DnD context "arena-a" with pointer sensor distance 0
    And a draggable "item-a" at rect 10,10,100,40
    And a second isolated DnD context "arena-b" with draggable "item-b" at rect 10,10,100,40
    When the pointer presses at 50,25 at time 0ms
    Then the active draggable should be "item-a"
    And the second context should have no active drag
