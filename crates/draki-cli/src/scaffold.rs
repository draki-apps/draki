use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::config::{DrakiConfig, Engine};

/// Scaffolds a new flat Draki application directory (without `build.rs`).
pub fn init_project(dir: &Path, engine: Engine, explicit_name: Option<&str>) -> Result<String> {
    if dir.join("draki.json").exists() {
        bail!(
            "directory {} already contains a draki.json file",
            dir.display()
        );
    }

    let pkg_name = resolve_package_name(dir, explicit_name)?;
    fs::create_dir_all(dir.join("app"))
        .with_context(|| format!("failed to create {}", dir.join("app").display()))?;
    fs::create_dir_all(dir.join("src"))
        .with_context(|| format!("failed to create {}", dir.join("src").display()))?;

    let draki_json = serde_json::to_string_pretty(&DrakiConfig::for_engine(engine))
        .context("failed to serialize draki.json")?;

    write_file(&dir.join("draki.json"), &format!("{draki_json}\n"))?;
    write_file(&dir.join("Cargo.toml"), &render_cargo_toml(&pkg_name, engine))?;
    write_file(
        &dir.join("package.json"),
        &render_package_json(&pkg_name, engine),
    )?;
    write_file(&dir.join("tsconfig.json"), TSCONFIG_JSON)?;
    write_file(&dir.join(".gitignore"), GITIGNORE)?;
    write_file(&dir.join("app/layout.tsx"), APP_LAYOUT_TSX)?;
    write_file(&dir.join("app/page.rs"), APP_PAGE_RS)?;
    write_file(&dir.join("app/page.tsx"), &render_app_page_tsx(&pkg_name))?;
    write_file(&dir.join("src/main.rs"), render_main_rs(engine))?;

    Ok(pkg_name)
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
    if trimmed.is_empty() {
        bail!("invalid package name `{raw}`");
    }
    Ok(trimmed)
}

fn write_file(path: &Path, content: &str) -> Result<()> {
    fs::write(path, content).with_context(|| format!("failed to write {}", path.display()))
}

fn render_cargo_toml(pkg_name: &str, engine: Engine) -> String {
    let engine_deps = match engine {
        Engine::Iced => {
            "iced = { version = \"0.14\", features = [\"svg\", \"image\"] }\ndraki-iced-core = \"0.1\""
        }
        Engine::Gpui => {
            "gpui = \"=0.3.0\"\ngpui-component = \"1.1\"\ndraki-gpui-core = \"0.1\""
        }
        Engine::Tui => "draki-tui-core = \"0.1\"",
        Engine::Web => "draki-web-core = \"0.1\"",
    };

    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"

[dependencies]
{engine_deps}
draki-contract = "0.1"
draki-ops = "0.1"
draki-runtime = "0.1"
"#
    )
}

fn render_package_json(pkg_name: &str, engine: Engine) -> String {
    let engine_pkg = engine.package_name();
    format!(
        r#"{{
  "name": "{pkg_name}-ui",
  "private": true,
  "type": "module",
  "scripts": {{
    "build": "draki build",
    "dev": "draki dev"
  }},
  "dependencies": {{
    "@draki/core": "^0.1.0",
    "@draki/tailwind": "^0.1.0",
    "{engine_pkg}": "^0.1.0"
  }},
  "devDependencies": {{
    "tsx": "^4.19.3",
    "typescript": "^5.9.3"
  }}
}}
"#
    )
}

fn render_app_page_tsx(pkg_name: &str) -> String {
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

fn render_main_rs(engine: Engine) -> &'static str {
    match engine {
        Engine::Iced => {
            r#"mod generated;

use generated::App;

pub fn main() -> iced::Result {
    iced::application(App::boot, App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((800.0, 600.0))
        .run()
}
"#
        }
        Engine::Gpui => {
            r#"mod generated;

use generated::App;

pub fn main() {
    App::run();
}
"#
        }
        Engine::Tui => {
            r#"mod generated;

use generated::App;

pub fn main() -> Result<(), draki_tui_core::TuiError> {
    App::run()
}
"#
        }
        Engine::Web => {
            r#"mod generated;

use generated::App;

pub fn main() -> Result<(), draki_web_core::WebError> {
    App::run()
}
"#
        }
    }
}

const TSCONFIG_JSON: &str = r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "strict": true,
    "skipLibCheck": true,
    "noEmit": true,
    "jsx": "react-jsx",
    "jsxImportSource": "@draki/core",
    "baseUrl": ".",
    "paths": {
      "@/*": ["./*"]
    }
  },
  "include": ["app/**/*", "components/**/*"]
}
"#;

const GITIGNORE: &str = r#"/target
/node_modules
/src/generated
app/**/.draki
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
            let path = std::env::temp_dir().join(format!(
                "draki-cli-init-{label}-{}-{n}",
                std::process::id()
            ));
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
        let _: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.0.join("tsconfig.json")).unwrap())
                .expect("valid tsconfig.json");

        let main_rs = fs::read_to_string(dir.0.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("iced::application"));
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
    fn init_scaffolds_web_project_without_build_rs() {
        let dir = TempDir::new("web");
        let name = init_project(&dir.0, Engine::Web, Some("my-web-app"))
            .expect("init web should succeed");
        assert_eq!(name, "my-web-app");
        assert!(!dir.0.join("build.rs").exists());

        let cfg = DrakiConfig::load(&dir.0.join("draki.json")).unwrap();
        assert_eq!(cfg.engine, Engine::Web);

        let cargo_doc: toml::Value =
            toml::from_str(&fs::read_to_string(dir.0.join("Cargo.toml")).unwrap())
                .expect("valid Cargo.toml");
        assert!(cargo_doc["dependencies"].get("draki-web-core").is_some());

        let pkg_doc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.0.join("package.json")).unwrap())
                .expect("valid package.json");
        assert!(pkg_doc["dependencies"].get("@draki/web-core").is_some());

        let main_rs = fs::read_to_string(dir.0.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("draki_web_core::WebError"));
        assert!(main_rs.contains("App::run()"));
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
        assert_eq!(fs::read_to_string(dir.0.join("draki.json")).unwrap(), before_cfg);
        assert_eq!(fs::read_to_string(dir.0.join("Cargo.toml")).unwrap(), before_cargo);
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
        let err = resolve_package_name(&dir.0, Some("---"))
            .expect_err("all-punctuation name must fail");
        assert!(err.to_string().contains("invalid package name"));
    }
}
