@headless @runtime
Feature: Core Runtime Lifecycle, Theme, Engine Capabilities, Clock, and Debug Registries
  As a Draki host engine author
  I want engine-agnostic lifecycle management, theme state, target capabilities, animation clocks, and debug registries
  So that Iced and GPUI shells share deterministic core runtime behavior

  Scenario: AppLifecycle validates plugin uniqueness, target and engine compatibility, and conditional registration
    Given an AppLifecycle configured for engine "gpui" and target "wasm" with queue capacity 4
    When a desktop-only plugin is registered strictly via register_plugin
    Then registration fails with PluginError::UnsupportedPlatform
    When the desktop-only plugin is registered conditionally via register_plugin_if_supported
    Then conditional registration returns false without error
    When an engine-restricted plugin for "iced" is registered strictly on engine "gpui"
    Then registration fails with PluginError::UnsupportedEngine
    When a compatible plugin "metrics" is registered twice
    Then the first registration succeeds and the second fails with PluginError::DuplicatePlugin

  Scenario: AppLifecycle boots in order, is idempotent, and rolls back on plugin or user hook boot failure
    Given an AppLifecycle with plugins "alpha" and "beta" where "beta" fails during boot
    When boot() is invoked
    Then boot() returns PluginError::InitFailed for "beta" and "alpha" is rolled back via on_shutdown
    Given an AppLifecycle with plugin "alpha" and a failing user on_boot hook
    When boot() is invoked
    Then boot() returns PluginError::InitFailed for "user" and "alpha" is rolled back via on_shutdown
    When boot() is invoked on an already shut down AppLifecycle
    Then boot() fails with PluginError::OperationFailed

  Scenario: AppLifecycle dispatches events and executes reverse-order idempotent RAII shutdown on Drop
    Given an AppLifecycle with two recording plugins, a SystemEventListener, user boot/shutdown hooks, and bundle metadata
    When boot() is called twice, notify_window_ready("main") fires, route and theme events are dispatched, and the lifecycle is dropped
    Then bundle metadata deduplicates URL schemes and preserves plist entries
    And hooks execute in order boot(first, second, user), window(first, second), route(first, second), and reverse shutdown(user, second, first)
    And the SystemEventListener observes Booted, WindowReady, RouteChanged, ThemeChanged, and ShuttingDown exactly once

  Scenario: AppHandle enforces bounded command queue backpressure and channel helpers
    Given an AppLifecycle with command queue capacity 2
    When two commands are sent via AppHandle navigation, theme, window, and plugin helpers
    Then both commands succeed and a third send fails with PluginError::CommandQueueFull
    When the CommandReceiver drains all queued commands
    Then drained commands match the exact enqueued order and further try_recv returns CommandTryRecvError::Empty
    When the lifecycle and all receivers are dropped
    Then sending on AppHandle fails with PluginError::CommandChannelClosed

  Scenario: ThemeContext resolves Light, Dark, and System theme preferences and toggles cleanly
    Given a default ThemeMode
    When ThemeMode is toggled twice and ThemeContext snapshots are built for System, Light, and Dark preferences
    Then ThemeMode starts Dark, toggles to Light and back to Dark, and ThemeContext reports is_dark, is_light, is_system, and as_str accurately

  Scenario: EngineKind and TargetPlatform declare capabilities, parse triples and bundles, and merge rustc cfg flags
    Given all supported Draki engines and target triples
    When target triples, bundle formats, engine capabilities, and rustc_cfg_flags are inspected
    Then TargetPlatform::from_triple and BundleFormat::parse map valid inputs and reject unknown strings
    And Iced and Gpui support desktop plus Wasm
    And merge_cargo_encoded_rustflags respects CARGO_ENCODED_RUSTFLAGS precedence, preserves user flags and lookalikes, and stays idempotent across engine switches

  Scenario: AnimClock and anim_debug control periodic waveforms, time scaling, pausing, scrubbing, and replay epochs
    Given a reset global anim_debug controller
    When AnimClock waveforms are sampled at key elapsed phases and anim_debug applies scale, pause, scrub, non-finite inputs, and replay
    Then AnimClock::pulse, bounce_offset, and spin_radians stay within exact analytical ranges
    And anim_debug clamps time_scale into [0.05, 8.0], rejects NaN/Inf, clamps scrub >= 0, increments replay_epoch monotonically, and resets cleanly

  Scenario: chart_debug merges per-chart overrides, resolves global precedence, and upserts live chart snapshots
    Given cleared global chart_debug overrides and live chart stores
    When global and per-chart ChartOverride patches and LiveChartSnapshot updates are recorded and cleared
    Then overrides merge non-None fields incrementally, clear single or all entries cleanly, and live snapshots upsert by chart_id

  Scenario: MockIoHub loads JSON seeds, honors thread-local scoping, and records a canonical monotonic journal
    Given a scoped MockIoHub initialized from a JSON seed with clipboard, FIFO dialog queues including cancel, secret store, and JSONL journal output
    When clipboard, dialog, notification, opener, secret store, and screenshot mock operations are executed through global_hub()
    Then dialog pops seeded responses including explicit cancel before falling back to defaults
    And secret store resolves bare and service-scoped keys without leaking secret values into the journal
    And the in-memory journal and flushed JSONL file record strictly monotonic sequence numbers matching every operation
