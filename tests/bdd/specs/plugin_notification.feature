@headless @plugin @notification
Feature: Notification Builder Validation, Bus Delivery, Loopback Suppression, and Web Backend
  As a Draki application developer
  I want validated notification payloads, reliable bus delivery/error events, and web recording support
  So that desktop and web apps dispatch system notifications safely without feedback loops

  Scenario Outline: Build NotificationRequest with each NotificationUrgency level
    When I build a NotificationRequest with title "Build Status", body "Completed", subtitle "CI", sound "Ping", timeout 5000, and urgency "<urgency>"
    Then the built notification has title "Build Status", body "Completed", subtitle "CI", sound "Ping", timeout 5000, and urgency "<urgency>"

    Examples:
      | urgency  |
      | Low      |
      | Normal   |
      | Critical |

  Scenario Outline: Reject empty or whitespace-only notification titles
    When I attempt to build a NotificationRequest with title "<raw_title>"
    Then the notification build fails with "EmptyTitle"

    Examples:
      | raw_title |
      | empty     |
      | spaces    |
      | tabs      |

  Scenario: Dispatch delivered and failed events over the plugin bus and suppress loopback
    Given a booted NotificationPlugin host backed by a mock NotificationBackend
    When the bus dispatches notification "send":
      """json
      {"title":"Event Alert","body":"Dispatched via bus","urgency":"low"}
      """
    And the bus dispatches notification "send" with raw payload "{not valid json"
    And the bus dispatches notification "send":
      """json
      {"title":"   "}
      """
    And the mock notification backend is configured to fail with "dbus unavailable"
    And the bus dispatches notification "send":
      """json
      {"title":"Failing Alert"}
      """
    And the bus dispatches loopback notification events "delivered" and "failed" and foreign plugin event "other" / "send"
    Then the mock notification backend delivered 1 notification titled "Event Alert"
    And the emitted notification events match:
      | kind      | contains                            |
      | delivered | Event Alert                         |
      | failed    | invalid notification event payload  |
      | failed    | notification title must not be empty |
      | failed    | dbus unavailable                    |

  Scenario: Record and clear sent notifications on WebNotificationBackend
    Given a WebNotificationBackend plugin
    When I send web notification titled "Deploy Ready" with body "Web bundle built" and urgency "Normal"
    And I send web notification titled "Disk Low" with body "Free up space" and urgency "Critical"
    Then WebNotificationBackend recorded 2 notifications with titles "Deploy Ready,Disk Low"
    When I clear WebNotificationBackend delivered notifications
    Then WebNotificationBackend recorded 0 notifications

  Scenario Outline: Support ALL_ENGINES compatibility for NotificationPlugin
    When I register NotificationPlugin on engine "<engine>" and target "<target>"
    Then notification plugin registration result is "ok"

    Examples:
      | engine | target  |
      | Iced   | Macos   |
      | Gpui   | Linux   |
      | Web    | Wasm    |
      | Tui    | Linux   |
      | Gpui   | Windows |
