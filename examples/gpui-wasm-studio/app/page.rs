use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub files: Vec<String>,
    pub active_file: String,
    pub content: String,
}

impl Default for State {
    fn default() -> Self {
        let (active_file, content) = crate::store::active_doc();
        Self {
            files: crate::store::list_titles(),
            active_file,
            content,
        }
    }
}

#[draki_actions]
impl State {
    pub fn stats(&self) -> String {
        crate::store::word_stats(&self.content)
    }

    pub fn outline(&self) -> Vec<String> {
        crate::store::extract_outline(&self.content)
    }

    pub fn live_preview(&self) -> bool {
        crate::store::prefs().live_preview
    }

    pub fn compact_toolbar(&self) -> bool {
        crate::store::prefs().compact_toolbar
    }

    pub fn open_file(&mut self, title: String) {
        if let Some((next_title, next_body)) = crate::store::open_doc(&title) {
            self.active_file = next_title;
            self.content = next_body;
        }
    }

    pub fn set_content(&mut self, next: String) {
        self.content = next;
        crate::store::save_doc(&self.active_file, &self.content);
    }

    pub fn insert_section(&mut self) {
        self.content
            .push_str("\n## New Section\n\nCompiled straight into pure Rust GPUI widgets.\n");
        crate::store::save_doc(&self.active_file, &self.content);
    }

    pub fn insert_code(&mut self) {
        self.content
            .push_str("\n```rust\nprintln!(\"Hello from GPUI WASM!\");\n```\n");
        crate::store::save_doc(&self.active_file, &self.content);
    }
}
