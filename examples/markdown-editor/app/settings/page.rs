use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    #[draki(set)]
    pub hl_theme: String,
    #[draki(set)]
    pub font_family: String,
    #[draki(set)]
    pub font_size: f32,
    #[draki(set)]
    pub auto_save: bool,
    #[draki(set)]
    pub live_preview: bool,
    #[draki(set)]
    pub word_wrap: bool,
    #[draki(set)]
    pub show_stats: bool,
    pub status: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            hl_theme: "base16-ocean".to_string(),
            font_family: "Geist".to_string(),
            font_size: 14.0,
            auto_save: true,
            live_preview: true,
            word_wrap: true,
            show_stats: true,
            status: "Preferences synced automatically".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn reset_defaults(&mut self) {
        self.hl_theme = "base16-ocean".to_string();
        self.font_family = "Geist".to_string();
        self.font_size = 14.0;
        self.auto_save = true;
        self.live_preview = true;
        self.word_wrap = true;
        self.show_stats = true;
        crate::actions::sync_highlight_theme(&self.hl_theme);
        self.status = "Settings restored to defaults".to_string();
    }

    pub fn sync_highlight_theme(&mut self) {
        crate::actions::sync_highlight_theme(&self.hl_theme);
        self.status = format!("Synced theme: {}", self.hl_theme);
    }
}
