@headless @plugin @opener
Feature: URL Scheme Allowlist, Local Path Validation, and Web Opener Policy
  As a Draki application developer
  I want strict URL scheme allowlisting, local path existence validation, and web opener fallbacks
  So that external link and file opening prevents unsafe scheme execution across platforms

  Scenario Outline: Enforce default AllowedSchemes policy for safe and dangerous URL schemes
    Given an OpenerPlugin with default AllowedSchemes and a mock OpenerBackend
    When I call open_url with "<url>"
    Then the opener result is "<outcome>"

    Examples:
      | url                        | outcome       |
      | http://draki.dev           | ok            |
      | https://draki.dev/docs     | ok            |
      | mailto:support@draki.dev   | ok            |
      | javascript:alert(1)        | BlockedScheme |
      | JAVASCRIPT:alert(1)        | BlockedScheme |
      | file:///etc/passwd         | BlockedScheme |
      | FILE:///etc/passwd         | BlockedScheme |
      | data:text/html,<h1>x</h1>  | BlockedScheme |
      | not a valid url            | InvalidUrl    |

  Scenario: Configure custom scheme allowlists and disallow defaults
    Given an OpenerPlugin allowing custom scheme "  DRAKI: "
    When I call open_url with "draki://workspace/open"
    Then the opener result is "ok"
    Given an OpenerPlugin with AllowedSchemes restricted to "HTTPS:" only
    When I call open_url with "https://draki.dev"
    Then the opener result is "ok"
    When I call open_url with "http://draki.dev"
    Then the opener result is "BlockedScheme"
    When I call open_url with "mailto:team@draki.dev"
    Then the opener result is "BlockedScheme"

  Scenario: Reject missing filesystem paths with PathNotFound and allow existing files and directories
    Given an OpenerPlugin with a mock OpenerBackend and a temporary fixture directory
    When I call open_path on a missing fixture file
    Then the opener result is "PathNotFound"
    When I call reveal_path on a missing fixture file
    Then the opener result is "PathNotFound"
    And the mock opener backend recorded 0 actions
    When I call open_path on an existing fixture file
    And I call reveal_path on an existing fixture file
    And I call open_path on the temporary fixture directory
    Then the mock opener backend recorded 3 actions

  Scenario: Dispatch open_url, open_path, and reveal_path commands via the plugin event bus
    Given a booted OpenerPlugin host with a mock OpenerBackend and a temporary fixture file
    When the bus dispatches opener command "open_url" with payload "https://example.com"
    And the bus dispatches opener command "open_url" with payload "javascript:void(0)"
    And the bus dispatches opener command "open_path" for the fixture file
    And the bus dispatches opener command "reveal_path" for the fixture file
    And the bus dispatches opener command "reveal_path" for a missing fixture file
    And the mock opener backend is configured to fail with "launcher crashed"
    And the bus dispatches opener command "open_url" with payload "https://failing.example"
    And the bus dispatches loopback event "opener" / "opened" and foreign event "other" / "open_url"
    Then the emitted opener plugin events match:
      | kind     | contains            |
      | opened   | https://example.com |
      | error    | javascript          |
      | opened   | notes.md            |
      | revealed | notes.md            |
      | error    | does not exist      |
      | error    | launcher crashed    |

  Scenario: Record allowed URL opens on WebOpener and reject local filesystem operations as Unsupported
    Given a WebOpener plugin and an existing temporary fixture file
    When I open web URL "https://draki.dev/web"
    Then WebOpener recorded opened URLs "https://draki.dev/web"
    When I open web URL "javascript:alert(1)"
    Then the opener result is "BlockedScheme"
    When I call web open_path on the existing fixture file
    Then the opener result is "Unsupported"
    When I call web reveal_path on the existing fixture file
    Then the opener result is "Unsupported"

  Scenario Outline: Support ALL_ENGINES compatibility for OpenerPlugin
    When I register OpenerPlugin on engine "<engine>" and target "<target>"
    Then opener plugin registration result is "ok"

    Examples:
      | engine | target |
      | Iced   | Macos  |
      | Gpui   | Linux  |
      | Web    | Wasm   |
      | Tui    | Linux  |
