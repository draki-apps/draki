pub mod generated;
pub mod store;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn wasm_main() {
    generated::App::run();
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard};

    use crate::generated::*;
    use crate::store;

    static LOCK: Mutex<()> = Mutex::new(());
    struct Guard(#[allow(dead_code)] MutexGuard<'static, ()>);
    impl Guard {
        fn lock() -> Self {
            let g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
            store::reset_store();
            Self(g)
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            store::reset_store();
        }
    }

    #[test]
    fn studio_routes_templates_and_reset_end_to_end() {
        let _guard = Guard::lock();
        let (mut app, _fx) = AppState::new();
        assert_eq!(app.router.pathname(), "/");
        let (initial_file, initial_content, initial_outline) = match &app.page {
            PageState::Home(s) => (
                s.data.active_file.clone(),
                s.data.content.clone(),
                s.data.outline(),
            ),
            other => panic!("expected Home route on startup, got {other:?}"),
        };
        assert_eq!(initial_file, "Welcome.md");
        assert_eq!(
            initial_outline,
            vec!["DrakiMark Studio on GPUI WASM", "  • Highlights"]
        );

        let _ = app.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/templates",
        ))));
        assert_eq!(app.router.pathname(), "/templates");
        assert!(matches!(app.page, PageState::Templates(_)));

        let _ = app.apply(AppMessage::PageTemplates(
            page_templates_msg::Message::UseTemplate("changelog".to_string()),
        ));
        match &app.page {
            PageState::Templates(s) => {
                assert_eq!(
                    s.last_applied,
                    "Applied `changelog` template into ReleaseChecklist.md"
                );
            }
            other => panic!("expected Templates route, got {other:?}"),
        }

        let _ = app.apply(AppMessage::Router(RouterMessage::Back));
        assert_eq!(app.router.pathname(), "/");
        match &app.page {
            PageState::Home(s) => {
                assert_eq!(s.data.active_file, "ReleaseChecklist.md");
                assert!(s.data.content.starts_with("# Changelog — v0.3.0"));
                assert_eq!(
                    s.data.outline(),
                    vec!["Changelog — v0.3.0", "  • Added", "  • Fixed"]
                );
            }
            other => panic!("expected Home route after Back, got {other:?}"),
        }

        let _ = app.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        assert_eq!(app.router.pathname(), "/settings");
        let _ = app.apply(AppMessage::PageSettings(
            page_settings_msg::Message::SetLivePreview(false),
        ));
        let _ = app.apply(AppMessage::PageSettings(
            page_settings_msg::Message::SetSpellCheck(false),
        ));
        let _ = app.apply(AppMessage::PageSettings(
            page_settings_msg::Message::SetCompactToolbar(true),
        ));
        match &app.page {
            PageState::Settings(s) => {
                assert!(!s.live_preview);
                assert!(!s.spell_check);
                assert!(s.compact_toolbar);
                assert_eq!(s.status, "Toolbar density: compact");
            }
            other => panic!("expected Settings route, got {other:?}"),
        }

        // Verify preferences persist across route navigation to `/` and back to `/settings`.
        let _ = app.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/",
        ))));
        match &app.page {
            PageState::Home(s) => {
                assert!(!s.data.live_preview());
                assert!(s.data.compact_toolbar());
            }
            other => panic!("expected Home route, got {other:?}"),
        }
        let _ = app.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        match &app.page {
            PageState::Settings(s) => {
                assert!(!s.live_preview);
                assert!(!s.spell_check);
                assert!(s.compact_toolbar);
            }
            other => panic!("expected Settings route with persisted preferences, got {other:?}"),
        }

        let _ = app.apply(AppMessage::PageSettings(
            page_settings_msg::Message::ResetWorkspace,
        ));
        match &app.page {
            PageState::Settings(s) => {
                assert!(s.live_preview);
                assert!(s.spell_check);
                assert!(!s.compact_toolbar);
                assert_eq!(s.status, "Restored starter documents & defaults");
            }
            other => panic!("expected Settings route after reset, got {other:?}"),
        }

        let _ = app.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/",
        ))));
        assert_eq!(app.router.pathname(), "/");
        match &app.page {
            PageState::Home(s) => {
                assert_eq!(s.data.active_file, initial_file);
                assert_eq!(s.data.content, initial_content);
                assert_eq!(s.data.outline(), initial_outline);
            }
            other => panic!("expected Home route after returning from Settings, got {other:?}"),
        }
    }

    #[test]
    fn studio_inactive_route_messages_are_ignored() {
        let _guard = Guard::lock();
        let (mut app, _fx) = AppState::new();
        assert_eq!(app.router.pathname(), "/");

        let _ = app.apply(AppMessage::PageTemplates(
            page_templates_msg::Message::UseTemplate("changelog".to_string()),
        ));
        assert_eq!(store::active_doc().0, "Welcome.md");

        let _ = app.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        let _ = app.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::OpenFile("Architecture.md".to_string()),
        )));
        assert_eq!(store::active_doc().0, "Welcome.md");
    }

    #[test]
    fn studio_store_outline_stats_and_fallbacks() {
        let _guard = Guard::lock();

        assert_eq!(store::extract_outline(""), vec!["(No headings)"]);
        assert_eq!(
            store::extract_outline("#NoSpace\n##AlsoNoSpace\nplain text"),
            vec!["(No headings)"]
        );
        assert_eq!(
            store::extract_outline("# Top\n## Mid\n### Leaf"),
            vec!["Top", "  • Mid", "    · Leaf"]
        );

        assert_eq!(store::word_stats(""), "0 words · 1 min read");
        assert_eq!(
            store::word_stats(&"w ".repeat(400)),
            "400 words · 2 min read"
        );

        let mut editor = page_home::State::default();
        let before_file = editor.active_file.clone();
        let before_content = editor.content.clone();
        editor.open_file("Missing.md".to_string());
        assert_eq!(editor.active_file, before_file);
        assert_eq!(editor.content, before_content);

        let fallback_target = store::apply_template("unknown-template");
        assert_eq!(fallback_target, "Architecture.md");
        let (active_title, active_body) = store::active_doc();
        assert_eq!(active_title, "Architecture.md");
        assert!(active_body.starts_with("# Draki Quickstart Note"));
    }
}
