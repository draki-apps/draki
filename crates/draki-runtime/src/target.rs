//! Target platforms, bundle formats, and per-engine capability declarations.

use derive_more::Display;
use serde::{Deserialize, Serialize};

/// Target operating system / runtime platform supported by Draki applications.
#[derive(Debug, Display, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[display("{}", self.as_str())]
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

/// All desktop platforms (`macos`, `linux`, `windows`).
pub const DESKTOP_TARGETS: &[TargetPlatform] = &[
    TargetPlatform::Macos,
    TargetPlatform::Linux,
    TargetPlatform::Windows,
];

/// WebAssembly target platform only (`wasm`).
pub const WASM_TARGETS: &[TargetPlatform] = &[TargetPlatform::Wasm];

/// All supported platforms (`macos`, `linux`, `windows`, `wasm`).
pub const ALL_TARGETS: &[TargetPlatform] = &[
    TargetPlatform::Macos,
    TargetPlatform::Linux,
    TargetPlatform::Windows,
    TargetPlatform::Wasm,
];

/// Distributable package/bundle output formats produced by `draki bundle`.
#[derive(Debug, Display, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[display("{}", self.as_str())]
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

/// ASCII Unit Separator (`0x1F`) used by Cargo to delimit arguments in `CARGO_ENCODED_RUSTFLAGS`.
pub const CARGO_ENCODED_RUSTFLAGS_SEP: char = '\x1f';

/// Supported rendering engines for Draki applications.
#[derive(Debug, Display, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[display("{}", self.as_str())]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Iced,
    Gpui,
    Tui,
    Web,
}

/// All supported Draki rendering engines (`iced`, `gpui`, `tui`, `web`).
pub const ALL_ENGINES: &[EngineKind] = &[
    EngineKind::Iced,
    EngineKind::Gpui,
    EngineKind::Tui,
    EngineKind::Web,
];

/// Desktop-capable rendering engines (`iced`, `gpui`, `tui`).
pub const DESKTOP_ENGINES: &[EngineKind] = &[EngineKind::Iced, EngineKind::Gpui, EngineKind::Tui];

/// Graphical UI rendering engines (`iced`, `gpui`, `web`).
pub const GUI_ENGINES: &[EngineKind] = &[EngineKind::Iced, EngineKind::Gpui, EngineKind::Web];

/// Native desktop GUI rendering engines (`iced`, `gpui`).
pub const NATIVE_GUI_ENGINES: &[EngineKind] = &[EngineKind::Iced, EngineKind::Gpui];

/// Declared build and bundle capabilities for a Draki rendering engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineCapabilities {
    pub engine: EngineKind,
    pub supported_targets: &'static [TargetPlatform],
    pub supports_raw_window_handle: bool,
    pub supports_wasm_bundle: bool,
}

