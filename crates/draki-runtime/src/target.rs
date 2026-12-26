//! Target platforms, bundle formats, and per-engine capability declarations.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Target operating system / runtime platform supported by Draki applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetPlatform {
    Macos,
    Linux,
    Windows,
    Wasm,
}

impl TargetPlatform {
    /// Returns the compile-time target platform for the currently compiled binary.
    pub const fn current() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::Wasm
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "macos"))]
        {
            Self::Macos
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
        {
            Self::Windows
        }
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "macos"),
            not(target_os = "windows")
        ))]
        {
            Self::Linux
        }
    }

    /// Infers a [`TargetPlatform`] from a Rust target triple (e.g. `aarch64-apple-darwin`,
    /// `x86_64-pc-windows-msvc`, `wasm32-unknown-unknown`) or short platform name.
    pub fn from_triple(triple: &str) -> Option<Self> {
        let lower = triple.trim().to_ascii_lowercase();
        if lower == "wasm" || lower.starts_with("wasm32-") || lower.starts_with("wasm64-") {
            return Some(Self::Wasm);
        }
        if lower == "macos" || lower == "darwin" || lower.contains("-apple-darwin") {
            return Some(Self::Macos);
        }
        if lower == "windows" || lower == "win32" || lower.contains("-windows-") {
            return Some(Self::Windows);
        }
        if lower == "linux" || lower.contains("-linux-") {
            return Some(Self::Linux);
        }
        None
    }

    /// Returns a canonical default Rust target triple for this platform.
    pub const fn default_triple(self) -> &'static str {
        match self {
            Self::Macos => "aarch64-apple-darwin",
            Self::Linux => "x86_64-unknown-linux-gnu",
            Self::Windows => "x86_64-pc-windows-msvc",
            Self::Wasm => "wasm32-unknown-unknown",
        }
    }

    /// Returns `true` for native desktop targets (`macos`, `linux`, `windows`).
    pub const fn is_desktop(self) -> bool {
        !matches!(self, Self::Wasm)
    }

    /// Returns the canonical lowercase identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Wasm => "wasm",
        }
    }
}

impl fmt::Display for TargetPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// All desktop platforms (`macos`, `linux`, `windows`).
pub const DESKTOP_TARGETS: &[TargetPlatform] = &[
    TargetPlatform::Macos,
    TargetPlatform::Linux,
    TargetPlatform::Windows,
];

/// All supported platforms (`macos`, `linux`, `windows`, `wasm`).
pub const ALL_TARGETS: &[TargetPlatform] = &[
    TargetPlatform::Macos,
    TargetPlatform::Linux,
    TargetPlatform::Windows,
    TargetPlatform::Wasm,
];

/// Distributable package/bundle output formats produced by `draki bundle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BundleFormat {
    App,
    Dmg,
    Deb,
    Rpm,
    AppImage,
    Nsis,
    Msi,
    #[serde(alias = "zip")]
    PortableZip,
    Wasm,
}

impl BundleFormat {
    /// Returns the target platform that this bundle format targets.
    pub const fn platform(self) -> TargetPlatform {
        match self {
            Self::App | Self::Dmg => TargetPlatform::Macos,
            Self::Deb | Self::Rpm | Self::AppImage => TargetPlatform::Linux,
            Self::Nsis | Self::Msi | Self::PortableZip => TargetPlatform::Windows,
            Self::Wasm => TargetPlatform::Wasm,
        }
    }

    /// Parses a CLI/config bundle format identifier.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "app" | "macos" => Some(Self::App),
            "dmg" => Some(Self::Dmg),
            "deb" => Some(Self::Deb),
            "rpm" => Some(Self::Rpm),
            "appimage" => Some(Self::AppImage),
            "nsis" => Some(Self::Nsis),
            "msi" => Some(Self::Msi),
            "zip" | "portablezip" | "portable-zip" => Some(Self::PortableZip),
            "wasm" | "web" => Some(Self::Wasm),
            _ => None,
        }
    }

    /// Returns the canonical lowercase identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Dmg => "dmg",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::AppImage => "appimage",
            Self::Nsis => "nsis",
            Self::Msi => "msi",
            Self::PortableZip => "zip",
            Self::Wasm => "wasm",
        }
    }
}

impl fmt::Display for BundleFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Supported native rendering engines for Draki applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Iced,
    Gpui,
}

/// Declared build and bundle capabilities for a Draki rendering engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineCapabilities {
    pub engine: EngineKind,
    pub supported_targets: &'static [TargetPlatform],
    pub supports_raw_window_handle: bool,
    pub supports_wasm_bundle: bool,
}

