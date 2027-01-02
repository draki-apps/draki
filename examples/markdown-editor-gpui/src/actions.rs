use std::collections::HashMap;
use std::sync::{OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};

#[derive(Debug, Clone)]
pub struct ProjectRecord {
    pub name: String,
    pub path: String,
    pub description: String,
    pub pinned: bool,
    pub files: Vec<String>,
    pub contents: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorPrefs {
    pub auto_save: bool,
    pub live_preview: bool,
    pub show_stats: bool,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self {
            auto_save: true,
            live_preview: true,
            show_stats: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkspaceStore {
    pub active_project: String,
    pub prefs: EditorPrefs,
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
- [x] `@draki/gpui-core` + `draki-gpui-core` GPUI 0.3 backend (Desktop & WASM)
- [x] `@draki/gpui-kit` wrapping `gpui-component` 1.1
- [x] iOS 26 Liquid Glass × Typora Markdown Studio
- [x] Dormant production Release DevTools (`draki inspect` + sidecar CodeMaps)
"#;

const CHANGELOG_DOC: &str = r#"# Changelog

## v0.3.0 — Zero-Copy Derivations, WASM & Release DevTools

- Added zero-copy `draki_ops::filter_ref` and allocation-free Unicode case-folding
- Added single-threaded GPUI 0.3 WebAssembly support and dormant OpenRPC Release DevTools
- Synchronized cross-route project workspaces, saved buffers, and studio settings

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

    let mut journal_contents = HashMap::new();
    journal_contents.insert(
        "2026-12-26.md".to_string(),
        "# Daily Log — 2026-12-26\n\nAligned GPUI and Iced DrakiMark studios with iOS 26 Liquid Glass.\n".to_string(),
    );

    WorkspaceStore {
        active_project: "draki-docs".to_string(),
        prefs: EditorPrefs::default(),
        projects: vec![
            ProjectRecord {
                name: "draki-docs".to_string(),
                path: "~/workspaces/draki-docs".to_string(),
                description: "Core architecture guides, RFCs, and release notes for Draki."
                    .to_string(),
                pinned: true,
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
                path: "~/workspaces/rust-notes".to_string(),
                description: "Engineering notes on Rust, GPUI 0.3, and gpui-component."
                    .to_string(),
                pinned: true,
                files: vec!["gpui-notes.md".to_string(), "ownership.md".to_string()],
                contents: rust_contents,
            },
            ProjectRecord {
                name: "product-specs".to_string(),
                path: "~/workspaces/product-specs".to_string(),
                description: "Design system specifications and Typora studio guidelines."
                    .to_string(),
                pinned: false,
                files: vec!["liquid-glass.md".to_string()],
                contents: spec_contents,
            },
            ProjectRecord {
                name: "daily-journal".to_string(),
                path: "~/workspaces/daily-journal".to_string(),
                description: "Daily writing journal, reading notes, and quick scratchpads."
                    .to_string(),
                pinned: false,
                files: vec!["2026-12-26.md".to_string()],
                contents: journal_contents,
            },
        ],
    }
}

fn store() -> &'static RwLock<WorkspaceStore> {
    static STORE: OnceLock<RwLock<WorkspaceStore>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(default_store()))
}

fn read_store() -> RwLockReadGuard<'static, WorkspaceStore> {
    store().read().unwrap_or_else(|e| e.into_inner())
}