impl EngineKind {
    /// Returns all supported rendering engines in canonical display order.
    pub const fn all() -> &'static [Self] {
        ALL_ENGINES
    }

    /// Returns the official npm target package for this engine.
    pub const fn package_name(self) -> &'static str {
        match self {
            Self::Iced => "@draki/iced-core",
            Self::Gpui => "@draki/gpui-core",
            Self::Tui => "@draki/tui-core",
            Self::Web => "@draki/web-core",
        }
    }

    /// Returns the companion Rust crate for this engine.
    pub const fn companion_crate(self) -> &'static str {
        match self {
            Self::Iced => "draki-iced-core",
            Self::Gpui => "draki-gpui-core",
            Self::Tui => "draki-tui-core",
            Self::Web => "draki-web-core",
        }
    }

    /// Returns the canonical lowercase engine identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Iced => "iced",
            Self::Gpui => "gpui",
            Self::Tui => "tui",
            Self::Web => "web",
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
            Self::Tui => EngineCapabilities {
                engine: Self::Tui,
                supported_targets: DESKTOP_TARGETS,
                supports_raw_window_handle: false,
                supports_wasm_bundle: false,
            },
            Self::Web => EngineCapabilities {
                engine: Self::Web,
                supported_targets: WASM_TARGETS,
                supports_raw_window_handle: false,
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

    /// Returns the `rustc` `--cfg` and `--check-cfg` arguments for this engine.
    ///
    /// Enables both `#[cfg(engine = "<engine>")]` and bare `#[cfg(<engine>)]` while
    /// declaring all known engines via `--check-cfg` so Rust's `unexpected_cfgs` lint
    /// remains silent for inactive engines and still catches typos.
    pub fn rustc_cfg_flags(self) -> Vec<String> {
        let name = self.as_str();
        let all = Self::all();
        let mut flags = Vec::with_capacity(6 + all.len() * 2);
        flags.push("--cfg".to_string());
        flags.push(format!("engine=\"{name}\""));
        flags.push("--cfg".to_string());
        flags.push(name.to_string());
        flags.push("--check-cfg".to_string());
        flags.push(managed_engine_values_check_cfg());
        for &engine in all {
            flags.push("--check-cfg".to_string());
            flags.push(format!("cfg({})", engine.as_str()));
        }
        flags
    }

    /// Merges this engine's `rustc` cfg flags with optional ambient
    /// `CARGO_ENCODED_RUSTFLAGS` / `RUSTFLAGS` values into a single
    /// `CARGO_ENCODED_RUSTFLAGS` string.
    ///
    /// Follows Cargo's precedence (`CARGO_ENCODED_RUSTFLAGS` overrides `RUSTFLAGS`),
    /// preserves all unrelated user flags, and replaces any previously injected
    /// Draki engine cfg/check-cfg flags so nested or engine-switched invocations
    /// stay idempotent and conflict-free.
    pub fn merge_cargo_encoded_rustflags(
        self,
        existing_encoded: Option<&str>,
        existing_rustflags: Option<&str>,
    ) -> String {
        let base_flags: Vec<String> = match existing_encoded {
            Some("") => Vec::new(),
            Some(encoded) => encoded
                .split(CARGO_ENCODED_RUSTFLAGS_SEP)
                .filter(|flag| !flag.is_empty())
                .map(ToString::to_string)
                .collect(),
            None => existing_rustflags
                .map(|raw| raw.split_whitespace().map(ToString::to_string).collect())
                .unwrap_or_default(),
        };

        let mut merged = strip_managed_engine_cfg_flags(&base_flags);
        merged.extend(self.rustc_cfg_flags());
        merged.join(&CARGO_ENCODED_RUSTFLAGS_SEP.to_string())
    }
}

fn managed_engine_values_check_cfg() -> String {
    let all_values = EngineKind::all()
        .iter()
        .map(|engine| format!("\"{}\"", engine.as_str()))
        .collect::<Vec<_>>()
        .join(",");
    format!("cfg(engine,values({all_values}))")
}

