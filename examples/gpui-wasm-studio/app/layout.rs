use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Default)]
pub struct State {}

#[draki_actions]
impl State {
    pub fn active_title(&self) -> String {
        crate::store::active_doc().0
    }
}
