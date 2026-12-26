use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone)]
pub struct ProjectRecord {
    pub name: String,
    pub files: Vec<String>,
    pub contents: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceStore {
    pub active_project: String,
    pub projects: Vec<ProjectRecord>,
}

pub struct ProjectSnapshot {
    pub name: String,
    pub files: Vec<String>,
    pub active_file: String,
    pub content: String,
}

pub const DEFAULT_DOC: &str = r#"# DrakiMark — Native Markdown Studio

A calm, distraction-free writing environment engineered for speed and typographic clarity. Built on **two-layer Liquid Glass** principles, it pairs `@draki/core` with `@draki/gpui-kit` and compiles ahead-of-time to **pure Rust + GPUI** with *zero JS runtime*.

> "Zero JavaScript runtime at execution — compiled ahead of time to pure native Rust."

## Architecture

Every document is edited and rendered natively on GPU-accelerated GPUI views without layout thrashing:

- Declarative TSX layout authored with Tailwind tokens and `@draki/gpui-kit`
- Pure GUI-free Rust contracts (`#[draki_model]` + `#[draki_actions]`)
- Strict separation between opaque editorial paper and translucent Liquid Glass chrome

```rust
#[draki_model]
pub struct DocumentBuffer {
    pub active_file: String,
    pub dirty: bool,
}
```

## Design Principles

- [x] Distraction-free Typora editorial canvas
- [x] Two-layer iOS 26 Liquid Glass floating chrome
- [ ] Custom PDF & Typst export themes
"#;

const ARCH_DOC: &str = r#"# Architecture Overview

Draki compiles declarative TSX views directly into native GPUI Rust modules (`src/generated/`) via `draki build` — no `build.rs` npm calls and no embedded JS engine.

## Pipeline

1. **Declarative Config (`draki.json`)**: Pins `"engine": "gpui"` and workspace paths.
2. **Typed Rust Contracts**: `#[draki_model]` and `#[draki_actions]` generate typed `.draki/*.gen.ts` handles while remaining 100% unit-testable without a window server.
3. **Native GPUI Kit**: `@draki/gpui-kit` wraps `gpui-component` (`longbridge/gpui-kit`) primitives with CVA variants and dark/light tokens.
"#;

const ROADMAP_DOC: &str = r#"# Roadmap

- [x] Rust CLI (`draki` & `cargo draki`) with `draki.json` engine selection
- [x] `@draki/gpui-core` + `draki-gpui-core` GPUI 0.3 backend
- [x] `@draki/gpui-kit` wrapping `gpui-component` 1.1
- [x] iOS 26 Liquid Glass × Typora Markdown Studio
- [ ] Live collaborative CRDT sync over QUIC
"#;

const CHANGELOG_DOC: &str = r#"# Changelog

## v0.2.0 — GPUI Backend & iOS 26 Liquid Glass Studio

- Added `crates/draki-cli` (`draki` / `cargo-draki`) written in pure Rust
- Added `crates/draki-gpui-core`, `@draki/gpui-core`, and `@draki/gpui-kit`
- Redesigned **DrakiMark** with iOS 26 Liquid Glass floating chrome and Typora editorial layout
"#;

fn default_store() -> WorkspaceStore {
    let mut docs_contents = HashMap::new();
    docs_contents.insert("README.md".to_string(), DEFAULT_DOC.to_string());
    docs_contents.insert("architecture.md".to_string(), ARCH_DOC.to_string());
    docs_contents.insert("roadmap.md".to_string(), ROADMAP_DOC.to_string());
    docs_contents.insert("changelog.md".to_string(), CHANGELOG_DOC.to_string());

    let mut rust_contents = HashMap::new();
    rust_contents.insert(
        "gpui-notes.md".to_string(),
        "# GPUI 0.3 Native Rendering\n\n- GPU-accelerated immediate-mode retained view tree\n- Native CoreText / Metal shaping on macOS\n- Zero browser engine memory footprint\n".to_string(),
    );
    rust_contents.insert(
        "ownership.md".to_string(),
        "# Rust Ownership Notes\n\nBorrowing rules guarantee memory safety with zero GC pauses.\n".to_string(),
    );

    let mut spec_contents = HashMap::new();
    spec_contents.insert(
        "liquid-glass.md".to_string(),
        "# iOS 26 Liquid Glass Guidelines\n\n- Keep the writing canvas strictly opaque paper\n- Reserve frosted translucent glass for floating sidebar, toolbar capsule, and status pill\n- Budget a single System Blue primary action (`Save`)\n".to_string(),
    );

    WorkspaceStore {
        active_project: "draki-docs".to_string(),
        projects: vec![
            ProjectRecord {
                name: "draki-docs".to_string(),
                files: vec![
                    "README.md".to_string(),
                    "architecture.md".to_string(),
                    "roadmap.md".to_string(),
                    "changelog.md".to_string(),
                ],
                contents: docs_contents,
            },
            ProjectRecord {
                name: "rust-notes".to_string(),
                files: vec!["gpui-notes.md".to_string(), "ownership.md".to_string()],
                contents: rust_contents,
            },
            ProjectRecord {
                name: "product-specs".to_string(),
                files: vec!["liquid-glass.md".to_string()],
                contents: spec_contents,
            },
        ],
    }
}

fn store() -> &'static RwLock<WorkspaceStore> {
    static STORE: OnceLock<RwLock<WorkspaceStore>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(default_store()))
}

