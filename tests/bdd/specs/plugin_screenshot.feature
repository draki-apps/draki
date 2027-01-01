@bdd @headless @plugin @screenshot
Feature: Screenshot Plugin
  As a Draki desktop and web developer
  I want reliable screen, window, and canvas capture with strict permission and bounds checks
  So that screenshots encode cleanly without leaking OS permissions or touching disk on web

  @rust
  Scenario: Enumerate monitors and windows and capture primary or specific targets
    Given a mock screenshot backend with permission granted
    And mock monitors:
      | id | name      | width | height | is_primary |
      | 10 | Secondary | 4     | 3      | false      |
      | 20 | Primary   | 2     | 1      | true       |
    And mock windows:
      | id | title  | app_name | width | height |
      | 42 | Editor | Draki    | 2     | 1      |
    When I list monitors and windows via ScreenshotPlugin
    Then monitor listing returns 2 monitors with ids "10,20"
    And window listing returns 1 window with id 42 titled "Editor"
    When I capture the primary monitor
    Then the captured image dimensions are 2x1
    When I capture monitor 10
    Then the captured image dimensions are 4x3
    When I capture window 42
    Then the captured image dimensions are 2x1
    When I capture monitor 999
    Then the screenshot operation fails with MonitorNotFound 999
    When I capture window 888
    Then the screenshot operation fails with WindowNotFound 888

  @rust
  Scenario: Primary monitor capture falls back to the first monitor when none is marked primary
    Given a mock screenshot backend with permission granted
    And mock monitors:
      | id | name   | width | height | is_primary |
      | 7  | Left   | 4     | 3      | false      |
      | 8  | Right  | 2     | 1      | false      |
    When I capture the primary monitor
    Then the captured image dimensions are 4x3

  @rust
  Scenario: Primary monitor capture fails with NoMonitors when no displays exist
    Given a mock screenshot backend with permission granted
    When I capture the primary monitor
    Then the screenshot operation fails with NoMonitors

  @rust
  Scenario: Permission preflight rejects captures with PermissionDenied
    Given a mock screenshot backend with permission denied
    And mock monitors:
      | id | name    | width | height | is_primary |
      | 1  | Primary | 4     | 3      | true       |
    And mock windows:
      | id | title | app_name | width | height |
      | 5  | Notes | Draki    | 4     | 3      |
    Then has_screen_permission is false
    When I capture the primary monitor
    Then the screenshot operation fails with PermissionDenied
    When I capture monitor 1
    Then the screenshot operation fails with PermissionDenied
    When I capture window 5
    Then the screenshot operation fails with PermissionDenied

  @rust
  Scenario: RGBA dimension validation, cropping bounds, and PNG or JPEG encoding
    Given a sample 4x3 RGBA captured image
    Then constructing CapturedImage rejects invalid dimensions:
      | width      | height     | byte_len |
      | 0          | 2          | 0        |
      | 2          | 0          | 0        |
      | 2          | 2          | 12       |
      | 4294967295 | 4294967295 | 0        |
    When I crop the captured image at x=1 y=1 width=2 height=2
    Then the cropped image dimensions are 2x2 with exact subregion pixels
    Then cropping rejects invalid bounds with InvalidCropRegion:
      | x          | y          | width | height |
      | 0          | 0          | 0     | 2      |
      | 0          | 0          | 2     | 0      |
      | 3          | 0          | 2     | 1      |
      | 0          | 2          | 1     | 2      |
      | 4294967295 | 0          | 2     | 1      |
      | 0          | 4294967295 | 1     | 2      |
    When I encode the captured image to PNG and JPEG qualities "0,85,200"
    Then the encoded PNG decodes losslessly to the original 4x3 RGBA pixels
    And all encoded JPEGs decode to 4x3 images

  @rust
  Scenario: Desktop plugin bus capture_primary writes PNG file and emits PathBuf JSON
    Given a mock screenshot backend with permission granted
    And mock monitors:
      | id | name    | width | height | is_primary |
      | 1  | Primary | 4     | 3      | true       |
    And a booted desktop lifecycle on engine "Iced" and target "Macos" with ScreenshotPlugin
    When I dispatch plugin event "capture_primary" with an explicit temp path
    Then the emitted plugin event "captured" contains a valid desktop PathBuf PNG on disk
    When I dispatch plugin event "capture_primary" with empty payload
    Then the emitted plugin event "captured" contains a valid desktop PathBuf PNG on disk

  @rust
  Scenario: Desktop plugin bus capture_primary emits error when permission is denied
    Given a mock screenshot backend with permission denied
    And mock monitors:
      | id | name    | width | height | is_primary |
      | 1  | Primary | 4     | 3      | true       |
    And a booted desktop lifecycle on engine "Gpui" and target "Linux" with ScreenshotPlugin
    When I dispatch plugin event "capture_primary" with an explicit temp path
    Then the emitted plugin event "error" matches PermissionDenied and no file was created

  @rust
  Scenario: WebCanvasCaptureBackend emits WebCapturedPayload JSON without writing to disk
    Given a WebCanvasCaptureBackend with a 4x3 synthetic surface
    And a booted web lifecycle on engine "Gpui" and target "Wasm" with ScreenshotPlugin
    When I dispatch plugin event "capture_primary" with an explicit temp path
    Then the emitted plugin event "captured" contains a valid WebCapturedPayload matching 4x3 PNG without touching disk

  @rust
  Scenario: Bundle metadata provides NSScreenCaptureUsageDescription and enforces GUI_ENGINES
    Given a mock screenshot backend with permission granted
    When I configure ScreenshotPlugin with permission reason "Capture workspace snapshots for bug reports."
    Then bundle metadata includes NSScreenCaptureUsageDescription "Capture workspace snapshots for bug reports."
    And default ScreenshotPlugin bundle metadata uses the default permission reason
    And ScreenshotPlugin enforces GUI_ENGINES compatibility on web and NATIVE_GUI_ENGINES on native backends
