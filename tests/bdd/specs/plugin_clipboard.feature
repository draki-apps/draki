@headless @plugin @clipboard
Feature: Cross-Platform Clipboard Backends, Image Validation, and RAII Watcher
  As a Draki application developer
  I want deterministic clipboard text/image operations and an RAII background change watcher
  So that clipboard sync works reliably on desktop and web without leaking threads or emitting duplicates

  Scenario Outline: Read, write, overwrite, and clear text on InMemoryClipboard and WebClipboard
    Given a fresh "<backend>" clipboard backend
    Then reading clipboard text fails with "Empty"
    When I write clipboard text "hello draki"
    Then reading clipboard text returns "hello draki"
    And reading clipboard image fails with "Empty"
    When I write a valid 2x1 RGBA clipboard image
    Then reading clipboard image returns the 2x1 RGBA image
    And reading clipboard text fails with "Empty"
    When I write clipboard text "back to text"
    Then reading clipboard text returns "back to text"
    When I clear the clipboard
    Then reading clipboard text fails with "Empty"

    Examples:
      | backend   |
      | InMemory  |
      | Web       |

  Scenario: Validate RGBA clipboard images and preserve existing clipboard content on error
    Given a fresh "InMemory" clipboard backend seeded with text "keep-me"
    When I validate invalid clipboard images:
      | case              | expected_error      |
      | zero_width        | ZeroImageDimensions |
      | zero_height       | ZeroImageDimensions |
      | short_buffer      | InvalidImageBuffer  |
      | oversized_buffer  | InvalidImageBuffer  |
      | dimension_overflow| ImageSizeOverflow   |
    Then every invalid image check matched its expected error
    When I write an unvalidated zero-dimension ClipboardImage directly to the backend
    Then the direct image write fails with "ZeroImageDimensions"
    And reading clipboard text still returns "keep-me"

  Scenario: Deduplicate polls, preserve last_seen on transient Occupied, and reset baseline on Empty
    Given an observing clipboard seeded with text "initial" and a started watcher polling every 5ms
    Then starting a watcher with zero poll interval fails with "InvalidPollInterval"
    When the clipboard text changes to "copied-1"
    Then the watcher notifies listener with "copied-1" and emits plugin event "clipboard" / "changed" with "copied-1"
    When 2 unchanged polls of "copied-1" complete
    Then no duplicate watcher events are emitted
    When the clipboard reports transient Occupied for 2 polls and then recovers with "copied-1"
    Then no duplicate watcher events are emitted
    When the clipboard is cleared and 2 Empty polls complete
    Then no duplicate watcher events are emitted
    When the clipboard text changes to "copied-1"
    Then the watcher notifies listener with "copied-1" and emits plugin event "clipboard" / "changed" with "copied-1"

  Scenario: Tear down watcher thread immediately on Drop and on plugin shutdown
    Given a clipboard watcher running with a 60 second poll interval
    When the watcher is dropped
    Then teardown finishes in under 5 seconds
    Given a desktop ClipboardPlugin host with a 60 second watch interval
    When the plugin host boots and then shuts down
    Then teardown finishes in under 5 seconds and backend strong count returns to 2

  Scenario: Skip spawning a background watcher thread on Web engine
    Given an in-memory clipboard backend wrapped in ClipboardPlugin with default watching
    When the clipboard plugin boots on engine "Web" and target "Wasm"
    Then no background watcher thread is spawned and backend strong count remains 2

  Scenario Outline: Support ALL_ENGINES compatibility for ClipboardPlugin
    When I register ClipboardPlugin on engine "<engine>" and target "<target>"
    Then clipboard plugin registration result is "ok"

    Examples:
      | engine | target  |
      | Iced   | Macos   |
      | Gpui   | Linux   |
      | Web    | Wasm    |
      | Tui    | Linux   |
      | Iced   | Windows |
