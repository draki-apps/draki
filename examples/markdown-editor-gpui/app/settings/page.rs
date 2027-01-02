use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub auto_save: bool,
    pub live_preview: bool,
    pub show_stats: bool,
    pub status: String,
}

impl Default for State {
    fn default() -> Self {
        let prefs = crate::actions::editor_prefs();
        Self {
            auto_save: prefs.auto_save,
            live_preview: prefs.live_preview,
            show_stats: prefs.show_stats,
            status: "Preferences synced automatically".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn set_auto_save(&mut self, next: bool) {
        self.auto_save = next;
        crate::actions::update_editor_prefs(|p| p.auto_save = next);
    }

    pub fn set_live_preview(&mut self, next: bool) {
        self.live_preview = next;
        crate::actions::update_editor_prefs(|p| p.live_preview = next);
    }

    pub fn set_show_stats(&mut self, next: bool) {
        self.show_stats = next;
        crate::actions::update_editor_prefs(|p| p.show_stats = next);
    }

    pub fn reset_defaults(&mut self) {
        let defaults = crate::actions::EditorPrefs::default();
        self.auto_save = defaults.auto_save;
        self.live_preview = defaults.live_preview;
        self.show_stats = defaults.show_stats;
        crate::actions::update_editor_prefs(|p| *p = defaults);
        self.status = "Settings restored to defaults".to_string();
    }
}
