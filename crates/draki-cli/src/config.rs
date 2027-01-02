use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use derive_more::Display;
use draki_bundler::{
    BundleConfig, LinuxBundleConfig, MacosBundleConfig, UpdaterBundleConfig, WasmBundleConfig,
    WindowsBundleConfig,
};
use draki_runtime::{
    BundleFormat, EngineCapabilities, EngineKind, PluginBundleMetadata, TargetPlatform,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Supported rendering engines for Draki applications.
#[derive(
    Debug,
    Display,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    ValueEnum,
)]
#[display("{}", self.as_str())]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Iced,
    Gpui,
}

impl Engine {
    /// Returns all supported engines in display order.
    pub const fn all() -> &'static [Self] {
        &[Self::Iced, Self::Gpui]
    }

    /// Converts to the runtime [`EngineKind`].
    pub const fn kind(self) -> EngineKind {
        match self {
            Self::Iced => EngineKind::Iced,
            Self::Gpui => EngineKind::Gpui,
        }
    }

    /// Returns the official npm target package for this engine.
    pub const fn package_name(self) -> &'static str {
        self.kind().package_name()
    }

    /// Returns the companion Rust crate for this engine.
    pub const fn companion_crate(self) -> &'static str {
        self.kind().companion_crate()
    }

    /// Returns the canonical lowercase engine identifier.
    pub const fn as_str(self) -> &'static str {
        self.kind().as_str()
    }

    /// Returns the declared build and bundle capabilities for this engine.
    pub const fn capabilities(self) -> EngineCapabilities {
        self.kind().capabilities()
    }

    /// Returns all target platforms supported by this engine.
    pub const fn supported_targets(self) -> &'static [TargetPlatform] {
        self.kind().supported_targets()
    }

    /// Returns `true` if this engine supports building for `target`.
    pub fn supports_target(self, target: TargetPlatform) -> bool {
        self.kind().supports_target(target)
    }

    /// Returns all bundle formats available for `target` under this engine.
    pub fn supported_bundles(self, target: TargetPlatform) -> &'static [BundleFormat] {
        self.kind().supported_bundles(target)
    }

    /// Returns the default bundle formats when `--bundles` is omitted.
    pub fn default_bundles(self, target: TargetPlatform) -> &'static [BundleFormat] {
        self.kind().default_bundles(target)
    }

    /// Returns the `rustc` `--cfg` and `--check-cfg` arguments for this engine.
    pub fn rustc_cfg_flags(self) -> Vec<String> {
        self.kind().rustc_cfg_flags()
    }

    /// Merges this engine's `rustc` cfg flags into a `CARGO_ENCODED_RUSTFLAGS` string.
    pub fn merge_cargo_encoded_rustflags(
        self,
        existing_encoded: Option<&str>,
        existing_rustflags: Option<&str>,
    ) -> String {
        self.kind()
            .merge_cargo_encoded_rustflags(existing_encoded, existing_rustflags)
    }
}

impl From<Engine> for EngineKind {
    fn from(value: Engine) -> Self {
        value.kind()
    }
}

impl From<EngineKind> for Engine {
    fn from(value: EngineKind) -> Self {
        match value {
            EngineKind::Iced => Self::Iced,
            EngineKind::Gpui => Self::Gpui,
        }
    }
}

/// Default initial theme mode emitted into generated Rust code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
    System,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

/// Text direction override for a locale in `draki.json`'s `i18n.directionOverrides`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextDirection {
    Ltr,
    Rtl,
}

impl TextDirection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }
}

/// Optional `@draki/i18n` external `locales/` catalog configuration in `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct I18nConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locales_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_locale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_locale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_partial_locales: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validate: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub direction_overrides: BTreeMap<String, TextDirection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub types_out_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust_out_file: Option<String>,
}

/// Optional `@draki/mdx` compiler diagnostics settings in `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MdxCompileConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub development: Option<bool>,
}

/// Optional Shiki syntax-highlighting theme configuration for `@draki/mdx`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MdxShikiConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<String>,
}

/// Optional Tailwind-Typography-style Prose defaults for `@draki/mdx`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MdxProseConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyable_code: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_line_numbers: Option<bool>,
}

/// Optional compile-time MDX plugin settings in `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MdxConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prose: Option<MdxProseConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shiki: Option<MdxShikiConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compile: Option<MdxCompileConfig>,
}

impl<'de> Deserialize<'de> for MdxConfig {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct StrictMdxMap {
            #[serde(default)]
            prose: Option<MdxProseConfig>,
            #[serde(default)]
            shiki: Option<MdxShikiConfig>,
            #[serde(default)]
            compile: Option<MdxCompileConfig>,
        }

        struct MdxConfigVisitor;

        impl<'de> serde::de::Visitor<'de> for MdxConfigVisitor {
            type Value = MdxConfig;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("struct MdxConfig")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let prose = seq.next_element::<Option<MdxProseConfig>>()?.flatten();
                let shiki = seq.next_element::<Option<MdxShikiConfig>>()?.flatten();
                let compile = seq.next_element::<Option<MdxCompileConfig>>()?.flatten();
                Ok(MdxConfig {
                    prose,
                    shiki,
                    compile,
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                let strict =
                    StrictMdxMap::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(MdxConfig {
                    prose: strict.prose,
                    shiki: strict.shiki,
                    compile: strict.compile,
                })
            }
        }

        deserializer.deserialize_struct(
            "MdxConfig",
            &["prose", "shiki", "compile"],
            MdxConfigVisitor,
        )
    }
}

/// Optional declarative initial window configuration in `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decorations: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resizable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_on_top: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparent_titlebar: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blurred_background: Option<bool>,
    /// macOS accessory activation (no Dock icon). Ignored by non-GPUI targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessory: Option<bool>,
    /// Excludes the window from macOS window switcher cycling and the Window menu.
    /// Ignored by non-GPUI targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_from_switcher: Option<bool>,
}

/// Structured `devtools` options in `draki.json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevToolsOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codemap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_abs_paths: Option<bool>,
}

impl DevToolsOptions {
    /// Returns whether sidecar CodeMap emission/packaging is enabled when DevTools is active.
    pub fn codemap_enabled(&self) -> bool {
        self.codemap.unwrap_or(true)
    }

    /// Returns whether absolute `absFile` paths should be stripped from packaged CodeMaps.
    pub fn strip_abs_paths(&self, default_strip: bool) -> bool {
        self.strip_abs_paths.unwrap_or(default_strip)
    }
}

/// Deserializable `devtools` field accepting either legacy boolean (`"devtools": true`)
/// or object form (`"devtools": { "enabled": true, "codemap": true, "stripAbsPaths": true }`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DevToolsConfigInput {
    #[default]
    Omitted,
    Bool(bool),
    Object(DevToolsOptions),
}

impl DevToolsConfigInput {
    pub fn is_omitted(&self) -> bool {
        matches!(self, Self::Omitted)
    }

    pub fn resolve_top_level(self) -> (bool, DevToolsOptions) {
        match self {
            Self::Omitted => (false, DevToolsOptions::default()),
            Self::Bool(enabled) => (
                enabled,
                DevToolsOptions {
                    enabled: Some(enabled),
                    codemap: None,
                    strip_abs_paths: None,
                },
            ),
            Self::Object(opts) => {
                let enabled = opts.enabled.unwrap_or(true);
                (
                    enabled,
                    DevToolsOptions {
                        enabled: Some(enabled),
                        codemap: opts.codemap,
                        strip_abs_paths: opts.strip_abs_paths,
                    },
                )
            }
        }
    }

    pub fn merge_into(
        self,
        base_enabled: bool,
        base_opts: DevToolsOptions,
    ) -> (bool, DevToolsOptions) {
        match self {
            Self::Omitted => (base_enabled, base_opts),
            Self::Bool(enabled) => (
                enabled,
                DevToolsOptions {
                    enabled: Some(enabled),
                    codemap: base_opts.codemap,
                    strip_abs_paths: base_opts.strip_abs_paths,
                },
            ),
            Self::Object(ov) => {
                let enabled = ov.enabled.unwrap_or(if base_opts.enabled.is_some() {
                    base_enabled
                } else {
                    true
                });
                (
                    enabled,
                    DevToolsOptions {
                        enabled: Some(enabled),
                        codemap: ov.codemap.or(base_opts.codemap),
                        strip_abs_paths: ov.strip_abs_paths.or(base_opts.strip_abs_paths),
                    },
                )
            }
        }
    }
}

impl Serialize for DevToolsConfigInput {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Omitted => serializer.serialize_bool(false),
            Self::Bool(b) => serializer.serialize_bool(*b),
            Self::Object(opts) => opts.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for DevToolsConfigInput {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DevToolsVisitor;

        impl<'de> serde::de::Visitor<'de> for DevToolsVisitor {
            type Value = DevToolsConfigInput;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a boolean or devtools configuration object")
            }

            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(DevToolsConfigInput::Bool(v))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                let opts = DevToolsOptions::deserialize(
                    serde::de::value::MapAccessDeserializer::new(map),
                )?;
                Ok(DevToolsConfigInput::Object(opts))
            }
        }

        deserializer.deserialize_any(DevToolsVisitor)
    }
}

/// Per-engine configuration overrides nested under `targets.<engine>` in `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TargetEngineOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_theme: Option<ThemeMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<bool>,
    #[serde(default, skip_serializing_if = "DevToolsConfigInput::is_omitted")]
    pub devtools: DevToolsConfigInput,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugins: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mdx: Option<MdxConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i18n: Option<I18nConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_plugin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<BundleConfig>,
}

/// Declarative `draki.json` project configuration.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "RawDrakiConfig")]
pub struct DrakiConfig {
    pub schema: Option<String>,
    pub engine: Engine,
    pub engine_package: Option<String>,
    pub app_dir: String,
    pub out_dir: String,
    pub default_theme: ThemeMode,
    pub file_name: String,
    pub format: bool,
    pub devtools: bool,
    pub devtools_options: DevToolsOptions,
    pub window: Option<WindowConfig>,
    pub plugins: Vec<String>,
    pub mdx: Option<MdxConfig>,
    pub i18n: Option<I18nConfig>,
    pub css: Option<String>,
    pub style_plugin: Option<String>,
    pub bundle: Option<BundleConfig>,
    pub targets: BTreeMap<Engine, TargetEngineOverride>,
}

