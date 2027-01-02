use std::sync::{Mutex, MutexGuard, OnceLock};

pub struct DocEntry {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StudioPrefs {
    pub live_preview: bool,
    pub spell_check: bool,
    pub compact_toolbar: bool,
}

impl Default for StudioPrefs {
    fn default() -> Self {
        Self {
            live_preview: true,
            spell_check: true,
            compact_toolbar: false,
        }
    }
}

struct StudioStore {
    active: String,
    docs: Vec<DocEntry>,
    prefs: StudioPrefs,
}

fn default_docs() -> Vec<DocEntry> {
    vec![
        DocEntry {
            title: "Welcome.md".to_string(),
            body: "\
# DrakiMark Studio on GPUI WASM

Write **TSX views** once, compile ahead-of-time into pure Rust, and render natively on WebGPU or WebGL2.

## Highlights

- Zero JavaScript runtime shipped inside the app binary
- Native App Router (`/` · `/templates` · `/settings`)
- Real-time Markdown parsing and GPU layout

> Edit this document on the left — every keystroke updates the GPUI Markdown canvas and outline instantly.

```rust
#[draki_actions]
impl State {
    pub fn set_content(&mut self, next: String) {
        self.content = next;
    }
}
```
"
            .to_string(),
        },
        DocEntry {
            title: "Architecture.md".to_string(),
            body: "\
# Zero-JS Partial Evaluation

Draki splits every route into two orthogonal state shells:

1. **Business Model** (`#[draki_model]` / `#[draki_actions]`) — pure GUI-free Rust
2. **UI State** (`useUiState`) — transient tabs, drafts, and layout drawers

## Supported Rendering Engines

- **GPUI 0.3** — desktop GPU & WebAssembly (`gpui_platform_web`)
- **Iced 0.14** — native desktop & cross-platform canvas
- **Release DevTools** — dormant OpenRPC IPC & sidecar CodeMaps
"
            .to_string(),
        },
        DocEntry {
            title: "ReleaseChecklist.md".to_string(),
            body: "\
# Release & Distribution

Package one codebase into native installers and static web demos:

- macOS `.app` & `.dmg`
- Linux `.deb`, `.rpm`, and `.AppImage`
- Windows `.zip` & NSIS installer
- Browser `.wasm` via `wasm-bindgen --target web`

---

Run `draki targets` to inspect every supported bundle format per engine.
"
            .to_string(),
        },
    ]
}

fn store() -> &'static Mutex<StudioStore> {
    static STORE: OnceLock<Mutex<StudioStore>> = OnceLock::new();
    STORE.get_or_init(|| {
        Mutex::new(StudioStore {
            active: "Welcome.md".to_string(),
            docs: default_docs(),
            prefs: StudioPrefs::default(),
        })
    })
}

fn lock_store() -> MutexGuard<'static, StudioStore> {
    store().lock().unwrap_or_else(|e| e.into_inner())
}

pub fn reset_store() {
    let mut guard = lock_store();
    guard.active = "Welcome.md".to_string();
    guard.docs = default_docs();
    guard.prefs = StudioPrefs::default();
}

pub fn prefs() -> StudioPrefs {
    lock_store().prefs
}

pub fn update_prefs(f: impl FnOnce(&mut StudioPrefs)) {
    let mut guard = lock_store();
    f(&mut guard.prefs);
}

pub fn list_titles() -> Vec<String> {
    let guard = lock_store();
    guard.docs.iter().map(|d| d.title.clone()).collect()
}

pub fn active_doc() -> (String, String) {
    let guard = lock_store();
    let found = guard
        .docs
        .iter()
        .find(|d| d.title == guard.active)
        .or_else(|| guard.docs.first());
    match found {
        Some(doc) => (doc.title.clone(), doc.body.clone()),
        None => ("Untitled.md".to_string(), String::new()),
    }
}

pub fn open_doc(title: &str) -> Option<(String, String)> {
    let mut guard = lock_store();
    let body = guard.docs.iter().find(|d| d.title == title)?.body.clone();
    guard.active = title.to_string();
    Some((title.to_string(), body))
}

pub fn save_doc(title: &str, body: &str) {
    let mut guard = lock_store();
    if let Some(doc) = guard.docs.iter_mut().find(|d| d.title == title) {
        doc.body = body.to_string();
    }
    guard.active = title.to_string();
}

pub fn apply_template(template_id: &str) -> String {
    let (title, body) = match template_id {
        "rfc" => (
            "Welcome.md",
            "# RFC: Cross-Engine Plugin ABI\n\n## Summary\n\nDefine a deterministic lifecycle contract shared across GPUI and Iced (desktop & WASM).\n\n## Motivation\n\n- Keep business logic 100% GUI-free\n- Validate target compatibility at registration time\n\n```rust\nimpl DrakiPlugin for ClipboardPlugin {\n    fn name(&self) -> &'static str { \"clipboard\" }\n}\n```\n",
        ),
        "changelog" => (
            "ReleaseChecklist.md",
            "# Changelog — v0.3.0\n\n## Added\n\n- Zero-copy `draki_ops::filter_ref` derivations & Release DevTools IPC\n- Single-threaded GPUI 0.3 WebAssembly runtime via `gpui_platform_web`\n\n## Fixed\n\n- Eliminated native-only `Instant::now()` calls on `wasm32`\n",
        ),
        _ => (
            "Architecture.md",
            "# Draki Quickstart Note\n\nRun two commands to scaffold and launch a native GPUI app:\n\n```bash\ndraki init my-app --engine gpui\ndraki run\n```\n\n> Switch to `--target wasm` to ship the exact same app to any modern browser.\n",
        ),
    };
    save_doc(title, body);
    title.to_string()
}

pub fn word_stats(content: &str) -> String {
    let words = content.split_whitespace().count();
    let mins = (words / 200).max(1);
    format!("{words} words · {mins} min read")
}

pub fn extract_outline(content: &str) -> Vec<String> {
    let mut items = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("### ") {
            items.push(format!("    · {}", rest.trim()));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            items.push(format!("  • {}", rest.trim()));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            items.push(rest.trim().to_string());
        }
    }
    if items.is_empty() {
        items.push("(No headings)".to_string());
    }
    items
}
