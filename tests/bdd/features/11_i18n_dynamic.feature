@headless @iced @gpui @tui @web
Feature: Compile-Time and Dynamic Runtime Internationalization (i18n) Plugin
  As a Draki application developer
  I want an external i18n plugin extending Draki core without modifying core packages
  So that UI copy is validated at compile time, compiled to zero-JS reactive Rust, and supports dynamic runtime catalogs, overrides, CLDR plurals, and RTL layout direction

  @ts
  Scenario: Compile-time catalog definition flattens nested keys and validates key and placeholder parity
    Given a multi-locale catalog defined with flat and nested message dictionaries
    When the catalog is validated via defineCatalog and validateCatalogs
    Then nested entries like "nav.home" and "nav.settings" are flattened to dot-keys
    And missing translation keys across locales raise StaticEvalError
    And invalid BCP-47 locale tags and duplicate canonicalized locales raise StaticEvalError
    And placeholder mismatches between locales raise StaticEvalError

  @ts
  Scenario: Reactive locale switching updates text and RTL text direction across en, zh-Hans, and ar
    Given a TSX page using useI18n with "en", "zh-Hans", and "ar" catalogs
    And a root container bound to data-dir={i18n.dir}
    When the user triggers i18n.setLocale("zh-Hans"), i18n.setLocale("ar"), or i18n.cycleLocale()
    Then each action atomically updates UI locale state and dispatches pluginEffect("i18n", "set_locale", ...)
    And i18n.isRtl evaluates to true and i18n.dir resolves to "rtl" for "ar"
    And the page evaluates to canonical IR and compiles cleanly for both Iced and GPUI targets

  @ts
  Scenario: Dynamic interpolation and Trans component bind reactive UI state and contract model values
    Given a TSX page with useUiState variables and a contract model proxy
    When translations use i18n.t("greeting", { name }) and <Trans i18n={i18n} id="files" values={{ count, name }} />
    Then static parameters fold at compile time without runtime formatting overhead
    And dynamic StrExpr, NumExpr, and model bindings compile to draki_ops str_fmt, str_concat, and select_str expressions

  @rust @ts
  Scenario: CLDR cardinal plural and ICU select formatting across language families
    Given an I18nEngine formatting ICU plural and select templates
    When cardinal plural and select templates are evaluated across language families
    Then English and German match 1 as one and 0 or 2+ as other while honoring explicit zero and =0/=1 exact matches
    And East Asian locales zh, ja, and ko always resolve to other
    And French treats 0 and 1 as one and 2+ as other
    And Russian resolves one (1, 21), few (2-4, 22-24), many (0, 5-20, 11-14), and other (non-integers)
    And Polish resolves one (1), few (2-4, 22-24), many (0, 5-21, 12-14), and other (non-integers)
    And Arabic resolves zero (0), one (1), two (2), few (n % 100 in 3-10), many (n % 100 in 11-99), and other (100, 101, 102, 200, non-integers)
    And select blocks interpolate nested variables and escaped {{literal}} braces cleanly

  @rust
  Scenario: Runtime dynamic JSON and file catalog loading extends locales without recompiling
    Given a running Draki AppLifecycle with I18nPlugin registered
    When load_catalog_json or pluginEffect("i18n", "load_json", [locale, json]) loads nested JSON for a new locale
    And load_catalog_file or pluginEffect("i18n", "load_file", [locale, path]) loads a JSON file from disk
    Then nested JSON objects are flattened into dot-keys and made available immediately
    And a CatalogLoaded event is delivered to listeners and broadcast as a PluginEvent

  @rust @ts
  Scenario: Runtime OTA translation overrides take priority over loaded catalogs and support dynamic key lookup
    Given an I18nEngine with loaded startup and dynamic catalogs
    When set_override or pluginEffect("i18n", "set_override", [locale, key, template]) installs an OTA patch
    Then translations resolve the override before the underlying catalog entry
    And tDynamic(key, targetSetter, params) dispatches pluginEffect("i18n", "resolve", ...) and writes the formatted reply into targetSetter
    And remove_override or clear_overrides (per-locale or global) restores the underlying catalog values

  @rust @ts
  Scenario: BCP-47 canonicalization, fallback chain resolution, and per-locale direction overrides
    Given catalogs loaded for "en" (default), "zh", "zh-Hant", and "zh-Hant-TW"
    When the active locale is set to "zh_hant_tw"
    Then the locale canonicalizes to "zh-Hant-TW"
    And key lookups walk "zh-Hant-TW" -> "zh-Hant" -> "zh" -> "en" in order
    And per-locale direction overrides inherit across subtag fallbacks until cleared

  @rust
  Scenario: Missing-key policies, error handling, and structured I18nEvent notifications
    Given an I18nEngine with an I18nEventListener and AppHandle attached
    When a missing translation key is requested under ReturnKey, ReturnEmpty, and CustomPlaceholder policies
    Then each policy returns the configured fallback text and emits MissingKey events
    And malformed JSON, missing catalog files, invalid keys, and malformed plugin command payloads report typed I18nError or "error" PluginEvent messages without panicking
    And shutting down the lifecycle or dropping I18nPlugin detaches the AppHandle cleanly via RAII
