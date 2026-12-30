//! Executable Gherkin BDD runner for the top-level `draki` facade crate
//! (`tests/bdd/specs/core_facade.feature`).

use draki::ops;
use draki::prelude::*;
use draki::runtime;
use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};

#[draki::contract::draki_enum]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum FacadeTab {
    #[default]
    Overview,
    Settings,
}

#[draki::draki_model]
#[derive(Debug, Clone, Default)]
struct FacadeModel {
    #[draki(set)]
    query: String,
    #[draki(toggle)]
    sidebar_open: bool,
    tab: FacadeTab,
    last_event: String,
}

#[draki_actions]
impl FacadeModel {
    #[draki(on_mount, then = "on_initialized")]
    fn initialize(&mut self) {
        self.sidebar_open = true;
    }

    fn on_initialized(&mut self) {
        self.last_event = "ready".to_string();
    }

    fn toggle_sidebar(&mut self) {
        self.sidebar_open = !self.sidebar_open;
    }

    fn set_query(&mut self, value: String) {
        self.query = value;
    }

    fn switch_tab(&mut self, tab: FacadeTab) {
        self.tab = tab;
    }
}

#[derive(Default)]
struct FacadeWorld {
    model: FacadeModel,
    theme: ThemeMode,
    matched: bool,
    missed: bool,
    empty_needle_match: bool,
    summary_true: String,
    summary_false: String,
}

fn execute_step(world: &mut FacadeWorld, step: &Step) {
    match step.text.as_str() {
        "a Rust ViewModel defined via `draki::contract`, crate-root, and `draki::prelude` macros alongside `draki::runtime` types" =>
        {
            world.model = FacadeModel::default();
            world.model.initialize();
            world.model.on_initialized();
            world.theme = runtime::ThemeMode::default();
            assert!(world.model.sidebar_open);
            assert_eq!(world.model.tab, FacadeTab::Overview);
            assert_eq!(world.model.last_event, "ready");
            assert_eq!(world.theme, draki_runtime::ThemeMode::Dark);
        }
        "contract actions mutate state, `draki::ops` evaluates positive and negative derivations, and `draki::runtime` toggles theme state" =>
        {
            world.model.set_query("draki".to_string());
            world.model.switch_tab(FacadeTab::Settings);
            world.model.toggle_sidebar();
            world.theme.toggle();

            world.matched = ops::str_contains_ci("Draki Framework", &world.model.query);
            world.missed = ops::str_contains_ci("Draki Framework", "missing");
            world.empty_needle_match = ops::str_contains_ci("Draki Framework", "");
            world.summary_true = ops::select_str(world.matched, "matched", "unmatched");
            world.summary_false = ops::select_str(world.missed, "matched", "unmatched");
        }
        "the re-exported contract macros, operators, and runtime primitives match the underlying core crates on both positive and boundary cases" =>
        {
            assert_eq!(world.model.query, "draki");
            assert_eq!(world.model.tab, FacadeTab::Settings);
            assert!(!world.model.sidebar_open);

            assert!(world.matched);
            assert!(!world.missed);
            assert!(world.empty_needle_match);
            assert_eq!(world.summary_true, "matched");
            assert_eq!(world.summary_false, "unmatched");
            assert_eq!(
                world.matched,
                draki_ops::str_contains_ci("Draki Framework", &world.model.query),
            );
            assert_eq!(
                world.missed,
                draki_ops::str_contains_ci("Draki Framework", "missing"),
            );

            let core_mode: draki_runtime::ThemeMode = world.theme;
            assert_eq!(core_mode, draki_runtime::ThemeMode::Light);
            let ctx = ThemeContext {
                mode: world.theme,
                preference: ThemePreference::System,
            };
            assert!(ctx.is_light());
            assert!(ctx.is_system());
            assert_eq!(ctx.as_str(), "light");

            world.theme.toggle();
            assert!(world.theme.is_dark());
            assert_eq!(
                runtime::Location::parse("/docs?tab=api#top"),
                draki_runtime::Location::parse("/docs?tab=api#top"),
            );
        }
        other => panic!("Unhandled BDD step in bdd_draki.rs: {other}"),
    }
}

#[test]
fn bdd_draki_facade_all_scenarios() {
    let feature_path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_facade.feature",
    );
    let feature = parse_feature_file(&feature_path);
    let executed = run_feature_with_tag::<FacadeWorld>(&feature, "rust", execute_step);
    assert_eq!(executed, 1, "expected 1 @rust facade scenario");
}
