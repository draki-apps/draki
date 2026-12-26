use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use derive_more::Display;
use draki_bundler::BundleConfig;
use draki_runtime::{
    BundleFormat, EngineCapabilities, EngineKind, PluginBundleMetadata, TargetPlatform,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Supported rendering engines for Draki applications.
#[derive(
    Debug, Display, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ValueEnum,
)]
#[display("{}", self.as_str())]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Iced,
    Gpui,
    Tui,
    Web,
}

impl Engine {
    /// Returns all supported engines in display order.
    pub const fn all() -> &'static [Self] {
        &[Self::Iced, Self::Gpui, Self::Tui, Self::Web]
    }

    /// Converts to the runtime [`EngineKind`].
    pub const fn kind(self) -> EngineKind {
        match self {
            Self::Iced => EngineKind::Iced,
            Self::Gpui => EngineKind::Gpui,
            Self::Tui => EngineKind::Tui,
            Self::Web => EngineKind::Web,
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
            EngineKind::Tui => Self::Tui,
            EngineKind::Web => Self::Web,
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
}

/// Optional declarative Web engine configuration in `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebJsonConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount_selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_hash_routing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_browser_history: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_system_theme: Option<bool>,
}

/// Declarative `draki.json` project configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<WebJsonConfig>,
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
            window: None,
            web: None,
            plugins: Vec::new(),
            mdx: None,
            css: None,
            style_plugin: None,
            bundle: None,
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_helpers_and_capabilities_match_explicit_contract() {
        assert_eq!(
            Engine::all(),
            &[Engine::Iced, Engine::Gpui, Engine::Tui, Engine::Web]
        );

        assert_eq!(Engine::Iced.as_str(), "iced");
        assert_eq!(Engine::Iced.to_string(), "iced");
        assert_eq!(Engine::Iced.package_name(), "@draki/iced-core");
        assert_eq!(Engine::Iced.companion_crate(), "draki-iced-core");

        assert_eq!(Engine::Gpui.as_str(), "gpui");
        assert_eq!(Engine::Gpui.to_string(), "gpui");
        assert_eq!(Engine::Gpui.package_name(), "@draki/gpui-core");
        assert_eq!(Engine::Gpui.companion_crate(), "draki-gpui-core");

        assert_eq!(Engine::Tui.as_str(), "tui");
        assert_eq!(Engine::Tui.to_string(), "tui");
        assert_eq!(Engine::Tui.package_name(), "@draki/tui-core");
        assert_eq!(Engine::Tui.companion_crate(), "draki-tui-core");
        assert_eq!(
            Engine::Tui.supported_targets(),
            &[
                TargetPlatform::Macos,
                TargetPlatform::Linux,
                TargetPlatform::Windows,
            ]
        );
        assert!(!Engine::Tui.capabilities().supports_wasm_bundle);
        assert!(!Engine::Tui.supports_target(TargetPlatform::Wasm));
        assert!(
            Engine::Tui
                .supported_bundles(TargetPlatform::Wasm)
                .is_empty()
        );
        assert!(
            Engine::Tui
                .default_bundles(TargetPlatform::Wasm)
                .is_empty()
        );

        assert_eq!(Engine::Web.as_str(), "web");
        assert_eq!(Engine::Web.to_string(), "web");
        assert_eq!(Engine::Web.package_name(), "@draki/web-core");
        assert_eq!(Engine::Web.companion_crate(), "draki-web-core");
        assert_eq!(Engine::Web.supported_targets(), &[TargetPlatform::Wasm]);
        assert!(Engine::Web.supports_target(TargetPlatform::Wasm));
        assert!(!Engine::Web.supports_target(TargetPlatform::Macos));
        assert_eq!(
            Engine::Web.supported_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert_eq!(
            Engine::Web.default_bundles(TargetPlatform::Wasm),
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
                &[BundleFormat::App, BundleFormat::Dmg]
            );
            assert_eq!(
                engine.default_bundles(TargetPlatform::Macos),
                &[BundleFormat::App, BundleFormat::Dmg]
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
        assert!(bundle.updater.enabled);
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
            (r#"{"engine": "iced", "mdx": "enabled"}"#, "struct MdxConfig"),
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
        assert_eq!(
            meta.linux_mime_types,
            vec!["x-scheme-handler/customscheme"]
        );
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
    fn rejects_invalid_engine() {
        let err = DrakiConfig::parse_str(r#"{"engine": "gtk"}"#, Path::new("draki.json"))
            .expect_err("unknown engine must be rejected");
        match err {
            ConfigError::ParseFailed { path, source } => {
                assert_eq!(path, Path::new("draki.json"));
                let msg = source.to_string();
                assert!(
                    msg.contains("unknown variant"),
                    "expected `unknown variant` error, got: {msg}"
                );
            }
            other => panic!("expected ParseFailed, got {other:?}"),
        }
    }

    #[test]
    fn rejects_missing_engine() {
        let err = DrakiConfig::parse_str(r#"{"appDir": "./app"}"#, Path::new("draki.json"))
            .expect_err("missing engine must be rejected");
        match err {
            ConfigError::ParseFailed { path, source } => {
                assert_eq!(path, Path::new("draki.json"));
                let msg = source.to_string();
                assert!(
                    msg.contains("missing field"),
                    "expected `missing field` error, got: {msg}"
                );
            }
            other => panic!("expected ParseFailed, got {other:?}"),
        }
    }
}