#[cfg(test)]
pub fn reset_store() {
    *store().write().expect("workspace lock") = default_store();
}

pub fn doc_stats(md: &str) -> String {
    let words = md.split_whitespace().count();
    let read_mins = words.div_ceil(200).max(1);
    format!("{words} words · {read_mins} min read")
}

pub fn extract_outline(md: &str) -> Vec<String> {
    let items: Vec<String> = md
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if let Some(h3) = trimmed.strip_prefix("### ") {
                Some(format!("    · {}", h3.trim()))
            } else if let Some(h2) = trimmed.strip_prefix("## ") {
                Some(format!("  • {}", h2.trim()))
            } else {
                trimmed.strip_prefix("# ").map(|h1| h1.trim().to_string())
            }
        })
        .collect();
    if items.is_empty() {
        vec!["(No headings yet)".to_string()]
    } else {
        items
    }
}

pub fn load_file(project: &str, filename: &str) -> String {
    let guard = store().read().expect("workspace lock");
    guard
        .projects
        .iter()
        .find(|p| p.name == project)
        .and_then(|p| p.contents.get(filename))
        .cloned()
        .unwrap_or_else(|| format!("# {filename}\n"))
}

pub fn create_file(project: &str, raw_name: &str) -> Option<(String, String)> {
    let raw = raw_name.trim();
    if raw.is_empty() {
        return None;
    }
    let filename = if raw.ends_with(".md") {
        raw.to_string()
    } else {
        format!("{raw}.md")
    };
    let title = filename.trim_end_matches(".md");
    let starter = format!(
        "# {title}\n\nCreated in **{project}** with DrakiMark GPUI.\n\n## Notes\n\n- Start writing here.\n"
    );
    let mut guard = store().write().expect("workspace lock");
    if let Some(proj) = guard.projects.iter_mut().find(|p| p.name == project) {
        if !proj.files.contains(&filename) {
            proj.files.push(filename.clone());
        }
        proj.contents.insert(filename.clone(), starter.clone());
    }
    Some((filename, starter))
}

pub fn delete_file(project: &str, filename: &str) -> (String, String) {
    let mut guard = store().write().expect("workspace lock");
    if let Some(proj) = guard.projects.iter_mut().find(|p| p.name == project) {
        proj.files.retain(|f| f != filename);
        proj.contents.remove(filename);
        let next_name = proj.files.first().cloned().unwrap_or_default();
        let next_body = proj.contents.get(&next_name).cloned().unwrap_or_default();
        (next_name, next_body)
    } else {
        (String::new(), String::new())
    }
}

pub fn switch_project(next_project: &str) -> Option<ProjectSnapshot> {
    let mut guard = store().write().expect("workspace lock");
    guard.active_project = next_project.to_string();
    let proj = guard.projects.iter().find(|p| p.name == next_project)?;
    let active_file = proj.files.first().cloned().unwrap_or_default();
    let content = proj.contents.get(&active_file).cloned().unwrap_or_default();
    Some(ProjectSnapshot {
        name: proj.name.clone(),
        files: proj.files.clone(),
        active_file,
        content,
    })
}

pub fn save_document(project: &str, filename: &str, content: &str) -> Result<String, String> {
    if filename.trim().is_empty() {
        return Err("No active file selected.".to_string());
    }
    let words = content.split_whitespace().count();
    let mut guard = store().write().expect("workspace lock");
    if let Some(proj) = guard.projects.iter_mut().find(|p| p.name == project) {
        proj.contents
            .insert(filename.to_string(), content.to_string());
    }
    Ok(format!("Saved {filename} ({words} words)"))
}
