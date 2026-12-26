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
            let guard = STORE_TEST_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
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
        let (mut state, _fx) = AppState::new();
        assert_eq!(state.router.pathname(), "/");
        assert!(state.title().contains("DrakiMark GPUI"));
        assert_eq!(state.theme_mode, ThemeMode::Light);

        let _ = state.apply(AppMessage::Theme(ThemeMessage::Toggle));
        assert_eq!(state.theme_mode, ThemeMode::Dark);

        let _ = state.apply(AppMessage::Theme(ThemeMessage::SetLight));
        assert_eq!(state.theme_mode, ThemeMode::Light);
    }

    #[test]
    fn drakimark_gpui_contract_state_transitions_and_workspace_crud() {
        let _guard = WorkspaceGuard::lock();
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

        editor.open_file("architecture.md".to_string());
        assert_eq!(editor.active_file, "architecture.md");
        assert!(!editor.dirty);
        assert!(editor.content.contains("Architecture Overview"));

        // Empty name is ignored; existing `.md` suffix is not doubled.
        editor.create_file("   ".to_string());
        assert_eq!(editor.active_file, "architecture.md");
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

        editor.switch_project("rust-notes".to_string());
        assert_eq!(editor.project, "rust-notes");
        assert_eq!(editor.active_file, "gpui-notes.md");
        assert!(!editor.dirty);

        // Saving with no active file surfaces error state cleanly.
        editor.active_file.clear();
        editor.save();
        assert!(editor.save_has_error);
        assert_eq!(editor.save_error, "No active file selected.");
    }

    #[test]
    fn drakimark_gpui_markdown_blocks_and_stats_helpers() {
        assert_eq!(
            crate::actions::doc_stats("# Title\n\nHello native GPUI world!"),
            "6 words · 1 min read"
        );
        assert_eq!(crate::actions::doc_stats(""), "0 words · 1 min read");

        assert_eq!(
            crate::actions::extract_outline("# Top\n## Mid\n### Leaf\nparagraph"),
            vec!["Top", "  • Mid", "    · Leaf"]
        );
        assert_eq!(
            crate::actions::extract_outline("plain text only"),
            vec!["(No headings yet)"]
        );

        let blocks = draki_gpui_core::parse_markdown_blocks(crate::actions::DEFAULT_DOC);
        assert_eq!(
            blocks.first(),
            Some(&MarkdownBlock::Heading {
                level: 1,
                text: "DrakiMark — Native Markdown Studio".to_string(),
            })
        );
        assert!(blocks
            .iter()
            .any(|b| matches!(b, MarkdownBlock::Blockquote(q) if q.contains("Zero JavaScript"))));
        assert!(blocks
            .iter()
            .any(|b| matches!(b, MarkdownBlock::CodeBlock { lang: Some(l), .. } if l == "rust")));
        assert!(blocks
            .iter()
            .any(|b| matches!(b, MarkdownBlock::BulletItem(_))));
    }
}
