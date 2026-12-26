@bdd @headless @plugin @secret-store
Feature: Secret Store Plugin
  As a Draki desktop and web developer
  I want redacted credential storage with strict validation, rotation, and keychain metadata
  So that sensitive tokens never leak into logs and work uniformly across engines

  @rust
  Scenario Outline: CRUD, rotate, exists, and NotFound behavior on <backend>
    Given a SecretStore backed by "<backend>" for service "dev.draki.auth"
    Then key "api_token" does not exist and get/delete return NotFound
    When I set key "api_token" to "token-v1"
    Then key "api_token" exists and exposes "token-v1"
    When I rotate key "api_token" to "token-v2"
    Then rotate returned previous secret "token-v1" and get now exposes "token-v2"
    When I delete key "api_token"
    Then key "api_token" does not exist and get/delete return NotFound

    Examples:
      | backend    |
      | in-memory  |
      | web-session |

  @rust
  Scenario: Service and key validation rejects blank, padded, and control-character identifiers
    Then SecretStore rejects invalid service identifiers with InvalidService:
      | service |
      |         |
      | blank   |
      | padded  |
      | newline |
      | nul     |
    And SecretStore rejects invalid keys on set, get, exists, rotate, and delete with InvalidKey:
      | key     |
      |         |
      | blank   |
      | padded  |
      | cr      |
      | nul     |

  @rust
  Scenario: SecretValue masks Debug and Display as [REDACTED] and implements constant-time equality
    Given a SecretValue holding "super-secret-api-token-98765"
    Then Debug formatting equals "SecretValue(\"[REDACTED]\")" and Display equals "[REDACTED]"
    And neither Debug nor Display nor backend Debug leaks the raw secret
    And constant-time equality matches equal values and rejects differing bytes and lengths

  @rust
  Scenario: Bundle metadata exports keychain-access-groups entitlement and supports ALL_ENGINES
    When I configure SecretStorePlugin with keychain access group "TEAM123.dev.draki.shared"
    Then merged bundle metadata contains entitlement "keychain-access-groups:TEAM123.dev.draki.shared"
    And configuring a blank keychain access group fails with InvalidService
    And SecretStorePlugin registers cleanly across ALL_ENGINES including Iced, Gpui, Tui, and Web on Wasm
