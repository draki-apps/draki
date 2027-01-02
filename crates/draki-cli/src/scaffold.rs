use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;

use draki_bundler::{BundleConfig, UpdaterBundleConfig};

use crate::config::{DrakiConfig, Engine, I18nConfig};

/// Pinned `updater-plus` crate version for Draki v0.3 differential auto-updater scaffolds.
pub const UPDATER_PLUS_VERSION: &str = "0.8.1";

/// Built-in v0.3 project starter templates for `draki init`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum InitTemplate {
    /// Clean minimal flat project (`draki.json`, `app/layout.tsx`, `app/page.{rs,tsx}`, `src/main.rs`).
    #[default]
    Minimal,
    /// Multi-locale starter wired with external `locales/{en,zh-CN}.json` and `@draki/i18n`.
    I18n,
    /// Full v0.3 desktop starter with external `locales/`, window metadata, `bundle` config, and `updater-plus` `"0.8.1"`.
    Desktop,
}

impl InitTemplate {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::I18n => "i18n",
            Self::Desktop => "desktop",
        }
    }

    pub const fn includes_i18n(self) -> bool {
        matches!(self, Self::I18n | Self::Desktop)
    }

    pub const fn includes_updater(self) -> bool {
        matches!(self, Self::Desktop)
    }
}

/// Customization options for [`init_project_with_options`].
#[derive(Debug, Clone, Default)]
pub struct InitOptions<'a> {
    pub explicit_name: Option<&'a str>,
    pub template: InitTemplate,
    pub i18n: bool,
    pub updater: bool,
}

impl<'a> InitOptions<'a> {
    pub const fn effective_i18n(&self) -> bool {
        self.i18n || self.template.includes_i18n()
    }

    pub const fn effective_updater(&self) -> bool {
        self.updater || self.template.includes_updater()
    }
}

/// Scaffolds a new flat Draki application directory (without `build.rs`) using the minimal template.
pub fn init_project(dir: &Path, engine: Engine, explicit_name: Option<&str>) -> Result<String> {
    init_project_with_options(
        dir,
        engine,
        &InitOptions {
            explicit_name,
            template: InitTemplate::Minimal,
            i18n: false,
            updater: false,
        },
    )
}

/// Scaffolds a new flat Draki v0.3 application directory with optional external `locales/` i18n
/// and `updater-plus` `"0.8.1"` auto-updater wiring.
pub fn init_project_with_options(
    dir: &Path,
    engine: Engine,
    opts: &InitOptions<'_>,
) -> Result<String> {
    if dir.join("draki.json").exists() {
        bail!(
            "directory {} already contains a draki.json file (run `draki doctor` or `draki dev` inside it instead)",
            dir.display()
        );
    }
    for legacy in ["uni.config.ts", "uni.config.js", "uni.json"] {
        if dir.join(legacy).exists() {
            bail!(
                "directory {} contains legacy `{legacy}` — remove or migrate `{legacy}` to `draki.json` and replace `@uni-ui/*` packages with `@draki/*` before initializing",
                dir.display()
            );
        }
    }

    let pkg_name = resolve_package_name(dir, opts.explicit_name)?;
    let with_i18n = opts.effective_i18n();
    let with_updater = opts.effective_updater();

    fs::create_dir_all(dir.join("app"))
        .with_context(|| format!("failed to create {}", dir.join("app").display()))?;
    fs::create_dir_all(dir.join("src"))
        .with_context(|| format!("failed to create {}", dir.join("src").display()))?;

    let draki_cfg = build_scaffold_config(&pkg_name, engine, opts);
    let draki_json =
        serde_json::to_string_pretty(&draki_cfg).context("failed to serialize draki.json")?;

    write_file(&dir.join("draki.json"), &format!("{draki_json}\n"))?;
    write_file(
        &dir.join("Cargo.toml"),
        &render_cargo_toml(&pkg_name, engine, with_updater),
    )?;
    write_file(
        &dir.join("package.json"),
        &render_package_json(&pkg_name, engine, with_i18n, with_updater),
    )?;
    write_file(&dir.join("tsconfig.json"), TSCONFIG_JSON)?;
    write_file(&dir.join(".gitignore"), GITIGNORE)?;
    write_file(&dir.join("app/layout.tsx"), APP_LAYOUT_TSX)?;
    write_file(&dir.join("app/page.rs"), APP_PAGE_RS)?;
    write_file(
        &dir.join("app/page.tsx"),
        &render_app_page_tsx(&pkg_name, with_i18n),
    )?;
    write_file(&dir.join("src/main.rs"), &render_main_rs(engine))?;

    if with_i18n {
        fs::create_dir_all(dir.join("locales"))
            .with_context(|| format!("failed to create {}", dir.join("locales").display()))?;
        write_file(
            &dir.join("locales/en.json"),
            &render_locale_en_json(&pkg_name),
        )?;
        write_file(
            &dir.join("locales/zh-CN.json"),
            &render_locale_zh_cn_json(&pkg_name),
        )?;
        write_file(&dir.join("app/i18n.ts"), APP_I18N_TS)?;
    }

    Ok(pkg_name)
}

