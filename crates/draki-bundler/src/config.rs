//! Declarative bundle configuration types shared by `draki.json` and `draki-bundler`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use derive_more::Display;
use draki_runtime::BundleFormat;
use serde::{Deserialize, Serialize};

/// Cargo compilation runner used when building target binaries.
#[derive(Debug, Display, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[display("{}", self.as_str())]
#[serde(rename_all = "kebab-case")]
pub enum BuildRunner {
    /// Automatically selects `cargo`, `cross`, or `cargo-xwin` based on host & target.
    #[default]
    Auto,
    /// Uses local `cargo build`.
    Cargo,
    /// Uses `cross build` (containerized Linux/macOS cross-compilation).
    Cross,
    /// Uses `cargo xwin build` (cross-compiling to Windows MSVC).
    CargoXwin,
}

impl BuildRunner {
    /// Parses a runner identifier from CLI or config text.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "cargo" => Some(Self::Cargo),
            "cross" => Some(Self::Cross),
            "cargo-xwin" | "xwin" | "cargoxwin" => Some(Self::CargoXwin),
            _ => None,
        }
    }

    /// Returns the canonical lowercase runner name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cargo => "cargo",
            Self::Cross => "cross",
            Self::CargoXwin => "cargo-xwin",
        }
    }
}

/// Custom file extension/MIME association registered in platform package manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAssociation {
    pub ext: Vec<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

/// macOS-specific `.app` and `.dmg` packaging options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacosBundleConfig {
    #[serde(default)]
    pub minimum_system_version: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub signing_identity: Option<String>,
    #[serde(default)]
    pub entitlements: Option<PathBuf>,
    #[serde(default)]
    pub frameworks: Vec<PathBuf>,
    #[serde(default)]
    pub info_plist: BTreeMap<String, String>,
    #[serde(default)]
    pub dmg_window_width: Option<u32>,
    #[serde(default)]
    pub dmg_window_height: Option<u32>,
    #[serde(default)]
    pub dmg_icon_size: Option<u32>,
    #[serde(default)]
    pub dmg_background: Option<PathBuf>,
    #[serde(default)]
    pub volume_name: Option<String>,
}

/// Linux-specific `.deb`, `.rpm`, and `.AppImage` packaging options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxBundleConfig {
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default)]
    pub desktop_categories: Vec<String>,
    #[serde(default)]
    pub maintainer: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
}

/// Windows-specific `.zip`, NSIS, and MSI packaging options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsBundleConfig {
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub install_mode: Option<String>,
    #[serde(default)]
    pub upgrade_code: Option<String>,
    #[serde(default)]
    pub webview_install: Option<bool>,
}

/// WebAssembly static web bundle options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WasmBundleConfig {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub theme_color: Option<String>,
    #[serde(default)]
    pub background_color: Option<String>,
    #[serde(default)]
    pub canvas_id: Option<String>,
    #[serde(default)]
    pub mount_id: Option<String>,
    #[serde(default)]
    pub public_dir: Option<PathBuf>,
    /// `None` keeps the default (`true`). Explicit `false` disables `wasm-opt`.
    #[serde(default)]
    pub optimize: Option<bool>,
}

impl WasmBundleConfig {
    /// Returns whether `wasm-opt` should run. Omitted config defaults to `true`.
    pub fn optimize_enabled(&self) -> bool {
        self.optimize.unwrap_or(true)
    }
}

/// Optional Ed25519 signing material for updater manifests.
///
/// `private_key` accepts a PKCS#8 PEM/DER (base64) document or a raw 32-byte seed
/// encoded as standard or URL-safe base64. `DRAKI_SIGNING_PRIVATE_KEY` overrides it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterSigningConfig {
    #[serde(default)]
    pub private_key: Option<String>,
}

/// Updater metadata emitted alongside bundle artifacts when `--updater` or `updater.enabled` is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterBundleConfig {
    /// `None` means disabled. Explicit `true` or `false` is preserved across target overrides.
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub endpoints: Vec<String>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub pubkey: Option<String>,
    /// Optional RFC 3339 timestamp. When omitted, manifest generation uses the current UTC time.
    #[serde(default)]
    pub pub_date: Option<String>,
    /// Flatten packager subdirectory prefixes (`dmg/`, `deb/`, `nsis/`, etc.) in manifest URLs
    /// and paths *before* computing Ed25519 `manifest_signature` (for flat GitHub Release assets).
    #[serde(default)]
    pub flat_asset_urls: Option<bool>,
    #[serde(default)]
    pub signing: UpdaterSigningConfig,
}

impl UpdaterBundleConfig {
    /// Returns whether updater manifest emission is enabled by config. Omitted means `false`.
    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(false)
    }
}