impl Serialize for DrakiConfig {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct DrakiConfigView<'a> {
            #[serde(rename = "$schema", skip_serializing_if = "Option::is_none")]
            schema: &'a Option<String>,
            engine: Engine,
            #[serde(skip_serializing_if = "Option::is_none")]
            engine_package: &'a Option<String>,
            app_dir: &'a str,
            out_dir: &'a str,
            default_theme: ThemeMode,
            file_name: &'a str,
            format: bool,
            devtools: DevToolsConfigInput,
            #[serde(skip_serializing_if = "Option::is_none")]
            window: &'a Option<WindowConfig>,
            #[serde(skip_serializing_if = "<[String]>::is_empty")]
            plugins: &'a [String],
            #[serde(skip_serializing_if = "Option::is_none")]
            mdx: &'a Option<MdxConfig>,
            #[serde(skip_serializing_if = "Option::is_none")]
            i18n: &'a Option<I18nConfig>,
            #[serde(skip_serializing_if = "Option::is_none")]
            css: &'a Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            style_plugin: &'a Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            bundle: &'a Option<BundleConfig>,
            #[serde(skip_serializing_if = "BTreeMap::is_empty")]
            targets: &'a BTreeMap<Engine, TargetEngineOverride>,
        }

        let view = DrakiConfigView {
            schema: &self.schema,
            engine: self.engine,
            engine_package: &self.engine_package,
            app_dir: &self.app_dir,
            out_dir: &self.out_dir,
            default_theme: self.default_theme,
            file_name: &self.file_name,
            format: self.format,
            devtools: self.devtools_config_input(),
            window: &self.window,
            plugins: &self.plugins,
            mdx: &self.mdx,
            i18n: &self.i18n,
            css: &self.css,
            style_plugin: &self.style_plugin,
            bundle: &self.bundle,
            targets: &self.targets,
        };
        view.serialize(serializer)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawDrakiConfig {
    #[serde(rename = "$schema", default)]
    schema: Option<String>,
    #[serde(default)]
    engine: Option<Engine>,
    #[serde(default)]
    engine_package: Option<String>,
    #[serde(default = "default_app_dir")]
    app_dir: String,
    #[serde(default = "default_out_dir")]
    out_dir: String,
    #[serde(default)]
    default_theme: ThemeMode,
    #[serde(default = "default_file_name")]
    file_name: String,
    #[serde(default = "default_format")]
    format: bool,
    #[serde(default)]
    devtools: DevToolsConfigInput,
    #[serde(default)]
    window: Option<WindowConfig>,
    #[serde(default)]
    plugins: Vec<String>,
    #[serde(default)]
    mdx: Option<MdxConfig>,
    #[serde(default)]
    i18n: Option<I18nConfig>,
    #[serde(default)]
    css: Option<String>,
    #[serde(default)]
    style_plugin: Option<String>,
    #[serde(default)]
    bundle: Option<BundleConfig>,
    #[serde(default)]
    targets: BTreeMap<Engine, TargetEngineOverride>,
}

impl TryFrom<RawDrakiConfig> for DrakiConfig {
    type Error = &'static str;

    fn try_from(raw: RawDrakiConfig) -> Result<Self, Self::Error> {
        let engine = match raw.engine {
            Some(engine) => engine,
            None => raw.targets.keys().next().copied().ok_or(
                "missing field `engine` (specify top-level `engine` or a non-empty `targets` map)",
            )?,
        };
        let (devtools, devtools_options) = raw.devtools.resolve_top_level();

        Ok(Self {
            schema: raw.schema,
            engine,
            engine_package: raw.engine_package,
            app_dir: raw.app_dir,
            out_dir: raw.out_dir,
            default_theme: raw.default_theme,
            file_name: raw.file_name,
            format: raw.format,
            devtools,
            devtools_options,
            window: raw.window,
            plugins: raw.plugins,
            mdx: raw.mdx,
            i18n: raw.i18n,
            css: raw.css,
            style_plugin: raw.style_plugin,
            bundle: raw.bundle,
            targets: raw.targets,
        })
    }
}

fn default_app_dir() -> String {
    "./app".to_string()
}

fn default_out_dir() -> String {
    "./src/generated".to_string()
}

fn default_file_name() -> String {
    "mod.rs".to_string()
}

fn default_format() -> bool {
    true
}

impl DrakiConfig {
    /// Creates a new configuration with standard defaults for the given engine.
    pub fn for_engine(engine: Engine) -> Self {
        Self {
            schema: None,
            engine,
            engine_package: None,
            app_dir: default_app_dir(),
            out_dir: default_out_dir(),
            default_theme: ThemeMode::default(),
            file_name: default_file_name(),
            format: default_format(),
            devtools: false,
            devtools_options: DevToolsOptions::default(),
            window: None,
            plugins: Vec::new(),
            mdx: None,
            i18n: None,
            css: None,
            style_plugin: None,
            bundle: None,
            targets: BTreeMap::new(),
        }
    }

    /// Validates all configured engines, target overrides, and output path non-collision rules.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.resolve_all_engines().map(|_| ())
    }

    /// Returns whether sidecar CodeMap packaging is enabled when DevTools is active.
    pub fn devtools_codemap_enabled(&self) -> bool {
        self.devtools_options.codemap_enabled()
    }

    /// Returns whether absolute `absFile` paths should be stripped from packaged CodeMaps.
    pub fn devtools_strip_abs_paths(&self, default_strip: bool) -> bool {
        self.devtools_options.strip_abs_paths(default_strip)
    }

    /// Returns the serializable `devtools` configuration preserving structured options
    /// (`codemap`, `stripAbsPaths`) when configured, or boolean form otherwise.
    pub fn devtools_config_input(&self) -> DevToolsConfigInput {
        if self.devtools_options.codemap.is_some()
            || self.devtools_options.strip_abs_paths.is_some()
        {
            DevToolsConfigInput::Object(DevToolsOptions {
                enabled: Some(self.devtools),
                codemap: self.devtools_options.codemap,
                strip_abs_paths: self.devtools_options.strip_abs_paths,
            })
        } else {
            DevToolsConfigInput::Bool(self.devtools)
        }
    }

    /// Returns all engines configured in this `draki.json`, starting with the default `engine`
    /// followed by any additional engines declared under `targets` in canonical order.
    pub fn configured_engines(&self) -> Vec<Engine> {
        let mut engines = vec![self.engine];
        for &target_engine in self.targets.keys() {
            if !engines.contains(&target_engine) {
                engines.push(target_engine);
            }
        }
        engines
    }

    /// Returns `true` when this configuration declares more than one target engine.
    pub fn is_multi_engine(&self) -> bool {
        self.configured_engines().len() > 1
    }

    /// Resolves a concrete single-engine [`DrakiConfig`] for `engine` (or the default `self.engine`
    /// when `None`), merging any per-engine overrides from `targets.<engine>`.
    ///
    /// - When `targets` is non-empty, passing an explicit `Some(requested)` engine that is neither
    ///   `self.engine` nor present in `targets` returns [`ConfigError::UnconfiguredEngine`].
    /// - When `targets` is empty (standard single-engine config), passing `Some(requested)` acts as
    ///   a CLI override for `engine`.
    pub fn resolve_for_engine(&self, engine: Option<Engine>) -> Result<Self, ConfigError> {
        let target_engine = engine.unwrap_or(self.engine);
        if !self.targets.is_empty()
            && let Some(requested) = engine
            && requested != self.engine
            && !self.targets.contains_key(&requested)
        {
            return Err(ConfigError::UnconfiguredEngine {
                requested,
                configured: self.configured_engines(),
            });
        }

        let inherited_engine_package = (target_engine == self.engine)
            .then(|| self.engine_package.clone())
            .flatten();

        let resolved = match self.targets.get(&target_engine) {
            Some(ov) => {
                let (devtools, devtools_options) =
                    ov.devtools.merge_into(self.devtools, self.devtools_options);
                Self {
                    schema: self.schema.clone(),
                    engine: target_engine,
                    engine_package: ov.engine_package.clone().or(inherited_engine_package),
                    app_dir: ov.app_dir.clone().unwrap_or_else(|| self.app_dir.clone()),
                    out_dir: ov.out_dir.clone().unwrap_or_else(|| self.out_dir.clone()),
                    default_theme: ov.default_theme.unwrap_or(self.default_theme),
                    file_name: ov
                        .file_name
                        .clone()
                        .unwrap_or_else(|| self.file_name.clone()),
                    format: ov.format.unwrap_or(self.format),
                    devtools,
                    devtools_options,
                    window: merge_window_config(self.window.clone(), ov.window.clone()),
                    plugins: ov.plugins.clone().unwrap_or_else(|| self.plugins.clone()),
                    mdx: merge_mdx_config(self.mdx.clone(), ov.mdx.clone()),
                    i18n: merge_i18n_config(self.i18n.clone(), ov.i18n.clone()),
                    css: ov.css.clone().or_else(|| self.css.clone()),
                    style_plugin: ov
                        .style_plugin
                        .clone()
                        .or_else(|| self.style_plugin.clone()),
                    bundle: merge_bundle_config(self.bundle.clone(), ov.bundle.clone()),
                    targets: BTreeMap::new(),
                }
            }
            None => Self {
                engine: target_engine,
                engine_package: inherited_engine_package,
                targets: BTreeMap::new(),
                ..self.clone()
            },
        };

        validate_resolved_config(&resolved)?;
        Ok(resolved)
    }

    /// Resolves every engine listed by [`Self::configured_engines`] and verifies that no two
    /// targets write to the same generated output file.
    pub fn resolve_all_engines(&self) -> Result<Vec<Self>, ConfigError> {
        let mut resolved = Vec::new();
        let mut seen_outputs: BTreeMap<PathBuf, Engine> = BTreeMap::new();

        for engine in self.configured_engines() {
            let cfg = self.resolve_for_engine(Some(engine))?;
            let output_path = normalize_output_path(&cfg.out_dir, &cfg.file_name);
            if let Some(&first) = seen_outputs.get(&output_path) {
                return Err(ConfigError::ConflictingOutputPath {
                    first,
                    second: engine,
                    path: output_path,
                });
            }
            seen_outputs.insert(output_path, engine);
            resolved.push(cfg);
        }

        Ok(resolved)
    }

    /// Loads and parses a `draki.json` file from disk.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let raw = fs::read_to_string(path).map_err(|source| {
            if source.kind() == ErrorKind::NotFound {
                ConfigError::NotFound {
                    path: path.to_path_buf(),
                }
            } else {
                ConfigError::ReadFailed {
                    path: path.to_path_buf(),
                    source,
                }
            }
        })?;
        Self::parse_str(&raw, path)
    }

    /// Parses a `draki.json` string with path context for error reporting.
    pub fn parse_str(raw: &str, path: &Path) -> Result<Self, ConfigError> {
        serde_json::from_str(raw).map_err(|source| ConfigError::ParseFailed {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Resolves merged [`PluginBundleMetadata`] contributed by configured `plugins`
    /// and explicit `bundle.urlSchemes`.
    pub fn resolve_plugin_bundle_metadata(&self, fallback_bin: &str) -> PluginBundleMetadata {
        let mut merged = PluginBundleMetadata::default();
        let bundle_cfg = self.bundle.clone().unwrap_or_default();
        let product_name = bundle_cfg.resolved_product_name(fallback_bin);
        let identifier = bundle_cfg.resolved_identifier(fallback_bin);

        // Merge explicit bundle URL schemes across macOS, Linux, and Windows.
        for scheme in &bundle_cfg.url_schemes {
            register_url_scheme(&mut merged, scheme);
        }

        for raw_plugin in &self.plugins {
            let trimmed = raw_plugin.trim();
            if trimmed.is_empty() {
                continue;
            }

            // Support `"deep-link:myscheme"` inline shorthand as well as bare plugin names.
            let (name_part, arg_part) = match trimmed.split_once(':') {
                Some((n, a)) => (n.trim(), Some(a.trim())),
                None => (trimmed, None),
            };
            let canonical = normalize_plugin_name(name_part);

            match canonical.as_str() {
                "screenshot" => {
                    merged.merge_from(PluginBundleMetadata {
                        macos_info_plist: vec![(
                            "NSScreenCaptureUsageDescription".to_string(),
                            format!(
                                "{product_name} requires screen capture permission to capture screenshots."
                            ),
                        )],
                        ..PluginBundleMetadata::default()
                    });
                }
                "deep-link" => {
                    if let Some(scheme) = arg_part.filter(|s| !s.is_empty()) {
                        register_url_scheme(&mut merged, scheme);
                    } else if bundle_cfg.url_schemes.is_empty() {
                        let derived = sanitize_url_scheme(fallback_bin);
                        register_url_scheme(&mut merged, &derived);
                    }
                }
                "notification" => {
                    merged.merge_from(PluginBundleMetadata {
                        macos_info_plist: vec![(
                            "NSUserNotificationAlertStyle".to_string(),
                            "alert".to_string(),
                        )],
                        ..PluginBundleMetadata::default()
                    });
                }
                "global-hotkey" => {
                    merged.merge_from(PluginBundleMetadata {
                        macos_info_plist: vec![(
                            "NSAppleEventsUsageDescription".to_string(),
                            format!(
                                "{product_name} uses system events to handle global keyboard shortcuts."
                            ),
                        )],
                        ..PluginBundleMetadata::default()
                    });
                }
                "secret-store" => {
                    merged.merge_from(PluginBundleMetadata {
                        entitlements: vec![format!(
                            "keychain-access-groups:$(AppIdentifierPrefix){identifier}"
                        )],
                        ..PluginBundleMetadata::default()
                    });
                }
                _ => {}
            }
        }

        merged
    }
}

fn normalize_plugin_name(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let stripped = lower
        .strip_prefix("@draki/plugin-")
        .or_else(|| lower.strip_prefix("draki-plugin-"))
        .unwrap_or(&lower);
    stripped.to_string()
}

fn sanitize_url_scheme(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.') {
            out.push(ch.to_ascii_lowercase());
        }
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        out
    } else {
        format!("draki-{out}")
    }
}

