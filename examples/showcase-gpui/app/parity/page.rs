use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub rows: Vec<String>,
    pub frame_tick: i32,
}

impl Default for State {
    fn default() -> Self {
        let rows = (0..40).map(|idx| format!("Parity Row {idx:02}")).collect();
        Self {
            rows,
            frame_tick: 0,
        }
    }
}

#[draki_actions]
impl State {
    pub fn advance_frame(&mut self) {
        self.frame_tick += 1;
    }
}
