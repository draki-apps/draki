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
    write_file(
        &dir.join("Cargo.toml"),
        &render_cargo_toml(&pkg_name, engine),
    )?;
    write_file(
        &dir.join("package.json"),
        &render_package_json(&pkg_name, engine),
    )?;
    write_file(&dir.join("tsconfig.json"), TSCONFIG_JSON)?;
    write_file(&dir.join(".gitignore"), GITIGNORE)?;
    write_file(&dir.join("app/layout.tsx"), APP_LAYOUT_TSX)?;
    write_file(&dir.join("app/page.rs"), APP_PAGE_RS)?;
    write_file(&dir.join("app/page.tsx"), &render_app_page_tsx(&pkg_name))?;
    if engine == Engine::Web {
        write_file(&dir.join("src/lib.rs"), WEB_LIB_RS)?;
    }
    write_file(&dir.join("src/main.rs"), &render_main_rs(&pkg_name, engine))?;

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
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        || matches!(trimmed.as_str(), "crate" | "self" | "super")
    {
        bail!(
            "invalid package name `{raw}`: must start with an ASCII letter and cannot be a Rust path keyword (`crate`, `self`, `super`, `Self`)"
        );
    }
    Ok(trimmed)
}

fn is_rust_2024_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "gen"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "try"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
    )
}

fn format_crate_ident(pkg_name: &str) -> String {
    let ident = pkg_name.replace('-', "_");
    if is_rust_2024_keyword(&ident) {
        format!("r#{ident}")
    } else {
        ident
    }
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

fn render_cargo_toml(pkg_name: &str, engine: Engine) -> String {
    let crate_ver = draki_crate_version_req();
    let engine_deps = match engine {
        Engine::Iced => format!(
            "iced = {{ version = \"0.14\", features = [\"svg\", \"image\", \"advanced\"] }}\ndraki-iced-core = \"{crate_ver}\""
        ),
        Engine::Gpui => {
            format!("gpui = \"=0.3.0\"\ngpui-component = \"1.1\"\ndraki-gpui-core = \"{crate_ver}\"")
        }
        Engine::Web => format!("draki-web-core = \"{crate_ver}\""),
    };

    let lib_section = if engine == Engine::Web {
        "\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n"
    } else {
        ""
    };
    let wasm_target_section = if engine == Engine::Web {
        "\n[target.'cfg(target_arch = \"wasm32\")'.dependencies]\nwasm-bindgen = \"0.2\"\n"
    } else {
        ""
    };

    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"
{lib_section}
[dependencies]
{engine_deps}
draki-contract = "{crate_ver}"
draki-ops = "{crate_ver}"
draki-runtime = "{crate_ver}"
{wasm_target_section}"#
    )
}

fn render_package_json(pkg_name: &str, engine: Engine) -> String {
    let engine_pkg = engine.package_name();
    let npm_ver = draki_npm_version_req();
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
    "@draki/core": "{npm_ver}",
    "@draki/tailwind": "{npm_ver}",
    "{engine_pkg}": "{npm_ver}"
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

const WEB_LIB_RS: &str = r#"pub mod generated;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn wasm_main() -> Result<(), wasm_bindgen::JsValue> {
    generated::App::run().map_err(|err| wasm_bindgen::JsValue::from_str(&err.to_string()))
}
"#;

fn render_main_rs(pkg_name: &str, engine: Engine) -> String {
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
        Engine::Web => {
            let crate_ident = format_crate_ident(pkg_name);
            format!(
                r#"use {crate_ident}::generated::App;

pub fn main() -> Result<(), draki_web_core::WebError> {{
    App::run()
}}
"#
            )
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
    "allowImportingTsExtensions": true,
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
            "non-web init must not generate src/lib.rs"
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
    fn init_scaffolds_web_project_without_build_rs() {
        let dir = TempDir::new("web");
        let name =
            init_project(&dir.0, Engine::Web, Some("my-web-app")).expect("init web should succeed");
        assert_eq!(name, "my-web-app");
        assert!(!dir.0.join("build.rs").exists());
        assert!(dir.0.join("src/lib.rs").is_file());

        let cfg = DrakiConfig::load(&dir.0.join("draki.json")).unwrap();
        assert_eq!(cfg.engine, Engine::Web);

        let cargo_doc: toml::Value =
            toml::from_str(&fs::read_to_string(dir.0.join("Cargo.toml")).unwrap())
                .expect("valid Cargo.toml");
        assert!(cargo_doc["dependencies"].get("draki-web-core").is_some());
        let crate_types = cargo_doc["lib"]["crate-type"]
            .as_array()
            .expect("web Cargo.toml must declare [lib] crate-type");
        let crate_type_strs: Vec<&str> =
            crate_types.iter().filter_map(toml::Value::as_str).collect();
        assert_eq!(crate_type_strs, vec!["cdylib", "rlib"]);
        assert_eq!(
            cargo_doc["target"]["cfg(target_arch = \"wasm32\")"]["dependencies"]["wasm-bindgen"]
                .as_str(),
            Some("0.2")
        );

        let pkg_doc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.0.join("package.json")).unwrap())
                .expect("valid package.json");
        assert!(pkg_doc["dependencies"].get("@draki/web-core").is_some());

        let lib_rs = fs::read_to_string(dir.0.join("src/lib.rs")).unwrap();
        assert!(lib_rs.contains("pub mod generated;"));
        assert!(lib_rs.contains("#[cfg(target_arch = \"wasm32\")]"));
        assert!(lib_rs.contains("#[wasm_bindgen::prelude::wasm_bindgen(start)]"));
        assert!(lib_rs.contains("pub fn wasm_main() -> Result<(), wasm_bindgen::JsValue>"));
        assert!(lib_rs.contains("generated::App::run().map_err("));

        let main_rs = fs::read_to_string(dir.0.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("use my_web_app::generated::App;"));
        assert!(!main_rs.contains("mod generated;"));
        assert!(main_rs.contains("draki_web_core::WebError"));
        assert!(main_rs.contains("App::run()"));
    }

    #[test]
    fn init_web_escapes_rust_2024_keyword_crate_names() {
        for kw in ["gen", "match", "async", "try", "type"] {
            let dir = TempDir::new(&format!("web-kw-{kw}"));
            let name = init_project(&dir.0, Engine::Web, Some(kw))
                .expect("keyword package name should scaffold cleanly");
            assert_eq!(name, kw);
            let main_rs = fs::read_to_string(dir.0.join("src/main.rs")).unwrap();
            assert!(
                main_rs.contains(&format!("use r#{kw}::generated::App;")),
                "expected raw crate ident for `{kw}` in src/main.rs, got:\n{main_rs}"
            );
        }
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
