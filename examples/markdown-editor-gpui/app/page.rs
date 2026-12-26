use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub project: String,
    pub files: Vec<String>,
    pub active_file: String,
    pub content: String,
    pub dirty: bool,
    pub status_msg: String,
    pub save_data: String,
    pub save_error: String,
    pub save_has_error: bool,
}

impl Default for State {
    fn default() -> Self {
        let initial = crate::actions::DEFAULT_DOC.to_string();
        Self {
            project: "draki-docs".to_string(),
            files: vec![
                "README.md".to_string(),
                "architecture.md".to_string(),
                "roadmap.md".to_string(),
                "changelog.md".to_string(),
            ],
            active_file: "README.md".to_string(),
            content: initial,
            dirty: false,
            status_msg: "Ready · GPUI Native Studio".to_string(),
            save_data: String::new(),
            save_error: String::new(),
            save_has_error: false,
        }
    }
}

#[draki_actions]
impl State {
    pub fn stats_text(&self) -> String {
        crate::actions::doc_stats(&self.content)
    }

    pub fn outline(&self) -> Vec<String> {
        crate::actions::extract_outline(&self.content)
    }

    pub fn set_content(&mut self, next: String) {
        self.content = next;
        self.dirty = true;
    }

    pub fn switch_project(&mut self, next: String) {
        if let Some(snap) = crate::actions::switch_project(&next) {
            self.project = snap.name;
            self.files = snap.files;
            self.active_file = snap.active_file;
            self.content = snap.content;
            self.dirty = false;
            self.save_has_error = false;
            self.save_error.clear();
            self.status_msg = format!("Switched to {next}");
        }
    }

    pub fn open_file(&mut self, filename: String) {
        if self.files.iter().any(|f| f == &filename) {
            self.content = crate::actions::load_file(&self.project, &filename);
            self.active_file = filename.clone();
            self.dirty = false;
            self.save_has_error = false;
            self.save_error.clear();
            self.status_msg = format!("Opened {filename}");
        }
    }

    pub fn delete_file(&mut self, filename: String) {
        if !self.files.iter().any(|f| f == &filename) {
            return;
        }
        self.files.retain(|f| f != &filename);
        let (next_name, next_body) = crate::actions::delete_file(&self.project, &filename);
        if self.active_file == filename {
            self.active_file = next_name;
            self.content = next_body;
            self.dirty = false;
        }
        self.status_msg = format!("Deleted {filename}");
    }

    pub fn create_file(&mut self, name: String) {
        if let Some((filename, starter)) = crate::actions::create_file(&self.project, &name) {
            if !self.files.contains(&filename) {
                self.files.push(filename.clone());
            }
            self.active_file = filename.clone();
            self.content = starter;
            self.dirty = false;
            self.status_msg = format!("Created {filename}");
        }
    }

    pub fn save(&mut self) {
        match crate::actions::save_document(&self.project, &self.active_file, &self.content) {
            Ok(msg) => {
                self.dirty = false;
                self.save_data = msg.clone();
                self.save_has_error = false;
                self.save_error.clear();
                self.status_msg = msg;
            }
            Err(err) => {
                self.save_error = err;
                self.save_has_error = true;
            }
        }
    }

    pub fn append_heading(&mut self) {
        self.content.push_str("\n## New Section\n\n");
        self.dirty = true;
    }

    pub fn append_code_block(&mut self) {
        self.content
            .push_str("\n```rust\nfn main() {\n    println!(\"Hello DrakiMark!\");\n}\n```\n");
        self.dirty = true;
    }
}
