use draki_contract::{draki_actions, draki_model};
use std::future::Future;

use crate::actions::SectionInfo;

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub section: String,
    pub loading: bool,
    pub description: String,
    pub badge: String,
    pub error: String,
    pub has_error: bool,
}

impl State {
    pub fn new(section: String) -> Self {
        Self {
            section,
            loading: true,
            description: String::new(),
            badge: String::new(),
            error: String::new(),
            has_error: false,
        }
    }
}

#[draki_actions]
impl State {
    #[draki(on_mount, then = "on_loaded")]
    pub fn reload(&mut self) -> impl Future<Output = Result<SectionInfo, String>> + Send + 'static {
        self.loading = true;
        self.error.clear();
        self.has_error = false;
        let section = self.section.clone();
        async move { crate::actions::load_section(section).await }
    }

    pub fn on_loaded(&mut self, result: Result<SectionInfo, String>) {
        self.loading = false;
        match result {
            Ok(info) => {
                self.description = info.description;
                self.badge = info.badge;
                self.error.clear();
                self.has_error = false;
            }
            Err(err) => {
                self.error = err;
                self.has_error = true;
            }
        }
    }
}
