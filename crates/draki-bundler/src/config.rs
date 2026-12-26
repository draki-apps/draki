//! Declarative bundle configuration types shared by `draki.json` and `draki-bundler`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use draki_runtime::BundleFormat;
use serde::{Deserialize, Serialize};

/// Cargo compilation runner used when building target binaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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

impl fmt::Display for BuildRunner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    pub public_dir: Option<PathBuf>,
    #[serde(default = "default_wasm_optimize")]
    pub optimize: bool,
}

fn default_wasm_optimize() -> bool {
    true
}

impl Default for WasmBundleConfig {
    fn default() -> Self {
        Self {
            title: None,
            theme_color: None,
            background_color: None,
            canvas_id: None,
            public_dir: None,
            optimize: true,
        }
    }
}

/// Updater metadata emitted alongside bundle artifacts when `--updater` or `updater.enabled` is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterBundleConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub endpoints: Vec<String>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub pubkey: Option<String>,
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
    #[serde(default)]
    pub resources: Vec<PathBuf>,
    #[serde(default)]
    pub url_schemes: Vec<String>,
    #[serde(default)]
    pub file_associations: Vec<FileAssociation>,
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
            .unwrap_or_else(|| format!("{} desktop application", self.resolved_product_name(fallback_bin)))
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
