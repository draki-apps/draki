use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub projects: Vec<String>,
    pub active_project: String,
    pub status: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            projects: vec![
                "draki-docs".to_string(),
                "rust-notes".to_string(),
                "product-specs".to_string(),
                "daily-journal".to_string(),
            ],
            active_project: "draki-docs".to_string(),
            status: "Select a workspace to switch or create a new project.".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn total_notes(&self) -> usize {
        crate::actions::workspace_total_notes(&self.projects)
    }

    pub fn total_words(&self) -> usize {
        crate::actions::workspace_total_words(&self.projects)
    }

    pub fn word_counts(&self) -> Vec<f32> {
        crate::actions::project_word_counts(&self.projects)
    }

    pub fn note_counts(&self) -> Vec<f32> {
        crate::actions::project_note_counts(&self.projects)
    }

    pub fn is_pinned(&self, name: &str) -> bool {
        crate::actions::is_project_pinned(name)
    }

    pub fn project_path(&self, name: &str) -> String {
        crate::actions::project_path(name)
    }

    pub fn project_meta(&self, name: &str) -> String {
        crate::actions::project_meta(name)
    }

    pub fn project_description(&self, name: &str) -> String {
        crate::actions::project_description(name)
    }

    pub fn activate_project(&mut self, name: String) {
        if crate::actions::activate_project(&name) {
            self.active_project = name.clone();
            self.status = format!("Active workspace set to {name}");
        }
    }

    pub fn toggle_pin_project(&mut self, name: String) {
        if let Some(pinned) = crate::actions::toggle_pin_project(&name) {
            self.status = if pinned {
                format!("Pinned {name}")
            } else {
                format!("Unpinned {name}")
            };
        }
    }

    pub fn create_project(&mut self, name: String, desc: String, template: String) {
        if let Some(created) = crate::actions::create_project(&name, &desc, &template) {
            if !self.projects.contains(&created) {
                self.projects.push(created.clone());
            }
            self.active_project = created.clone();
            self.status = format!("Created project {created}");
        }
    }
}
