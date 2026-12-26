@headless @iced @gpui @tui @web
Feature: TanStack-style Virtualizer Plugin
  As a Draki application developer
  I want an external virtualizer plugin with O(log N) range calculation, dynamic measurement, multi-lane masonry, sticky headers, and declarative TSX components
  So that Iced, GPUI, TUI, and Web applications render 100,000+ rows smoothly without modifying Draki core.

  @rust @ts
  Scenario: 100,000-item O(log N) windowing and overscan
    Given a virtualizer configured with 100000 items of estimated size 40, viewport size 400, and overscan 2
    When the scroll offset is set to 2000000
    Then the total scrollable size is 4000000
    And the visible range spans indices 50000 through 50009
    And get_virtual_items returns exactly 14 items covering indices 49998 through 50011

  @rust @ts
  Scenario: Variable-height dynamic measurement and scroll anchor stabilization
    Given a virtualizer with 100 items of estimated size 50, viewport size 300, and scroll offset 500
    When item 3 before the viewport is measured at size 110
    Then downstream item offsets shift forward by 60
    And measure_element returns a scroll adjustment of +60 moving scroll offset from 500 to 560
    And visible items preserve their exact screen position relative to scroll offset
    When item 20 after the viewport is measured at size 90
    Then measure_element returns no scroll adjustment and scroll offset remains 560
    When measure resets all measurements
    Then total scrollable size returns to 5000

  @rust @ts
  Scenario: Programmatic scrollToIndex with start, center, end, and auto alignment
    Given a virtualizer with 100 items of size 50, gap 10, padding start 20, padding end 30, and viewport size 300
    When scrollToIndex is invoked for index 20 with alignment "start"
    Then the resolved scroll target offset places item 20 at padding start
    When scrollToIndex is invoked for index 20 with alignment "center"
    Then the resolved scroll target offset centers item 20 inside the 300px viewport
    When scrollToIndex is invoked for index 20 with alignment "end"
    Then the resolved scroll target offset aligns item 20 bottom with padding end
    When scrollToIndex is invoked with alignment "auto" for an item already fully visible
    Then the scroll offset remains unchanged

  @rust @ts
  Scenario: Multi-lane masonry and virtual grid placement
    Given a virtualizer configured with 3 lanes, gap 8, viewport size 400, and variable item heights
    When virtual items are computed
    Then each item is placed into the shortest available lane
    And tall items from earlier indices remain visible while their end exceeds scroll offset
    And measuring an earlier item incrementally reflows downstream lane assignments

  @rust @ts
  Scenario: Sticky headers via StickyRangeExtractor
    Given a virtualizer with 200 items of size 40, viewport size 200, overscan 1, and StickyRangeExtractor pinning indices 0 and 50
    When the scroll offset is set to 4000
    Then get_virtual_items includes pinned sticky indices 0 and 50 alongside the overscanned window
    And returned indices are strictly sorted and deduplicated

  @rust @ts
  Scenario: Horizontal virtualization with scroll direction tracking
    Given a horizontal virtualizer with 500 items of size 120, gap 8, and viewport size 600
    When the scroll offset advances from 0 to 1280 and then returns to 640
    Then scroll direction updates to forward and then backward
    And virtual items reflect horizontal coordinates along the x-axis

  @rust @ts
  Scenario: Declarative TSX VirtualList, VirtualGrid, VirtualTable lowering and plugin effects
    Given a Draki component calling useVirtualizer and rendering VirtualList, VirtualGrid, and VirtualTable
    When the component is evaluated and lowered via @draki/core
    Then VirtualList, VirtualGrid, and VirtualTable lower to canonical ScrollArea, Container, Column, Row, and For IR nodes with data-virtual-* metadata
    And useVirtualizer actions emit plugin_effect operations targeting plugin "virtual"
    And VirtualPlugin processes scroll_to_index, scroll_to_offset, set_offset, set_viewport, set_count, measure_item, and reset_measurements events on AppLifecycle