fn register_url_scheme(meta: &mut PluginBundleMetadata, raw_scheme: &str) {
    let cleaned = raw_scheme.trim().trim_end_matches("://");
    if cleaned.is_empty() {
        return;
    }
    meta.merge_from(PluginBundleMetadata {
        macos_url_schemes: vec![cleaned.to_string()],
        windows_url_schemes: vec![cleaned.to_string()],
        linux_mime_types: vec![format!("x-scheme-handler/{cleaned}")],
        ..PluginBundleMetadata::default()
    });
}

fn is_legacy_uni_spec(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("@uni-ui/") || lower.starts_with("uni-plugin-") || lower == "uni-ui"
}

fn is_valid_locale_tag(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed.split(['-', '_']).all(|part| {
        !part.is_empty() && part.len() <= 16 && part.chars().all(|ch| ch.is_ascii_alphanumeric())
    })
}

fn is_valid_bundle_identifier(raw: &str) -> bool {
    let trimmed = raw.trim();
    let segments: Vec<&str> = trimmed.split('.').collect();
    if segments.len() < 2 {
        return false;
    }
    segments.iter().all(|seg| {
        !seg.is_empty()
            && seg
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    })
}

fn is_valid_url_scheme(raw: &str) -> bool {
    let cleaned = raw.trim().trim_end_matches("://");
    let mut chars = cleaned.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
}

fn validate_resolved_config(cfg: &DrakiConfig) -> Result<(), ConfigError> {
    let engine = cfg.engine;
    if cfg.app_dir.trim().is_empty() || cfg.app_dir.contains('\0') {
        return Err(ConfigError::InvalidField {
            engine,
            field: "appDir",
            reason: "must be a non-empty directory path (for example `\"./app\"`)".to_string(),
        });
    }
    if cfg.out_dir.trim().is_empty() || cfg.out_dir.contains('\0') {
        return Err(ConfigError::InvalidField {
            engine,
            field: "outDir",
            reason: "must be a non-empty output directory path (for example `\"./src/generated\"`)"
                .to_string(),
        });
    }
    if normalize_rel_config_path(&cfg.app_dir) == normalize_rel_config_path(&cfg.out_dir) {
        return Err(ConfigError::InvalidField {
            engine,
            field: "outDir",
            reason: format!(
                "`outDir` (`{}`) must differ from `appDir` (`{}`) so generated Rust code does not overwrite source routes (set `\"outDir\": \"./src/generated\"`)",
                cfg.out_dir, cfg.app_dir
            ),
        });
    }

    let file_name = cfg.file_name.trim();
    if file_name.is_empty() || file_name.contains('\0') {
        return Err(ConfigError::InvalidField {
            engine,
            field: "fileName",
            reason: "must be a non-empty Rust filename (for example `\"mod.rs\"`)".to_string(),
        });
    }
    if file_name.contains(['/', '\\']) || file_name == "." || file_name == ".." {
        return Err(ConfigError::InvalidField {
            engine,
            field: "fileName",
            reason: format!(
                "`{file_name}` must be a bare file name without `/` or `\\` directory separators — move directory segments into `\"outDir\"`"
            ),
        });
    }
    if !file_name.ends_with(".rs") {
        return Err(ConfigError::InvalidField {
            engine,
            field: "fileName",
            reason: format!(
                "`{file_name}` must end with `.rs` (for example `\"mod.rs\"` or `\"router.rs\"`)"
            ),
        });
    }

    if let Some(pkg) = &cfg.engine_package {
        if pkg.trim().is_empty() {
            return Err(ConfigError::InvalidField {
                engine,
                field: "enginePackage",
                reason: "must not be empty when specified".to_string(),
            });
        }
        if is_legacy_uni_spec(pkg) {
            return Err(ConfigError::InvalidField {
                engine,
                field: "enginePackage",
                reason: format!(
                    "legacy package `{pkg}` was renamed in Draki v0.3 — use `{}` instead",
                    engine.package_name()
                ),
            });
        }
    }

    if let Some(css) = &cfg.css
        && css.trim().is_empty()
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "css",
            reason: "must not be empty when specified (for example `\"./styles/app.css\"`)"
                .to_string(),
        });
    }

    if let Some(style_plugin) = &cfg.style_plugin {
        if style_plugin.trim().is_empty() {
            return Err(ConfigError::InvalidField {
                engine,
                field: "stylePlugin",
                reason: "must not be empty when specified".to_string(),
            });
        }
        if is_legacy_uni_spec(style_plugin) {
            return Err(ConfigError::InvalidField {
                engine,
                field: "stylePlugin",
                reason: format!(
                    "legacy style plugin `{style_plugin}` was renamed in Draki v0.3 — use `@draki/tailwind` or `\"tailwind\"`"
                ),
            });
        }
    }

    for plugin in &cfg.plugins {
        let trimmed = plugin.trim();
        if trimmed.is_empty() {
            return Err(ConfigError::InvalidField {
                engine,
                field: "plugins",
                reason:
                    "plugin entries must not be empty strings — remove empty items from `plugins`"
                        .to_string(),
            });
        }
        if is_legacy_uni_spec(trimmed) {
            return Err(ConfigError::InvalidField {
                engine,
                field: "plugins",
                reason: format!(
                    "legacy plugin `{trimmed}` was renamed in Draki v0.3 — replace `@uni-ui/*` with `@draki/*` (or short plugin name such as `\"mdx\"`, `\"screenshot\"`)"
                ),
            });
        }
    }

    if let Some(win) = &cfg.window {
        validate_window_config(engine, win)?;
    }
    if let Some(mdx) = &cfg.mdx {
        validate_mdx_config(engine, mdx)?;
    }
    if let Some(i18n) = &cfg.i18n {
        validate_i18n_config(engine, i18n)?;
    }
    if let Some(bundle) = &cfg.bundle {
        validate_bundle_config(engine, bundle)?;
    }

    Ok(())
}

fn validate_window_config(engine: Engine, win: &WindowConfig) -> Result<(), ConfigError> {
    if let Some(title) = &win.title
        && title.trim().is_empty()
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "window.title",
            reason: "must not be empty when specified".to_string(),
        });
    }
    for (field, value) in [
        ("window.width", win.width),
        ("window.height", win.height),
        ("window.minWidth", win.min_width),
        ("window.minHeight", win.min_height),
    ] {
        if let Some(v) = value
            && (!v.is_finite() || v <= 0.0)
        {
            return Err(ConfigError::InvalidField {
                engine,
                field,
                reason: "must be a positive finite number greater than 0".to_string(),
            });
        }
    }
    if win.min_width.is_some() != win.min_height.is_some() {
        return Err(ConfigError::InvalidField {
            engine,
            field: "window.minWidth",
            reason: "`window.minWidth` and `window.minHeight` must be specified together"
                .to_string(),
        });
    }
    if let (Some(width), Some(min_width)) = (win.width, win.min_width)
        && width < min_width
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "window.width",
            reason: format!("`window.width` ({width}) must be >= `window.minWidth` ({min_width})"),
        });
    }
    if let (Some(height), Some(min_height)) = (win.height, win.min_height)
        && height < min_height
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "window.height",
            reason: format!(
                "`window.height` ({height}) must be >= `window.minHeight` ({min_height})"
            ),
        });
    }
    Ok(())
}

fn validate_mdx_config(engine: Engine, mdx: &MdxConfig) -> Result<(), ConfigError> {
    if let Some(prose) = &mdx.prose {
        if let Some(size) = &prose.size
            && !matches!(size.as_str(), "sm" | "base" | "lg")
        {
            return Err(ConfigError::InvalidField {
                engine,
                field: "mdx.prose.size",
                reason: format!(
                    "unsupported prose size `{size}` — expected one of `\"sm\"`, `\"base\"`, or `\"lg\"`"
                ),
            });
        }
        if let Some(color) = &prose.color
            && color.trim().is_empty()
        {
            return Err(ConfigError::InvalidField {
                engine,
                field: "mdx.prose.color",
                reason: "must not be empty when specified".to_string(),
            });
        }
        if let Some(max_width) = &prose.max_width
            && max_width.trim().is_empty()
        {
            return Err(ConfigError::InvalidField {
                engine,
                field: "mdx.prose.maxWidth",
                reason: "must not be empty when specified".to_string(),
            });
        }
    }
    if let Some(shiki) = &mdx.shiki {
        if let Some(light) = &shiki.light
            && light.trim().is_empty()
        {
            return Err(ConfigError::InvalidField {
                engine,
                field: "mdx.shiki.light",
                reason: "must not be empty when specified".to_string(),
            });
        }
        if let Some(dark) = &shiki.dark
            && dark.trim().is_empty()
        {
            return Err(ConfigError::InvalidField {
                engine,
                field: "mdx.shiki.dark",
                reason: "must not be empty when specified".to_string(),
            });
        }
    }
    Ok(())
}

