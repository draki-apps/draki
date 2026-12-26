use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Default)]
pub struct State {}

#[draki_actions]
impl State {
    pub fn active_project(&self) -> String {
        crate::actions::active_project_name()
    }
}
