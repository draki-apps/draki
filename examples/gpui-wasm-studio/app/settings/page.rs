use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub live_preview: bool,
    pub spell_check: bool,
    pub compact_toolbar: bool,
    pub status: String,
}

impl Default for State {
    fn default() -> Self {
        let prefs = crate::store::prefs();
        Self {
            live_preview: prefs.live_preview,
            spell_check: prefs.spell_check,
            compact_toolbar: prefs.compact_toolbar,
            status: "Synced with GPUI runtime".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn set_live_preview(&mut self, next: bool) {
        self.live_preview = next;
        crate::store::update_prefs(|p| p.live_preview = next);
        self.status = format!(
            "Live preview {}",
            if next { "enabled" } else { "paused" }
        );
    }

    pub fn set_spell_check(&mut self, next: bool) {
        self.spell_check = next;
        crate::store::update_prefs(|p| p.spell_check = next);
        self.status = format!(
            "Typography checks {}",
            if next { "enabled" } else { "disabled" }
        );
    }

    pub fn set_compact_toolbar(&mut self, next: bool) {
        self.compact_toolbar = next;
        crate::store::update_prefs(|p| p.compact_toolbar = next);
        self.status = format!(
            "Toolbar density: {}",
            if next { "compact" } else { "comfortable" }
        );
    }

    pub fn reset_workspace(&mut self) {
        crate::store::reset_store();
        let prefs = crate::store::prefs();
        self.live_preview = prefs.live_preview;
        self.spell_check = prefs.spell_check;
        self.compact_toolbar = prefs.compact_toolbar;
        self.status = "Restored starter documents & defaults".to_string();
    }
}
