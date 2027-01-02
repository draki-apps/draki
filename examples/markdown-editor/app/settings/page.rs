use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub hl_theme: String,
    pub font_family: String,
    pub font_size: f32,
    pub auto_save: bool,
    pub live_preview: bool,
    pub word_wrap: bool,
    pub show_stats: bool,
    pub status: String,
}

impl Default for State {
    fn default() -> Self {
        let prefs = crate::actions::editor_prefs();
        Self {
            hl_theme: prefs.hl_theme,
            font_family: prefs.font_family,
            font_size: prefs.font_size,
            auto_save: prefs.auto_save,
            live_preview: prefs.live_preview,
            word_wrap: prefs.word_wrap,
            show_stats: prefs.show_stats,
            status: "Preferences synced automatically".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn set_hl_theme(&mut self, next: String) {
        self.hl_theme = next.clone();
        crate::actions::update_editor_prefs(|p| p.hl_theme = next);
    }

    pub fn set_font_family(&mut self, next: String) {
        self.font_family = next.clone();
        crate::actions::update_editor_prefs(|p| p.font_family = next);
    }

    pub fn set_font_size(&mut self, next: f32) {
        self.font_size = next;
        crate::actions::update_editor_prefs(|p| p.font_size = next);
    }

    pub fn set_auto_save(&mut self, next: bool) {
        self.auto_save = next;
        crate::actions::update_editor_prefs(|p| p.auto_save = next);
    }

    pub fn set_live_preview(&mut self, next: bool) {
        self.live_preview = next;
        crate::actions::update_editor_prefs(|p| p.live_preview = next);
    }

    pub fn set_word_wrap(&mut self, next: bool) {
        self.word_wrap = next;
        crate::actions::update_editor_prefs(|p| p.word_wrap = next);
    }

    pub fn set_show_stats(&mut self, next: bool) {
        self.show_stats = next;
        crate::actions::update_editor_prefs(|p| p.show_stats = next);
    }

    pub fn reset_defaults(&mut self) {
        let defaults = crate::actions::EditorPrefs::default();
        self.hl_theme = defaults.hl_theme.clone();
        self.font_family = defaults.font_family.clone();
        self.font_size = defaults.font_size;
        self.auto_save = defaults.auto_save;
        self.live_preview = defaults.live_preview;
        self.word_wrap = defaults.word_wrap;
        self.show_stats = defaults.show_stats;
        crate::actions::update_editor_prefs(|p| *p = defaults);
        crate::actions::sync_highlight_theme(&self.hl_theme);
        self.status = "Settings restored to defaults".to_string();
    }

    pub fn sync_highlight_theme(&mut self) {
        crate::actions::sync_highlight_theme(&self.hl_theme);
        self.status = format!("Synced theme: {}", self.hl_theme);
    }
}
