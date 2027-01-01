@multi-window @devtools @iced @gpui
Feature: Cross-Backend Multi-Window DevTools Consistency (Iced, GPUI)

  Scenario: Multi-window DevTools tracks open windows, isolates per-window nodes, and serves per-window screenshots
    Given the DevTools multi-window app is launched with policy "primary"
    Then DevTools health should report ok for the active engine
    And DevTools windows should report labels "main"
    And DevTools screenshot for window "main" should return a valid PNG image
    When I open the "inspector" secondary window via DevTools
    Then DevTools windows should report labels "inspector,main"
    And DevTools window "inspector" should have route "/inspector"
    And DevTools window "inspector" should have title "Draki MultiWindow · Inspector"
    And DevTools node "inspector-inc-btn" should belong exclusively to window "inspector" and not "main"
    And DevTools screenshot for window "inspector" should return a valid PNG image
    When I open the "notes" secondary window via DevTools
    Then DevTools windows should report labels "inspector,main,notes"
    And DevTools window "notes" should have route "/notes"
    And DevTools node "notes-inc-btn" should belong exclusively to window "notes" and not "main"
    And DevTools screenshot for window "notes" should return a valid PNG image
    And DevTools screenshot for unknown window "nonexistent-window" should return not found

  Scenario: Multi-window DevTools focus_window, secondary click_node, navigation, rename, and close_window work identically
    Given the DevTools multi-window app is launched with policy "primary"
    When I open the "inspector" secondary window via DevTools
    And I open the "notes" secondary window via DevTools
    Then DevTools windows should report labels "inspector,main,notes"
    When I send DevTools focus_window "inspector"
    Then DevTools windows should report focused window "inspector"
    When I increment the inspector local counter via DevTools
    Then DevTools window "inspector" page state should contain "hits: 1"
    When I navigate the inspector window to settings via DevTools
    Then DevTools window "inspector" should have route "/settings"
    When I rename the inspector window via DevTools
    Then DevTools window "inspector" should have title "Draki MultiWindow · Renamed"
    And DevTools window "main" should have title "Draki MultiWindow · Main"
    When I close the notes window from inside itself via DevTools
    Then DevTools windows should report labels "inspector,main"
    When I send DevTools close_window "inspector"
    Then DevTools windows should report labels "main"

  Scenario: ExitOnPrimaryClose terminates cleanly when main window is closed via DevTools close_window
    Given the DevTools multi-window app is launched with initial windows "inspector:/inspector:Draki MultiWindow · Inspector" under policy "primary"
    Then DevTools windows should report labels "inspector,main"
    When I send DevTools close_window "main"
    Then the multi-window app should exit cleanly with code 0

  Scenario: ExitWhenAllClosed keeps secondary window alive until closed via DevTools close_window
    Given the DevTools multi-window app is launched with initial windows "inspector:/inspector:Draki MultiWindow · Inspector" under policy "all-closed"
    Then DevTools windows should report labels "inspector,main"
    When I send DevTools close_window "main"
    Then the multi-window app should remain running after window "main" closes
    And DevTools windows should report labels "inspector"
    And DevTools screenshot for window "inspector" should return a valid PNG image
    When I send DevTools close_window "inspector"
    Then the multi-window app should exit cleanly with code 0