fn validate_i18n_config(engine: Engine, i18n: &I18nConfig) -> Result<(), ConfigError> {
    if let Some(dir) = &i18n.locales_dir
        && (dir.trim().is_empty() || dir.contains('\0'))
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "i18n.localesDir",
            reason: "must be a non-empty directory path (for example `\"./locales\"`)".to_string(),
        });
    }
    if let Some(locale) = &i18n.default_locale
        && !is_valid_locale_tag(locale)
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "i18n.defaultLocale",
            reason: format!(
                "`{locale}` is not a valid locale tag — use a BCP-47 tag such as `\"en\"` or `\"zh-CN\"`"
            ),
        });
    }
    if let Some(locale) = &i18n.fallback_locale
        && !is_valid_locale_tag(locale)
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "i18n.fallbackLocale",
            reason: format!(
                "`{locale}` is not a valid locale tag — use a BCP-47 tag such as `\"en\"`"
            ),
        });
    }
    for locale in i18n.direction_overrides.keys() {
        if !is_valid_locale_tag(locale) {
            return Err(ConfigError::InvalidField {
                engine,
                field: "i18n.directionOverrides",
                reason: format!("`{locale}` is not a valid locale tag key"),
            });
        }
    }
    if let Some(types_out) = &i18n.types_out_file {
        let trimmed = types_out.trim();
        if trimmed.is_empty() || !trimmed.ends_with(".ts") {
            return Err(ConfigError::InvalidField {
                engine,
                field: "i18n.typesOutFile",
                reason: "must be a non-empty TypeScript path ending in `.ts` or `.d.ts` (for example `\"./src/generated/i18n.d.ts\"`)".to_string(),
            });
        }
    }
    if let Some(rust_out) = &i18n.rust_out_file {
        let trimmed = rust_out.trim();
        if trimmed.is_empty() || !trimmed.ends_with(".rs") {
            return Err(ConfigError::InvalidField {
                engine,
                field: "i18n.rustOutFile",
                reason: "must be a non-empty Rust path ending in `.rs` (for example `\"./src/generated/i18n.rs\"`)".to_string(),
            });
        }
    }
    Ok(())
}

fn validate_bundle_config(engine: Engine, bundle: &BundleConfig) -> Result<(), ConfigError> {
    if let Some(id) = &bundle.identifier
        && !is_valid_bundle_identifier(id)
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "bundle.identifier",
            reason: format!(
                "`{id}` must be a reverse-DNS bundle identifier with at least two dot-separated segments (for example `\"com.example.myapp\"`)"
            ),
        });
    }
    if let Some(name) = &bundle.product_name
        && name.trim().is_empty()
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "bundle.productName",
            reason: "must not be empty when specified".to_string(),
        });
    }
    if let Some(version) = &bundle.version
        && version.trim().is_empty()
    {
        return Err(ConfigError::InvalidField {
            engine,
            field: "bundle.version",
            reason: "must not be empty when specified (for example `\"0.1.0\"`)".to_string(),
        });
    }
    for scheme in &bundle.url_schemes {
        if !is_valid_url_scheme(scheme) {
            return Err(ConfigError::InvalidField {
                engine,
                field: "bundle.urlSchemes",
                reason: format!(
                    "`{scheme}` must start with an ASCII letter and contain only letters, digits, `+`, `-`, or `.`"
                ),
            });
        }
    }
    for endpoint in &bundle.updater.endpoints {
        let trimmed = endpoint.trim();
        let has_http_scheme = trimmed.split_once("://").is_some_and(|(scheme, rest)| {
            (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
                && !rest.is_empty()
        });
        if !has_http_scheme {
            return Err(ConfigError::InvalidField {
                engine,
                field: "bundle.updater.endpoints",
                reason: format!(
                    "updater endpoint `{endpoint}` must use an `https` (or `http` for local testing) scheme with a non-empty host"
                ),
            });
        }
    }
    Ok(())
}

/// Normalizes a config-relative directory or file path across POSIX (`/`) and Windows (`\`)
/// separators so output collision detection behaves identically on Windows, macOS, and Linux.
pub(crate) fn normalize_rel_config_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    let has_unix_root = trimmed.starts_with('/');
    let mut drive_prefix: Option<String> = None;
    let rest = if trimmed.len() >= 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
    {
        let drive = trimmed[..2].to_ascii_lowercase();
        let after = &trimmed[2..];
        let rooted = after.starts_with(['/', '\\']);
        drive_prefix = Some(if rooted { format!("{drive}/") } else { drive });
        after.trim_start_matches(['/', '\\'])
    } else {
        trimmed.trim_start_matches('/')
    };

    let is_rooted = has_unix_root || drive_prefix.as_deref().is_some_and(|p| p.ends_with('/'));
    let mut stack: Vec<&str> = Vec::new();
    for seg in rest.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                if stack.last().is_some_and(|last| *last != "..") {
                    stack.pop();
                } else if !is_rooted {
                    stack.push("..");
                }
            }
            normal => stack.push(normal),
        }
    }

    let mut normalized = match drive_prefix {
        Some(prefix) => PathBuf::from(prefix),
        None if has_unix_root => PathBuf::from("/"),
        None => PathBuf::new(),
    };
    for seg in stack {
        normalized.push(seg);
    }
    if normalized.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalized
    }
}

fn normalize_output_path(out_dir: &str, file_name: &str) -> PathBuf {
    let combined = format!("{}/{}", out_dir.trim(), file_name.trim());
    normalize_rel_config_path(&combined)
}

fn merge_window_config(
    base: Option<WindowConfig>,
    override_cfg: Option<WindowConfig>,
) -> Option<WindowConfig> {
    match (base, override_cfg) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(o)) => Some(o),
        (Some(b), Some(o)) => Some(WindowConfig {
            title: o.title.or(b.title),
            width: o.width.or(b.width),
            height: o.height.or(b.height),
            min_width: o.min_width.or(b.min_width),
            min_height: o.min_height.or(b.min_height),
            decorations: o.decorations.or(b.decorations),
            resizable: o.resizable.or(b.resizable),
            always_on_top: o.always_on_top.or(b.always_on_top),
            transparent_titlebar: o.transparent_titlebar.or(b.transparent_titlebar),
            blurred_background: o.blurred_background.or(b.blurred_background),
            accessory: o.accessory.or(b.accessory),
            exclude_from_switcher: o.exclude_from_switcher.or(b.exclude_from_switcher),
        }),
    }
}

fn merge_mdx_config(base: Option<MdxConfig>, override_cfg: Option<MdxConfig>) -> Option<MdxConfig> {
    match (base, override_cfg) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(o)) => Some(o),
        (Some(b), Some(o)) => Some(MdxConfig {
            prose: match (b.prose, o.prose) {
                (None, None) => None,
                (Some(bp), None) => Some(bp),
                (None, Some(op)) => Some(op),
                (Some(bp), Some(op)) => Some(MdxProseConfig {
                    size: op.size.or(bp.size),
                    color: op.color.or(bp.color),
                    max_width: op.max_width.or(bp.max_width),
                    copyable_code: op.copyable_code.or(bp.copyable_code),
                    show_line_numbers: op.show_line_numbers.or(bp.show_line_numbers),
                }),
            },
            shiki: match (b.shiki, o.shiki) {
                (None, None) => None,
                (Some(bs), None) => Some(bs),
                (None, Some(os)) => Some(os),
                (Some(bs), Some(os)) => Some(MdxShikiConfig {
                    light: os.light.or(bs.light),
                    dark: os.dark.or(bs.dark),
                }),
            },
            compile: match (b.compile, o.compile) {
                (None, None) => None,
                (Some(bc), None) => Some(bc),
                (None, Some(oc)) => Some(oc),
                (Some(bc), Some(oc)) => Some(MdxCompileConfig {
                    development: oc.development.or(bc.development),
                }),
            },
        }),
    }
}

fn merge_i18n_config(
    base: Option<I18nConfig>,
    override_cfg: Option<I18nConfig>,
) -> Option<I18nConfig> {
    match (base, override_cfg) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(o)) => Some(o),
        (Some(mut b), Some(o)) => {
            b.direction_overrides.extend(o.direction_overrides);
            Some(I18nConfig {
                locales_dir: o.locales_dir.or(b.locales_dir),
                default_locale: o.default_locale.or(b.default_locale),
                fallback_locale: o.fallback_locale.or(b.fallback_locale),
                allow_partial_locales: o.allow_partial_locales.or(b.allow_partial_locales),
                validate: o.validate.or(b.validate),
                direction_overrides: b.direction_overrides,
                types_out_file: o.types_out_file.or(b.types_out_file),
                rust_out_file: o.rust_out_file.or(b.rust_out_file),
            })
        }
    }
}

fn merge_non_empty_vec<T>(base: Vec<T>, ov: Vec<T>) -> Vec<T> {
    if ov.is_empty() { base } else { ov }
}

fn merge_bundle_config(
    base: Option<BundleConfig>,
    override_cfg: Option<BundleConfig>,
) -> Option<BundleConfig> {
    match (base, override_cfg) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(o)) => Some(o),
        (Some(b), Some(o)) => {
            let mut info_plist = b.macos.info_plist;
            info_plist.extend(o.macos.info_plist);
            Some(BundleConfig {
                identifier: o.identifier.or(b.identifier),
                product_name: o.product_name.or(b.product_name),
                version: o.version.or(b.version),
                description: o.description.or(b.description),
                publisher: o.publisher.or(b.publisher),
                homepage: o.homepage.or(b.homepage),
                copyright: o.copyright.or(b.copyright),
                icon: o.icon.or(b.icon),
                inline_asset_max_bytes: o.inline_asset_max_bytes.or(b.inline_asset_max_bytes),
                resources: merge_non_empty_vec(b.resources, o.resources),
                url_schemes: merge_non_empty_vec(b.url_schemes, o.url_schemes),
                file_associations: merge_non_empty_vec(b.file_associations, o.file_associations),
                category: o.category.or(b.category),
                targets: merge_non_empty_vec(b.targets, o.targets),
                macos: MacosBundleConfig {
                    minimum_system_version: o
                        .macos
                        .minimum_system_version
                        .or(b.macos.minimum_system_version),
                    category: o.macos.category.or(b.macos.category),
                    signing_identity: o.macos.signing_identity.or(b.macos.signing_identity),
                    entitlements: o.macos.entitlements.or(b.macos.entitlements),
                    frameworks: merge_non_empty_vec(b.macos.frameworks, o.macos.frameworks),
                    info_plist,
                    dmg_window_width: o.macos.dmg_window_width.or(b.macos.dmg_window_width),
                    dmg_window_height: o.macos.dmg_window_height.or(b.macos.dmg_window_height),
                    dmg_icon_size: o.macos.dmg_icon_size.or(b.macos.dmg_icon_size),
                    dmg_background: o.macos.dmg_background.or(b.macos.dmg_background),
                    volume_name: o.macos.volume_name.or(b.macos.volume_name),
                },
                linux: LinuxBundleConfig {
                    section: o.linux.section.or(b.linux.section),
                    priority: o.linux.priority.or(b.linux.priority),
                    depends: merge_non_empty_vec(b.linux.depends, o.linux.depends),
                    desktop_categories: merge_non_empty_vec(
                        b.linux.desktop_categories,
                        o.linux.desktop_categories,
                    ),
                    maintainer: o.linux.maintainer.or(b.linux.maintainer),
                    license: o.linux.license.or(b.linux.license),
                },
                windows: WindowsBundleConfig {
                    publisher: o.windows.publisher.or(b.windows.publisher),
                    install_mode: o.windows.install_mode.or(b.windows.install_mode),
                    upgrade_code: o.windows.upgrade_code.or(b.windows.upgrade_code),
                    webview_install: o.windows.webview_install.or(b.windows.webview_install),
                },
                wasm: WasmBundleConfig {
                    title: o.wasm.title.or(b.wasm.title),
                    theme_color: o.wasm.theme_color.or(b.wasm.theme_color),
                    background_color: o.wasm.background_color.or(b.wasm.background_color),
                    canvas_id: o.wasm.canvas_id.or(b.wasm.canvas_id),
                    mount_id: o.wasm.mount_id.or(b.wasm.mount_id),
                    public_dir: o.wasm.public_dir.or(b.wasm.public_dir),
                    optimize: o.wasm.optimize.or(b.wasm.optimize),
                },
                updater: UpdaterBundleConfig {
                    enabled: o.updater.enabled.or(b.updater.enabled),
                    pub_date: o.updater.pub_date.or(b.updater.pub_date),
                    flat_asset_urls: o.updater.flat_asset_urls.or(b.updater.flat_asset_urls),
                    signing: if o.updater.signing.private_key.is_some() {
                        o.updater.signing
                    } else {
                        b.updater.signing
                    },
                    endpoints: merge_non_empty_vec(b.updater.endpoints, o.updater.endpoints),
                    channel: o.updater.channel.or(b.updater.channel),
                    pubkey: o.updater.pubkey.or(b.updater.pubkey),
                },
            })
        }
    }
}

