//! Deterministic public API surface and re-export verification for the `draki`
//! umbrella facade crate across native and `wasm32-unknown-unknown` targets.

use draki::ops;
use draki::prelude::*;
use draki::runtime;

#[draki::contract::draki_enum]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ApiTab {
    #[default]
    Home,
    About,
}

#[draki::draki_model]
#[derive(Debug, Clone, Default)]
struct ApiModel {
    #[draki(set)]
    title: String,
    #[draki(toggle)]
    open: bool,
    tab: ApiTab,
}

#[draki_actions]
impl ApiModel {
    fn set_title(&mut self, value: String) {
        self.title = value;
    }

    fn toggle_open(&mut self) {
        self.open = !self.open;
    }

    fn select_tab(&mut self, tab: ApiTab) {
        self.tab = tab;
    }
}

#[test]
fn facade_contract_and_prelude_macros_work() {
    let mut model = ApiModel::default();
    assert_eq!(model.tab, ApiTab::Home);
    assert!(!model.open);

    model.set_title("Draki".to_string());
    model.toggle_open();
    model.select_tab(ApiTab::About);

    assert_eq!(model.title, "Draki");
    assert!(model.open);
    assert_eq!(model.tab, ApiTab::About);
}

#[test]
fn facade_ops_matches_core_crate() {
    assert_eq!(
        ops::str_contains_ci("Draki Framework", "draki"),
        draki_ops::str_contains_ci("Draki Framework", "draki"),
    );
    assert_eq!(
        ops::str_contains_ci("Draki Framework", "missing"),
        draki_ops::str_contains_ci("Draki Framework", "missing"),
    );
    assert_eq!(
        ops::select_str(true, "yes", "no"),
        draki_ops::select_str(true, "yes", "no"),
    );
}

#[test]
fn facade_runtime_and_prelude_types_match_core_crate() {
    let mut mode: ThemeMode = runtime::ThemeMode::default();
    assert_eq!(mode, draki_runtime::ThemeMode::Dark);
    mode.toggle();
    assert_eq!(mode, draki_runtime::ThemeMode::Light);

    let ctx = ThemeContext {
        mode,
        preference: ThemePreference::System,
    };
    assert!(ctx.is_light());
    assert!(ctx.is_system());

    let loc: Location = runtime::Location::parse("/guide?section=api#top");
    assert_eq!(
        loc,
        draki_runtime::Location::parse("/guide?section=api#top")
    );

    let _engine: EngineKind = runtime::EngineKind::Gpui;
    let _platform: TargetPlatform = runtime::TargetPlatform::current();
    let _key: KeyCode = runtime::KeyCode::Enter;
    let _mods: ShortcutModifiers = runtime::ShortcutModifiers::default();
    let _clock: AnimClock = runtime::AnimClock::default();

    // Ensure all target-agnostic runtime submodules are re-exported.
    let _ = (
        runtime::anim_debug::is_anim_paused(),
        runtime::chart_debug::is_chart_debug_active(),
    );
}