fn strip_managed_engine_cfg_flags(flags: &[String]) -> Vec<String> {
    let managed_values_check = managed_engine_values_check_cfg();
    let is_managed_cfg = |value: &str| {
        EngineKind::all().iter().any(|engine| {
            let name = engine.as_str();
            value == name || value == format!("engine=\"{name}\"")
        })
    };
    let is_managed_check_cfg = |value: &str| {
        if EngineKind::all()
            .iter()
            .any(|engine| value == format!("cfg({})", engine.as_str()))
        {
            return true;
        }
        let compact: String = value.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        compact == managed_values_check
    };

    let mut out = Vec::with_capacity(flags.len());
    let mut i = 0;
    while i < flags.len() {
        let flag = &flags[i];
        if flag == "--cfg"
            && let Some(next) = flags.get(i + 1)
            && is_managed_cfg(next)
        {
            i += 2;
            continue;
        }
        if flag == "--check-cfg"
            && let Some(next) = flags.get(i + 1)
            && is_managed_check_cfg(next)
        {
            i += 2;
            continue;
        }
        if let Some(val) = flag.strip_prefix("--cfg=")
            && is_managed_cfg(val)
        {
            i += 1;
            continue;
        }
        if let Some(val) = flag.strip_prefix("--check-cfg=")
            && is_managed_check_cfg(val)
        {
            i += 1;
            continue;
        }
        out.push(flag.clone());
        i += 1;
    }
    out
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
    fn engines_declare_honest_targets_and_bundles() {
        let iced_caps = EngineKind::Iced.capabilities();
        assert_eq!(
            iced_caps.supported_targets,
            &[
                TargetPlatform::Macos,
                TargetPlatform::Linux,
                TargetPlatform::Windows,
                TargetPlatform::Wasm,
            ]
        );
        assert!(iced_caps.supports_raw_window_handle);
        assert!(iced_caps.supports_wasm_bundle);
        assert!(EngineKind::Iced.supports_target(TargetPlatform::Wasm));
        assert_eq!(
            EngineKind::Iced.supported_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert_eq!(
            EngineKind::Iced.default_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );

        let gpui_caps = EngineKind::Gpui.capabilities();
        assert_eq!(
            gpui_caps.supported_targets,
            &[
                TargetPlatform::Macos,
                TargetPlatform::Linux,
                TargetPlatform::Windows,
                TargetPlatform::Wasm,
            ]
        );
        assert!(gpui_caps.supports_raw_window_handle);
        assert!(gpui_caps.supports_wasm_bundle);
        assert!(EngineKind::Gpui.supports_target(TargetPlatform::Wasm));
        assert_eq!(
            EngineKind::Gpui.supported_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert_eq!(
            EngineKind::Gpui.default_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );

        for engine in [EngineKind::Iced, EngineKind::Gpui] {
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
        assert!(EngineKind::Tui.supports_target(TargetPlatform::Macos));
        assert!(EngineKind::Tui.supports_target(TargetPlatform::Linux));
        assert!(EngineKind::Tui.supports_target(TargetPlatform::Windows));
        assert!(!EngineKind::Tui.supports_target(TargetPlatform::Wasm));
        assert!(EngineKind::Tui.supported_bundles(TargetPlatform::Wasm).is_empty());
        assert!(!EngineKind::Tui.capabilities().supports_raw_window_handle);
        assert!(!EngineKind::Tui.capabilities().supports_wasm_bundle);

        assert!(EngineKind::Web.supports_target(TargetPlatform::Wasm));
        assert!(!EngineKind::Web.supports_target(TargetPlatform::Macos));
        assert!(!EngineKind::Web.supports_target(TargetPlatform::Linux));
        assert!(!EngineKind::Web.supports_target(TargetPlatform::Windows));
        assert_eq!(
            EngineKind::Web.supported_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert_eq!(
            EngineKind::Web.default_bundles(TargetPlatform::Wasm),
            &[BundleFormat::Wasm]
        );
        assert!(!EngineKind::Web.capabilities().supports_raw_window_handle);
        assert!(EngineKind::Web.capabilities().supports_wasm_bundle);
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

    #[test]
    fn engine_rustc_cfg_flags_emit_both_kv_and_bare_cfg_with_check_cfg() {
        assert_eq!(
            EngineKind::all(),
            &[
                EngineKind::Iced,
                EngineKind::Gpui,
                EngineKind::Tui,
                EngineKind::Web,
            ]
        );

        let expected_check_cfgs = [
            "--check-cfg",
            "cfg(engine,values(\"iced\",\"gpui\",\"tui\",\"web\"))",
            "--check-cfg",
            "cfg(iced)",
            "--check-cfg",
            "cfg(gpui)",
            "--check-cfg",
            "cfg(tui)",
            "--check-cfg",
            "cfg(web)",
        ];

        for (engine, name) in [
            (EngineKind::Iced, "iced"),
            (EngineKind::Gpui, "gpui"),
            (EngineKind::Tui, "tui"),
            (EngineKind::Web, "web"),
        ] {
            let mut expected = vec![
                "--cfg".to_string(),
                format!("engine=\"{name}\""),
                "--cfg".to_string(),
                name.to_string(),
            ];
            expected.extend(expected_check_cfgs.iter().map(|s| (*s).to_string()));
            assert_eq!(engine.rustc_cfg_flags(), expected);
        }
    }

    #[test]
    fn merge_cargo_encoded_rustflags_respects_precedence_preserves_user_flags_and_deduplicates() {
        let sep = CARGO_ENCODED_RUSTFLAGS_SEP;

        // Ambient empty -> only engine cfg flags, no leading separator.
        let bare = EngineKind::Iced.merge_cargo_encoded_rustflags(None, None);
        assert!(!bare.starts_with(sep));
        let bare_parts: Vec<&str> = bare.split(sep).collect();
        assert_eq!(bare_parts, EngineKind::Iced.rustc_cfg_flags());

        // RUSTFLAGS used when CARGO_ENCODED_RUSTFLAGS is unset.
        let from_rustflags = EngineKind::Gpui.merge_cargo_encoded_rustflags(
            None,
            Some("-C target-cpu=native -D warnings --cfg custom_flag"),
        );
        let mut expected_from_rustflags = vec![
            "-C",
            "target-cpu=native",
            "-D",
            "warnings",
            "--cfg",
            "custom_flag",
        ];
        let gpui_flags = EngineKind::Gpui.rustc_cfg_flags();
        expected_from_rustflags.extend(gpui_flags.iter().map(String::as_str));
        assert_eq!(
            from_rustflags.split(sep).collect::<Vec<_>>(),
            expected_from_rustflags
        );

        // CARGO_ENCODED_RUSTFLAGS takes precedence over RUSTFLAGS and preserves internal spaces.
        let encoded_in = ["-C", "link-arg=/my path/libfoo.a", "--cfg", "tokio_unstable"]
            .join(&sep.to_string());
        let from_encoded = EngineKind::Iced
            .merge_cargo_encoded_rustflags(Some(&encoded_in), Some("-D ignored"));
        let mut expected_from_encoded = vec![
            "-C",
            "link-arg=/my path/libfoo.a",
            "--cfg",
            "tokio_unstable",
        ];
        let iced_flags = EngineKind::Iced.rustc_cfg_flags();
        expected_from_encoded.extend(iced_flags.iter().map(String::as_str));
        assert_eq!(
            from_encoded.split(sep).collect::<Vec<_>>(),
            expected_from_encoded
        );

        // Empty CARGO_ENCODED_RUSTFLAGS overrides RUSTFLAGS without creating an empty arg.
        let from_empty_encoded =
            EngineKind::Iced.merge_cargo_encoded_rustflags(Some(""), Some("-D ignored"));
        assert!(!from_empty_encoded.starts_with(sep));
        assert_eq!(
            from_empty_encoded.split(sep).collect::<Vec<_>>(),
            iced_flags.iter().map(String::as_str).collect::<Vec<_>>()
        );

        // Replacing previous engine flags (including `=` forms & spaced check-cfg) is idempotent
        // and preserves custom user cfgs and custom engine check-cfg values.
        let switched_in = [
            "--cfg",
            "engine=\"iced\"",
            "--cfg=iced",
            "--check-cfg",
            "cfg(engine, values(\"iced\", \"gpui\", \"tui\", \"web\"))",
            "--check-cfg=cfg(iced)",
            "--check-cfg",
            "cfg(gpui)",
            "--check-cfg",
            "cfg(tui)",
            "--check-cfg",
            "cfg(web)",
            "--cfg",
            "user_flag",
            "--check-cfg",
            "cfg(engine, values(\"custom\"))",
        ]
        .join(&sep.to_string());
        let switched = EngineKind::Gpui.merge_cargo_encoded_rustflags(Some(&switched_in), None);
        let mut expected_switched = vec![
            "--cfg",
            "user_flag",
            "--check-cfg",
            "cfg(engine, values(\"custom\"))",
        ];
        expected_switched.extend(gpui_flags.iter().map(String::as_str));
        assert_eq!(
            switched.split(sep).collect::<Vec<_>>(),
            expected_switched
        );

        // Merging twice for the same engine is idempotent.
        let twice = EngineKind::Gpui.merge_cargo_encoded_rustflags(Some(&switched), None);
        assert_eq!(twice, switched);

        // Empty and whitespace-only RUSTFLAGS produce no empty segments.
        for blank in ["", "  \t\n "] {
            assert_eq!(
                EngineKind::Iced
                    .merge_cargo_encoded_rustflags(None, Some(blank))
                    .split(sep)
                    .collect::<Vec<_>>(),
                iced_flags.iter().map(String::as_str).collect::<Vec<_>>()
            );
        }

        // Leading, trailing, and repeated 0x1F separators are filtered out;
        // separator-only CARGO_ENCODED_RUSTFLAGS still overrides RUSTFLAGS.
        assert_eq!(
            EngineKind::Iced
                .merge_cargo_encoded_rustflags(Some("\x1f\x1f"), Some("-D ignored"))
                .split(sep)
                .collect::<Vec<_>>(),
            iced_flags.iter().map(String::as_str).collect::<Vec<_>>()
        );
        assert_eq!(
            EngineKind::Iced
                .merge_cargo_encoded_rustflags(Some("\x1f-D\x1f\x1fwarnings\x1f"), None)
                .split(sep)
                .collect::<Vec<_>>(),
            ["-D", "warnings"]
                .into_iter()
                .chain(iced_flags.iter().map(String::as_str))
                .collect::<Vec<_>>()
        );

        // Dangling `--cfg` / `--check-cfg` at end of input are preserved safely.
        assert_eq!(
            EngineKind::Iced
                .merge_cargo_encoded_rustflags(None, Some("-D warnings --cfg"))
                .split(sep)
                .collect::<Vec<_>>(),
            ["-D", "warnings", "--cfg"]
                .into_iter()
                .chain(iced_flags.iter().map(String::as_str))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            EngineKind::Iced
                .merge_cargo_encoded_rustflags(Some("--check-cfg"), None)
                .split(sep)
                .collect::<Vec<_>>(),
            ["--check-cfg"]
                .into_iter()
                .chain(iced_flags.iter().map(String::as_str))
                .collect::<Vec<_>>()
        );

        // `=` forms for engine kv/values check-cfg are stripped while lookalikes are kept;
        // stale engine flags in ambient RUSTFLAGS are also stripped on engine switch.
        let lookalikes_and_eq = [
            "--cfg=engine=\"iced\"",
            "--check-cfg=cfg(engine,values(\"iced\",\"gpui\",\"tui\",\"web\"))",
            "--cfg",
            "iced_custom",
            "--cfg=iced_custom",
            "--cfg",
            "engine=\"custom\"",
            "--check-cfg",
            "cfg(iced_custom)",
        ]
        .join(&sep.to_string());
        assert_eq!(
            EngineKind::Gpui
                .merge_cargo_encoded_rustflags(Some(&lookalikes_and_eq), None)
                .split(sep)
                .collect::<Vec<_>>(),
            [
                "--cfg",
                "iced_custom",
                "--cfg=iced_custom",
                "--cfg",
                "engine=\"custom\"",
                "--check-cfg",
                "cfg(iced_custom)",
            ]
            .into_iter()
            .chain(gpui_flags.iter().map(String::as_str))
            .collect::<Vec<_>>()
        );
        assert_eq!(
            EngineKind::Gpui
                .merge_cargo_encoded_rustflags(
                    None,
                    Some("--cfg iced --cfg=engine=\"iced\" -D warnings"),
                )
                .split(sep)
                .collect::<Vec<_>>(),
            ["-D", "warnings"]
                .into_iter()
                .chain(gpui_flags.iter().map(String::as_str))
                .collect::<Vec<_>>()
        );
    }
}
