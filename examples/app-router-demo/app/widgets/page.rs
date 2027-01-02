use draki_contract::{draki_actions, draki_model};
use std::future::Future;

#[draki_model]
#[derive(Debug)]
pub struct State {
    pub runtime_loading: bool,
    pub runtime_data: String,
    pub save_pending: bool,
    pub save_data: String,
    pub save_error: String,
    pub save_has_error: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            runtime_loading: true,
            runtime_data: String::new(),
            save_pending: false,
            save_data: String::new(),
            save_error: String::new(),
            save_has_error: false,
        }
    }
}

#[draki_actions]
impl State {
    #[draki(on_mount, then = "on_runtime_loaded")]
    pub fn reload_runtime(&mut self) -> impl Future<Output = String> + Send + 'static {
        self.runtime_loading = true;
        crate::actions::load_runtime_info()
    }

    pub fn on_runtime_loaded(&mut self, info: String) {
        self.runtime_loading = false;
        self.runtime_data = info;
    }

    #[draki(then = "on_saved")]
    pub fn save_note(
        &mut self,
        title: String,
        language: String,
    ) -> impl Future<Output = Result<String, String>> + Send + 'static {
        self.save_pending = true;
        self.save_error.clear();
        self.save_has_error = false;
        crate::actions::save_note(title, language)
    }

    pub fn on_saved(&mut self, result: Result<String, String>) {
        self.save_pending = false;
        match result {
            Ok(msg) => {
                self.save_data = msg;
                self.save_error.clear();
                self.save_has_error = false;
            }
            Err(err) => {
                self.save_error = err;
                self.save_has_error = true;
            }
        }
    }
}
