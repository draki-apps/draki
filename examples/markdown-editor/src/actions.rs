use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone)]
pub struct ProjectRecord {
    pub name: String,
    pub path: String,
    pub description: String,
    pub pinned: bool,
    pub files: Vec<String>,
    pub contents: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceStore {
    pub active_project: String,
    pub highlight_theme: String,
    pub projects: Vec<ProjectRecord>,
}

pub struct ProjectSnapshot {
    pub name: String,
    pub files: Vec<String>,
    pub active_file: String,
    pub content: String,
}

pub const DEFAULT_DOC: &str = r#"# DrakiMark — Native Markdown Studio

Welcome to **DrakiMark**, a native desktop Markdown studio written in **TSX + `@draki/ui` (shadcn style)** and compiled ahead-of-time to **pure Rust + Iced 0.14** with *zero JS runtime*.

## Key Capabilities

- **Live Native Syntax Highlighting** powered by `iced::highlighter` (`syntect` TextMate grammars — Rust's native counterpart to Shiki)
- **Split-Pane Live Preview** with draggable divider and instant re-parsing on edit
- **Frontend-Backend Separation** via `#[draki_model]` / `#[draki_actions]` contracts, `useUiState`, `draki_ops`, and Tailwind `data-*` styling
- **Fontsource + React Icons + Motion** embedded at compile time with zero runtime web assets

## Native Rust Snippet

```rust
pub fn doc_stats(md: &str) -> String {
    let words = md.split_whitespace().count();
    let lines = md.lines().count().max(1);
    format!("{words} words · {lines} lines · {} chars", md.chars().count())
}
```

> Edit this document on the left to watch live syntax highlighting, word statistics, heading outline, and rendered preview update in real time!
"#;

const ARCH_DOC: &str = r#"# Architecture Overview

Draki separates **declarative UI authoring** (TSX + Tailwind `data-*` + `@draki/ui`) from **native business execution** (Rust `#[draki_model]` / `#[draki_actions]` + Iced 0.14).

## Pipeline

1. **Rust Business Contracts**: `#[draki_model]` and `#[draki_actions]` export typed `.draki/*.gen.ts` handles while remaining 100% GUI-free and unit-testable.
2. **Typed View Derivations**: Fluent `draki_ops` expressions compile 1-to-1 to pure Rust with automatic CSE hoisting and zero JS AST rewriting.
3. **Orthogonal State Shell**: Business state (`state.data`) and ephemeral UI state (`state.ui`) compose cleanly via atomic `batch(...)` messages.

```ts
const visibleFiles = model.files.filter((f) => f.containsCi(searchQuery.trim()));
```
"#;

const ROADMAP_DOC: &str = r#"# Roadmap

- [x] Rust contracts (`#[draki_model]`, `#[draki_actions]`, `#[draki_enum]`, `#[draki(on_mount)]`)
- [x] Zero-AST `draki_ops` derivations & Tailwind `data-[...]:` dynamic styling
- [x] Shadcn-style `@draki/ui` component library
- [x] Native TextMate syntax highlighting (`iced::highlighter`)
- [ ] Extract `crates/draki-iced-runtime` & value-level `.debounce(ms)`
"#;

const CHANGELOG_DOC: &str = r#"# Changelog

## v0.1.0 — Initial Native Studio Release

- Added **DrakiMark** native Markdown editor built on `@draki/ui`
- Integrated `Inter`, `Playfair Display`, and `JetBrains Mono` via `@fontsource`
- Powered live syntax highlighting with `Base16 Ocean`, `Solarized Dark`, `Inspired GitHub`, and `Ferra` themes
"#;

fn default_store() -> WorkspaceStore {
    let mut docs_contents = HashMap::new();
    docs_contents.insert("README.md".to_string(), DEFAULT_DOC.to_string());
    docs_contents.insert("architecture.md".to_string(), ARCH_DOC.to_string());
    docs_contents.insert("roadmap.md".to_string(), ROADMAP_DOC.to_string());
    docs_contents.insert("changelog.md".to_string(), CHANGELOG_DOC.to_string());

    let mut rust_contents = HashMap::new();
    rust_contents.insert(
        "ownership.md".to_string(),
        "# Rust Ownership Notes\n\nBorrowing rules guarantee memory safety with zero GC overhead.\n\n```rust\nfn greet(name: &str) -> String {\n    format!(\"Hello, {name}!\")\n}\n```\n".to_string(),
    );
    rust_contents.insert(
        "iced-0.14.md".to_string(),
        "# Iced 0.14 Native Widgets\n\n- `text_editor` with `syntect` TextMate highlighting\n- `markdown::view` with interactive links\n- `pane_grid` resizable split panes\n".to_string(),
    );

    let mut spec_contents = HashMap::new();
    spec_contents.insert(
        "drakimark-rfc.md".to_string(),
        "# RFC-001: DrakiMark Studio\n\nDesigning a distraction-free, shadcn-inspired native Markdown workspace.\n".to_string(),
    );

    let mut journal_contents = HashMap::new();
    journal_contents.insert(
        "2026-11-29.md".to_string(),
        "# Daily Log — 2026-11-29\n\nShipped `@draki/ui` and designed DrakiMark in Stitch.\n".to_string(),
    );

    WorkspaceStore {
        active_project: "draki-docs".to_string(),
        highlight_theme: "base16-ocean".to_string(),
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
                description: "Personal engineering handbook on Rust, Iced 0.14, and async tasks."
                    .to_string(),
                pinned: true,
                files: vec!["ownership.md".to_string(), "iced-0.14.md".to_string()],
                contents: rust_contents,
            },
            ProjectRecord {
                name: "product-specs".to_string(),
                path: "~/workspaces/product-specs".to_string(),
                description: "Design system specifications and technical RFC drafts.".to_string(),
                pinned: false,
                files: vec!["drakimark-rfc.md".to_string()],
                contents: spec_contents,
            },
            ProjectRecord {
                name: "daily-journal".to_string(),
                path: "~/workspaces/daily-journal".to_string(),
                description: "Daily writing journal, reading notes, and quick scratchpads."
                    .to_string(),
                pinned: false,
                files: vec!["2026-11-29.md".to_string()],
                contents: journal_contents,
            },
        ],
    }
}

