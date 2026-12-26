@iced @gpui
Feature: Multi-Window Plugin Lifecycle, Routing, Targeting, and Close Policies

  Scenario: Opening multiple named secondary windows maps distinct native X11 windows
    Given the multi-window app is launched with policy "primary"
    Then there should be 1 visible X11 app window
    And an X11 window titled "Draki MultiWindow · Main" should be visible
    And the multi-window registry should report labels "main"
    When I click the "Open Inspector" button in the primary window
    Then there should be 2 visible X11 app windows
    And the X11 window "Draki MultiWindow · Inspector" should have size roughly 520x420
    And the multi-window registry should report labels "inspector,main"
    And the multi-window registry should report window "inspector" as ready
    When I click the "Open Notes" button in the primary window
    Then there should be 3 visible X11 app windows
    And the X11 window "Draki MultiWindow · Notes" should have size roughly 480x360
    And the multi-window registry should report labels "inspector,main,notes"

  Scenario: Duplicate focusIfExists avoids extra windows while navigate, rename, resize, and broadcast work
    Given the multi-window app is launched with policy "primary"
    When I click the "Open Inspector" button in the primary window
    Then there should be 2 visible X11 app windows
    When I click the "Open Inspector" button in the primary window
    Then there should be 2 visible X11 app windows
    And the multi-window registry should report labels "inspector,main"
    And the multi-window registry should report focused window "inspector"
    When I click the "Inspector -> Settings" button in the primary window
    Then the multi-window registry should report route "/settings" for window "inspector"
    When I click the "Rename Inspector" button in the primary window
    Then an X11 window titled "Draki MultiWindow · Renamed" should be visible
    And an X11 window titled "Draki MultiWindow · Main" should be visible
    When I send multi-window command "set_size" with payload '{"label":"inspector","width":620,"height":460}'
    Then the X11 window "Draki MultiWindow · Renamed" should have size roughly 620x460
    When I click the "Broadcast Sync" button in the primary window
    Then the multi-window event log should record a broadcast message on topic "sync" with payload "hello-from-main"

  Scenario: Closing a secondary window from inside itself and closing all secondary windows cleanly removes X11 windows
    Given the multi-window app is launched with policy "primary"
    When I click the "Open Inspector" button in the primary window
    And I click the "Open Notes" button in the primary window
    Then there should be 3 visible X11 app windows
    When I click the close button inside the "Draki MultiWindow · Notes" window
    Then there should be 2 visible X11 app windows
    And the multi-window registry should report labels "inspector,main"
    When I click the "Close All Secondary" button in the primary window
    Then there should be 1 visible X11 app window
    And the multi-window registry should report labels "main"

  Scenario: ExitOnPrimaryClose closes all secondary windows and exits cleanly when primary closes
    Given the multi-window app is launched with initial windows "inspector:/inspector:Draki MultiWindow · Inspector" under policy "primary"
    Then there should be 2 visible X11 app windows
    And an X11 window titled "Draki MultiWindow · Inspector" should be visible
    When I close the X11 window titled "Draki MultiWindow · Main"
    Then the multi-window app process should exit cleanly with code 0

  Scenario: ExitWhenAllClosed keeps secondary window alive until the final window closes
    Given the multi-window app is launched with initial windows "inspector:/inspector:Draki MultiWindow · Inspector" under policy "all-closed"
    Then there should be 2 visible X11 app windows
    When I close the X11 window titled "Draki MultiWindow · Main"
    Then the multi-window app process should remain running
    And there should be 1 visible X11 app window
    And an X11 window titled "Draki MultiWindow · Inspector" should be visible
    And the multi-window registry should report labels "inspector"
    When I close the X11 window titled "Draki MultiWindow · Inspector"
    Then the multi-window app process should exit cleanly with code 0
