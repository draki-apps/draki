use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub last_applied: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            last_applied: "Choose any starter document below".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn use_template(&mut self, id: String) {
        let target = crate::store::apply_template(&id);
        self.last_applied = format!("Applied `{id}` template into {target}");
    }
}