fn format_engine_list(engines: &[Engine]) -> String {
    engines
        .iter()
        .map(|e| e.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_unconfigured_engine(requested: Engine, configured: &[Engine]) -> String {
    let list = format_engine_list(configured);
    format!(
        "engine `{requested}` is not configured in draki.json targets (configured: {list})\n  hint: pass `--engine <{list}>` or add `\"{requested}\": {{ \"outDir\": \"./src/generated/{requested}\" }}` under `\"targets\"` in draki.json"
    )
}

fn format_not_found(path: &Path) -> String {
    let mut msg = format!(
        "draki config file not found at {}\n  hint: run `draki init .` to scaffold a new Draki v0.3 project, or pass `--config <PATH>`",
        path.display()
    );
    if let Some(parent) = path.parent() {
        for legacy in ["uni.config.ts", "uni.config.js", "uni.json"] {
            if parent.join(legacy).is_file() {
                msg.push_str(&format!(
                    "\n  note: found legacy `{legacy}` in {} — rename/migrate it to `draki.json` and replace `@uni-ui/*` imports with `@draki/*`",
                    parent.display()
                ));
                break;
            }
        }
    }
    msg
}

fn suggest_camel_case_field(unknown: &str) -> Option<&'static str> {
    match unknown {
        "app_dir" | "appdir" | "routesDir" | "pagesDir" => Some("appDir"),
        "out_dir" | "outdir" | "outputDir" => Some("outDir"),
        "default_theme" | "theme" => Some("defaultTheme"),
        "file_name" | "filename" => Some("fileName"),
        "engine_package" => Some("enginePackage"),
        "style_plugin" => Some("stylePlugin"),
        "devTools" | "dev_tools" => Some("devtools"),
        "strip_abs_paths" => Some("stripAbsPaths"),
        "min_width" => Some("minWidth"),
        "min_height" => Some("minHeight"),
        "always_on_top" => Some("alwaysOnTop"),
        "transparent_titlebar" => Some("transparentTitlebar"),
        "blurred_background" => Some("blurredBackground"),
        "exclude_from_switcher" => Some("excludeFromSwitcher"),
        "locales_dir" | "localeDir" => Some("localesDir"),
        "default_locale" => Some("defaultLocale"),
        "fallback_locale" => Some("fallbackLocale"),
        "allow_partial_locales" => Some("allowPartialLocales"),
        "direction_overrides" => Some("directionOverrides"),
        "types_out_file" => Some("typesOutFile"),
        "rust_out_file" => Some("rustOutFile"),
        "max_width" => Some("maxWidth"),
        "copyable_code" => Some("copyableCode"),
        "show_line_numbers" => Some("showLineNumbers"),
        "target" => Some("targets"),
        _ => None,
    }
}

fn extract_backticked_token<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let after = text.split_once(prefix)?.1;
    after.split_once('`').map(|(token, _)| token)
}

