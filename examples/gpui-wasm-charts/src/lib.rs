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

    fn assert_series_invariants(state: &page_home::State) {
        assert!(!state.labels.is_empty());
        assert_eq!(state.labels.len(), state.gpui_fps.len());
        assert_eq!(state.labels.len(), state.iced_fps.len());
        assert_eq!(state.engine_labels.len(), state.engine_shares.len());
        let share_sum: f32 = state.engine_shares.iter().sum();
        assert!(
            (share_sum - 100.0).abs() < 1e-3,
            "engine shares must sum to 100%, got {share_sum}"
        );
    }

    #[test]
    fn charts_dispatch_ranges_spike_ui_and_theme() {
        let (mut app, _fx) = AppState::new();
        let initial = home_state(&app);
        assert_eq!(initial.data.range, "7d");
        assert_eq!(initial.data.labels.len(), 7);
        assert_eq!(initial.ui.chart_mode, "area");
        assert!(initial.ui.inspector_open);
        assert_series_invariants(&initial.data);

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::SetRange("30d".to_string()),
        )));
        let s = home_state(&app);
        assert_eq!(s.data.range, "30d");
        assert_eq!(s.data.labels.len(), 6);
        assert_eq!(s.data.frame_p95, "4.8 ms");
        assert_eq!(s.data.selected_point, "Loaded 30d window (6 samples)");
        assert_series_invariants(&s.data);

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::SetRange("90d".to_string()),
        )));
        let s = home_state(&app);
        assert_eq!(s.data.range, "90d");
        assert_eq!(s.data.throughput, "120.0 fps");
        assert_eq!(s.data.selected_point, "Loaded 90d window (6 samples)");
        assert_series_invariants(&s.data);

        let gpui_prefix = s.data.gpui_fps[..s.data.gpui_fps.len() - 1].to_vec();
        let iced_prefix = s.data.iced_fps[..s.data.iced_fps.len() - 1].to_vec();

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::SimulateSpike,
        )));
        let s = home_state(&app);
        assert_eq!(s.data.gpui_fps.last(), Some(&108.0));
        assert_eq!(s.data.iced_fps.last(), Some(&95.0));
        assert_eq!(
            &s.data.gpui_fps[..s.data.gpui_fps.len() - 1],
            gpui_prefix.as_slice()
        );
        assert_eq!(
            &s.data.iced_fps[..s.data.iced_fps.len() - 1],
            iced_prefix.as_slice()
        );
        assert_eq!(
            s.data.selected_point,
            "Injected live GPU load delta — smooth interpolation active"
        );

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::SimulateSpike,
        )));
        let s = home_state(&app);
        assert_eq!(s.data.gpui_fps.last(), Some(&120.0));
        assert_eq!(s.data.iced_fps.last(), Some(&114.0));

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::SelectPoint("M3".to_string()),
        )));
        assert_eq!(
            home_state(&app).data.selected_point,
            "Focused bucket: M3 (90d)"
        );

        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Ui(
            page_home_ui::UiMessage::ToggleInspectorOpen,
        )));
        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Ui(
            page_home_ui::UiMessage::SetChartMode2,
        )));
        let s = home_state(&app);
        assert!(!s.ui.inspector_open);
        assert_eq!(s.ui.chart_mode, "bar");

        assert_eq!(app.theme_mode, ThemeMode::Dark);
        assert_eq!(app.theme_pref, ThemePreference::Dark);
        let _ = app.apply(AppMessage::Theme(ThemeMessage::Toggle));
        assert_eq!(app.theme_mode, ThemeMode::Light);
        assert_eq!(app.theme_pref, ThemePreference::Light);
    }

    #[test]
    fn charts_unknown_range_and_empty_series_safety() {
        let mut state = page_home::State::default();
        state.set_range("30d".to_string());
        assert_eq!(state.range, "30d");

        state.set_range("invalid".to_string());
        assert_eq!(state.range, "7d");
        assert_eq!(state.labels.len(), 7);
        assert_eq!(state.selected_point, "Loaded 7d window (7 samples)");
        assert_series_invariants(&state);

        state.gpui_fps.clear();
        state.iced_fps.clear();
        state.simulate_spike();
        assert!(state.gpui_fps.is_empty());
        assert!(state.iced_fps.is_empty());
        assert_eq!(
            state.selected_point,
            "Injected live GPU load delta — smooth interpolation active"
        );
    }
}
