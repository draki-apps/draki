@headless @plugin @multi-window
Feature: Multi-Window Lifecycle, Bus Commands, Messaging, and Close Policies
  As a Draki desktop and web application developer
  I want coordinated multi-window lifecycle tracking, targeted commands, inter-window messaging, and close policies
  So that secondary workspace windows remain synchronized and enforce strict validation guardrails

  Scenario: Boot initial secondary windows and track ready state across primary and secondary windows
    Given a MultiWindowPlugin configured with max_windows 4 and initial secondary window "inspector" on "/inspector" titled "Inspector" sized 520x420
    When the multi-window host boots on engine "Iced" and target "Linux"
    And windows "main" and "inspector" report ready
    Then the runtime received an Open window command for "inspector" on "/inspector"
    And the registry tracks labels "inspector,main"
    And window "main" is marked ready and window "inspector" is marked ready
    And the listener recorded multi-window events:
      | kind   | label     | detail     |
      | opened | inspector | /inspector |
      | ready  | main      |            |
      | ready  | inspector |            |

  Scenario: Dispatch full suite of plugin bus commands and verify registry and result events
    Given a booted default MultiWindowPlugin host on engine "Iced" and target "Linux"
    When the bus receives multi-window command "open":
      """json
      {"label":"notes","route":"/notes","title":"Scratchpad","width":640,"height":480}
      """
    Then the runtime emits plugin event "multi-window" / "open_result" with JSON string "notes"
    When the bus receives multi-window command "navigate":
      """json
      {"label":"notes","route":"/settings"}
      """
    Then the runtime emits plugin event "multi-window" / "navigate_result" with JSON string "/settings"
    When the bus receives multi-window command "set_title":
      """json
      {"label":"notes","title":"Pinned Notes"}
      """
    Then the runtime emits plugin event "multi-window" / "set_title_result" with JSON string "Pinned Notes"
    When the bus receives multi-window command "set_size":
      """json
      {"label":"notes","width":800,"height":600}
      """
    Then the runtime emits plugin event "multi-window" / "set_size_result" with JSON string "800x600"
    When the bus receives multi-window command "set_position":
      """json
      {"label":"notes","x":120,"y":90}
      """
    Then the runtime emits plugin event "multi-window" / "set_position_result" with JSON string "notes"
    When the bus receives multi-window command "set_visible":
      """json
      {"label":"notes","value":false}
      """
    Then the runtime emits plugin event "multi-window" / "set_visible_result" with JSON string "notes"
    When the bus receives multi-window command "set_always_on_top":
      """json
      {"label":"notes","value":true}
      """
    Then the runtime emits plugin event "multi-window" / "set_always_on_top_result" with JSON string "notes"
    And registry metadata for "notes" reflects route "/settings", title "Pinned Notes", size 800x600, position 120,90, and always_on_top "true"
    When the bus receives multi-window command "focus":
      """json
      {"label":"notes"}
      """
    Then the runtime emits plugin event "multi-window" / "focus_result" with JSON string "notes"
    When the bus receives multi-window command "list" with payload ""
    Then the runtime emits plugin event "multi-window" / "list_result" with JSON string "main,notes"
    When the bus receives multi-window command "count" with payload ""
    Then the runtime emits plugin event "multi-window" / "count_result" with JSON string "2"
    When the bus receives multi-window command "close" with payload "notes"
    Then the runtime emits plugin event "multi-window" / "close_result" with JSON string "notes"
    When the bus receives multi-window command "open":
      """json
      {"label":"aux-a","route":"/a","width":400,"height":300}
      """
    And the bus receives multi-window command "open":
      """json
      {"label":"aux-b","route":"/b","width":400,"height":300}
      """
    And the bus receives multi-window command "close_all" with payload ""
    Then the runtime emits plugin event "multi-window" / "close_all_result" with JSON string "3"

  Scenario: Support inter-window send_message and broadcast with topic validation
    Given a booted default MultiWindowPlugin host on engine "Gpui" and target "Macos"
    When the bus receives multi-window command "open":
      """json
      {"label":"notes","route":"/notes","width":480,"height":360}
      """
    And pending commands are cleared
    When the bus receives multi-window command "send_message":
      """json
      {"from":"main","to":"notes","topic":"doc.saved","payload":"README.md"}
      """
    And the bus receives multi-window command "broadcast":
      """json
      {"from":"notes","topic":"theme.sync","payload":"dark"}
      """
    And the bus receives multi-window command "send_message":
      """json
      {"from":"main","to":"notes","topic":"   ","payload":"bad"}
      """
    And the bus receives multi-window command "send_message":
      """json
      {"from":"main","to":"ghost","topic":"ping","payload":""}
      """
    Then the runtime emitted message from "main" to "notes" on topic "doc.saved" with payload "README.md"
    And the runtime emitted broadcast from "notes" on topic "theme.sync" with payload "dark"
    And the runtime emitted error containing "invalid cross-window message topic"
    And the runtime emitted error containing "window `ghost` was not found"

  Scenario: Focus and optionally navigate an existing window when focus_if_exists is true
    Given a booted default MultiWindowPlugin host on engine "Gpui" and target "Macos"
    When the bus receives multi-window command "open":
      """json
      {"label":"inspector","route":"/inspector","focusIfExists":false}
      """
    And pending commands are cleared
    When the bus receives multi-window command "open":
      """json
      {"label":"inspector","route":"/settings","focusIfExists":false}
      """
    Then the runtime emitted error containing "already open"
    When the bus receives multi-window command "open":
      """json
      {"label":"inspector","route":"/settings","focusIfExists":true}
      """
    Then the runtime received Focus and NavigateWindow "/settings" for "inspector"
    And registry route for "inspector" equals "/settings"
    When pending commands are cleared
    And the bus receives multi-window command "open":
      """json
      {"label":"inspector","route":"/settings","focusIfExists":true}
      """
    Then the runtime received Focus only for "inspector" without NavigateWindow

  Scenario Outline: Enforce ClosePolicy exit and secondary teardown rules
    Given a booted MultiWindowPlugin host with close policy "<policy>" and initial secondary window "tools"
    When window "<first_closed>" closes
    Then exit command emitted so far is "<exit_after_first>" and secondary close emitted is "<secondary_close_after_first>"
    When window "<second_closed>" closes
    Then exit command emitted so far is "<exit_after_second>"

    Examples:
      | policy             | first_closed | exit_after_first | secondary_close_after_first | second_closed | exit_after_second |
      | ExitOnPrimaryClose | main         | true             | true                        | tools         | true              |
      | ExitWhenAllClosed  | main         | false            | false                       | tools         | true              |
      | KeepAlive          | main         | false            | false                       | tools         | false             |

  Scenario: Enforce label, route, duplicate, and max window validation errors
    When I validate multi-window rules:
      | check                  | expected_error       |
      | reserved_primary_label | ReservedPrimaryLabel |
      | invalid_label_space    | InvalidLabel         |
      | invalid_label_slash    | InvalidLabel         |
      | invalid_route_no_slash | InvalidRoute         |
      | max_windows_reached    | MaxWindowsReached    |
      | duplicate_window       | DuplicateWindow      |
    Then every multi-window validation check matched its expected error variant

  Scenario: Suppress outbound loopback events and foreign plugin events
    Given a booted default MultiWindowPlugin host on engine "Iced" and target "Linux"
    When the bus receives loopback and foreign events:
      | plugin       | kind        | payload |
      | multi-window | open_result | "x"     |
      | multi-window | list_result | "main"  |
      | multi-window | error       | boom    |
      | multi-window | message     | {}      |
      | other-plugin | open        | {}      |
    Then no commands are emitted to the runtime

  Scenario: Open popups and post cross-tab messages with WebMultiWindowBridge
    Given a WebMultiWindowBridge configured with channel "draki:multi-window:studio"
    When I open a web popup "inspector" on "/inspector" sized 640x480 at 100,80
    Then the recorded web popup has url "/inspector" and features "width=640,height=480,resizable=yes,popup=yes,left=100,top=80,noopener,noreferrer"
    When I post a web cross-window message from "main" to "inspector" on topic "doc.sync" with payload "hello"
    Then the bridge recorded 1 posted message on channel "draki:multi-window:studio"
    When I attempt to open a web popup with reserved label "main"
    Then the last bridge operation failed with "ReservedPrimaryLabel"
    When I attempt to post a message on an unconfigured WebMultiWindowBridge
    Then the last bridge operation failed with "WebBridge"

  Scenario Outline: Enforce GUI_ENGINES compatibility for MultiWindowPlugin
    When I register MultiWindowPlugin on engine "<engine>" and target "<target>"
    Then multi-window plugin registration result is "<outcome>"

    Examples:
      | engine | target | outcome           |
      | Iced   | Macos  | ok                |
      | Gpui   | Linux  | ok                |
      | Web    | Wasm   | ok                |
      | Tui    | Linux  | UnsupportedEngine |
