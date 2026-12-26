@bdd @headless @plugin @autostart
Feature: Autostart Plugin
  As a Draki desktop developer
  I want strict autostart configuration validation, boot reconciliation, and event-driven control
  So that launch-at-login entries remain safe and synchronized across desktop OSes

  @rust
  Scenario: AutostartConfig validates app names, executable paths, launch args, and --hidden deduplication
    Then AutostartConfig rejects invalid application names:
      | app_name   |
      |            |
      | blank      |
      | padded     |
      | .          |
      | ..         |
      | Draki..App |
      | Draki/App  |
      | Draki\App  |
      | control    |
    And AutostartConfig rejects empty, relative, and NUL executable paths
    And AutostartConfig rejects launch arguments containing NUL, CR, or LF
    And AutostartConfig deduplicates "--hidden" in effective_args and verifies existing executables

  @rust
  Scenario: InMemoryAutostartBackend supports enable, disable, toggle, idempotency, and app isolation
    Given an InMemoryAutostartBackend with apps "DrakiMark" and "DrakiNotes"
    When I enable "DrakiMark"
    Then "DrakiMark" is enabled and "DrakiNotes" remains disabled
    When I toggle "DrakiMark" twice
    Then "DrakiMark" is enabled
    When I disable "DrakiMark" twice
    Then "DrakiMark" is disabled

  @rust
  Scenario: Boot reconciliation applies desired_on_boot true and false and emits status
    Given an InMemoryAutostartBackend with app "DrakiReconcile" initially disabled
    When I boot AutostartPlugin with desired_on_boot true
    Then the backend reports "DrakiReconcile" enabled and AppHandle receives status enabled=true
    When I boot a second AutostartPlugin with desired_on_boot false on the same backend
    Then the backend reports "DrakiReconcile" disabled and AppHandle receives status enabled=false

  @rust
  Scenario: Plugin bus commands enable, disable, toggle, query emit status and backend failures emit error
    Given a booted desktop AutostartPlugin lifecycle backed by InMemoryAutostartBackend for "DrakiBus"
    When I dispatch autostart plugin command "query"
    Then AppHandle receives autostart status enabled=false for "DrakiBus"
    When I dispatch autostart plugin command "enable"
    Then AppHandle receives autostart status enabled=true for "DrakiBus"
    When I dispatch autostart plugin command "toggle"
    Then AppHandle receives autostart status enabled=false for "DrakiBus"
    When I dispatch autostart plugin command "toggle"
    Then AppHandle receives autostart status enabled=true for "DrakiBus"
    When I dispatch autostart plugin command "disable"
    Then AppHandle receives autostart status enabled=false for "DrakiBus"
    Given a booted desktop AutostartPlugin lifecycle backed by a failing backend for "DrakiErr"
    When I dispatch autostart plugin command "enable"
    Then AppHandle receives autostart error containing "simulated enable failure"

  @rust
  Scenario: AutostartPlugin enforces DESKTOP_ENGINES and DESKTOP_TARGETS rejecting Wasm and Web
    Then AutostartPlugin accepts desktop engines "Iced", "Gpui", and "Tui"
    And AutostartPlugin rejects target "Wasm" with UnsupportedPlatform
    And AutostartPlugin rejects engine "Web" with UnsupportedEngine
