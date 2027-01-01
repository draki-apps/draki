@bdd @headless @plugin @deep-link
Feature: Deep Link Plugin
  As a Draki desktop and web developer
  I want RFC 3986 URL scheme registration, cold-start and single-instance deep-link dispatch, and web location parsing
  So that incoming links route safely across desktop OSes and browsers

  @rust
  Scenario: RFC 3986 scheme validation, deduplication, and HTTP policy enforcement
    Then validate_scheme normalizes "Draki" to "draki" and "my+App-2.0" to "my+app-2.0"
    And DeepLinkConfig deduplicates schemes "Draki,drakimark,DRAKI" to "draki,drakimark"
    And DeepLinkConfig rejects an empty scheme list with EmptySchemes
    And validate_scheme rejects invalid or default-blocked schemes:
      | scheme   |
      |          |
      | 1app     |
      | -app     |
      | my_app   |
      | app/path |
      | http     |
      | HTTPS    |
    And DeepLinkConfig with_http_policy allows "HTTPS" and parses "https://draki.dev/docs?v=2#install"

  @rust
  Scenario: Cold-start initial_args and live single-instance events dispatch to route mapper, listener, and opened event
    Given a desktop lifecycle with DeepLinkPlugin for scheme "draki" and route mapper
    And initial launch args:
      | arg                  |
      | draki                |
      | draki://docs/intro   |
      | https://ignored.test |
    When the deep-link lifecycle boots
    Then AppHandle receives deep-link opened "draki://docs/intro" and Navigate "/docs/intro"
    When a single-instance "second-instance" event arrives with args:
      | arg                             |
      | draki                           |
      | draki://notes/99?mode=preview   |
      | other://skip                    |
      | draki://projects/alpha          |
    And malformed and unrelated single-instance events arrive
    Then AppHandle receives deep-link opened "draki://notes/99?mode=preview" and Navigate "/notes/99"
    And AppHandle receives deep-link opened "draki://projects/alpha" and Navigate "/projects/alpha"
    And DeepLinkListener observed 3 deep links in order and no extra commands remain

  @rust
  Scenario: parse_web_location and with_web_location handle query deep_link and hash routes on web
    Then parse_web_location extracts query and hash routes while rejecting disallowed schemes:
      | href                                                                           | matched | expected_scheme | expected_path  |
      | https://app.draki.dev/?deep_link=drakimark%3A%2F%2Fnotes%2F42%3Ftab%3Dedit     | true    | drakimark       | /42            |
      | https://app.draki.dev/?deep_link=%2Fsettings%2Fkeys%3Fp%3D1                    | true    | draki           | /settings/keys |
      | https://app.draki.dev/index.html#/projects/alpha?view=board                    | true    | draki           | /projects/alpha |
      | https://app.draki.dev/?deep_link=javascript%3Aalert(1)                         | false   |                 |                |
      | https://app.draki.dev/?deep_link=evil%3A%2F%2Fbad                              | false   |                 |                |
      | https://app.draki.dev/index.html#plain-anchor                                  | false   |                 |                |
    Given a web lifecycle on engine "Gpui" and target "Wasm" with DeepLinkPlugin and web location "https://app.draki.dev/#/workspace/42?mode=split"
    When the deep-link lifecycle boots
    Then AppHandle receives deep-link opened path "/workspace/42" query "mode=split" and Navigate "/workspace/42"

  @rust
  Scenario: Bundle metadata exports macos_url_schemes, linux_mime_types, and windows_url_schemes
    When I inspect bundle metadata for DeepLinkPlugin schemes "Draki,draki-mark"
    Then macos_url_schemes equals "draki,draki-mark"
    And linux_mime_types equals "x-scheme-handler/draki,x-scheme-handler/draki-mark"
    And windows_url_schemes equals "draki,draki-mark"