fn write_store() -> RwLockWriteGuard<'static, WorkspaceStore> {
    store().write().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub fn reset_store() {
    *write_store() = default_store();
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

pub fn list_projects() -> Vec<String> {
    read_store().projects.iter().map(|p| p.name.clone()).collect()
}

pub fn active_project_name() -> String {
    read_store().active_project.clone()
}

pub fn editor_prefs() -> EditorPrefs {
    read_store().prefs
}

pub fn update_editor_prefs(f: impl FnOnce(&mut EditorPrefs)) {
    let mut guard = write_store();
    f(&mut guard.prefs);
}

pub fn active_project_snapshot() -> ProjectSnapshot {
    let guard = read_store();
    let found = guard
        .projects
        .iter()
        .find(|p| p.name == guard.active_project)
        .or_else(|| guard.projects.first());
    if let Some(proj) = found {
        let active_file = proj.files.first().cloned().unwrap_or_default();
        let content = proj.contents.get(&active_file).cloned().unwrap_or_default();
        ProjectSnapshot {
            name: proj.name.clone(),
            files: proj.files.clone(),
            active_file,
            content,
        }
    } else {
        ProjectSnapshot {
            name: "draki-docs".to_string(),
            files: vec!["README.md".to_string()],
            active_file: "README.md".to_string(),
            content: DEFAULT_DOC.to_string(),
        }
    }
}

pub fn is_project_pinned(name: &str) -> bool {
    let guard = read_store();
    guard
        .projects
        .iter()
        .find(|p| p.name == name)
        .is_some_and(|p| p.pinned)
}

pub fn project_description(name: &str) -> String {
    let guard = read_store();
    guard
        .projects
        .iter()
        .find(|p| p.name == name)
        .map_or_else(
            || "Custom Markdown workspace".to_string(),
            |p| p.description.clone(),
        )
}

pub fn project_meta(name: &str) -> String {
    let guard = read_store();
    guard
        .projects
        .iter()
        .find(|p| p.name == name)
        .map_or_else(
            || "0 files".to_string(),
            |p| {
                let words: usize = p
                    .contents
                    .values()
                    .map(|c| c.split_whitespace().count())
                    .sum();
                let pin_label = if p.pinned { " · Pinned" } else { "" };
                format!("{} files · {} words{pin_label}", p.files.len(), words)
            },
        )
}

pub fn project_path(name: &str) -> String {
    let guard = read_store();
    guard
        .projects
        .iter()
        .find(|p| p.name == name)
        .map_or_else(|| format!("~/workspaces/{name}"), |p| p.path.clone())
}

pub fn workspace_total_notes(projects: &[String]) -> usize {
    let guard = read_store();
    guard
        .projects
        .iter()
        .filter(|p| projects.contains(&p.name))
        .map(|p| p.files.len())
        .sum()
}

pub fn workspace_total_words(projects: &[String]) -> usize {
    let guard = read_store();
    guard
        .projects
        .iter()
        .filter(|p| projects.contains(&p.name))
        .flat_map(|p| p.contents.values())
        .map(|c| c.split_whitespace().count())
        .sum()
}

pub fn project_word_counts(projects: &[String]) -> Vec<f32> {
    let guard = read_store();
    projects
        .iter()
        .map(|name| {
            guard
                .projects
                .iter()
                .find(|p| &p.name == name)
                .map_or(0.0, |p| {
                    p.contents
                        .values()
                        .map(|c| c.split_whitespace().count())
                        .sum::<usize>() as f32
                })
        })
        .collect()
}

pub fn project_note_counts(projects: &[String]) -> Vec<f32> {
    let guard = read_store();
    projects
        .iter()
        .map(|name| {
            guard
                .projects
                .iter()
                .find(|p| &p.name == name)
                .map_or(0.0, |p| p.files.len() as f32)
        })
        .collect()
}

pub fn load_file(project: &str, filename: &str) -> String {
    let guard = read_store();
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
    let mut guard = write_store();
    if let Some(proj) = guard.projects.iter_mut().find(|p| p.name == project) {
        if !proj.files.contains(&filename) {
            proj.files.push(filename.clone());
        }
        proj.contents.insert(filename.clone(), starter.clone());
    }
    Some((filename, starter))
}

pub fn delete_file(project: &str, filename: &str) -> (String, String) {
    let mut guard = write_store();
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
    let mut guard = write_store();
    let snapshot = {
        let proj = guard.projects.iter().find(|p| p.name == next_project)?;
        let active_file = proj.files.first().cloned().unwrap_or_default();
        let content = proj.contents.get(&active_file).cloned().unwrap_or_default();
        ProjectSnapshot {
            name: proj.name.clone(),
            files: proj.files.clone(),
            active_file,
            content,
        }
    };
    guard.active_project = snapshot.name.clone();
    Some(snapshot)
}

pub fn activate_project(name: &str) -> bool {
    let mut guard = write_store();
    if guard.projects.iter().any(|p| p.name == name) {
        guard.active_project = name.to_string();
        true
    } else {
        false
    }
}

pub fn toggle_pin_project(name: &str) -> Option<bool> {
    let mut guard = write_store();
    let proj = guard.projects.iter_mut().find(|p| p.name == name)?;
    proj.pinned = !proj.pinned;
    Some(proj.pinned)
}

pub fn create_project(raw_name: &str, raw_desc: &str, template: &str) -> Option<String> {
    let name = raw_name.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let desc = if raw_desc.trim().is_empty() {
        format!("{template} Markdown workspace")
    } else {
        raw_desc.trim().to_string()
    };
    let mut contents = HashMap::new();
    let starter_file = "README.md".to_string();
    contents.insert(
        starter_file.clone(),
        format!("# {name}\n\n{desc}\n\nTemplate: **{template}**\n"),
    );
    let mut guard = write_store();
    if !guard.projects.iter().any(|p| p.name == name) {
        guard.projects.push(ProjectRecord {
            name: name.clone(),
            path: format!("~/workspaces/{name}"),
            description: desc,
            pinned: false,
            files: vec![starter_file],
            contents,
        });
    }
    guard.active_project = name.clone();
    Some(name)
}

pub fn save_document(project: &str, filename: &str, content: &str) -> Result<String, String> {
    if filename.trim().is_empty() {
        return Err("No active file selected.".to_string());
    }
    let words = content.split_whitespace().count();
    let mut guard = write_store();
    if let Some(proj) = guard.projects.iter_mut().find(|p| p.name == project) {
        proj.contents
            .insert(filename.to_string(), content.to_string());
    }
    Ok(format!("Saved {filename} ({words} words)"))
}