fn build_scaffold_config(pkg_name: &str, engine: Engine, opts: &InitOptions<'_>) -> DrakiConfig {
    let mut cfg = DrakiConfig::for_engine(engine);
    let with_i18n = opts.effective_i18n();
    let with_updater = opts.effective_updater();

    if with_i18n {
        cfg.i18n = Some(I18nConfig {
            locales_dir: Some("./locales".to_string()),
            default_locale: Some("en".to_string()),
            fallback_locale: Some("en".to_string()),
            validate: Some(true),
            ..I18nConfig::default()
        });
    }

    if with_updater {
        cfg.plugins.push("updater".to_string());
    }

    if opts.template == InitTemplate::Desktop || with_updater {
        let product_name = format_product_title(pkg_name);
        let identifier_slug: String = pkg_name
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
            .collect();
        let mut bundle = BundleConfig {
            identifier: Some(format!("com.draki.{identifier_slug}")),
            product_name: Some(product_name),
            ..BundleConfig::default()
        };
        if with_updater {
            bundle.updater = UpdaterBundleConfig {
                enabled: Some(true),
                channel: Some("stable".to_string()),
                ..UpdaterBundleConfig::default()
            };
        }
        cfg.bundle = Some(bundle);
    }

    cfg
}

fn format_product_title(pkg_name: &str) -> String {
    pkg_name
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut word = String::with_capacity(part.len());
                    word.push(first.to_ascii_uppercase());
                    word.push_str(chars.as_str());
                    word
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn resolve_package_name(dir: &Path, explicit_name: Option<&str>) -> Result<String> {
    let raw = match explicit_name {
        Some(name) if !name.trim().is_empty() => name.trim().to_string(),
        _ => dir
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && *s != ".")
            .map(ToString::to_string)
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|cwd| cwd.file_name().map(|s| s.to_string_lossy().into_owned()))
            })
            .unwrap_or_else(|| "draki-app".to_string()),
    };

    let sanitized: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches('-').to_string();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        || matches!(trimmed.as_str(), "crate" | "self" | "super")
    {
        bail!(
            "invalid package name `{raw}`: must start with an ASCII letter and cannot be a Rust path keyword (`crate`, `self`, `super`, `Self`) — pass `--name my-app`"
        );
    }
    Ok(trimmed)
}

fn write_file(path: &Path, content: &str) -> Result<()> {
    fs::write(path, content).with_context(|| format!("failed to write {}", path.display()))
}

fn draki_crate_version_req() -> String {
    let major = env!("CARGO_PKG_VERSION_MAJOR");
    let minor = env!("CARGO_PKG_VERSION_MINOR");
    if major == "0" {
        format!("{major}.{minor}")
    } else {
        major.to_string()
    }
}

fn draki_npm_version_req() -> String {
    format!("^{}", env!("CARGO_PKG_VERSION"))
}

fn render_cargo_toml(pkg_name: &str, engine: Engine, with_updater: bool) -> String {
    let crate_ver = draki_crate_version_req();
    let engine_deps = match engine {
        Engine::Iced => format!(
            "iced = {{ version = \"0.14\", features = [\"svg\", \"image\", \"advanced\"] }}\ndraki-iced-core = \"{crate_ver}\""
        ),
        Engine::Gpui => {
            format!(
                "gpui = \"=0.3.0\"\ngpui-component = \"1.1\"\ndraki-gpui-core = \"{crate_ver}\""
            )
        }
    };
    let updater_deps = if with_updater {
        format!(
            "\ndraki-plugin-updater = \"{crate_ver}\"\nupdater-plus = {{ version = \"{UPDATER_PLUS_VERSION}\", default-features = false }}"
        )
    } else {
        String::new()
    };

    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"

[dependencies]
{engine_deps}
draki-contract = "{crate_ver}"
draki-ops = "{crate_ver}"
draki-runtime = "{crate_ver}"{updater_deps}
"#
    )
}

