use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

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

/// Optional Shiki syntax-highlighting theme configuration for `@draki/mdx`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdxShikiConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<String>,
}

/// Optional Tailwind-Typography-style Prose defaults for `@draki/mdx`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdxConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prose: Option<MdxProseConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shiki: Option<MdxShikiConfig>,
}

/// Optional declarative initial window configuration in `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
#[serde(rename_all = "camelCase")]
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
#[serde(rename_all = "camelCase")]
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
    pub css: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_plugin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<BundleConfig>,
}

/// Declarative `draki.json` project configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "RawDrakiConfig")]
pub struct DrakiConfig {
    pub engine: Engine,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_package: Option<String>,
    #[serde(default = "default_app_dir")]
    pub app_dir: String,
    #[serde(default = "default_out_dir")]
    pub out_dir: String,
    #[serde(default)]
    pub default_theme: ThemeMode,
    #[serde(default = "default_file_name")]
    pub file_name: String,
    #[serde(default = "default_format")]
    pub format: bool,
    #[serde(default)]
    pub devtools: bool,
    #[serde(default, skip_serializing)]
    pub devtools_options: DevToolsOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mdx: Option<MdxConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_plugin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<BundleConfig>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub targets: BTreeMap<Engine, TargetEngineOverride>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDrakiConfig {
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
            css: None,
            style_plugin: None,
            bundle: None,
            targets: BTreeMap::new(),
        }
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

    /// Loads and validates a `draki.json` file from disk.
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

fn validate_resolved_config(cfg: &DrakiConfig) -> Result<(), ConfigError> {
    if cfg.app_dir.trim().is_empty() {
        return Err(ConfigError::InvalidField {
            engine: cfg.engine,
            field: "appDir",
            reason: "must not be empty".to_string(),
        });
    }
    if cfg.out_dir.trim().is_empty() {
        return Err(ConfigError::InvalidField {
            engine: cfg.engine,
            field: "outDir",
            reason: "must not be empty".to_string(),
        });
    }
    if cfg.file_name.trim().is_empty() {
        return Err(ConfigError::InvalidField {
            engine: cfg.engine,
            field: "fileName",
            reason: "must not be empty".to_string(),
        });
    }
    Ok(())
}

fn normalize_output_path(out_dir: &str, file_name: &str) -> PathBuf {
    let joined = Path::new(out_dir.trim()).join(file_name.trim());
    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(
                    normalized.components().next_back(),
                    Some(Component::Normal(_))
                ) {
                    normalized.pop();
                } else if !normalized.has_root() {
                    normalized.push(component.as_os_str());
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    if normalized.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalized
    }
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
        }),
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

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("draki config file not found at {path}")]
    NotFound { path: PathBuf },

    #[error("failed to read draki config at {path}: {source}")]
    ReadFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse draki config at {path}: {source}")]
    ParseFailed {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error(
        "engine `{requested}` is not configured in draki.json targets (configured: {})",
        format_engine_list(configured)
    )]
    UnconfiguredEngine {
        requested: Engine,
        configured: Vec<Engine>,
    },

    #[error("invalid `{field}` for engine `{engine}`: {reason}")]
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
        assert_eq!(
            cfg.resolve_plugin_bundle_metadata("docs-app"),
            PluginBundleMetadata::default()
        );

        let serialized = serde_json::to_value(&cfg).expect("serialize DrakiConfig");
        assert_eq!(serialized["mdx"]["prose"]["maxWidth"], "max-w-4xl");
        assert_eq!(serialized["mdx"]["prose"]["copyableCode"], false);
        assert_eq!(serialized["mdx"]["prose"]["showLineNumbers"], true);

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
            .resolve_for_engine(Some(Engine::Iced))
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
}