impl EngineKind {
    /// Returns the official npm target package for this engine.
    pub const fn package_name(self) -> &'static str {
        match self {
            Self::Iced => "@draki/iced-core",
            Self::Gpui => "@draki/gpui-core",
        }
    }

    /// Returns the companion Rust crate for this engine.
    pub const fn companion_crate(self) -> &'static str {
        match self {
            Self::Iced => "draki-iced-core",
            Self::Gpui => "draki-gpui-core",
        }
    }

    /// Returns the canonical lowercase engine identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Iced => "iced",
            Self::Gpui => "gpui",
        }
    }

    /// Returns the declared capabilities of this engine.
    pub const fn capabilities(self) -> EngineCapabilities {
        match self {
            Self::Iced => EngineCapabilities {
                engine: Self::Iced,
                supported_targets: ALL_TARGETS,
                supports_raw_window_handle: true,
                supports_wasm_bundle: true,
            },
            Self::Gpui => EngineCapabilities {
                engine: Self::Gpui,
                supported_targets: ALL_TARGETS,
                supports_raw_window_handle: true,
                supports_wasm_bundle: true,
            },
        }
    }

    /// Returns all target platforms supported by this engine.
    pub const fn supported_targets(self) -> &'static [TargetPlatform] {
        self.capabilities().supported_targets
    }

    /// Returns `true` if this engine declares support for `target`.
    pub fn supports_target(self, target: TargetPlatform) -> bool {
        self.supported_targets().contains(&target)
    }

    /// Returns the bundle formats available for `target` under this engine.
    pub fn supported_bundles(self, target: TargetPlatform) -> &'static [BundleFormat] {
        if !self.supports_target(target) {
            return &[];
        }
        match target {
            TargetPlatform::Macos => &[BundleFormat::App, BundleFormat::Dmg],
            TargetPlatform::Linux => &[BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
            TargetPlatform::Windows => &[
                BundleFormat::PortableZip,
                BundleFormat::Nsis,
                BundleFormat::Msi,
            ],
            TargetPlatform::Wasm => &[BundleFormat::Wasm],
        }
    }

    /// Returns the default bundle formats produced when `--bundles` is omitted.
    pub fn default_bundles(self, target: TargetPlatform) -> &'static [BundleFormat] {
        if !self.supports_target(target) {
            return &[];
        }
        match target {
            TargetPlatform::Macos => &[BundleFormat::App, BundleFormat::Dmg],
            TargetPlatform::Linux => &[BundleFormat::Deb, BundleFormat::AppImage],
            TargetPlatform::Windows => &[BundleFormat::PortableZip, BundleFormat::Nsis],
            TargetPlatform::Wasm => &[BundleFormat::Wasm],
        }
    }
}

impl fmt::Display for EngineKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_target_triples_and_short_names() {
        assert_eq!(
            TargetPlatform::from_triple("aarch64-apple-darwin"),
            Some(TargetPlatform::Macos)
        );
        assert_eq!(
            TargetPlatform::from_triple("x86_64-unknown-linux-gnu"),
            Some(TargetPlatform::Linux)
        );
        assert_eq!(
            TargetPlatform::from_triple("x86_64-pc-windows-msvc"),
            Some(TargetPlatform::Windows)
        );
        assert_eq!(
            TargetPlatform::from_triple("wasm32-unknown-unknown"),
            Some(TargetPlatform::Wasm)
        );
        assert_eq!(TargetPlatform::from_triple("wasm"), Some(TargetPlatform::Wasm));
        assert_eq!(TargetPlatform::from_triple("freebsd-amd64"), None);
    }

    #[test]
    fn engines_declare_desktop_and_wasm_targets_and_bundles() {
        for engine in [EngineKind::Iced, EngineKind::Gpui] {
            assert!(engine.supports_target(TargetPlatform::Macos));
            assert!(engine.supports_target(TargetPlatform::Linux));
            assert!(engine.supports_target(TargetPlatform::Windows));
            assert!(engine.supports_target(TargetPlatform::Wasm));
            assert_eq!(
                engine.supported_bundles(TargetPlatform::Wasm),
                &[BundleFormat::Wasm]
            );
            assert!(engine.supported_bundles(TargetPlatform::Macos).contains(&BundleFormat::Dmg));
            assert!(engine.supported_bundles(TargetPlatform::Linux).contains(&BundleFormat::Deb));
        }
    }

    #[test]
    fn bundle_format_parsing_and_platform_mapping() {
        assert_eq!(BundleFormat::parse("dmg"), Some(BundleFormat::Dmg));
        assert_eq!(BundleFormat::parse("AppImage"), Some(BundleFormat::AppImage));
        assert_eq!(BundleFormat::parse("zip"), Some(BundleFormat::PortableZip));
        assert_eq!(BundleFormat::parse("web"), Some(BundleFormat::Wasm));
        assert_eq!(BundleFormat::parse("unknown"), None);

        assert_eq!(BundleFormat::Dmg.platform(), TargetPlatform::Macos);
        assert_eq!(BundleFormat::Rpm.platform(), TargetPlatform::Linux);
        assert_eq!(BundleFormat::Nsis.platform(), TargetPlatform::Windows);
        assert_eq!(BundleFormat::Wasm.platform(), TargetPlatform::Wasm);
    }
}