fn render_package_json(
    pkg_name: &str,
    engine: Engine,
    with_i18n: bool,
    with_updater: bool,
) -> String {
    let engine_pkg = engine.package_name();
    let npm_ver = draki_npm_version_req();
    let mut deps = vec![
        ("@draki/core".to_string(), npm_ver.clone()),
        ("@draki/tailwind".to_string(), npm_ver.clone()),
        (engine_pkg.to_string(), npm_ver.clone()),
    ];
    if with_i18n {
        deps.push(("@draki/i18n".to_string(), npm_ver.clone()));
    }
    if with_updater {
        deps.push(("@draki/plugin-updater".to_string(), npm_ver));
    }
    deps.sort_by(|a, b| a.0.cmp(&b.0));

    let deps_block = deps
        .into_iter()
        .map(|(name, ver)| format!("    \"{name}\": \"{ver}\""))
        .collect::<Vec<_>>()
        .join(",\n");

    format!(
        r#"{{
  "name": "{pkg_name}-ui",
  "private": true,
  "type": "module",
  "scripts": {{
    "build": "draki build",
    "dev": "draki dev",
    "bundle": "draki bundle",
    "doctor": "draki doctor"
  }},
  "dependencies": {{
{deps_block}
  }},
  "devDependencies": {{
    "tsx": "^4.19.3",
    "typescript": "^5.9.3"
  }}
}}
"#
    )
}

fn render_app_page_tsx(pkg_name: &str, with_i18n: bool) -> String {
    if with_i18n {
        return format!(
            r#"import {{ Button, Column, Container, Row, Text, useWindowTitle }} from "@draki/core";
import {{ useI18n }} from "./i18n";
import {{ actions, model }} from "./.draki/page.gen";

export default function HomePage() {{
  const {{ t }} = useI18n();
  useWindowTitle("{pkg_name} — Draki");

  return (
    <Container class="w-full h-full p-8 bg-neutral-950">
      <Column class="gap-4 w-full">
        <Text class="text-2xl font-bold text-white">{{t("home.title")}}</Text>
        <Text class="text-sm text-neutral-400">
          {{t("home.counter", {{ count: model.count }})}}
        </Text>
        <Row class="gap-3 items-center">
          <Button
            class="px-4 py-2 rounded-md bg-blue-600 text-white"
            onClick={{actions.increment}}
          >
            {{t("home.increment")}}
          </Button>
          <Button
            class="px-4 py-2 rounded-md bg-neutral-800 text-neutral-200"
            onClick={{actions.reset}}
          >
            {{t("home.reset")}}
          </Button>
        </Row>
      </Column>
    </Container>
  );
}}
"#
        );
    }

    format!(
        r#"import {{ Button, Column, Container, Row, Text, useWindowTitle }} from "@draki/core";
import {{ actions, model }} from "./.draki/page.gen";

export default function HomePage() {{
  useWindowTitle("{pkg_name} — Draki");

  return (
    <Container class="w-full h-full p-8 bg-neutral-950">
      <Column class="gap-4 w-full">
        <Text class="text-2xl font-bold text-white">Welcome to Draki</Text>
        <Text class="text-sm text-neutral-400">Count: {{model.count}}</Text>
        <Row class="gap-3 items-center">
          <Button
            class="px-4 py-2 rounded-md bg-blue-600 text-white"
            onClick={{actions.increment}}
          >
            Increment
          </Button>
          <Button
            class="px-4 py-2 rounded-md bg-neutral-800 text-neutral-200"
            onClick={{actions.reset}}
          >
            Reset
          </Button>
        </Row>
      </Column>
    </Container>
  );
}}
"#
    )
}

fn render_locale_en_json(pkg_name: &str) -> String {
    let title = format_product_title(pkg_name);
    format!(
        r#"{{
  "home": {{
    "title": "Welcome to {title}",
    "counter": "Count: {{count}}",
    "increment": "Increment",
    "reset": "Reset"
  }}
}}
"#
    )
}

fn render_locale_zh_cn_json(pkg_name: &str) -> String {
    let title = format_product_title(pkg_name);
    format!(
        r#"{{
  "home": {{
    "title": "欢迎使用 {title}",
    "counter": "当前计数：{{count}}",
    "increment": "增加",
    "reset": "重置"
  }}
}}
"#
    )
}

fn render_main_rs(engine: Engine) -> String {
    match engine {
        Engine::Iced => r#"mod generated;

use generated::App;

pub fn main() -> iced::Result {
    App::run()
}
"#
        .to_string(),
        Engine::Gpui => r#"mod generated;

use generated::App;

pub fn main() {
    App::run();
}
"#
        .to_string(),
    }
}

const APP_I18N_TS: &str = r#"import { defineI18n } from "@draki/i18n";
import type en from "../locales/en.json";

