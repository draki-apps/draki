//! Executable Gherkin BDD runner for `draki-contract` (`@contract` scenarios in
//! `tests/bdd/specs/core_contract_and_ops.feature`).

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_contract::{draki_actions, draki_enum, draki_model};

#[draki_enum]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    Editor,
    #[default]
    Split,
    Preview,
}

#[draki_model]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocumentState {
    #[draki(toggle)]
    pub sidebar_open: bool,
    #[draki(set)]
    pub view_mode: ViewMode,
    #[draki(set)]
    pub query: String,
    pub saved_log: Vec<String>,
    pub last_status: Option<String>,
}

#[draki_actions]
impl DocumentState {
    pub fn is_split(&self) -> bool {
        self.view_mode == ViewMode::Split
    }

    pub fn summary(&self) -> String {
        let mode = match self.view_mode {
            ViewMode::Editor => "editor",
            ViewMode::Split => "split",
            ViewMode::Preview => "preview",
        };
        format!("{}:{}:{}", mode, self.sidebar_open, self.query)
    }

    pub fn set_query(&mut self, next: String) {
        self.query = next;
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar_open = !self.sidebar_open;
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) {
        self.view_mode = mode;
    }

    #[draki(on_mount, then = "on_saved")]
    pub fn save_snapshot(&mut self) -> Result<String, String> {
        if self.query.trim().is_empty() {
            Err("empty query".to_string())
        } else {
            Ok(format!("saved:{}", self.query.trim()))
        }
    }

    #[draki(then = "on_saved")]
    pub fn quick_save(&mut self, label: &str) -> Result<String, String> {
        Ok(format!("quick:{label}"))
    }

    pub fn on_saved(&mut self, res: Result<String, String>) {
        match res {
            Ok(msg) => {
                self.saved_log.push(msg.clone());
                self.last_status = Some(msg);
            }
            Err(err) => {
                self.last_status = Some(format!("err:{err}"));
            }
        }
    }
}

#[derive(Default)]
struct ContractWorld {
    compiled_verified: bool,
    state: Option<DocumentState>,
}

impl ContractWorld {
    fn execute(&mut self, step: &Step) {
        match step.text.as_str() {
            "a Rust module using #[draki_model], #[draki_actions], and #[draki_enum] with #[draki(set)], #[draki(toggle)], #[draki(then)], and #[draki(on_mount)] attributes" =>
            {
                let default_state = DocumentState::default();
                assert!(!default_state.sidebar_open);
                assert_eq!(default_state.view_mode, ViewMode::Split);
                assert!(default_state.query.is_empty());
                assert!(default_state.saved_log.is_empty());
                self.state = Some(default_state);
            }
            "the module compiles with zero GUI dependencies" => {
                // Compilation of this test binary proves `#[draki(...)]` helper attributes were
                // stripped cleanly by `draki-contract` without pulling any GUI crate.
                let mut state = self.state.clone().expect("state initialized");
                let quick = state.quick_save("v1");
                assert_eq!(quick.as_deref(), Ok("quick:v1"));
                self.compiled_verified = true;
            }
            "all struct fields, enum variants, derives, and impl methods remain intact and callable" =>
            {
                assert!(self.compiled_verified);
                let mut s1 = DocumentState::default();
                let s2 = s1.clone();
                assert_eq!(s1, s2);
                assert!(format!("{s1:?}").contains("DocumentState"));
                assert!(s1.is_split());
                assert_eq!(s1.summary(), "split:false:");
                let err_res = s1.save_snapshot();
                assert_eq!(err_res, Err("empty query".to_string()));
                let variants = [ViewMode::Editor, ViewMode::Split, ViewMode::Preview];
                assert_eq!(variants.len(), 3);
                assert_ne!(ViewMode::Editor, ViewMode::Preview);
            }
            "a default contract DocumentState ViewModel" => {
                self.state = Some(DocumentState::default());
            }
            "contract actions update the query, toggle sidebar visibility, switch view mode, and invoke on_saved" =>
            {
                let state = self.state.as_mut().expect("state initialized");
                state.set_query("  architecture  ".to_string());
                state.toggle_sidebar();
                state.set_view_mode(ViewMode::Preview);
                let result = state.save_snapshot();
                state.on_saved(result);
            }
            "pure Rust getters and enum pattern matching reflect the updated state without any GUI toolkit" =>
            {
                let state = self.state.as_ref().expect("state initialized");
                assert!(state.sidebar_open);
                assert!(!state.is_split());
                assert_eq!(state.view_mode, ViewMode::Preview);
                assert_eq!(state.summary(), "preview:true:  architecture  ");
                assert_eq!(state.saved_log, vec!["saved:architecture".to_string()]);
                assert_eq!(state.last_status.as_deref(), Some("saved:architecture"));

                let matched = match state.view_mode {
                    ViewMode::Editor => "ed",
                    ViewMode::Split => "sp",
                    ViewMode::Preview => "pr",
                };
                assert_eq!(matched, "pr");
            }
            other => panic!("Unhandled BDD step on line {}: {}", step.line, other),
        }
    }
}

#[test]
fn bdd_core_contract_macros() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_contract_and_ops.feature",
    );
    let feature = parse_feature_file(&path);
    let count = run_feature_with_tag::<ContractWorld>(&feature, "contract", |world, step| {
        world.execute(step);
    });
    assert_eq!(count, 2, "expected 2 @contract scenarios");
}

#[draki_enum]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum r#type {
    #[default]
    r#match,
    r#async,
}

#[draki_model]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct r#struct {
    #[r#draki(r#set)]
    /// Interleaved doc comment between attributes and raw field identifier.
    pub r#type: r#type,
    #[draki(r#toggle)]
    pub r#loop: bool,
    #[draki(set)]
    pub r#where: String,
}

#[draki_actions]
impl r#struct {
    #[r#draki(r#on_mount, r#then = "r#fn")]
    /// Interleaved doc comment before raw action method.
    pub fn r#match(&mut self) -> Result<String, String> {
        self.r#loop = !self.r#loop;
        Ok(format!("{:?}:{}", self.r#type, self.r#loop))
    }

    #[draki(r#on_plugin_event = "deep-link:opened")]
    pub fn r#async(&mut self, url: String) {
        self.r#where = url;
    }

    pub fn r#fn(&mut self, res: Result<String, String>) {
        if let Ok(summary) = res {
            self.r#where = summary;
        }
    }
}

#[test]
fn contract_macros_compile_and_strip_raw_identifiers_and_interleaved_docs() {
    let mut model = r#struct {
        r#type: r#type::r#async,
        r#loop: false,
        r#where: String::new(),
    };
    model.r#async("/docs/intro".to_string());
    assert_eq!(model.r#where, "/docs/intro");

    let out = model.r#match();
    model.r#fn(out);
    assert!(model.r#loop);
    assert_eq!(model.r#where, "async:true");
}
