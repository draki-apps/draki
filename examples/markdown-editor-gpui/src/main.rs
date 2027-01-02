mod actions;
mod generated;

use generated::App;

pub fn main() {
    App::run();
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard};

    use draki_gpui_core::MarkdownBlock;

    use crate::generated::*;

    static STORE_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct WorkspaceGuard(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl WorkspaceGuard {
        fn lock() -> Self {
            let guard = STORE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    fn drakimark_gpui_app_state_boots_routes_and_toggles_theme() {
        let _guard = WorkspaceGuard::lock();
        let (mut state, _fx) = AppState::new();
        assert_eq!(state.router.pathname(), "/");
        assert_eq!(state.title(), "DrakiMark GPUI · README.md");
        assert_eq!(state.theme_mode, ThemeMode::Light);
        assert_eq!(state.theme_pref, ThemePreference::Light);
        assert!(matches!(state.page, PageState::Home(_)));

        let _ = state.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/projects",
        ))));
        assert_eq!(state.router.pathname(), "/projects");
        assert_eq!(state.title(), "DrakiMark GPUI · Projects");
        assert!(matches!(state.page, PageState::Projects(_)));

        let _ = state.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        assert_eq!(state.router.pathname(), "/settings");
        assert_eq!(state.title(), "DrakiMark GPUI · Settings");
        assert!(matches!(state.page, PageState::Settings(_)));

        let _ = state.apply(AppMessage::Theme(ThemeMessage::Toggle));
        assert_eq!(state.theme_mode, ThemeMode::Dark);
        assert_eq!(state.theme_pref, ThemePreference::Dark);

        let _ = state.apply(AppMessage::Theme(ThemeMessage::SetLight));
        assert_eq!(state.theme_mode, ThemeMode::Light);
        assert_eq!(state.theme_pref, ThemePreference::Light);

        let _ = state.apply(AppMessage::Router(RouterMessage::Back));
        assert_eq!(state.router.pathname(), "/projects");
        assert!(matches!(state.page, PageState::Projects(_)));

        let fx = state.apply(AppMessage::HostCommand(AppCommand::Plugin(
            PluginEvent::new("window", "ping", "ok"),
        )));
        assert!(matches!(fx, GpuiEffect::PluginEffect { .. }));
    }

    #[test]
    fn drakimark_gpui_contract_state_transitions_and_workspace_crud() {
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
                "  • Architecture",
                "  • Design Principles",
            ]
        );

        editor.set_content("# Custom Heading\n\nHello GPUI Liquid Glass!".to_string());
        assert!(editor.dirty);
        assert_eq!(editor.stats_text(), "7 words · 1 min read");
        assert_eq!(editor.outline(), vec!["Custom Heading".to_string()]);

        editor.save();
        assert!(!editor.dirty);
        assert!(!editor.save_has_error);
        assert_eq!(editor.save_data, "Saved README.md (7 words)");

        // Reloading after switching files proves save() persisted into WorkspaceStore.
        editor.open_file("architecture.md".to_string());
        assert_eq!(editor.active_file, "architecture.md");
        assert!(!editor.dirty);
        assert!(editor.content.contains("Architecture Overview"));

        editor.open_file("README.md".to_string());
        assert_eq!(
            editor.content,
            "# Custom Heading\n\nHello GPUI Liquid Glass!"
        );

        editor.append_heading();
        assert!(editor.dirty);
        assert!(editor.content.contains("## New Section"));

        editor.append_code_block();
        assert!(editor.content.contains("```rust"));

        // Unknown open/delete are safe no-ops.
        editor.open_file("missing.md".to_string());
        assert_eq!(editor.active_file, "README.md");
        editor.delete_file("missing.md".to_string());
        assert_eq!(editor.files.len(), 4);

        // Empty name is ignored; existing `.md` suffix is not doubled.
        editor.create_file("   ".to_string());
        assert_eq!(editor.active_file, "README.md");
        editor.create_file("gpui-scratch".to_string());
        assert_eq!(editor.active_file, "gpui-scratch.md");
        editor.create_file("already.md".to_string());
        assert_eq!(editor.active_file, "already.md");

        // Deleting a non-active file keeps the current active_file.
        editor.delete_file("gpui-scratch.md".to_string());
        assert!(!editor.files.contains(&"gpui-scratch.md".to_string()));
        assert_eq!(editor.active_file, "already.md");

        // Deleting the active file falls back to the first remaining file.
        editor.delete_file("already.md".to_string());
        assert_eq!(editor.active_file, "README.md");

        // Switching to a nonexistent project must leave active_project unchanged.
        editor.switch_project("nonexistent-project".to_string());
        assert_eq!(editor.project, "draki-docs");
        assert_eq!(crate::actions::active_project_name(), "draki-docs");

        editor.switch_project("rust-notes".to_string());
        assert_eq!(editor.project, "rust-notes");
        assert_eq!(editor.active_file, "gpui-notes.md");
        assert!(!editor.dirty);

        // Saving with no active file surfaces error state cleanly.
        editor.active_file.clear();
        editor.save();
        assert!(editor.save_has_error);
        assert_eq!(editor.save_error, "No active file selected.");

        // Projects route exact totals, metadata, and create_project boundary cases.
        let mut projects = page_projects::State::default();
        assert_eq!(projects.projects.len(), 4);
        assert_eq!(projects.total_notes(), 8);
        assert!(projects.total_words() > 50);
        assert!(projects.is_pinned("draki-docs"));
        assert!(!projects.is_pinned("product-specs"));
        projects.toggle_pin_project("product-specs".to_string());
        assert!(projects.is_pinned("product-specs"));
        projects.activate_project("rust-notes".to_string());
        assert_eq!(projects.active_project, "rust-notes");

        projects.create_project("   ".to_string(), "".to_string(), "Notes".to_string());
        assert_eq!(projects.projects.len(), 4);
        projects.create_project("qa-gpui".to_string(), "".to_string(), "Docs".to_string());
        assert_eq!(projects.active_project, "qa-gpui");
        assert_eq!(
            projects.project_description("qa-gpui"),
            "Docs Markdown workspace"
        );

        let mut settings = page_settings::State {
            auto_save: false,
            live_preview: false,
            show_stats: false,
            status: "Custom".to_string(),
        };
        settings.reset_defaults();
        assert!(settings.auto_save);
        assert!(settings.live_preview);
        assert!(settings.show_stats);
        assert_eq!(settings.status, "Settings restored to defaults");
    }

    #[test]
    fn drakimark_gpui_inherits_declarative_window_config_from_draki_json() {
        let _guard = WorkspaceGuard::lock();
        // App::builder() must inherit window settings straight from draki.json with zero boilerplate.
        let builder = App::builder();

        let cfg = builder.build_window_config();
        assert!(cfg.decorations);
        assert!(cfg.transparent_titlebar);
        assert!(!cfg.blurred_background);
        assert_eq!(cfg.traffic_light_position, Some((14.0, 14.0)));
        assert_eq!(cfg.width, 1360.0);
        assert_eq!(cfg.height, 860.0);
        assert_eq!(cfg.title, "DrakiMark GPUI · README.md");
        assert_eq!(cfg.default_theme, ThemeMode::Light);
        assert_eq!(cfg.embedded_fonts.len(), 7);
        assert!(cfg.embedded_fonts.iter().all(|font| !font.is_empty()));

        let handle = builder.handle();
        assert_eq!(handle.engine(), EngineKind::Gpui);
    }

    #[test]
    fn drakimark_gpui_persists_active_project_saved_buffer_and_settings_across_routes() {
        let _guard = WorkspaceGuard::lock();
        let (mut state, _fx) = AppState::new();

        // 1. Edit and save README.md on `/`.
        let _ = state.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::SetContent("# Saved Across Routes\n\nPersisted!".to_string()),
        )));
        let _ = state.apply(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::Save,
        )));

        // 2. Navigate to `/settings`, toggle show_stats off, and verify persistence across routes.
        let _ = state.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        let _ = state.apply(AppMessage::PageSettings(
            page_settings_msg::Message::SetShowStats(false),
        ));

        // 3. Return to `/` -> saved buffer & show_stats=false are preserved.
        let _ = state.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/",
        ))));
        match &state.page {
            PageState::Home(s) => {
                assert_eq!(s.data.content, "# Saved Across Routes\n\nPersisted!");
                assert!(!s.data.show_stats());
            }
            other => panic!("expected Home route, got {other:?}"),
        }

        // 4. Activate `rust-notes` on `/projects`, then navigate back to `/`.
        let _ = state.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/projects",
        ))));
        let _ = state.apply(AppMessage::PageProjects(
            page_projects_combined::Message::Data(page_projects_msg::Message::ActivateProject(
                "rust-notes".to_string(),
            )),
        ));
        let _ = state.apply(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/",
        ))));
        match &state.page {
            PageState::Home(s) => {
                assert_eq!(s.data.project, "rust-notes");
                assert_eq!(s.data.active_file, "gpui-notes.md");
            }
            other => panic!("expected Home route on rust-notes, got {other:?}"),
        }
    }

    #[test]
    fn drakimark_gpui_markdown_blocks_and_stats_helpers() {
        assert_eq!(
            crate::actions::doc_stats("# Title\n\nHello native GPUI world!"),
            "6 words · 1 min read"
        );
        assert_eq!(crate::actions::doc_stats(""), "0 words · 1 min read");
        assert_eq!(
            crate::actions::doc_stats(&vec!["word"; 200].join(" ")),
            "200 words · 1 min read"
        );
        assert_eq!(
            crate::actions::doc_stats(&vec!["word"; 201].join(" ")),
            "201 words · 2 min read"
        );

        assert_eq!(
            crate::actions::extract_outline("# Top\n## Mid\n### Leaf\nparagraph"),
            vec!["Top", "  • Mid", "    · Leaf"]
        );
        assert_eq!(
            crate::actions::extract_outline("plain text only"),
            vec!["(No headings yet)"]
        );

        assert!(draki_gpui_core::parse_markdown_blocks("").is_empty());

        let fixture = "\
# Heading One

Paragraph line 1
line 2

> Quoted thought

- First bullet
1. First step

---

```rust
let x = 1;
```";

        assert_eq!(
            draki_gpui_core::parse_markdown_blocks(fixture),
            vec![
                MarkdownBlock::Heading {
                    level: 1,
                    text: "Heading One".to_string(),
                },
                MarkdownBlock::Paragraph("Paragraph line 1 line 2".to_string()),
                MarkdownBlock::Blockquote("Quoted thought".to_string()),
                MarkdownBlock::BulletItem("First bullet".to_string()),
                MarkdownBlock::OrderedItem {
                    number: 1,
                    text: "First step".to_string(),
                },
                MarkdownBlock::Divider,
                MarkdownBlock::CodeBlock {
                    lang: Some("rust".to_string()),
                    code: "let x = 1;".to_string(),
                },
            ]
        );
    }
}