export const { useI18n, t } = defineI18n<typeof en>({
  defaultLocale: "en",
  locales: ["en", "zh-CN"] as const,
});
"#;

const TSCONFIG_JSON: &str = r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "resolveJsonModule": true,
    "strict": true,
    "skipLibCheck": true,
    "noEmit": true,
    "jsx": "react-jsx",
    "jsxImportSource": "@draki/core",
    "allowImportingTsExtensions": true,
    "baseUrl": ".",
    "paths": {
      "@/*": ["./*"]
    }
  },
  "include": ["app/**/*", "components/**/*", "locales/**/*.json", "src/generated/**/*.d.ts"]
}
"#;

const GITIGNORE: &str = r#"/target
/node_modules
/src/generated
/.draki
app/**/.draki
.draki.resolved.*.json
"#;

const APP_LAYOUT_TSX: &str = r#"import { Container, type LayoutProps } from "@draki/core";

export default function RootLayout({ children }: LayoutProps) {
  return (
    <Container class="w-full h-full bg-neutral-950 text-white">
      {children}
    </Container>
  );
}
"#;

const APP_PAGE_RS: &str = r#"use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Clone, Default)]
pub struct State {
    pub count: u32,
}

#[draki_actions]
impl State {
    pub fn increment(&mut self) {
        self.count += 1;
    }

