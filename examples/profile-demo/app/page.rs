use draki_contract::{draki_actions, draki_model};

const DEMO_USERS: [(&str, &str); 3] = [
    ("Ada Lovelace", "Principal Systems Architect"),
    ("Grace Hopper", "Compiler Lead"),
    ("Linus Torvalds", "Kernel Maintainer"),
];

#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub username: String,
    pub role: String,
    pub save_count: u32,
    user_index: usize,
}

impl Default for State {
    fn default() -> Self {
        let (username, role) = DEMO_USERS[0];
        Self {
            username: username.to_string(),
            role: role.to_string(),
            save_count: 0,
            user_index: 0,
        }
    }
}

#[draki_actions]
impl State {
    pub fn save(&mut self) {
        self.save_count = self.save_count.saturating_add(1);
    }

    pub fn cycle_user(&mut self) {
        self.user_index = (self.user_index + 1) % DEMO_USERS.len();
        let (username, role) = DEMO_USERS[self.user_index];
        self.username = username.to_string();
        self.role = role.to_string();
    }
}