/// Top-level `bundle` section of `draki.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleConfig {
    #[serde(default)]
    pub identifier: Option<String>,
    #[serde(default)]
    pub product_name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub copyright: Option<String>,
    #[serde(default)]
    pub icon: Option<PathBuf>,
    /// Optional byte threshold above which binary file assets (images/fonts) are emitted into
    /// external bundle resources (`draki-assets/**`) and loaded via `draki_runtime::resource_path`
    /// on desktop targets instead of being inlined into `.rodata` with `include_bytes!`.
    /// When `None` (default), all assets remain inlined for 100% backward compatibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_asset_max_bytes: Option<u64>,
    #[serde(default)]
    pub resources: Vec<PathBuf>,
    #[serde(default)]
    pub url_schemes: Vec<String>,
    #[serde(default)]
    pub file_associations: Vec<FileAssociation>,
    /// Top-level category fallback used when `linux.desktopCategories` / `macos.category` are unset.
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub targets: Vec<BundleFormat>,
    #[serde(default)]
    pub macos: MacosBundleConfig,
    #[serde(default)]
    pub linux: LinuxBundleConfig,
    #[serde(default)]
    pub windows: WindowsBundleConfig,
    #[serde(default)]
    pub wasm: WasmBundleConfig,
    #[serde(default)]
    pub updater: UpdaterBundleConfig,
}

impl BundleConfig {
    /// Resolves the human-readable application name, falling back to `fallback_bin`.
    pub fn resolved_product_name(&self, fallback_bin: &str) -> String {
        self.product_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| fallback_bin.to_string())
    }

    /// Resolves the reverse-DNS bundle identifier (e.g. `com.draki.my-app`).
    pub fn resolved_identifier(&self, fallback_bin: &str) -> String {
        if let Some(id) = self
            .identifier
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return id.to_string();
        }
        let sanitized: String = fallback_bin
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let trimmed = sanitized.trim_matches('-');
        let slug = if trimmed.is_empty() { "app" } else { trimmed };
        format!("com.draki.{slug}")
    }

    /// Resolves the application version string, defaulting to `"0.1.0"`.
    pub fn resolved_version(&self) -> String {
        self.version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| "0.1.0".to_string())
    }

    /// Resolves the application description string.
    pub fn resolved_description(&self, fallback_bin: &str) -> String {
        self.description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                format!(
                    "{} desktop application",
                    self.resolved_product_name(fallback_bin)
                )
            })
    }

    /// Top-level `bundle.category`, trimmed.
    pub fn resolved_category(&self) -> Option<String> {
        self.category
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string)
    }

    /// macOS `LSApplicationCategoryType`, falling back to top-level `bundle.category`.
    pub fn resolved_macos_category(&self) -> Option<String> {
        self.macos
            .category
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string)
            .or_else(|| self.resolved_category())
    }

    /// Linux `.desktop` categories, falling back to top-level `bundle.category`.
    pub fn resolved_linux_categories(&self) -> Vec<String> {
        if !self.linux.desktop_categories.is_empty() {
            return self.linux.desktop_categories.clone();
        }
        self.resolved_category().into_iter().collect()
    }

    /// Resolves the publisher / vendor string.
    pub fn resolved_publisher(&self) -> String {
        self.windows
            .publisher
            .as_deref()
            .or(self.publisher.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| "Draki Apps".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_level_category_falls_back_until_platform_override() {
        let cfg = BundleConfig {
            category: Some("Office".to_string()),
            ..BundleConfig::default()
        };
        assert_eq!(cfg.resolved_linux_categories(), vec!["Office".to_string()]);
        assert_eq!(cfg.resolved_macos_category().as_deref(), Some("Office"));

        let overridden = BundleConfig {
            category: Some("Office".to_string()),
            linux: LinuxBundleConfig {
                desktop_categories: vec!["Utility".to_string()],
                ..LinuxBundleConfig::default()
            },
            macos: MacosBundleConfig {
                category: Some("public.app-category.developer-tools".to_string()),
                ..MacosBundleConfig::default()
            },
            ..BundleConfig::default()
        };
        assert_eq!(
            overridden.resolved_linux_categories(),
            vec!["Utility".to_string()]
        );
        assert_eq!(
            overridden.resolved_macos_category().as_deref(),
            Some("public.app-category.developer-tools")
        );
    }

    #[test]
    fn option_bool_overrides_can_toggle_either_direction() {
        let wasm = WasmBundleConfig {
            optimize: Some(false),
            ..WasmBundleConfig::default()
        };
        assert!(!wasm.optimize_enabled());
        let enabled = WasmBundleConfig {
            optimize: Some(true),
            ..WasmBundleConfig::default()
        };
        assert!(enabled.optimize_enabled());
        assert!(WasmBundleConfig::default().optimize_enabled());
        assert!(!UpdaterBundleConfig::default().is_enabled());
        assert!(
            UpdaterBundleConfig {
                enabled: Some(true),
                ..UpdaterBundleConfig::default()
            }
            .is_enabled()
        );
        assert!(
            !UpdaterBundleConfig {
                enabled: Some(false),
                ..UpdaterBundleConfig::default()
            }
            .is_enabled()
        );
    }
}
