@bdd @headless @plugin @single-instance
Feature: Single Instance Plugin
  As a Draki desktop and web developer
  I want exclusive single-instance enforcement with IPC and browser tab forwarding
  So that secondary launches forward their arguments to the active primary cleanly

  @rust
  Scenario: validate_app_id accepts safe identifiers and rejects traversal, whitespace, and invalid characters
    Then validate_app_id accepts "dev.draki.mark-1_test"
    And validate_app_id rejects invalid identifiers:
      | app_id          | reason_fragment               |
      |                 | must not be empty             |
      |    spaces       | leading or trailing whitespace |
      | .               | relative path segment         |
      | ..              | relative path segment         |
      | dev/draki       | ASCII alphanumerics           |
      | dev\draki       | ASCII alphanumerics           |
      | dev draki       | ASCII alphanumerics           |
      | dev:draki       | ASCII alphanumerics           |

  @rust
  Scenario: OS single-instance primary receives forwarded payload with focus and releases lock on RAII drop
    Given an isolated temporary socket directory for app "dev.draki.bdd.primary"
    When a primary instance acquires the single-instance lock with focus_on_second_instance true
    And a secondary instance attempts to acquire with args "draki,draki://notes/42" and cwd "/workspace"
    Then the secondary acquisition fails with AlreadyRunning forwarded=true
    And the primary listener receives args "draki,draki://notes/42" and cwd "/workspace"
    And the primary AppHandle receives event "second-instance" followed by WindowCommand::Focus
    When another secondary uses acquire_or_forward with args "draki,--open" and cwd "/tmp"
    Then acquire_or_forward reports SecondaryForwarded and primary receives args "draki,--open" and cwd "/tmp"
    When the primary SingleInstanceGuard is dropped
    Then the IPC endpoint is removed and a new primary acquires the lock cleanly

  @rust
  Scenario: Primary disables automatic window focus when focus_on_second_instance is false
    Given an isolated temporary socket directory for app "dev.draki.bdd.nofocus"
    When a primary instance acquires the single-instance lock with focus_on_second_instance false
    And a secondary instance attempts to acquire with args "draki,file.md" and cwd "/docs"
    Then the secondary acquisition fails with AlreadyRunning forwarded=true
    And the primary AppHandle receives event "second-instance" without WindowCommand::Focus

  @rust
  Scenario: Stale lock or socket from a crashed instance is recovered cleanly across OS platforms
    Given an isolated temporary socket directory for app "dev.draki.bdd.stale"
    And a stale single-instance lock or socket artifact exists at the endpoint path
    When a primary instance acquires the single-instance lock with focus_on_second_instance true
    Then the primary lock is active and accepts forwarded args "draki,draki://recovered" and cwd "/ok"

  @rust
  Scenario: WebSingleInstanceCoordinator manages tab leases, forwarding, renewal, and expired takeover
    Given a WebSingleInstanceCoordinator for app "dev.draki.bdd.web" with lease TTL 1000 ms
    When web tab "tab-a" acquires the lease at t=10000
    And web tab "tab-b" attempts to acquire at t=10400 with args "/open?doc=1" and cwd "/"
    Then web tab "tab-b" fails with AlreadyRunning forwarded=true and tab-a receives the payload
    When web tab "tab-a" renews its lease at t=10500
    Then the active web lease belongs to "tab-a" expiring at 11500
    When web tab "tab-b" acquires the expired lease at t=12000
    And stale web guard "tab-a" is dropped
    Then the active web lease still belongs to "tab-b" expiring at 13000
    When web guard "tab-b" is dropped
    Then no active web lease remains
