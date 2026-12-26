use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    #[draki(set)]
    pub auto_save: bool,
    #[draki(set)]
    pub live_preview: bool,
    #[draki(set)]
    pub show_stats: bool,
    pub status: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            auto_save: true,
            live_preview: true,
            show_stats: true,
            status: "Preferences synced automatically".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn reset_defaults(&mut self) {
        self.auto_save = true;
        self.live_preview = true;
        self.show_stats = true;
        self.status = "Settings restored to defaults".to_string();
    }
}
