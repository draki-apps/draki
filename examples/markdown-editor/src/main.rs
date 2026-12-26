mod actions;
mod generated;

use generated::App;

pub fn main() -> iced::Result {
    iced::application(App::boot, App::update, App::view)
        .title(App::title)
        .settings(App::settings())
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((1360.0, 860.0))
        .run()
}

#[cfg(test)]
mod tests {
    use crate::generated::*;

    #[test]
    fn drakimark_routes_editor_projects_and_settings_render_cleanly() {
        let (mut app, _boot) = App::boot();
        assert_eq!(app.router.pathname(), "/");
        assert!(app.title().contains("DrakiMark"));
        assert!(!App::fonts().is_empty());
        let _ = app.view();

        // Navigate to /projects and verify rendering.
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/projects",
        ))));
        assert_eq!(app.router.pathname(), "/projects");
        let _ = app.view();

        // Navigate to /settings and verify rendering & theme switch.
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        assert_eq!(app.router.pathname(), "/settings");
        let _ = app.update(AppMessage::Theme(ThemeMessage::Toggle));
        let _ = app.view();
    }

    #[test]
    fn drakimark_contract_state_transitions() {
        // Root layout state (pure business data only; sidebar_open lives in TSX useUiState)
        let layout = layout_root::State::default();
        assert!(!layout.active_project().is_empty());

        // Editor page pure business state
        let mut editor = page_home::State::default();
        assert_eq!(editor.project, "draki-docs");
        assert_eq!(editor.active_file, "README.md");
        assert!(!editor.dirty);
        assert!(!editor.files.is_empty());
        assert!(!editor.outline().is_empty());

        editor.on_editor_action(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        ));
        assert!(editor.dirty);
        assert!(editor.stats_text().contains("words"));

        editor.on_saved(Ok("Saved README.md".to_string()));
        assert!(!editor.save_pending);
        assert!(!editor.save_has_error);
        assert_eq!(editor.save_data, "Saved README.md");

        editor.on_saved(Err("Disk full".to_string()));
        assert!(editor.save_has_error);
        assert_eq!(editor.save_error, "Disk full");

        editor.open_file("architecture.md".to_string());
        assert_eq!(editor.active_file, "architecture.md");
        assert!(!editor.dirty);
        assert!(editor.editor_text.contains("Architecture"));

        editor.create_file("scratch-test".to_string());
        assert_eq!(editor.active_file, "scratch-test.md");
        assert!(editor.files.contains(&"scratch-test.md".to_string()));

        editor.delete_file("scratch-test.md".to_string());
        assert!(!editor.files.contains(&"scratch-test.md".to_string()));
        assert_ne!(editor.active_file, "scratch-test.md");

        editor.switch_project("rust-notes".to_string());
        assert_eq!(editor.project, "rust-notes");
        assert!(!editor.dirty);
        editor.switch_project("draki-docs".to_string());
        assert_eq!(editor.project, "draki-docs");

        // Projects page pure business state
        let mut projects = page_projects::State::default();
        assert_eq!(projects.projects.len(), 4);
        assert!(projects.total_notes() > 0);
        assert!(projects.total_words() > 0);
        assert_eq!(projects.word_counts().len(), 4);
        assert_eq!(projects.note_counts().len(), 4);
        assert!(projects.is_pinned("draki-docs"));
        assert!(!projects.is_pinned("product-specs"));
        assert!(!projects.project_path("draki-docs").is_empty());
        assert!(!projects.project_meta("draki-docs").is_empty());
        assert!(!projects.project_description("draki-docs").is_empty());

        projects.toggle_pin_project("product-specs".to_string());
        assert!(projects.is_pinned("product-specs"));
        projects.toggle_pin_project("product-specs".to_string());
        assert!(!projects.is_pinned("product-specs"));

        projects.activate_project("rust-notes".to_string());
        assert_eq!(projects.active_project, "rust-notes");
        projects.activate_project("draki-docs".to_string());
        assert_eq!(projects.active_project, "draki-docs");

        projects.create_project(
            "qa-sandbox".to_string(),
            "Test workspace".to_string(),
            "Documentation Kit".to_string(),
        );
        assert!(projects.projects.contains(&"qa-sandbox".to_string()));
        assert_eq!(projects.active_project, "qa-sandbox");
        assert_eq!(projects.project_description("qa-sandbox"), "Test workspace");
        projects.activate_project("draki-docs".to_string());
        assert_eq!(projects.active_project, "draki-docs");

        // Settings page pure business state
        let mut settings = page_settings::State::default();
        assert_eq!(settings.font_size, 14.0);
        settings.hl_theme = "solarized-dark".to_string();
        settings.font_size = 18.0;
        settings.auto_save = false;
        settings.sync_highlight_theme();
        assert!(settings.status.contains("solarized-dark"));

        settings.reset_defaults();
        assert_eq!(settings.hl_theme, "base16-ocean");
        assert_eq!(settings.font_size, 14.0);
        assert!(settings.auto_save);
    }

    #[test]
    fn drakimark_rust_computations_and_workspace_helpers() {
        let stats = crate::actions::doc_stats("# Title\n\nHello native Rust world!");
        assert!(stats.contains("6 words"));
        let outline = crate::actions::extract_outline("# One\n## Two\n### Three\nbody");
        assert_eq!(outline.len(), 3);
        assert!(crate::actions::is_project_pinned("draki-docs"));
        assert!(!crate::actions::is_project_pinned("product-specs"));
    }
}
