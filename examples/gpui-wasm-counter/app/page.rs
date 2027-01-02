use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub count: i64,
    pub step: i64,
    pub operations: i64,
    pub last_event: String,
    pub entries: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            count: 24,
            step: 5,
            operations: 3,
            last_event: "Compiled TSX -> GPUI 0.3 WASM".to_string(),
            entries: vec![
                "[snapshot] Initial release checkpoint at 24".to_string(),
                "[step] +5 via atomic batch dispatch".to_string(),
                "[step] +10 warm-start benchmark target".to_string(),
                "[snapshot] Verified zero-JS partial evaluation".to_string(),
            ],
        }
    }
}

#[draki_actions]
impl State {
    pub fn increment(&mut self) {
        self.count = self.count.saturating_add(self.step);
        self.operations = self.operations.saturating_add(1);
        let msg = format!("[step] +{} -> count {}", self.step, self.count);
        self.last_event = msg.clone();
        self.entries.insert(0, msg);
        self.entries.truncate(24);
    }

    pub fn decrement(&mut self) {
        self.count = self.count.saturating_sub(self.step);
        self.operations = self.operations.saturating_add(1);
        let msg = format!("[step] -{} -> count {}", self.step, self.count);
        self.last_event = msg.clone();
        self.entries.insert(0, msg);
        self.entries.truncate(24);
    }

    pub fn set_step(&mut self, next: i64) {
        if next > 0 {
            self.step = next;
            self.last_event = format!("Step increment set to {next}");
        }
    }

    pub fn record_note(&mut self, note: String) {
        let trimmed = note.trim();
        let summary = if trimmed.is_empty() {
            format!("[snapshot] Checkpoint recorded at {}", self.count)
        } else {
            format!("[snapshot] {trimmed} (count = {})", self.count)
        };
        self.operations = self.operations.saturating_add(1);
        self.last_event = summary.clone();
        self.entries.insert(0, summary);
        self.entries.truncate(24);
    }

    pub fn reset(&mut self) {
        self.count = 0;
        self.operations = self.operations.saturating_add(1);
        let msg = "[snapshot] Counter reset to 0".to_string();
        self.last_event = msg.clone();
        self.entries.insert(0, msg);
        self.entries.truncate(24);
    }
}
