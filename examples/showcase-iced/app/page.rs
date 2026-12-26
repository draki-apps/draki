use draki_contract::{draki_actions, draki_enum, draki_model};

#[draki_enum]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub count: i32,
    pub priority: Priority,
    pub tasks: Vec<String>,
    pub syncing: bool,
    pub sync_round: u32,
    pub sync_status: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            count: 0,
            priority: Priority::Normal,
            tasks: vec![
                "Verify compile-time TSX lowering".to_string(),
                "Audit Tailwind v4 dark mode".to_string(),
                "Record BDD scenario video".to_string(),
            ],
            syncing: false,
            sync_round: 0,
            sync_status: "Idle".to_string(),
        }
    }
}

#[draki_actions]
impl State {
    pub fn increment(&mut self) {
        self.count += 1;
    }

    pub fn decrement(&mut self) {
        self.count -= 1;
    }

    pub fn reset(&mut self) {
        self.count = 0;
    }

    pub fn cycle_priority(&mut self) {
        self.priority = match self.priority {
            Priority::Low => Priority::Normal,
            Priority::Normal => Priority::High,
            Priority::High => Priority::Low,
        };
    }

    pub fn priority_label(&self) -> String {
        match self.priority {
            Priority::Low => "Priority: Low".to_string(),
            Priority::Normal => "Priority: Normal".to_string(),
            Priority::High => "Priority: High".to_string(),
        }
    }

    pub fn add_task(&mut self, title: String) {
        let trimmed = title.trim();
        if !trimmed.is_empty() {
            self.tasks.push(trimmed.to_string());
        }
    }

    pub fn remove_last_task(&mut self) {
        self.tasks.pop();
    }

    #[draki(then = "on_sync_done")]
    pub fn sync_remote(&mut self) -> impl std::future::Future<Output = String> + Send + 'static {
        self.syncing = true;
        self.sync_round += 1;
        let round = self.sync_round;
        self.sync_status = format!("Syncing #{round}...");
        async move { format!("Synced #{round}") }
    }

    pub fn on_sync_done(&mut self, msg: String) {
        self.syncing = false;
        self.sync_status = msg;
    }
}
