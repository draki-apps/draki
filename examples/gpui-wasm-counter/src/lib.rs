pub mod generated;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn wasm_main() {
    generated::App::run();
}

#[cfg(test)]
mod tests {
    use crate::generated::*;

    fn home_state(app: &AppState) -> &page_home_combined::State {
        let PageState::Home(state) = &app.page;
        state
    }

    #[test]
    fn counter_dispatch_batch_and_theme_transitions() {
        let (mut app, _fx) = AppState::new();
        let initial = home_state(&app);
        let start_count = initial.data.count;
        let start_step = initial.data.step;
        let start_ops = initial.data.operations;

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::Increment,
        )));
        let after_inc = start_count + start_step;
        let expected_inc = format!("[step] +{start_step} -> count {after_inc}");
        let s = home_state(&app);
        assert_eq!(s.data.count, after_inc);
        assert_eq!(s.data.operations, start_ops + 1);
        assert_eq!(s.data.last_event, expected_inc);
        assert_eq!(s.data.entries[0], expected_inc);

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::SetStep(10),
        )));
        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::Decrement,
        )));
        let after_dec = after_inc - 10;
        let expected_dec = format!("[step] -10 -> count {after_dec}");
        let s = home_state(&app);
        assert_eq!(s.data.step, 10);
        assert_eq!(s.data.count, after_dec);
        assert_eq!(s.data.operations, start_ops + 2);
        assert_eq!(s.data.last_event, expected_dec);
        assert_eq!(s.data.entries[0], expected_dec);

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Ui(
            page_home_ui::UiMessage::SetDraftNote("Deploy RC1".to_string()),
        )));
        assert_eq!(home_state(&app).ui.draft_note, "Deploy RC1");

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Batch(
            vec![
                page_home_combined::Message::Data(page_home_msg::Message::RecordNote(
                    "Deploy RC1".to_string(),
                )),
                page_home_combined::Message::Ui(page_home_ui::UiMessage::ClearDraftNote),
            ],
        )));
        let expected_note = format!("[snapshot] Deploy RC1 (count = {after_dec})");
        let s = home_state(&app);
        assert!(s.ui.draft_note.is_empty());
        assert_eq!(s.data.operations, start_ops + 3);
        assert_eq!(s.data.last_event, expected_note);
        assert_eq!(s.data.entries[0], expected_note);

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::Reset,
        )));
        let s = home_state(&app);
        assert_eq!(s.data.count, 0);
        assert_eq!(s.data.operations, start_ops + 4);
        assert_eq!(s.data.last_event, "[snapshot] Counter reset to 0");
        assert_eq!(s.data.entries[0], "[snapshot] Counter reset to 0");

        assert_eq!(app.theme_mode, ThemeMode::Dark);
        assert_eq!(app.theme_pref, ThemePreference::Dark);
        let _ = app.apply(AppMessage::Theme(ThemeMessage::Toggle));
        assert_eq!(app.theme_mode, ThemeMode::Light);
        assert_eq!(app.theme_pref, ThemePreference::Light);
        let _ = app.apply(AppMessage::Theme(ThemeMessage::Toggle));
        assert_eq!(app.theme_mode, ThemeMode::Dark);
        assert_eq!(app.theme_pref, ThemePreference::Dark);
    }

    #[test]
    fn counter_guards_boundaries_and_history_cap() {
        let mut state = page_home::State::default();
        let initial_step = state.step;
        let initial_event = state.last_event.clone();

        state.set_step(0);
        state.set_step(-7);
        assert_eq!(state.step, initial_step);
        assert_eq!(state.last_event, initial_event);

        let ops_before_note = state.operations;
        let expected_blank = format!("[snapshot] Checkpoint recorded at {}", state.count);
        state.record_note("   \t ".to_string());
        assert_eq!(state.operations, ops_before_note + 1);
        assert_eq!(state.entries[0], expected_blank);
        assert_eq!(state.last_event, expected_blank);

        state.reset();
        state.decrement();
        assert_eq!(state.count, -initial_step);
        let expected_neg = format!("[step] -{initial_step} -> count -{}", initial_step);
        assert_eq!(state.entries[0], expected_neg);

        for _ in 0..30 {
            state.increment();
        }
        assert_eq!(state.entries.len(), 24);
        assert_eq!(state.entries[0], state.last_event);
    }
}