    pub fn reset(&mut self) {
        self.count = 0;
    }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("draki-cli-init-{label}-{}-{n}", std::process::id()));
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn init_scaffolds_flat_iced_project_without_build_rs() {
        let dir = TempDir::new("iced");
        let name = init_project(&dir.0, Engine::Iced, Some("my-desktop-app"))
            .expect("init_project should succeed");
        assert_eq!(name, "my-desktop-app");

        for expected in [
            "draki.json",
            "Cargo.toml",
            "package.json",
            "tsconfig.json",
            ".gitignore",
            "app/layout.tsx",
            "app/page.rs",
            "app/page.tsx",
            "src/main.rs",
        ] {
            assert!(
                dir.0.join(expected).is_file(),
                "expected scaffold file {expected} to exist"
            );
        }
        assert!(
            !dir.0.join("build.rs").exists(),
            "draki init must NOT generate build.rs"
        );
        assert!(
            !dir.0.join("src/lib.rs").exists(),
            "init must not generate src/lib.rs"
        );

        let cfg = DrakiConfig::load(&dir.0.join("draki.json")).unwrap();
        assert_eq!(cfg.engine, Engine::Iced);

        let cargo_raw = fs::read_to_string(dir.0.join("Cargo.toml")).unwrap();
        let cargo_doc: toml::Value = toml::from_str(&cargo_raw).expect("valid Cargo.toml");
        assert_eq!(
            cargo_doc["package"]["name"].as_str(),
            Some("my-desktop-app")
        );
        assert!(cargo_doc["dependencies"].get("draki-iced-core").is_some());

        let pkg_doc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.0.join("package.json")).unwrap())
                .expect("valid package.json");
        assert!(pkg_doc["dependencies"].get("@draki/iced-core").is_some());
        assert_eq!(pkg_doc["scripts"]["build"].as_str(), Some("draki build"));
        assert_eq!(pkg_doc["scripts"]["dev"].as_str(), Some("draki dev"));
        assert_eq!(pkg_doc["scripts"]["doctor"].as_str(), Some("draki doctor"));
        let tsconfig_doc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.0.join("tsconfig.json")).unwrap())
                .expect("valid tsconfig.json");
        assert_eq!(
            tsconfig_doc["compilerOptions"]["resolveJsonModule"].as_bool(),
            Some(true)
        );

        let gitignore = fs::read_to_string(dir.0.join(".gitignore")).unwrap();
        assert!(gitignore.contains("/.draki"));

        let main_rs = fs::read_to_string(dir.0.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("pub fn main() -> iced::Result"));
        assert!(main_rs.contains("App::run()"));
        assert!(!main_rs.contains("iced::application"));
        assert!(!main_rs.contains("window_size"));
    }

    #[test]
    fn init_scaffolds_gpui_project_without_build_rs() {
        let dir = TempDir::new("gpui");
        let name = init_project(&dir.0, Engine::Gpui, None).expect("init gpui should succeed");
        let expected_dir_name = dir.0.file_name().unwrap().to_str().unwrap();
        assert_eq!(name, expected_dir_name);
        assert!(!dir.0.join("build.rs").exists());

        let cfg = DrakiConfig::load(&dir.0.join("draki.json")).unwrap();
        assert_eq!(cfg.engine, Engine::Gpui);

        let cargo_doc: toml::Value =
            toml::from_str(&fs::read_to_string(dir.0.join("Cargo.toml")).unwrap())
                .expect("valid Cargo.toml");
        assert_eq!(cargo_doc["dependencies"]["gpui"].as_str(), Some("=0.3.0"));
        assert!(cargo_doc["dependencies"].get("draki-gpui-core").is_some());

        let pkg_doc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.0.join("package.json")).unwrap())
                .expect("valid package.json");
        assert!(pkg_doc["dependencies"].get("@draki/gpui-core").is_some());
        assert_eq!(pkg_doc["scripts"]["build"].as_str(), Some("draki build"));
        assert_eq!(pkg_doc["scripts"]["dev"].as_str(), Some("draki dev"));

        let main_rs = fs::read_to_string(dir.0.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("App::run()"));
    }

    #[test]
    fn init_scaffolds_v03_i18n_and_desktop_updater_templates_without_legacy_strings() {
        let dir = TempDir::new("desktop-v03");
        let name = init_project_with_options(
            &dir.0,
            Engine::Gpui,
            &InitOptions {
                explicit_name: Some("spark-desk"),
                template: InitTemplate::Desktop,
                i18n: false,
                updater: false,
            },
        )
        .expect("desktop template scaffold succeeds");
        assert_eq!(name, "spark-desk");

        let cfg = DrakiConfig::load(&dir.0.join("draki.json")).unwrap();
        cfg.validate()
            .expect("scaffolded desktop draki.json validates");
        assert_eq!(
            cfg.i18n.as_ref().and_then(|i| i.locales_dir.as_deref()),
            Some("./locales")
        );
        assert!(cfg.plugins.contains(&"updater".to_string()));
        assert!(cfg.bundle.as_ref().is_some_and(|b| b.updater.is_enabled()));

        for rel in ["locales/en.json", "locales/zh-CN.json", "app/i18n.ts"] {
            assert!(dir.0.join(rel).is_file(), "missing {rel}");
        }

        let cargo_raw = fs::read_to_string(dir.0.join("Cargo.toml")).unwrap();
        let cargo_doc: toml::Value = toml::from_str(&cargo_raw).unwrap();
        assert_eq!(
            cargo_doc["dependencies"]["updater-plus"]["version"].as_str(),
            Some("0.8.1")
        );
        assert_eq!(
            cargo_doc["dependencies"]["updater-plus"]["default-features"].as_bool(),
            Some(false)
        );
        assert!(
            cargo_doc["dependencies"]
                .get("draki-plugin-updater")
                .is_some()
        );

        let pkg_doc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.0.join("package.json")).unwrap()).unwrap();
        assert!(pkg_doc["dependencies"].get("@draki/i18n").is_some());
        assert!(
            pkg_doc["dependencies"]
                .get("@draki/plugin-updater")
                .is_some()
        );
    }

    #[test]
    fn init_refuses_to_overwrite_existing_draki_project_without_mutating_files() {
        let dir = TempDir::new("existing");
        init_project(&dir.0, Engine::Iced, Some("existing-app")).unwrap();
        let before_cfg = fs::read_to_string(dir.0.join("draki.json")).unwrap();
        let before_cargo = fs::read_to_string(dir.0.join("Cargo.toml")).unwrap();

        let err = init_project(&dir.0, Engine::Gpui, Some("other-app"))
            .expect_err("re-initializing existing project must fail");
        assert!(err.to_string().contains("already contains a draki.json"));
        assert_eq!(
            fs::read_to_string(dir.0.join("draki.json")).unwrap(),
            before_cfg
        );
        assert_eq!(
            fs::read_to_string(dir.0.join("Cargo.toml")).unwrap(),
            before_cargo
        );
    }

    #[test]
    fn resolve_package_name_sanitizes_and_rejects_empty_names() {
        let dir = TempDir::new("sanitize");
        assert_eq!(
            resolve_package_name(&dir.0, Some("  My App!  ")).unwrap(),
            "my-app"
        );
        assert_eq!(
            resolve_package_name(&dir.0, Some("   ")).unwrap(),
            dir.0.file_name().unwrap().to_str().unwrap()
        );
        for bad in [
            "---", "123app", "_leading", "crate", "self", "Self", "super",
        ] {
            let err = resolve_package_name(&dir.0, Some(bad))
                .expect_err(&format!("invalid name `{bad}` must fail"));
            assert!(
                err.to_string().contains("invalid package name"),
                "unexpected error for `{bad}`: {err}"
            );
        }
    }
}
