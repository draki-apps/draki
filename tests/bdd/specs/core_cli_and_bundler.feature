Feature: Core CLI Toolchain and Cross-Platform Bundler
  As a Draki application developer
  I want reliable CLI command parsing, project scaffolding, manifest synchronization, and pure-Rust cross-platform bundling
  So that Draki apps build and ship deterministically across macOS, Linux, Windows, and WebAssembly

  @cli
  Scenario: Normalize argv for direct draki and cargo draki invocations
    Given CLI argv normalization cases:
      | argv                                                       | expected                                           |
      | cargo-draki draki build --release                          | cargo-draki build --release                        |
      | /usr/local/bin/cargo-draki draki sync                      | /usr/local/bin/cargo-draki sync                    |
      | C:\Users\dev\.cargo\bin\cargo-draki.exe draki init my-app  | C:\Users\dev\.cargo\bin\cargo-draki.exe init my-app |
      | CARGO-DRAKI.EXE draki init draki                           | CARGO-DRAKI.EXE init draki                         |
      | draki build --codegen-only                                 | draki build --codegen-only                         |
      | cargo-draki build                                          | cargo-draki build                                  |
      | draki draki build                                          | draki draki build                                  |
    When each argv sequence is normalized
    Then every normalized argv sequence matches its expected output
    And clap parses direct "draki" and "cargo draki" build flags identically
    And clap parses the "update" visible alias as Sync with dry-run

  @cli
  Scenario Outline: Scaffold new Draki application for engine <engine>
    Given an empty temporary project directory
    When init_project scaffolds engine "<engine>" with package name "<pkg>"
    Then the scaffolded project contains "draki.json", "Cargo.toml", "package.json", "tsconfig.json", and "src/main.rs"
    And the scaffolded project does not generate a "build.rs" file
    And the scaffolded draki.json configures engine "<engine>"
    And the scaffolded Cargo.toml depends on "<crate_dep>"
    And the scaffolded package.json depends on "<npm_pkg>"
    And the scaffolded src/main.rs contains "<main_marker>"

    Examples:
      | engine | pkg           | crate_dep       | npm_pkg          | main_marker        |
      | iced   | demo-iced-app | draki-iced-core | @draki/iced-core | App::run()         |
      | gpui   | demo-gpui-app | draki-gpui-core | @draki/gpui-core | App::run()         |
      | web    | demo-web-app  | draki-web-core  | @draki/web-core  | draki_web_core     |

  @cli
  Scenario: Refuse to scaffold over an existing draki.json
    Given an empty temporary project directory
    And init_project scaffolds engine "iced" with package name "existing-app"
    When init_project attempts to scaffold engine "gpui" in the same directory
    Then the scaffolding fails with an existing draki.json error

  @cli
  Scenario: Parse DrakiConfig and merge plugin bundle metadata
    Given a draki.json configuration document:
      """json
      {
        "engine": "gpui",
        "defaultTheme": "light",
        "devtools": true,
        "window": {
          "title": "Studio",
          "width": 1440,
          "height": 900,
          "transparentTitlebar": true
        },
        "plugins": [
          "screenshot",
          "deep-link:studio-link",
          "@draki/plugin-notification",
          "draki-plugin-global-hotkey"
        ],
        "bundle": {
          "productName": "Draki Studio",
          "urlSchemes": ["drakistudio"]
        }
      }
      """
    When DrakiConfig parses the document and resolves plugin bundle metadata for "draki-studio"
    Then the parsed config uses engine "gpui" with default theme "light" and devtools enabled
    And the resolved macOS Info.plist includes "NSScreenCaptureUsageDescription", "NSUserNotificationAlertStyle", and "NSAppleEventsUsageDescription"
    And the resolved URL schemes include "drakistudio" and "studio-link" across macOS, Linux, and Windows
    And parsing malformed draki.json returns a ConfigError::ParseFailed error

  @cli
  Scenario: Filter Draki-prefixed npm packages and reject incompatible engines or targets
    Given npm package prefix test cases:
      | package                  | is_draki | bare_name             |
      | @draki/core@^0.1.0       | true     | @draki/core           |
      | @draki/iced-core         | true     | @draki/iced-core      |
      | draki-webview@1.2.3      | true     | draki-webview         |
      | @acme/draki-audio@latest | true     | @acme/draki-audio     |
      | react@19.0.0             | false    | react                 |
      | tailwind-merge           | false    | tailwind-merge        |
      | @acme/not-draki          | false    | @acme/not-draki       |
      | draki-                   | false    | draki-                |
      | @draki/                  | false    | @draki/               |
    When package prefix classification and name extraction run
    Then every package classification and extracted bare name matches
    And a GPUI-only package manifest is rejected for an "iced" project
    And a WASM-only package manifest is rejected for target "macos"

  @cli
  Scenario: Sync Cargo dependencies by merging features while preserving path and workspace entries
    Given an empty temporary project directory
    And a project Cargo.toml with existing path and workspace dependencies
    And Draki package manifests requiring merged features and a new crate
    When plan_crate_sync computes Cargo sync actions for engine "iced"
    Then existing path and workspace crate sources are preserved with only missing features added
    And duplicate features across packages are merged and sorted without duplication
    And missing registry crates are planned with their version and flags

  @cli
  Scenario: Build engine rustc cfg environment while preserving ambient flags
    When build_engine_cfg_env runs for engine "gpui" with ambient encoded flags "-C\u001fopt-level=2" and fallback RUSTFLAGS "-D warnings"
    Then CARGO_ENCODED_RUSTFLAGS preserves "-C" and "opt-level=2" with precedence over RUSTFLAGS
    And CARGO_ENCODED_RUSTFLAGS emits engine cfg flags for "gpui"
    When build_engine_cfg_env runs for engine "web" with only ambient RUSTFLAGS "-C target-feature=+simd128"
    Then CARGO_ENCODED_RUSTFLAGS preserves "-C" and "target-feature=+simd128"
    And CARGO_ENCODED_RUSTFLAGS emits engine cfg flags for "web"

  @cli
  Scenario: Format targets capability report in text and JSON
    When format_targets_output runs for all engines in text mode
    Then the text targets report lists "iced", "gpui", and "web"
    When format_targets_output runs filtered to engine "web" in JSON mode
    Then the JSON targets report contains only engine "web" with wasm bundle support

  @cli
  Scenario: Build dev debug cargo args, watched source filters, and recording environment
    When build_cargo_debug_args runs for Iced with devtools and time-travel enabled
    Then the Cargo args include "--features" with "draki-iced-core/devtools,iced/time-travel"
    When build_devtools_env_with_recording runs with record_out "trace.mp4" and record_fps 120
    Then the environment enables DRAKI_DEVTOOLS, DRAKI_DEVTOOLS_RECORD, DRAKI_DEVTOOLS_OVERLAY, and clamps FPS to "60"
    And watched source filtering accepts "app/page.tsx" and rejects "src/generated/mod.rs" and "node_modules/pkg/index.ts"
    And the formatted debug banner includes the active recording output path and pointer overlay status

  @cli
  Scenario: Parse multi-engine draki.json targets and resolve isolated per-engine configs
    Given a draki.json configuration document:
      """json
      {
        "engine": "iced",
        "devtools": true,
        "plugins": ["mdx", "screenshot"],
        "bundle": {
          "identifier": "dev.draki.multi",
          "productName": "Draki Multi",
          "version": "2.0.0"
        },
        "targets": {
          "iced": {
            "outDir": "./src/generated/iced",
            "fileName": "iced_mod.rs"
          },
          "gpui": {
            "outDir": "./src/generated/gpui",
            "defaultTheme": "light",
            "plugins": ["mdx", "global-hotkey"]
          },
          "web": {
            "outDir": "./src/generated/web",
            "devtools": false,
            "plugins": [],
            "web": {
              "mountId": "multi-root",
              "useHashRouting": true
            },
            "bundle": {
              "targets": ["wasm"]
            }
          }
        }
      }
      """
    When DrakiConfig parses the multi-engine document and resolves all configured engines
    Then configured_engines lists "iced", "gpui", and "web"
    And each resolved target isolates its outDir, plugins, devtools, and bundle settings
    And a targets-only draki.json defaults to its first canonical engine and rejects unconfigured engines
    And resolve_all_engines rejects colliding output paths across configured engines

  @cli
  Scenario: Parse multi-engine CLI flags and materialize isolated codegen configs
    Given an empty temporary project directory
    When clap parses "--engine" and "--all-engines" flags across build, run, dev, bundle, and eval
    Then every subcommand captures its engine override and rejects conflicting "--engine" with "--all-engines"
    And prepare_resolved_codegen_config materializes an isolated single-engine JSON config and removes it on drop

  @bundler
  Scenario: Plan desktop and web bundles and reject unsupported targets or formats
    When plan_bundle runs for Web engine without an explicit target
    Then the planned bundle defaults to triple "wasm32-unknown-unknown" and format "wasm"
    When plan_bundle runs for Iced engine targeting "x86_64-unknown-linux-gnu"
    Then the planned bundle targets platform "linux" with default Linux formats
    And plan_bundle rejects unknown target triple "mips64-unknown-plan9"
    And plan_bundle rejects "web" targeting "x86_64-unknown-linux-gnu"
    And plan_bundle rejects format "dmg" on Linux target "x86_64-unknown-linux-gnu"

  @bundler
  Scenario: Resolve native, WASM, cross, and cargo-xwin compilation runners
    Given runner resolution matrix:
      | requested | host                     | target                   | platform | expected   |
      | auto      | aarch64-apple-darwin     | aarch64-apple-darwin     | macos    | cargo      |
      | auto      | x86_64-unknown-linux-gnu | wasm32-unknown-unknown   | wasm     | cargo      |
      | auto      | x86_64-unknown-linux-gnu | aarch64-apple-darwin     | macos    | cross      |
      | auto      | x86_64-unknown-linux-gnu | aarch64-unknown-linux-gnu | linux   | cross      |
      | auto      | aarch64-apple-darwin     | x86_64-pc-windows-msvc   | windows  | cargo-xwin |
      | cross     | aarch64-apple-darwin     | aarch64-apple-darwin     | macos    | cross      |
    When resolve_runner evaluates every row in the matrix
    Then every resolved build runner matches its expected runner
    And plan_build_command produces cargo xwin args for Windows MSVC and underscore wasm path for WASM

  @bundler
  Scenario: Rsyncable DEFLATE and GZIP writers guarantee deterministic chunks and high differential reuse
    Given a deterministic 512 KiB synthetic binary payload
    When the payload is compressed with RsyncableDeflateWriter using 17-byte and 4096-byte writes
    Then both raw DEFLATE streams are byte-for-byte identical and roundtrip losslessly
    When the payload is compressed with RsyncableGzipWriter before and after an early 64-byte mutation
    Then the GZIP header sets deterministic MTIME=0 and OS=3 and roundtrips losslessly
    And the v2 BlockMap differential DownloadPlan reuses more than 60 percent of the mutated GZIP archive

  @bundler
  Scenario: Write update manifest with SHA-256 digests and v2 blockmaps for file artifacts only
    Given a temporary bundler workspace with a file artifact and a directory artifact
    When write_update_manifest generates update-manifest.json
    Then the file artifact entry contains a 64-char SHA-256 matching sha256_bytes and a valid gzip v2 .blockmap
    And the directory artifact entry contains a deterministic SHA-256 and omits blockmap fields

  @bundler
  Scenario: Package macOS .app, pure-Rust UDIF .dmg, and Buddy .DS_Store without external tools
    Given a temporary bundler project with a dummy native binary and sample bundle config
    When bundle_project packages macOS "app" and "dmg" artifacts without external tools
    Then the generated .app contains a valid Info.plist with plugin keys, URL schemes, document types, and AppIcon.icns
    And the generated .dmg carries a UDIF koly trailer, passes pure-Rust HFS+ verification, and includes /Applications and .DS_Store
    And standalone generate_ds_store encodes a Bud1 allocator with DSDB superblock and 5 sorted records

  @bundler
  Scenario: Package deterministic Linux .deb and .AppDir archive with zeroed timestamps
    Given a temporary bundler project with nested resources and a dummy Linux binary
    When bundle_project packages Linux "deb" and "appimage" twice with reversed resource ordering
    Then both .deb files are byte-for-byte identical with zeroed ar, gzip, and tar timestamps
    And both .AppDir.tar.gz archives are byte-for-byte identical and contain an executable AppRun launcher
    And the .deb archive contains valid debian-binary, control metadata, usr/bin binary, and desktop MIME types

  @bundler
  Scenario: Package Windows portable .zip and generate NSIS script and WiX v4 manifest
    Given a temporary bundler project with resources and a dummy Windows binary
    When bundle_project packages Windows "zip" twice with reversed resource ordering
    Then both portable .zip archives are byte-for-byte identical with default DOS timestamps and sorted entries
    When generate_nsis_script renders the NSIS installer script
    Then the NSIS script uses non-solid "SetCompressor zlib", escapes special characters, and registers URL schemes and file associations
    When generate_wix_manifest renders perUser and perMachine WiX v4 manifests
    Then the perUser WiX manifest satisfies ICE38 and ICE64 under LocalAppDataFolder
    And the perMachine WiX manifest clamps MSI version numbers, escapes UpgradeCode XML, and targets ProgramFiles64Folder
    And build_msi_installer fails cleanly with MissingExternalTool for "wix" when tool paths are empty

  @bundler
  Scenario: Package WASM PWA bundle with mount_id DOM root, canvas_id fallback, and XSS escaping
    Given a temporary bundler project with a minimal WebAssembly module
    When bundle_project packages a WASM bundle with mount_id "draki-app"
    Then index.html mounts a "<div id=\"draki-app\"></div>" DOM root without a canvas element
    And manifest.json and 192px/512px PNG icons are emitted
    When bundle_project packages a WASM bundle with malicious HTML title, styles, and unsafe canvas_id
    Then index.html escapes all HTML and style-closing payloads and falls back to safe canvas_id "draki-canvas"