fn store() -> &'static RwLock<WorkspaceStore> {
    static STORE: OnceLock<RwLock<WorkspaceStore>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(default_store()))
}

// ---------------------------------------------------------------------------
// Pure UI-agnostic workspace queries & mutations (zero `iced::*` imports)
// ---------------------------------------------------------------------------

pub fn doc_stats(md: &str) -> String {
    let words = md.split_whitespace().count();
    let lines = md.lines().count().max(1);
    let chars = md.chars().count();
    format!("{words} words · {lines} lines · {chars} chars")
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

pub fn active_project_name() -> String {
    store().read().expect("workspace lock").active_project.clone()
}

pub fn is_project_pinned(name: &str) -> bool {
    let guard = store().read().expect("workspace lock");
    guard
        .projects
        .iter()
        .find(|p| p.name == name)
        .is_some_and(|p| p.pinned)
}

pub fn project_description(name: &str) -> String {
    let guard = store().read().expect("workspace lock");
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
    let guard = store().read().expect("workspace lock");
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
    let guard = store().read().expect("workspace lock");
    guard
        .projects
        .iter()
        .find(|p| p.name == name)
        .map_or_else(|| format!("~/workspaces/{name}"), |p| p.path.clone())
}

pub fn workspace_total_notes(projects: &[String]) -> usize {
    let guard = store().read().expect("workspace lock");
    guard
        .projects
        .iter()
        .filter(|p| projects.contains(&p.name))
        .map(|p| p.files.len())
        .sum()
}

pub fn workspace_total_words(projects: &[String]) -> usize {
    let guard = store().read().expect("workspace lock");
    guard
        .projects
        .iter()
        .filter(|p| projects.contains(&p.name))
        .flat_map(|p| p.contents.values())
        .map(|c| c.split_whitespace().count())
        .sum()
}

pub fn project_word_counts(projects: &[String]) -> Vec<f32> {
    let guard = store().read().expect("workspace lock");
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
    let guard = store().read().expect("workspace lock");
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
        "# {title}\n\nCreated in **{project}**.\n\n```rust\nfn main() {{\n    println!(\"Hello from {filename}!\");\n}}\n```\n"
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

pub fn activate_project(name: &str) -> bool {
    let mut guard = store().write().expect("workspace lock");
    if guard.projects.iter().any(|p| p.name == name) {
        guard.active_project = name.to_string();
        true
    } else {
        false
    }
}

pub fn toggle_pin_project(name: &str) -> Option<bool> {
    let mut guard = store().write().expect("workspace lock");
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
    let mut guard = store().write().expect("workspace lock");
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

pub fn sync_highlight_theme(theme_name: &str) {
    store().write().expect("workspace lock").highlight_theme = theme_name.to_string();
}

pub async fn save_document(
    project: String,
    filename: String,
    content: String,
) -> Result<String, String> {
    if filename.trim().is_empty() {
        return Err("No active file selected.".to_string());
    }
    let words = content.split_whitespace().count();
    {
        let mut guard = store().write().expect("workspace lock");
        if let Some(proj) = guard.projects.iter_mut().find(|p| p.name == project) {
            proj.contents.insert(filename.clone(), content);
        }
    }
    Ok(format!("Saved {filename} ({words} words)"))
}
