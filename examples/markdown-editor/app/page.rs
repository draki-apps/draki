use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub project: String,
    pub projects: Vec<String>,
    pub files: Vec<String>,
    pub active_file: String,
    pub hl_theme: String,
    pub editor: iced::widget::text_editor::Content,
    pub editor_text: String,
    pub preview: Vec<iced::widget::markdown::Item>,
    pub dirty: bool,
    pub status_msg: String,
    pub save_pending: bool,
    pub save_data: String,
    pub save_error: String,
    pub save_has_error: bool,
}

impl Default for State {
    fn default() -> Self {
        let snap = crate::actions::active_project_snapshot();
        let preview = iced::widget::markdown::parse(&snap.content).collect();
        let editor = iced::widget::text_editor::Content::with_text(&snap.content);
        Self {
            project: snap.name,
            projects: crate::actions::list_projects(),
            files: snap.files,
            active_file: snap.active_file,
            hl_theme: crate::actions::active_highlight_theme(),
            editor,
            editor_text: snap.content,
            preview,
            dirty: false,
            status_msg: "Ready · Syntect TextMate highlighting active".to_string(),
            save_pending: false,
            save_data: String::new(),
            save_error: String::new(),
            save_has_error: false,
        }
    }
}

impl State {
    fn load_buffer(&mut self, text: String) {
        self.editor = iced::widget::text_editor::Content::with_text(&text);
        self.preview = iced::widget::markdown::parse(&text).collect();
        self.editor_text = text;
        self.dirty = false;
    }
}

#[draki_actions]
impl State {
    pub fn stats_text(&self) -> String {
        crate::actions::doc_stats(&self.editor_text)
    }

    pub fn show_stats(&self) -> bool {
        crate::actions::editor_prefs().show_stats
    }

    pub fn outline(&self) -> Vec<String> {
        crate::actions::extract_outline(&self.editor_text)
    }

    pub fn set_hl_theme(&mut self, theme: String) {
        crate::actions::sync_highlight_theme(&theme);
        self.hl_theme = theme.clone();
        self.status_msg = format!("Syntax theme: {theme}");
    }

    pub fn on_editor_action(&mut self, action: iced::widget::text_editor::Action) {
        let is_edit = action.is_edit();
        self.editor.perform(action);
        if is_edit {
            self.editor_text = self.editor.text();
            self.preview = iced::widget::markdown::parse(&self.editor_text).collect();
            self.dirty = true;
        }
    }

    pub fn copy_editor(&mut self) -> iced::Task<()> {
        iced::clipboard::write(self.editor_text.clone())
    }

    pub fn switch_project(&mut self, next: String) {
        if let Some(snap) = crate::actions::switch_project(&next) {
            self.project = snap.name;
            self.projects = crate::actions::list_projects();
            self.files = snap.files;
            self.active_file = snap.active_file;
            self.load_buffer(snap.content);
            self.save_has_error = false;
            self.save_error.clear();
            self.status_msg = format!("Switched to {next}");
        }
    }

    pub fn open_file(&mut self, filename: String) {
        if self.files.iter().any(|f| f == &filename) {
            let text = crate::actions::load_file(&self.project, &filename);
            self.active_file = filename.clone();
            self.load_buffer(text);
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
            self.load_buffer(next_body);
        }
        self.status_msg = format!("Deleted {filename}");
    }

    pub fn create_file(&mut self, name: String) {
        if let Some((filename, starter)) = crate::actions::create_file(&self.project, &name) {
            if !self.files.contains(&filename) {
                self.files.push(filename.clone());
            }
            self.active_file = filename.clone();
            self.load_buffer(starter);
            self.status_msg = format!("Created {filename}");
        }
    }

    #[draki(then = "on_saved")]
    pub fn save(
        &mut self,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send + 'static {
        self.dirty = false;
        self.save_pending = true;
        self.save_has_error = false;
        self.save_error.clear();
        let project = self.project.clone();
        let active_file = self.active_file.clone();
        let content = self.editor_text.clone();
        async move { crate::actions::save_document(project, active_file, content).await }
    }

    pub fn on_saved(&mut self, result: Result<String, String>) {
        self.save_pending = false;
        match result {
            Ok(msg) => {
                self.save_data = msg;
                self.save_has_error = false;
                self.save_error.clear();
            }
            Err(err) => {
                self.save_error = err;
                self.save_has_error = true;
            }
        }
    }
}
