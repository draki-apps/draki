mod actions;
mod generated;

use generated::App;

pub fn main() -> iced::Result {
    App::run()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, MutexGuard};

    use crate::generated::*;

    static STORE_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct WorkspaceGuard(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl WorkspaceGuard {
        fn lock() -> Self {
            let guard = STORE_TEST_LOCK
                .lock()
                .expect("workspace test lock poisoned");
            crate::actions::reset_store();
            Self(guard)
        }
    }

    impl Drop for WorkspaceGuard {
        fn drop(&mut self) {
            crate::actions::reset_store();
        }
    }

    #[test]
    fn drakimark_routes_editor_projects_and_settings_render_cleanly() {
        let _guard = WorkspaceGuard::lock();
        let (mut app, _boot) = App::boot();
        assert_eq!(app.router.pathname(), "/");
        assert_eq!(app.title(), "DrakiMark · README.md");
        assert_eq!(app.theme, ThemeMode::Light);
        assert_eq!(app.theme_preference, ThemePreference::Light);
        assert!(matches!(app.page, PageState::Home(_)));

        let fonts = App::fonts();
        assert_eq!(fonts.len(), 11);
        assert!(fonts.iter().all(|font| !font.is_empty()));
        let _ = app.view();

        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/projects",
        ))));
        assert_eq!(app.router.pathname(), "/projects");
        assert_eq!(app.title(), "DrakiMark · Projects");
        assert!(matches!(app.page, PageState::Projects(_)));
        let _ = app.view();

        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        assert_eq!(app.router.pathname(), "/settings");
        assert_eq!(app.title(), "DrakiMark · Settings");
        assert!(matches!(app.page, PageState::Settings(_)));

        let _ = app.update(AppMessage::Theme(ThemeMessage::Toggle));
        assert_eq!(app.theme, ThemeMode::Dark);
        assert_eq!(app.theme_preference, ThemePreference::Dark);
        let _ = app.view();

        let _ = app.update(AppMessage::Router(RouterMessage::Back));
        assert_eq!(app.router.pathname(), "/projects");
        assert!(matches!(app.page, PageState::Projects(_)));
    }

    #[test]
    fn drakimark_contract_state_transitions() {
        let _guard = WorkspaceGuard::lock();
        let layout = layout_root::State::default();
        assert_eq!(layout.active_project(), "draki-docs");

        let mut editor = page_home::State::default();
        assert_eq!(editor.project, "draki-docs");
        assert_eq!(editor.active_file, "README.md");
        assert!(!editor.dirty);
        assert_eq!(
            editor.files,
            vec!["README.md", "architecture.md", "roadmap.md", "changelog.md"]
        );
        assert_eq!(
            editor.outline(),
            vec![
                "DrakiMark — Native Markdown Studio",
                "  • Key Capabilities",
                "  • Native Rust Snippet",
            ]
        );

        // Non-edit cursor movement must not dirty the buffer.
        editor.on_editor_action(iced::widget::text_editor::Action::Move(
            iced::widget::text_editor::Motion::Right,
        ));
        assert!(!editor.dirty);

        editor.on_editor_action(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        ));
        assert!(editor.dirty);
        assert!(editor.editor_text.starts_with("#! DrakiMark"));

        // Exercise the real async save() contract and verify persistence across reload.
        let expected_saved_text = editor.editor_text.clone();
        let expected_words = expected_saved_text.split_whitespace().count();
        let save_fut = editor.save();
        assert!(editor.save_pending);
        assert!(!editor.dirty);
        let save_result = iced::futures::executor::block_on(save_fut);
        editor.on_saved(save_result);
        assert!(!editor.save_pending);
        assert!(!editor.save_has_error);
        assert_eq!(
            editor.save_data,
            format!("Saved README.md ({expected_words} words)")
        );

        editor.open_file("architecture.md".to_string());
        assert_eq!(editor.active_file, "architecture.md");
        assert!(!editor.dirty);
        assert!(editor.editor_text.contains("Architecture Overview"));

        editor.open_file("README.md".to_string());
        assert_eq!(editor.editor_text, expected_saved_text);

        // Empty active_file exercises the real error path from save_document.
        let saved_file = std::mem::take(&mut editor.active_file);
        let err_result = iced::futures::executor::block_on(editor.save());
        editor.on_saved(err_result);
        assert!(!editor.save_pending);
        assert!(editor.save_has_error);
        assert_eq!(editor.save_error, "No active file selected.");
        editor.active_file = saved_file;

        editor.create_file("   ".to_string());
        assert_eq!(editor.active_file, "README.md");
        editor.create_file("scratch-test".to_string());
        assert_eq!(editor.active_file, "scratch-test.md");
        assert!(editor.files.contains(&"scratch-test.md".to_string()));

        editor.delete_file("scratch-test.md".to_string());
        assert!(!editor.files.contains(&"scratch-test.md".to_string()));
        assert_eq!(editor.active_file, "README.md");

        // Unknown project switch must leave active project intact.
        editor.switch_project("nonexistent-project".to_string());
        assert_eq!(editor.project, "draki-docs");
        assert_eq!(crate::actions::active_project_name(), "draki-docs");

        editor.switch_project("rust-notes".to_string());
        assert_eq!(editor.project, "rust-notes");
        assert!(!editor.dirty);
        editor.switch_project("draki-docs".to_string());
        assert_eq!(editor.project, "draki-docs");

        // Projects page exact metrics & metadata (not fallback strings).
        let mut projects = page_projects::State::default();
        assert_eq!(projects.projects.len(), 4);
        assert_eq!(projects.total_notes(), 8);
        assert_eq!(projects.note_counts(), vec![4.0, 2.0, 1.0, 1.0]);
        let word_sum: usize = projects.word_counts().iter().map(|&w| w as usize).sum();
        assert_eq!(projects.total_words(), word_sum);
        assert!(projects.is_pinned("draki-docs"));
        assert!(!projects.is_pinned("product-specs"));
        assert_eq!(projects.project_path("draki-docs"), "~/workspaces/draki-docs");
        assert_eq!(
            projects.project_description("draki-docs"),
            "Core architecture guides, RFCs, and release notes for Draki."
        );
        assert_eq!(
            projects.project_meta("draki-docs"),
            format!("4 files · {} words · Pinned", projects.word_counts()[0] as usize)
        );

        projects.toggle_pin_project("product-specs".to_string());
        assert!(projects.is_pinned("product-specs"));
        projects.toggle_pin_project("product-specs".to_string());
        assert!(!projects.is_pinned("product-specs"));

        projects.activate_project("rust-notes".to_string());
        assert_eq!(projects.active_project, "rust-notes");
        projects.activate_project("draki-docs".to_string());
        assert_eq!(projects.active_project, "draki-docs");

        projects.create_project("   ".to_string(), "".to_string(), "Notes".to_string());
        assert_eq!(projects.projects.len(), 4);
        projects.create_project(
            "qa-sandbox".to_string(),
            "Test workspace".to_string(),
            "Documentation Kit".to_string(),
        );
        assert!(projects.projects.contains(&"qa-sandbox".to_string()));
        assert_eq!(projects.active_project, "qa-sandbox");
        assert_eq!(projects.project_description("qa-sandbox"), "Test workspace");

        let mut settings = page_settings::State {
            hl_theme: "solarized-dark".to_string(),
            font_family: "Geist Mono".to_string(),
            font_size: 18.0,
            auto_save: false,
            live_preview: false,
            word_wrap: false,
            show_stats: false,
            status: "Custom".to_string(),
        };
        settings.sync_highlight_theme();
        assert_eq!(settings.status, "Synced theme: solarized-dark");

        settings.reset_defaults();
        assert_eq!(settings.hl_theme, "base16-ocean");
        assert_eq!(settings.font_family, "Geist");
        assert_eq!(settings.font_size, 14.0);
        assert!(settings.auto_save);
        assert!(settings.live_preview);
        assert!(settings.word_wrap);
        assert!(settings.show_stats);
        assert_eq!(settings.status, "Settings restored to defaults");
    }

    #[test]
    fn drakimark_rust_computations_and_workspace_helpers() {
        let _guard = WorkspaceGuard::lock();
        assert_eq!(
            crate::actions::doc_stats("# Title\n\nHello native Rust world!"),
            "6 words · 3 lines · 33 chars"
        );
        assert_eq!(crate::actions::doc_stats(""), "0 words · 1 lines · 0 chars");
        assert_eq!(
            crate::actions::extract_outline("# One\n## Two\n### Three\nbody"),
            vec!["One", "  • Two", "    · Three"]
        );
        assert_eq!(
            crate::actions::extract_outline("plain text only"),
            vec!["(No headings yet)"]
        );
        assert!(crate::actions::is_project_pinned("draki-docs"));
        assert!(!crate::actions::is_project_pinned("product-specs"));
        assert!(!crate::actions::is_project_pinned("nonexistent"));
    }

    #[test]
    fn drakimark_inherits_declarative_window_config_from_draki_json() {
        let _guard = WorkspaceGuard::lock();

        struct EventLog(Arc<Mutex<Vec<SystemEvent>>>);
        impl SystemEventListener for EventLog {
            fn on_system_event(&self, event: &SystemEvent) {
                self.0.lock().expect("event log lock").push(event.clone());
            }
        }

        // App::builder() must inherit window settings straight from draki.json with zero boilerplate.
        let builder = App::builder();
        let cfg = builder.window_config();
        assert_eq!(cfg.title, None);
        assert!(cfg.decorations);
        assert!(cfg.transparent_titlebar);
        assert!(!cfg.blurred_background);
        assert_eq!(cfg.width, 1360.0);
        assert_eq!(cfg.height, 860.0);

        let events = Arc::new(Mutex::new(Vec::new()));
        {
            let (app, _task) = builder
                .add_listener(Arc::new(EventLog(Arc::clone(&events))))
                .build_app()
                .expect("boot app with draki.json window config");
            let handle = app.handle().expect("built app must attach lifecycle handle");
            assert_eq!(handle.engine(), EngineKind::Iced);
            assert_eq!(app.router.pathname(), "/");
            assert_eq!(app.title(), "DrakiMark · README.md");
        }

        let recorded = events.lock().expect("event log lock");
        assert_eq!(
            *recorded,
            vec![SystemEvent::Booted, SystemEvent::ShuttingDown]
        );
    }
}