fn format_parse_failed(path: &Path, source: &serde_json::Error) -> String {
    let raw_msg = source.to_string();
    let mut out = format!(
        "failed to parse draki config at {}: {raw_msg}",
        path.display()
    );

    if let Some(unknown) = extract_backticked_token(&raw_msg, "unknown field `") {
        if matches!(unknown, "uni" | "uniConfig") {
            out.push_str(
                "\n  hint: legacy `uni` settings were removed in Draki v0.3 — migrate to `draki.json` top-level fields (`engine`, `appDir`, `outDir`, `i18n`, `bundle`)",
            );
        } else if let Some(suggested) = suggest_camel_case_field(unknown) {
            out.push_str(&format!(
                "\n  hint: `draki.json` uses camelCase field names — did you mean `\"{suggested}\"`?"
            ));
        } else {
            out.push_str(
                "\n  hint: check `draki doctor` or remove unsupported fields from `draki.json`",
            );
        }
    } else if raw_msg.contains("missing field `engine`") {
        out.push_str(
            "\n  hint: add `\"engine\": \"iced\"` or `\"engine\": \"gpui\"` at the top level of `draki.json`",
        );
    } else if raw_msg.contains("unknown variant")
        && (raw_msg.contains("`iced`") && raw_msg.contains("`gpui`"))
    {
        out.push_str(
            "\n  hint: Draki v0.3 supports `\"iced\"` and `\"gpui\"` engines (desktop + WebAssembly via `draki bundle --target wasm`)",
        );
    } else if raw_msg.contains("unknown variant")
        && raw_msg.contains("`light`")
        && raw_msg.contains("`dark`")
    {
        out.push_str(
            "\n  hint: `defaultTheme` must be one of `\"light\"`, `\"dark\"`, or `\"system\"`",
        );
    } else if source.is_syntax() || source.is_eof() {
        out.push_str(
            "\n  hint: verify valid JSON syntax (double-quoted keys/strings and no trailing commas)",
        );
    }

    out
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{}", format_not_found(path))]
    NotFound { path: PathBuf },

    #[error("failed to read draki config at {path}: {source}")]
    ReadFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{}", format_parse_failed(path, source))]
    ParseFailed {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("{}", format_unconfigured_engine(*requested, configured))]
    UnconfiguredEngine {
        requested: Engine,
        configured: Vec<Engine>,
    },

    #[error("invalid `{field}` in draki.json for engine `{engine}`: {reason}")]
    InvalidField {
        engine: Engine,
        field: &'static str,
        reason: String,
    },

    #[error(
        "engines `{first}` and `{second}` resolve to the same output path `{}` — set distinct `outDir` or `fileName` per target in draki.json",
        path.display()
    )]
    ConflictingOutputPath {
        first: Engine,
        second: Engine,
        path: PathBuf,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_helpers_and_capabilities_match_explicit_contract() {
        assert_eq!(Engine::all(), &[Engine::Iced, Engine::Gpui]);

        assert_eq!(Engine::Iced.as_str(), "iced");
        assert_eq!(Engine::Iced.to_string(), "iced");
        assert_eq!(Engine::Iced.package_name(), "@draki/iced-core");
        assert_eq!(Engine::Iced.companion_crate(), "draki-iced-core");

        assert_eq!(Engine::Gpui.as_str(), "gpui");
        assert_eq!(Engine::Gpui.to_string(), "gpui");
        assert_eq!(Engine::Gpui.package_name(), "@draki/gpui-core");
        assert_eq!(Engine::Gpui.companion_crate(), "draki-gpui-core");

        assert!(Engine::Iced.supports_target(TargetPlatform::Wasm));
        assert!(Engine::Gpui.supports_target(TargetPlatform::Wasm));
        assert_eq!(
            Engine::Gpui.supported_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert_eq!(
            Engine::Gpui.default_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );

        assert_eq!(
            Engine::Iced.supported_targets(),
            &[
                TargetPlatform::Macos,
                TargetPlatform::Linux,
                TargetPlatform::Windows,
                TargetPlatform::Wasm,
            ]
        );
        assert!(Engine::Iced.capabilities().supports_wasm_bundle);
        assert!(Engine::Iced.supports_target(TargetPlatform::Wasm));
        assert_eq!(
            Engine::Iced.supported_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert_eq!(
            Engine::Iced.default_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );

        assert_eq!(
            Engine::Gpui.supported_targets(),
            &[
                TargetPlatform::Macos,
                TargetPlatform::Linux,
                TargetPlatform::Windows,
                TargetPlatform::Wasm,
            ]
        );
        assert!(Engine::Gpui.capabilities().supports_wasm_bundle);
        assert!(Engine::Gpui.supports_target(TargetPlatform::Wasm));
        assert_eq!(
            Engine::Gpui.supported_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert_eq!(
            Engine::Gpui.default_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );

        for engine in [Engine::Iced, Engine::Gpui] {
            assert!(engine.supports_target(TargetPlatform::Macos));
            assert!(engine.supports_target(TargetPlatform::Linux));
            assert!(engine.supports_target(TargetPlatform::Windows));

            assert_eq!(
                engine.supported_bundles(TargetPlatform::Macos),
                &[BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg,]
            );
            assert_eq!(
                engine.default_bundles(TargetPlatform::Macos),
                &[BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg,]
            );
            assert_eq!(
                engine.supported_bundles(TargetPlatform::Linux),
                &[BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage]
            );
            assert_eq!(
                engine.default_bundles(TargetPlatform::Linux),
                &[BundleFormat::Deb, BundleFormat::AppImage]
            );
            assert_eq!(
                engine.supported_bundles(TargetPlatform::Windows),
                &[
                    BundleFormat::PortableZip,
                    BundleFormat::Nsis,
                    BundleFormat::Msi,
                ]
            );
            assert_eq!(
                engine.default_bundles(TargetPlatform::Windows),
                &[BundleFormat::PortableZip, BundleFormat::Nsis]
            );
        }
    }

    #[test]
    fn parses_minimal_config_backwards_compatibly() {
        let cfg = DrakiConfig::parse_str(r#"{"engine": "iced"}"#, Path::new("draki.json"))
            .expect("minimal draki.json should parse");

        assert_eq!(cfg.engine, Engine::Iced);
        assert_eq!(cfg.app_dir, "./app");
        assert_eq!(cfg.out_dir, "./src/generated");
        assert_eq!(cfg.default_theme, ThemeMode::Dark);
        assert_eq!(cfg.file_name, "mod.rs");
        assert!(cfg.format);
        assert!(!cfg.devtools);
        assert!(cfg.plugins.is_empty());
        assert!(cfg.mdx.is_none());
        assert!(cfg.i18n.is_none());
        assert!(cfg.bundle.is_none());
    }

    #[test]
    fn parses_devtools_flag_when_explicitly_enabled() {
        let cfg = DrakiConfig::parse_str(
            r#"{"engine": "gpui", "devtools": true}"#,
            Path::new("draki.json"),
        )
        .expect("config with devtools: true should parse");

        assert_eq!(cfg.engine, Engine::Gpui);
        assert!(cfg.devtools);

        let explicit_false = DrakiConfig::parse_str(
            r#"{"engine": "iced", "devtools": false}"#,
            Path::new("draki.json"),
        )
        .expect("config with devtools: false should parse");
        assert!(!explicit_false.devtools);
    }

    #[test]
    fn rejects_non_boolean_devtools_flag() {
        for raw in [
            r#"{"engine": "iced", "devtools": "true"}"#,
            r#"{"engine": "iced", "devtools": 1}"#,
            r#"{"engine": "iced", "devtools": null}"#,
            r#"{"engine": "iced", "devtools": []}"#,
            r#"{"engine": "iced", "devtools": {"enabled": "yes"}}"#,
            r#"{"engine": "iced", "devtools": {"codemap": 1}}"#,
            r#"{"engine": "iced", "devtools": {"stripAbsPaths": "no"}}"#,
        ] {
            let err = DrakiConfig::parse_str(raw, Path::new("draki.json"))
                .expect_err("non-boolean devtools must be rejected");
            match err {
                ConfigError::ParseFailed { path, source } => {
                    assert_eq!(path, Path::new("draki.json"));
                    let msg = source.to_string();
                    assert!(
                        msg.contains("boolean"),
                        "expected boolean type error for `{raw}`, got: {msg}"
                    );
                }
                other => panic!("expected ParseFailed, got {other:?}"),
            }
        }
    }

    #[test]
    fn parses_object_form_devtools_config_with_sensible_defaults_and_target_merging() {
        let full = DrakiConfig::parse_str(
            r#"{
                "engine": "gpui",
                "devtools": {
                    "enabled": true,
                    "codemap": true,
                    "stripAbsPaths": true
                }
            }"#,
            Path::new("draki.json"),
        )
        .expect("object-form devtools config should parse");
        assert!(full.devtools);
        assert!(full.devtools_codemap_enabled());
        assert!(full.devtools_strip_abs_paths(false));

        // Round-trips structured object-form `devtools` without losing `codemap` or `stripAbsPaths`.
        let serialized_full = serde_json::to_value(&full).expect("serialize full devtools");
        assert_eq!(
            serialized_full["devtools"],
            serde_json::json!({
                "enabled": true,
                "codemap": true,
                "stripAbsPaths": true
            })
        );

        let implicit_enabled = DrakiConfig::parse_str(
            r#"{"engine": "iced", "devtools": {"stripAbsPaths": false}}"#,
            Path::new("draki.json"),
        )
        .expect("partial object-form devtools should default enabled & codemap to true");
        assert!(implicit_enabled.devtools);
        assert!(implicit_enabled.devtools_codemap_enabled());
        assert!(!implicit_enabled.devtools_strip_abs_paths(true));

        let disabled = DrakiConfig::parse_str(
            r#"{"engine": "iced", "devtools": {"enabled": false, "codemap": false}}"#,
            Path::new("draki.json"),
        )
        .expect("disabled object-form devtools should parse");
        assert!(!disabled.devtools);
        assert!(!disabled.devtools_codemap_enabled());

        let multi = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "devtools": { "enabled": true, "codemap": true, "stripAbsPaths": true },
                "targets": {
                    "iced": { "outDir": "./src/gen/iced", "devtools": { "stripAbsPaths": false } },
                    "gpui": { "outDir": "./src/gen/gpui", "devtools": { "enabled": false } }
                }
            }"#,
            Path::new("draki.json"),
        )
        .expect("multi-engine object-form devtools should parse");
        let iced = multi.resolve_for_engine(Some(Engine::Iced)).unwrap();
        assert!(iced.devtools);
        assert!(iced.devtools_codemap_enabled());
        assert!(!iced.devtools_strip_abs_paths(true));

        let gpui = multi.resolve_for_engine(Some(Engine::Gpui)).unwrap();
        assert!(!gpui.devtools);
        assert!(gpui.devtools_codemap_enabled());
        assert!(gpui.devtools_strip_abs_paths(false));
    }

    #[test]
    fn parses_full_gpui_config_with_plugins_and_bundle() {
        let raw = r#"{
            "engine": "gpui",
            "appDir": "./ui",
            "outDir": "./src/ui_gen",
            "defaultTheme": "light",
            "fileName": "router.rs",
            "format": false,
            "plugins": ["screenshot", "deep-link"],
            "bundle": {
                "identifier": "dev.acme.notes",
                "productName": "Acme Notes",
                "version": "1.2.3",
                "urlSchemes": ["acmenotes"],
                "targets": ["app", "dmg"],
                "updater": {
                    "enabled": true,
                    "channel": "stable"
                }
            }
        }"#;
        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .expect("full gpui config with bundle & plugins should parse");

        assert_eq!(cfg.engine, Engine::Gpui);
        assert_eq!(cfg.app_dir, "./ui");
        assert_eq!(cfg.out_dir, "./src/ui_gen");
        assert_eq!(cfg.default_theme, ThemeMode::Light);
        assert_eq!(cfg.file_name, "router.rs");
        assert!(!cfg.format);
        assert!(!cfg.devtools);
        assert_eq!(cfg.plugins, vec!["screenshot", "deep-link"]);

        let bundle = cfg.bundle.as_ref().expect("bundle section present");
        assert_eq!(bundle.identifier.as_deref(), Some("dev.acme.notes"));
        assert_eq!(bundle.product_name.as_deref(), Some("Acme Notes"));
        assert_eq!(bundle.version.as_deref(), Some("1.2.3"));
        assert_eq!(bundle.targets, vec![BundleFormat::App, BundleFormat::Dmg]);
        assert!(bundle.updater.is_enabled());
        assert_eq!(bundle.updater.channel.as_deref(), Some("stable"));

        let meta = cfg.resolve_plugin_bundle_metadata("acme-notes");
        assert!(
            meta.macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSScreenCaptureUsageDescription" && v.contains("Acme Notes"))
        );
        assert_eq!(meta.macos_url_schemes, vec!["acmenotes"]);
        assert_eq!(meta.windows_url_schemes, vec!["acmenotes"]);
        assert_eq!(meta.linux_mime_types, vec!["x-scheme-handler/acmenotes"]);
    }

    #[test]
    fn deep_link_plugin_derives_default_scheme_when_unset() {
        let cfg = DrakiConfig::parse_str(
            r#"{"engine": "iced", "plugins": ["draki-plugin-deep-link"]}"#,
            Path::new("draki.json"),
        )
        .unwrap();

        let meta = cfg.resolve_plugin_bundle_metadata("my-app");
        assert_eq!(meta.macos_url_schemes, vec!["my-app"]);
        assert_eq!(meta.windows_url_schemes, vec!["my-app"]);
        assert_eq!(meta.linux_mime_types, vec!["x-scheme-handler/my-app"]);
    }

    #[test]
    fn parses_and_roundtrips_partial_and_full_mdx_config() {
        let raw = r#"{
            "engine": "gpui",
            "plugins": ["mdx"],
            "mdx": {
                "prose": {
                    "size": "lg",
                    "color": "slate",
                    "maxWidth": "max-w-4xl",
                    "copyableCode": false,
                    "showLineNumbers": true
                },
                "shiki": {
                    "light": "vitesse-light",
                    "dark": "vitesse-dark"
                },
                "compile": {
                    "development": true
                }
            }
        }"#;
        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .expect("draki.json with mdx config should parse");
        assert_eq!(cfg.plugins, vec!["mdx"]);
        let mdx = cfg.mdx.as_ref().expect("mdx config present");
        let prose = mdx.prose.as_ref().expect("prose config present");
        assert_eq!(prose.size.as_deref(), Some("lg"));
        assert_eq!(prose.color.as_deref(), Some("slate"));
        assert_eq!(prose.max_width.as_deref(), Some("max-w-4xl"));
        assert_eq!(prose.copyable_code, Some(false));
        assert_eq!(prose.show_line_numbers, Some(true));
        let shiki = mdx.shiki.as_ref().expect("shiki config present");
        assert_eq!(shiki.light.as_deref(), Some("vitesse-light"));
        assert_eq!(shiki.dark.as_deref(), Some("vitesse-dark"));
        assert_eq!(mdx.compile.as_ref().and_then(|c| c.development), Some(true));
        assert_eq!(
            cfg.resolve_plugin_bundle_metadata("docs-app"),
            PluginBundleMetadata::default()
        );

        let serialized = serde_json::to_value(&cfg).expect("serialize DrakiConfig");
        assert_eq!(serialized["mdx"]["prose"]["maxWidth"], "max-w-4xl");
        assert_eq!(serialized["mdx"]["prose"]["copyableCode"], false);
        assert_eq!(serialized["mdx"]["prose"]["showLineNumbers"], true);
        assert_eq!(serialized["mdx"]["compile"]["development"], true);

        let default_json = serde_json::to_value(DrakiConfig::for_engine(Engine::Iced)).unwrap();
        assert!(default_json.get("mdx").is_none());

        let partial = DrakiConfig::parse_str(
            r#"{"engine": "iced", "mdx": {"shiki": {"dark": "nord"}}}"#,
            Path::new("draki.json"),
        )
        .expect("partial mdx config should parse");
        let partial_mdx = partial.mdx.expect("mdx present");
        assert!(partial_mdx.prose.is_none());
        assert_eq!(
            partial_mdx.shiki.as_ref().and_then(|s| s.light.as_deref()),
            None
        );
        assert_eq!(
            partial_mdx.shiki.as_ref().and_then(|s| s.dark.as_deref()),
            Some("nord")
        );

        let partial_json = serde_json::to_value(&partial_mdx).unwrap();
        assert!(partial_json.get("prose").is_none());
        assert!(partial_json["shiki"].get("light").is_none());

        let empty =
            DrakiConfig::parse_str(r#"{"engine": "iced", "mdx": {}}"#, Path::new("draki.json"))
                .expect("empty mdx object should parse");
        assert_eq!(empty.mdx, Some(MdxConfig::default()));
    }

    #[test]
    fn rejects_invalid_mdx_config_field_types() {
        for (raw, expected_substr) in [
            (
                r#"{"engine": "iced", "mdx": "enabled"}"#,
                "struct MdxConfig",
            ),
            (r#"{"engine": "iced", "mdx": [1]}"#, "struct MdxProseConfig"),
            (
                r#"{"engine": "iced", "mdx": {"prose": {"copyableCode": "true"}}}"#,
                "boolean",
            ),
            (
                r#"{"engine": "iced", "mdx": {"prose": {"showLineNumbers": 1}}}"#,
                "boolean",
            ),
            (
                r#"{"engine": "iced", "mdx": {"shiki": "github-dark"}}"#,
                "struct MdxShikiConfig",
            ),
        ] {
            let err = DrakiConfig::parse_str(raw, Path::new("draki.json"))
                .expect_err("malformed mdx config must be rejected");
            match err {
                ConfigError::ParseFailed { path, source } => {
                    assert_eq!(path, Path::new("draki.json"));
                    let msg = source.to_string();
                    assert!(
                        msg.contains(expected_substr),
                        "expected `{expected_substr}` in error for `{raw}`, got: {msg}"
                    );
                }
                other => panic!("expected ParseFailed, got {other:?}"),
            }
        }
    }

    #[test]
    fn resolves_inline_deep_link_notification_global_hotkey_scoped_prefix_and_leading_digit_scheme()
    {
        let cfg = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "plugins": [
                    "deep-link:customscheme",
                    "@draki/plugin-notification",
                    "global-hotkey",
                    "@draki/plugin-screenshot"
                ],
                "bundle": {
                    "productName": "Pulse Desk"
                }
            }"#,
            Path::new("draki.json"),
        )
        .unwrap();

        let meta = cfg.resolve_plugin_bundle_metadata("pulse-desk");
        assert_eq!(meta.macos_url_schemes, vec!["customscheme"]);
        assert_eq!(meta.windows_url_schemes, vec!["customscheme"]);
        assert_eq!(meta.linux_mime_types, vec!["x-scheme-handler/customscheme"]);
        assert!(
            meta.macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSUserNotificationAlertStyle" && v == "alert")
        );
        assert!(
            meta.macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSAppleEventsUsageDescription" && v.contains("Pulse Desk"))
        );
        assert!(
            meta.macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSScreenCaptureUsageDescription" && v.contains("Pulse Desk"))
        );

        let digit_cfg = DrakiConfig::parse_str(
            r#"{"engine": "iced", "plugins": ["@draki/plugin-deep-link"]}"#,
            Path::new("draki.json"),
        )
        .unwrap();
        let digit_meta = digit_cfg.resolve_plugin_bundle_metadata("123app");
        assert_eq!(digit_meta.macos_url_schemes, vec!["draki-123app"]);
        assert_eq!(digit_meta.windows_url_schemes, vec!["draki-123app"]);
        assert_eq!(
            digit_meta.linux_mime_types,
            vec!["x-scheme-handler/draki-123app"]
        );
        assert_eq!(sanitize_url_scheme("99_demo!"), "draki-99demo");
    }

    #[test]
    fn secret_store_plugin_emits_array_valued_keychain_access_groups_entitlement() {
        let custom_cfg = DrakiConfig::parse_str(
            r#"{
                "engine": "gpui",
                "plugins": ["@draki/plugin-secret-store", "secret-store"],
                "bundle": {
                    "identifier": "dev.acme.vault"
                }
            }"#,
            Path::new("draki.json"),
        )
        .expect("secret-store config should parse");
        let custom_meta = custom_cfg.resolve_plugin_bundle_metadata("vault-bin");
        assert_eq!(
            custom_meta.entitlements,
            vec!["keychain-access-groups:$(AppIdentifierPrefix)dev.acme.vault".to_string()],
            "secret-store must emit $(AppIdentifierPrefix)<identifier> and never bare boolean keychain-access-groups"
        );

        let default_id_cfg = DrakiConfig::parse_str(
            r#"{"engine": "iced", "plugins": ["draki-plugin-secret-store"]}"#,
            Path::new("draki.json"),
        )
        .expect("default identifier secret-store config should parse");
        let default_meta = default_id_cfg.resolve_plugin_bundle_metadata("my-vault");
        assert_eq!(
            default_meta.entitlements,
            vec!["keychain-access-groups:$(AppIdentifierPrefix)com.draki.my-vault".to_string()]
        );
    }

    #[test]
    fn rejects_invalid_engine() {
        for invalid in ["gtk", "tui"] {
            let raw = format!(r#"{{"engine": "{invalid}"}}"#);
            let err = DrakiConfig::parse_str(&raw, Path::new("draki.json"))
                .expect_err("unknown engine must be rejected");
            let rendered = err.to_string();
            assert!(
                rendered.contains("hint:"),
                "expected actionable engine hint for `{invalid}`, got: {rendered}"
            );
            match err {
                ConfigError::ParseFailed { path, source } => {
                    assert_eq!(path, Path::new("draki.json"));
                    let msg = source.to_string();
                    assert!(
                        msg.contains("unknown variant"),
                        "expected `unknown variant` error for `{invalid}`, got: {msg}"
                    );
                }
                other => panic!("expected ParseFailed for `{invalid}`, got {other:?}"),
            }
        }
    }

    #[test]
    fn rejects_missing_engine() {
        for raw in [r#"{"appDir": "./app"}"#, r#"{"targets": {}}"#] {
            let err = DrakiConfig::parse_str(raw, Path::new("draki.json"))
                .expect_err("missing engine and empty targets must be rejected");
            let rendered = err.to_string();
            assert!(
                rendered.contains("hint:"),
                "expected actionable missing-engine hint for `{raw}`, got: {rendered}"
            );
            match err {
                ConfigError::ParseFailed { path, source } => {
                    assert_eq!(path, Path::new("draki.json"));
                    let msg = source.to_string();
                    assert!(
                        msg.contains("missing field"),
                        "expected `missing field` error for `{raw}`, got: {msg}"
                    );
                }
                other => panic!("expected ParseFailed for `{raw}`, got {other:?}"),
            }
        }
    }

    #[test]
    fn parses_multi_engine_targets_and_resolves_per_engine_overrides() {
        let raw = r#"{
            "engine": "iced",
            "appDir": "./app",
            "outDir": "./src/generated",
            "defaultTheme": "dark",
            "devtools": true,
            "css": "./styles/base.css",
            "stylePlugin": "tailwind",
            "plugins": ["mdx", "screenshot"],
            "window": {
                "title": "Draki Suite",
                "width": 1280,
                "height": 720
            },
            "bundle": {
                "identifier": "dev.acme.suite",
                "productName": "Acme Suite",
                "version": "1.0.0",
                "urlSchemes": ["acmesuite"]
            },
            "targets": {
                "iced": {
                    "outDir": "./src/generated/iced",
                    "fileName": "iced_app.rs",
                    "window": { "title": "Draki Suite (Iced)" }
                },
                "gpui": {
                    "outDir": "./src/generated/gpui",
                    "enginePackage": "@acme/gpui-custom",
                    "defaultTheme": "light",
                    "devtools": false,
                    "css": "./styles/gpui.css",
                    "stylePlugin": "uno",
                    "plugins": ["mdx", "global-hotkey"],
                    "bundle": {
                        "targets": ["wasm"],
                        "wasm": { "title": "Acme WASM" }
                    }
                }
            }
        }"#;

        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .expect("multi-engine draki.json should parse");
        assert_eq!(cfg.engine, Engine::Iced);
        assert!(cfg.is_multi_engine());
        assert_eq!(cfg.configured_engines(), vec![Engine::Iced, Engine::Gpui]);

        // Default resolution (`None`) picks top-level `engine` (`iced`) and merges `targets.iced`.
        let iced = cfg.resolve_for_engine(None).expect("resolve default iced");
        assert_eq!(iced.engine, Engine::Iced);
        assert_eq!(iced.app_dir, "./app");
        assert_eq!(iced.out_dir, "./src/generated/iced");
        assert_eq!(iced.file_name, "iced_app.rs");
        assert_eq!(iced.default_theme, ThemeMode::Dark);
        assert!(iced.devtools);
        assert_eq!(iced.plugins, vec!["mdx", "screenshot"]);
        assert!(iced.targets.is_empty());
        let iced_win = iced.window.as_ref().expect("merged iced window");
        assert_eq!(iced_win.title.as_deref(), Some("Draki Suite (Iced)"));
        assert_eq!(iced_win.width, Some(1280.0));
        assert_eq!(iced_win.height, Some(720.0));

        // GPUI resolution merges its overrides cleanly.
        let gpui = cfg
            .resolve_for_engine(Some(Engine::Gpui))
            .expect("resolve gpui");
        assert_eq!(gpui.engine, Engine::Gpui);
        assert_eq!(gpui.out_dir, "./src/generated/gpui");
        assert_eq!(gpui.file_name, "mod.rs");
        assert_eq!(gpui.engine_package.as_deref(), Some("@acme/gpui-custom"));
        assert_eq!(gpui.default_theme, ThemeMode::Light);
        assert_eq!(gpui.css.as_deref(), Some("./styles/gpui.css"));
        assert_eq!(gpui.style_plugin.as_deref(), Some("uno"));
        assert_eq!(gpui.plugins, vec!["mdx", "global-hotkey"]);
        assert!(!gpui.devtools);
        let gpui_bundle = gpui.bundle.as_ref().expect("merged gpui bundle");
        assert_eq!(gpui_bundle.identifier.as_deref(), Some("dev.acme.suite"));
        assert_eq!(gpui_bundle.product_name.as_deref(), Some("Acme Suite"));
        assert_eq!(gpui_bundle.version.as_deref(), Some("1.0.0"));
        assert_eq!(gpui_bundle.targets, vec![BundleFormat::Wasm]);
        assert_eq!(gpui_bundle.wasm.title.as_deref(), Some("Acme WASM"));

        // All engines resolve without output collision.
        let all = cfg
            .resolve_all_engines()
            .expect("all engines resolve cleanly");
        assert_eq!(all.len(), 2);
        assert_eq!(
            all.iter().map(|c| c.engine).collect::<Vec<_>>(),
            vec![Engine::Iced, Engine::Gpui]
        );
    }

    #[test]
    fn targets_without_top_level_engine_defaults_to_first_target_and_rejects_unconfigured() {
        let raw = r#"{
            "appDir": "./app",
            "targets": {
                "gpui": { "outDir": "./src/generated/gpui" }
            }
        }"#;
        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .expect("targets-only config should parse");
        assert_eq!(cfg.engine, Engine::Gpui);
        assert_eq!(cfg.configured_engines(), vec![Engine::Gpui]);

        let default_resolved = cfg
            .resolve_for_engine(None)
            .expect("default resolution should select gpui");
        assert_eq!(default_resolved.engine, Engine::Gpui);
        assert_eq!(default_resolved.out_dir, "./src/generated/gpui");

        let err = cfg
            .resolve_for_engine(Some(Engine::Iced))
            .expect_err("unconfigured engine must be rejected when targets is non-empty");
        assert!(matches!(
            err,
            ConfigError::UnconfiguredEngine {
                requested: Engine::Iced,
                ref configured,
            } if configured == &[Engine::Gpui]
        ));
    }

    #[test]
    fn single_engine_config_allows_cli_engine_override_and_omits_targets_in_json() {
        let cfg = DrakiConfig::parse_str(
            r#"{"engine": "iced", "enginePackage": "@acme/custom-iced"}"#,
            Path::new("draki.json"),
        )
        .expect("single-engine config parses");
        assert!(!cfg.is_multi_engine());
        assert_eq!(cfg.configured_engines(), vec![Engine::Iced]);

        let same_engine = cfg.resolve_for_engine(None).unwrap();
        assert_eq!(
            same_engine.engine_package.as_deref(),
            Some("@acme/custom-iced")
        );

        let overridden = cfg
            .resolve_for_engine(Some(Engine::Gpui))
            .expect("single-engine config should permit --engine CLI override");
        assert_eq!(overridden.engine, Engine::Gpui);
        assert_eq!(overridden.out_dir, "./src/generated");
        assert_eq!(
            overridden.engine_package, None,
            "switching engines must not leak another engine's custom enginePackage"
        );
        assert!(overridden.targets.is_empty());

        let serialized = serde_json::to_value(&cfg).expect("serialize single-engine config");
        assert!(serialized.get("targets").is_none());
    }

    #[test]
    fn resolve_for_engine_and_resolve_all_engines_validate_paths_and_collisions() {
        let colliding = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "targets": {
                    "iced": { "outDir": "./src/generated" },
                    "gpui": { "outDir": "src/generated/" }
                }
            }"#,
            Path::new("draki.json"),
        )
        .expect("colliding config parses before multi-engine resolution");
        let err = colliding
            .resolve_all_engines()
            .expect_err("colliding normalized output paths must fail");
        assert!(matches!(
            err,
            ConfigError::ConflictingOutputPath {
                first: Engine::Iced,
                second: Engine::Gpui,
                ref path,
            } if path == Path::new("src/generated/mod.rs")
        ));

        let parent_dir_collision = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "targets": {
                    "iced": { "outDir": "./src/generated" },
                    "gpui": { "outDir": "src/tmp/../generated" }
                }
            }"#,
            Path::new("draki.json"),
        )
        .unwrap();
        assert!(matches!(
            parent_dir_collision.resolve_all_engines().unwrap_err(),
            ConfigError::ConflictingOutputPath {
                first: Engine::Iced,
                second: Engine::Gpui,
                ref path,
            } if path == Path::new("src/generated/mod.rs")
        ));

        // Cross-OS Windows backslash vs POSIX slash collision detection works on every host OS.
        let win_slash_collision = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "targets": {
                    "iced": { "outDir": ".\\src\\generated\\" },
                    "gpui": { "outDir": "./src/generated" }
                }
            }"#,
            Path::new("draki.json"),
        )
        .unwrap();
        assert!(matches!(
            win_slash_collision.resolve_all_engines().unwrap_err(),
            ConfigError::ConflictingOutputPath {
                first: Engine::Iced,
                second: Engine::Gpui,
                ref path,
            } if path == Path::new("src/generated/mod.rs")
        ));

        let shared_dir_distinct_files = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "targets": {
                    "gpui": { "fileName": "gpui_app.rs" }
                }
            }"#,
            Path::new("draki.json"),
        )
        .unwrap();
        let non_colliding = shared_dir_distinct_files
            .resolve_all_engines()
            .expect("distinct fileNames in shared outDir must not collide");
        assert_eq!(non_colliding.len(), 2);
        assert_eq!(non_colliding[0].engine, Engine::Iced);
        assert_eq!(non_colliding[0].file_name, "mod.rs");
        assert_eq!(non_colliding[1].engine, Engine::Gpui);
        assert_eq!(non_colliding[1].file_name, "gpui_app.rs");

        // Deep merge for `mdx` when both base and target specify partial fields.
        let deep_merged = DrakiConfig::parse_str(
            r#"{
                "engine": "gpui",
                "mdx": {
                    "prose": { "size": "base", "copyableCode": true },
                    "shiki": { "light": "github-light", "dark": "github-dark" }
                },
                "targets": {
                    "gpui": {
                        "mdx": {
                            "prose": { "size": "lg" },
                            "shiki": { "dark": "nord" }
                        }
                    }
                }
            }"#,
            Path::new("draki.json"),
        )
        .unwrap()
        .resolve_for_engine(None)
        .unwrap();
        let mdx = deep_merged.mdx.as_ref().expect("merged mdx");
        assert_eq!(mdx.prose.as_ref().unwrap().size.as_deref(), Some("lg"));
        assert_eq!(mdx.prose.as_ref().unwrap().copyable_code, Some(true));
        assert_eq!(
            mdx.shiki.as_ref().unwrap().light.as_deref(),
            Some("github-light")
        );
        assert_eq!(mdx.shiki.as_ref().unwrap().dark.as_deref(), Some("nord"));

        for (field, raw) in [
            (
                "outDir",
                r#"{"engine": "iced", "targets": {"iced": {"outDir": "   "}}}"#,
            ),
            (
                "appDir",
                r#"{"engine": "iced", "targets": {"iced": {"appDir": ""}}}"#,
            ),
            (
                "fileName",
                r#"{"engine": "iced", "targets": {"iced": {"fileName": "  "}}}"#,
            ),
        ] {
            let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json")).unwrap();
            let err = cfg
                .resolve_for_engine(None)
                .expect_err("empty resolved path field must be rejected");
            assert!(matches!(
                err,
                ConfigError::InvalidField {
                    engine: Engine::Iced,
                    field: actual,
                    ..
                } if actual == field
            ));
        }
    }

    #[test]
    fn parses_window_accessory_and_merges_target_override() {
        let raw = r#"{
            "engine": "gpui",
            "window": { "accessory": true, "title": "Spark" },
            "targets": {
                "gpui": { "window": { "title": "Spark GPUI" } }
            }
        }"#;
        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .expect("accessory window config should parse");
        assert_eq!(
            cfg.window.as_ref().and_then(|win| win.accessory),
            Some(true)
        );
        let gpui = cfg
            .resolve_for_engine(Some(Engine::Gpui))
            .expect("resolve gpui");
        let win = gpui.window.expect("merged gpui window");
        assert_eq!(win.title.as_deref(), Some("Spark GPUI"));
        assert_eq!(win.accessory, Some(true));

        let absent = DrakiConfig::parse_str(
            r#"{"engine":"gpui","window":{"title":"Spark"}}"#,
            Path::new("draki.json"),
        )
        .expect("window without accessory should parse");
        assert_eq!(absent.window.expect("window").accessory, None);
    }

    #[test]
    fn parses_window_exclude_from_switcher_and_merges_target_override() {
        let raw = r#"{
            "engine": "gpui",
            "window": { "excludeFromSwitcher": true, "title": "Spark" },
            "targets": {
                "gpui": { "window": { "title": "Spark GPUI" } },
                "iced": { "window": { "excludeFromSwitcher": false } }
            }
        }"#;
        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .expect("excludeFromSwitcher window config should parse");
        assert_eq!(
            cfg.window
                .as_ref()
                .and_then(|win| win.exclude_from_switcher),
            Some(true)
        );
        let gpui = cfg
            .resolve_for_engine(Some(Engine::Gpui))
            .expect("resolve gpui");
        let gpui_win = gpui.window.expect("merged gpui window");
        assert_eq!(gpui_win.title.as_deref(), Some("Spark GPUI"));
        assert_eq!(gpui_win.exclude_from_switcher, Some(true));
        let gpui_win_json = serde_json::to_value(&gpui_win).expect("serialize gpui window");
        assert_eq!(
            gpui_win_json["excludeFromSwitcher"],
            serde_json::json!(true)
        );

        let iced = cfg
            .resolve_for_engine(Some(IcedEngine::VALUE))
            .expect("resolve iced");
        assert_eq!(
            iced.window
                .expect("merged iced window")
                .exclude_from_switcher,
            Some(false)
        );

        let target_only = DrakiConfig::parse_str(
            r#"{
                "engine": "gpui",
                "window": { "title": "Spark" },
                "targets": {
                    "gpui": { "window": { "excludeFromSwitcher": true } }
                }
            }"#,
            Path::new("draki.json"),
        )
        .expect("target-only excludeFromSwitcher should parse");
        assert_eq!(
            target_only
                .resolve_for_engine(Some(Engine::Gpui))
                .expect("resolve gpui")
                .window
                .expect("merged gpui window")
                .exclude_from_switcher,
            Some(true)
        );

        let absent = DrakiConfig::parse_str(
            r#"{"engine":"gpui","window":{"title":"Spark"}}"#,
            Path::new("draki.json"),
        )
        .expect("window without excludeFromSwitcher should parse");
        let absent_win = absent.window.expect("window");
        assert_eq!(absent_win.exclude_from_switcher, None);
        let absent_json = serde_json::to_value(&absent_win).expect("serialize absent window");
        assert!(absent_json.get("excludeFromSwitcher").is_none());

        let invalid = DrakiConfig::parse_str(
            r#"{"engine":"gpui","window":{"excludeFromSwitcher":"yes"}}"#,
            Path::new("draki.json"),
        );
        assert!(
            invalid.is_err(),
            "non-boolean excludeFromSwitcher must fail"
        );
    }

    struct IcedEngine;
    impl IcedEngine {
        const VALUE: Engine = Engine::Iced;
    }

    #[test]
    fn parses_v03_i18n_schema_and_validates_semantic_edge_cases() {
        let raw = r#"{
            "$schema": "./node_modules/@draki/core/draki.schema.json",
            "engine": "gpui",
            "i18n": {
                "localesDir": "./locales",
                "defaultLocale": "en",
                "fallbackLocale": "en",
                "allowPartialLocales": false,
                "validate": true,
                "directionOverrides": { "ar": "rtl", "en": "ltr" },
                "typesOutFile": "./src/generated/i18n.d.ts",
                "rustOutFile": "./src/generated/i18n.rs"
            },
            "targets": {
                "gpui": {
                    "i18n": {
                        "defaultLocale": "zh-CN",
                        "directionOverrides": { "he": "rtl" }
                    }
                }
            }
        }"#;
        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .expect("v0.3 i18n + $schema config should parse");
        assert_eq!(
            cfg.schema.as_deref(),
            Some("./node_modules/@draki/core/draki.schema.json")
        );
        let resolved = cfg.resolve_for_engine(None).expect("resolve i18n target");
        let i18n = resolved.i18n.as_ref().expect("merged i18n");
        assert_eq!(i18n.locales_dir.as_deref(), Some("./locales"));
        assert_eq!(i18n.default_locale.as_deref(), Some("zh-CN"));
        assert_eq!(i18n.fallback_locale.as_deref(), Some("en"));
        assert_eq!(
            i18n.direction_overrides.get("ar"),
            Some(&TextDirection::Rtl)
        );
        assert_eq!(
            i18n.direction_overrides.get("he"),
            Some(&TextDirection::Rtl)
        );

        // Unknown field typo produces camelCase `did you mean` guidance.
        let typo_err = DrakiConfig::parse_str(
            r#"{"engine": "iced", "app_dir": "./app"}"#,
            Path::new("draki.json"),
        )
        .expect_err("snake_case typo must fail");
        assert!(
            typo_err.to_string().contains("did you mean `\"appDir\"`"),
            "unexpected typo error: {typo_err}"
        );
    }
}
