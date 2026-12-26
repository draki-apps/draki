@headless @plugin @dialog
Feature: File Filter Validation, Dialog Plugin Bus, and Web Dialog Fallback
  As a Draki application developer
  I want strict file filter normalization, bus-driven native/mock dialog results, and safe web fallbacks
  So that file pickers and confirmation dialogs behave predictably across desktop and browser targets

  Scenario: Normalize and deduplicate valid FileFilter extensions
    When I construct a FileFilter named "  Archives  " with extensions:
      | ext      |
      | .MD      |
      | markdown |
      | ..md     |
      | .txt     |
      | .TAR.GZ  |
    Then the normalized filter name is "Archives"
    And the normalized filter extensions equal "md,markdown,txt,tar.gz"

  Scenario: Reject invalid FileFilter names and unsafe extensions
    When I validate invalid file filter inputs:
      | case            | expected_error        |
      | empty_name      | EmptyFilterName       |
      | blank_name      | EmptyFilterName       |
      | nul_name        | InvalidFilterName     |
      | no_extensions   | EmptyFilterExtensions |
      | empty_ext       | InvalidExtension      |
      | dots_only       | InvalidExtension      |
      | trailing_dot    | InvalidExtension      |
      | wildcard_ext    | InvalidExtension      |
      | forward_slash   | InvalidExtension      |
      | backslash       | InvalidExtension      |
      | traversal       | InvalidExtension      |
      | whitespace_ext  | InvalidExtension      |
      | nul_ext         | InvalidExtension      |
    Then every invalid filter check matched its expected error variant

  Scenario: Dispatch pick_file, pick_files, pick_folder, save_file, and message via plugin bus
    Given a booted DialogPlugin host backed by a mock DialogBackend with responses:
      | command     | value                          |
      | pick_file   | /workspace/open.md             |
      | pick_files  | /workspace/a.rs,/workspace/b.rs |
      | pick_folder | /workspace                     |
      | save_file   | /workspace/notes.md            |
      | message     | Ok                             |
    When the bus dispatches dialog command "pick_file" with payload "{}"
    And the bus dispatches dialog command "pick_files" with payload "{}"
    And the bus dispatches dialog command "pick_folder" with payload "{}"
    And the bus dispatches dialog command "save_file" with payload "{}"
    And the bus dispatches dialog command "message":
      """json
      {"title":"Saved","description":"Done","level":"info","buttons":"ok"}
      """
    Then the dialog result events match:
      | kind               | contains           |
      | pick_file_result   | /workspace/open.md |
      | pick_files_result  | /workspace/b.rs    |
      | pick_folder_result | /workspace         |
      | save_file_result   | /workspace/notes.md |
      | message_result     | "ok"               |

  Scenario: Emit error events for malformed JSON, invalid filters, and backend failures while ignoring unknown events
    Given a booted DialogPlugin host backed by an empty mock DialogBackend
    When the bus dispatches dialog command "pick_file" with payload "{invalid json"
    And the bus dispatches dialog command "pick_file":
      """json
      {"filters":[{"name":"Broken","extensions":[]}]}
      """
    And the mock dialog backend is configured to fail with "xdg-portal crashed"
    And the bus dispatches dialog command "pick_folder" with payload "{}"
    And the bus dispatches a foreign plugin event "other" / "pick_file" and unknown dialog kind "unknown_kind"
    Then the emitted dialog error events contain:
      | substring               |
      | serialize or deserialize |
      | at least one extension  |
      | xdg-portal crashed      |
    And the mock dialog backend was invoked only 1 time

  Scenario Outline: Evaluate MessageDialogResult::is_confirmed across all variants
    When I evaluate MessageDialogResult variant "<variant>"
    Then is_confirmed equals "<confirmed>"

    Examples:
      | variant | confirmed |
      | Yes     | true      |
      | Ok      | true      |
      | No      | false     |
      | Cancel  | false     |
      | Custom  | false     |

  Scenario: Record alerts and confirms on WebDialogBackend and reject filesystem pickers as Unsupported
    Given a WebDialogBackend with default_confirm "true"
    When I display web message dialogs:
      | title  | buttons  | expected_result |
      | Notice | Ok       | Ok              |
      | Delete | YesNo    | Yes             |
      | Save   | OkCancel | Ok              |
    Then the web dialog backend recorded 3 message requests
    And web filesystem dialog operations pick_file, pick_files, pick_folder, and save_file all fail with "Unsupported"
    Given a WebDialogBackend with default_confirm "false"
    When I display web message dialogs:
      | title   | buttons     | expected_result |
      | Discard | OkCancel    | Cancel          |
      | Remove  | YesNo       | No              |
      | Close   | YesNoCancel | Cancel          |
    Then the web dialog backend recorded 3 message requests

  Scenario: Detach AppHandle on shutdown so subsequent direct dialog calls do not emit events
    Given a directly booted DialogPlugin backed by a mock DialogBackend returning "/workspace/attached.txt"
    When I call direct pick_file before shutdown
    Then the host received 1 "pick_file_result" event
    When I invoke on_shutdown on the DialogPlugin
    And I call direct pick_file after shutdown
    Then the direct call succeeds and emits 0 new plugin events

  Scenario Outline: Support ALL_ENGINES compatibility for DialogPlugin
    When I register DialogPlugin on engine "<engine>" and target "<target>"
    Then dialog plugin registration result is "ok"

    Examples:
      | engine | target |
      | Iced   | Macos  |
      | Gpui   | Linux  |
      | Web    | Wasm   |
      | Tui    | Linux  |
