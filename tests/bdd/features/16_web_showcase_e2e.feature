@showcase @web
Feature: Web WASM Showcase End-to-End Parity and SSR Hydration

  Scenario: Fresh Web WASM mount renders multi-engine badge, toggles theme, updates nested struct state, and preserves keyed For row state
    Given the Web WASM showcase is open in "fresh" mode
    Then "engine-badge" should have text "Engine: web"
    And the web element "qr-preview" should be visible
    And "theme-mode" should contain text "dark"
    When I click "toggle-theme"
    Then "theme-mode" should contain text "light"
    When I click "toggle-theme"
    Then "theme-mode" should contain text "dark"
    And "profile-summary" should have text "Ada · level 1 · verified=false"
    When I click "profile-promote"
    Then "profile-summary" should have text "Ada · level 2 · verified=true"
    And "task-count" should have text "Tasks: 0"
    When I click "task-add-first"
    And I click "task-add-second"
    Then "task-count" should have text "Tasks: 2"
    When in keyed row "t-2" I click "row-bump"
    And in keyed row "t-2" I click "row-toggle-done"
    Then keyed row "t-2" should contain text "Clicks: 1"
    And keyed row "t-2" should contain text "Done: true"
    When I click "task-remove-first"
    Then "task-count" should have text "Tasks: 1"
    And keyed row "t-2" should contain text "Clicks: 1"
    And keyed row "t-2" should contain text "Done: true"
    And the browser should have no console or page errors

  Scenario: Dynamic inline transforms, hoverStyle, and darkStyle apply real computed CSS in Chromium
    Given the Web WASM showcase is open in "fresh" mode
    Then the computed "width" of "dynamic-box" should be approximately 160 px
    When I click "transform-boost"
    Then the computed "width" of "dynamic-box" should be approximately 240 px
    And the computed "transform" of "dynamic-box" should be an active matrix
    When I hover "dynamic-box"
    Then the computed color "backgroundColor" of "dynamic-box" should equal "#0ea5e9"
    When I move the pointer away from web controls
    Then the computed color "backgroundColor" of "dynamic-box" should equal "#1e293b"
    When I click "toggle-theme"
    Then the computed color "backgroundColor" of "dynamic-box" should equal "#e2e8f0"
    And the browser should have no console or page errors

  Scenario: Searchable ComboBox, rich Tooltip, Slider, Select, Radio, and disabled toggle work interactively
    Given the Web WASM showcase is open in "fresh" mode
    When I search "Web" and pick "Web WASM" in combobox "combo-box"
    Then "combo-value" should have text "Combo: Web WASM"
    When I select option "Beta" in "select-box"
    Then "select-value" should have text "Select: Beta"
    When I set slider "slider-control" to 75
    Then "slider-value" should have text "Slider: 75"
    When I click "radio-safe"
    Then "radio-value" should have text "Radio: safe"
    When I hover "tooltip-trigger"
    Then the web element "tooltip-rich-card" should be visible
    And "tooltip-rich-card" should contain text "Rich Web Tooltip"
    When I click "forms-disabled-toggle"
    Then the web control "combo-box" should be disabled
    And the web control "select-box" should be disabled
    And the web control "slider-control" should be disabled
    And the web control "radio-safe" should be disabled
    And the browser should have no console or page errors

  Scenario: Markdown link interception, draggable PaneGrid splitters, and syntax-highlighted TextEditor work live
    Given the Web WASM showcase is open in "fresh" mode
    Then the computed "fontSize" of "markdown-viewer" should equal "18px"
    When I click the markdown link "Draki Guide" inside "markdown-viewer" without navigating away
    Then "markdown-last-link" should have text "Link: https://draki.dev/guide"
    When I drag splitter 0 of pane grid "pane-grid" by 90 px
    Then pane 0 of "pane-grid" should have ratio greater than 0.55
    And pane 1 of "pane-grid" should have ratio less than 0.45
    And editor "code-editor" should render at least 1 "draki-tok-keyword" syntax tokens
    And editor "code-editor" should render at least 1 "draki-tok-number" syntax tokens
    When I type "pub fn demo() -> i32 { 99 }" into "code-editor"
    Then "code-length" should contain text "27"
    And editor "code-editor" syntax layer should contain "demo"
    And editor "code-editor" should render at least 2 "draki-tok-keyword" syntax tokens
    And editor "code-editor" should render at least 1 "draki-tok-number" syntax tokens
    And the browser should have no console or page errors

  Scenario: Auto-measured VirtualList windows 200 variable-height items and reacts to scroll and ResizeObserver
    Given the Web WASM showcase is open in "fresh" mode
    Then virtual list "virtual-list" should render fewer than 25 items starting at index 0
    And virtual list "virtual-list" item 0 should report measured size 44
    And virtual list "virtual-list" item 1 should report measured size 84
    And virtual list "virtual-list" total size should exceed the unmeasured estimate 9600
    And "virtual-metrics" should contain text "Viewport: 240"
    When I scroll web container "virtual-list" to 1800 px
    Then virtual list "virtual-list" should shift past index 15 and unmount index 0
    And "virtual-metrics" should contain text "Scroll: 1800"
    When I click "virtual-resize-btn"
    Then the computed "height" of "virtual-list" should be approximately 360 px
    And "virtual-metrics" should contain text "Viewport: 360"
    When I resize the browser viewport to 960x640
    Then virtual list "virtual-list" should remain windowed under 25 items
    And the web element "virtual-metrics" should be visible
    And the browser should have no console or page errors

  Scenario: SSR Hydration attaches live WASM reactivity to pre-rendered DOM nodes in place
    Given the Web WASM showcase is open in "ssr" mode
    Then the SSR DOM node "counter-value" should be hydrated in place without replacement
    And the SSR DOM node "theme-mode" should be hydrated in place without replacement
    When I click "counter-inc"
    Then the SSR DOM node "counter-value" should still be the same element with text "Count: 1"
    And the browser should have no console or page errors
