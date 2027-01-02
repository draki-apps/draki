use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub hotkey_status: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            hotkey_status: "Hotkey: idle".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    #[draki(on_plugin_event = "global-hotkey:triggered")]
    pub fn on_hotkey_triggered(&mut self, payload: String) {
        let id = extract_json_id(&payload).unwrap_or("triggered");
        self.hotkey_status = format!("Hotkey: {id}");
    }
}

fn extract_json_id(payload: &str) -> Option<&str> {
    let marker = "\"id\":\"";
    let start = payload.find(marker)? + marker.len();
    let rest = &payload[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}
