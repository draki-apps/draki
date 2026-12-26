@bdd @headless @plugin @updater
Feature: Verified Application Updater Plugin
  As a Draki desktop developer
  I want HTTPS-enforced, SHA-256 and Ed25519 verified full and differential updates
  So that tampered or downgraded packages can never be installed

  @rust
  Scenario: UpdaterConfig enforces HTTPS by default and permits HTTP only with allow_insecure_http
    Then UpdaterConfig rejects plaintext endpoint "http://releases.draki.dev/latest.json" by default
    And UpdaterConfig accepts plaintext endpoint "http://releases.draki.dev/latest.json" when allow_insecure_http is enabled
    And UpdaterConfig rejects non-HTTP scheme "ftp://releases.draki.dev/latest.json" even with allow_insecure_http
    And UpdaterConfig rejects out-of-range full_download_threshold values "0.0,1.5,-0.1"

  @rust
  Scenario: Semver check reports UpToDate, Available, and DowngradeRejected accurately
    Given a mock updater configured at current version "2.0.0" for platform "aarch64-apple-darwin"
    When the remote manifest advertises version "2.0.0"
    Then checking for updates returns UpToDate "2.0.0"
    When the remote manifest advertises version "2.1.0"
    Then checking for updates returns Available "2.1.0"
    When the remote manifest advertises version "1.9.0"
    Then checking for updates fails with DowngradeRejected from "2.0.0" to "1.9.0"

  @rust
  Scenario: SHA-256 verification installs valid artifacts and rejects tampered hashes fail-closed
    Given a mock updater configured at current version "1.0.0" for platform "aarch64-apple-darwin"
    When the remote manifest advertises a valid artifact for version "1.1.0"
    And I check and install the update
    Then the installer runs once with the verified artifact and listener records full lifecycle
    When the transport returns a tampered artifact for version "1.1.0"
    And I attempt to check and install the update
    Then installation fails with IntegrityMismatch and installer call count remains 0

  @rust
  Scenario: Ed25519 signature verification accepts genuine signatures and rejects forged or tampered payloads
    Given a mock updater with an Ed25519 verifying key at current version "1.0.0"
    When the release for version "2.0.0" is signed with the genuine Ed25519 key
    And I check and install the update
    Then the installer runs once with the verified artifact and listener records full lifecycle
    When the release for version "2.0.0" is signed with a forged Ed25519 key
    And I attempt to check and install the update
    Then installation fails with InvalidSignature and installer call count remains 0

  @rust
  Scenario: FastCDC differential blockmap patching reuses unchanged blocks and verifies Ed25519
    Then plan_download_ranges and reconstruct_artifact reassemble patched spans accurately
    Given a 512 KiB baseline artifact and a localized 2 KiB mutated target with valid blockmap and Ed25519 signature
    When I execute download_and_install_differential with the local baseline
    Then differential update succeeds reusing blocks with zero full downloads and installs exact target bytes

  @rust
  Scenario: Bad differential ranges transparently fall back to verified full download, and double tamper fails closed
    Given a 512 KiB baseline artifact and a localized 2 KiB mutated target with valid blockmap and Ed25519 signature
    When differential range bytes are tampered while the full download is genuine
    And I execute download_and_install_differential with the local baseline
    Then updater falls back to full download, verifies Ed25519, and installs exact target bytes
    When both differential range bytes and the full download are tampered
    And I attempt download_and_install_differential with the local baseline
    Then installation fails with IntegrityMismatch and installer call count remains 0

  @rust
  Scenario: Plugin bus "check" emits lifecycle events, enforces DESKTOP_ENGINES and DESKTOP_TARGETS, and detaches on shutdown
    Given a booted desktop UpdaterPlugin lifecycle on engine "Iced" and target "Macos" with available version "2.0.0"
    When I dispatch updater plugin event "check"
    Then AppHandle receives updater lifecycle events "checking,available"
    When the updater lifecycle shuts down
    And I invoke check_for_update directly on the engine after shutdown
    Then AppHandle receives no further updater events
    And UpdaterPlugin enforces DESKTOP_ENGINES and DESKTOP_TARGETS rejecting Wasm and Web
