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
        assert_eq!(
            projects.project_path("draki-docs"),
            "~/workspaces/draki-docs"
        );
        assert_eq!(
            projects.project_description("draki-docs"),
            "Core architecture guides, RFCs, and release notes for Draki."
        );
        assert_eq!(
            projects.project_meta("draki-docs"),
            format!(
                "4 files · {} words · Pinned",
                projects.word_counts()[0] as usize
            )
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
    fn drakimark_persists_active_project_saved_buffer_and_settings_across_routes() {
        let _guard = WorkspaceGuard::lock();
        let (mut app, _boot) = App::boot();

        // 1. Navigate to /settings, update highlight theme & hide stats, sync to editor.
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        let _ = app.update(AppMessage::PageSettings(
            page_settings_combined::Message::Data(page_settings_msg::Message::SetHlTheme(
                "solarized-dark".to_string(),
            )),
        ));
        let _ = app.update(AppMessage::PageSettings(
            page_settings_combined::Message::Data(page_settings_msg::Message::SetShowStats(false)),
        ));
        let _ = app.update(AppMessage::PageSettings(
            page_settings_combined::Message::Data(page_settings_msg::Message::SyncHighlightTheme),
        ));

        // 2. Navigate to /projects, create a new workspace, and return to `/`.
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/projects",
        ))));
        let _ = app.update(AppMessage::PageProjects(
            page_projects_combined::Message::Data(page_projects_msg::Message::CreateProject(
                "v03-vault".to_string(),
                "Cross-route vault".to_string(),
                "Technical RFC".to_string(),
            )),
        ));
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/",
        ))));

        match &app.page {
            PageState::Home(s) => {
                assert_eq!(s.data.project, "v03-vault");
                assert!(s.data.projects.contains(&"v03-vault".to_string()));
                assert_eq!(s.data.hl_theme, "solarized-dark");
                assert!(!s.data.show_stats());
                assert!(s.data.editor_text.contains("Cross-route vault"));
            }
            other => panic!("expected Home route, got {other:?}"),
        }

        // 3. Re-entering /settings preserves updated preferences.
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings",
        ))));
        match &app.page {
            PageState::Settings(s) => {
                assert_eq!(s.data.hl_theme, "solarized-dark");
                assert!(!s.data.show_stats);
            }
            other => panic!("expected Settings route, got {other:?}"),
        }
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
            let handle = app
                .handle()
                .expect("built app must attach lifecycle handle");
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

    #[test]
    fn drakimark_sidebar_rail_and_dock_render_expand_and_collapse_cleanly() {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::{Layout, Shell};

        let _guard = WorkspaceGuard::lock();
        let (mut app, _boot) = App::boot();
        let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");

        let viewport = iced::Rectangle::with_size(iced::Size::new(1360.0, 860.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());
        let mut clipboard = iced::advanced::clipboard::Null;

        let mut element = app.view();
        let mut tree = Tree::new(&element);
        let mut node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let mut now = iced::time::Instant::now();

        fn collapsible_layout<'a>(node: &'a iced::advanced::layout::Node) -> Layout<'a> {
            Layout::new(node)
                .children()
                .next()
                .expect("root Row")
                .children()
                .next()
                .expect("sidebar outer Container")
                .children()
                .next()
                .expect("sidebar Collapsible")
        }

        fn stack_children<'a>(node: &'a iced::advanced::layout::Node) -> (Layout<'a>, Layout<'a>) {
            let mut children = collapsible_layout(node)
                .children()
                .next()
                .expect("glass Container")
                .children()
                .next()
                .expect("rail/dock Stack")
                .children();
            (
                children.next().expect("rail Motion"),
                children.next().expect("dock Motion"),
            )
        }

        fn expand_btn_center(node: &iced::advanced::layout::Node) -> iced::Point {
            let (rail, _) = stack_children(node);
            rail.children()
                .next()
                .expect("rail Container")
                .children()
                .next()
                .expect("rail Column")
                .children()
                .next()
                .expect("Expand Tooltip/Button")
                .bounds()
                .center()
        }

        fn collapse_btn_center(node: &iced::advanced::layout::Node) -> iced::Point {
            let (_, dock) = stack_children(node);
            dock.children()
                .next()
                .expect("dock Container")
                .children()
                .next()
                .expect("dock Column")
                .children()
                .next()
                .expect("dock header Row")
                .children()
                .nth(2)
                .expect("Collapse Tooltip/Button")
                .bounds()
                .center()
        }

        let is_toggle_sidebar = |msg: &AppMessage| {
            matches!(
                msg,
                AppMessage::LayoutRoot(layout_root_combined::Message::Ui(
                    layout_root_ui::UiMessage::ToggleSidebarOpen
                ))
            )
        };

        let advance_until_settled = |element: &mut iced::Element<'_, AppMessage>,
                                     tree: &mut Tree,
                                     node: &mut iced::advanced::layout::Node,
                                     now: &mut iced::time::Instant,
                                     max_frames: u32,
                                     renderer: &iced::Renderer,
                                     clipboard: &mut iced::advanced::clipboard::Null|
         -> (Vec<f32>, bool) {
            let mut widths = Vec::new();
            let mut messages = Vec::new();
            let mut settled = false;
            for _ in 0..max_frames {
                *now += std::time::Duration::from_millis(16);
                let ev = iced::Event::Window(iced::window::Event::RedrawRequested(*now));
                let mut shell = Shell::new(&mut messages);
                element.as_widget_mut().update(
                    tree,
                    &ev,
                    Layout::new(node),
                    iced::mouse::Cursor::Unavailable,
                    renderer,
                    clipboard,
                    &mut shell,
                    &viewport,
                );
                let redraw = shell.redraw_request();
                if shell.is_layout_invalid() {
                    *node = element.as_widget_mut().layout(tree, renderer, &limits);
                }
                widths.push(collapsible_layout(node).bounds().width);
                if redraw == iced::window::RedrawRequest::Wait {
                    settled = true;
                    break;
                }
            }
            (widths, settled)
        };

        let click_at = |element: &mut iced::Element<'_, AppMessage>,
                        tree: &mut Tree,
                        node: &iced::advanced::layout::Node,
                        pt: iced::Point,
                        renderer: &iced::Renderer,
                        clipboard: &mut iced::advanced::clipboard::Null|
         -> Vec<AppMessage> {
            let mut messages = Vec::new();
            let cursor = iced::mouse::Cursor::Available(pt);
            for ev in [
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: pt }),
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                    iced::mouse::Button::Left,
                )),
            ] {
                let mut shell = Shell::new(&mut messages);
                element.as_widget_mut().update(
                    tree,
                    &ev,
                    Layout::new(node),
                    cursor,
                    renderer,
                    clipboard,
                    &mut shell,
                    &viewport,
                );
            }
            messages
        };

        let stride = viewport.width as usize;
        let max_y = viewport.height as usize;
        let count_dark_pixels = |rgba: &[u8], rect: iced::Rectangle| -> usize {
            let x0 = (rect.x.max(0.0) as usize).min(stride);
            let x1 = ((rect.x + rect.width).ceil().max(0.0) as usize).min(stride);
            let y0 = (rect.y.max(0.0) as usize).min(max_y);
            let y1 = ((rect.y + rect.height).ceil().max(0.0) as usize).min(max_y);
            let mut count = 0usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    let idx = (y * stride + x) * 4;
                    if rgba[idx] < 200 || rgba[idx + 1] < 200 || rgba[idx + 2] < 200 {
                        count += 1;
                    }
                }
            }
            count
        };

        let render_frame = |element: &iced::Element<'_, AppMessage>,
                            tree: &Tree,
                            node: &iced::advanced::layout::Node,
                            renderer: &mut iced::Renderer|
         -> Vec<u8> {
            iced::advanced::Renderer::reset(renderer, viewport);
            element.as_widget().draw(
                tree,
                renderer,
                &iced::Theme::Light,
                &iced::advanced::renderer::Style::default(),
                Layout::new(node),
                iced::mouse::Cursor::Unavailable,
                &viewport,
            );
            renderer.screenshot(
                iced::Size::new(viewport.width as u32, viewport.height as u32),
                1.0,
                iced::Color::WHITE,
            )
        };

        // 1. Initial boot: 48px Studio Dock rail must animate via NextFrame, settle to Wait,
        // keep Dock unmounted, and render visible clickable buttons.
        let (boot_widths, boot_settled) = advance_until_settled(
            &mut element,
            &mut tree,
            &mut node,
            &mut now,
            120,
            &renderer,
            &mut clipboard,
        );
        assert!(
            boot_settled,
            "initial animations must settle to RedrawRequest::Wait"
        );
        assert!((*boot_widths.last().unwrap() - 48.0).abs() < 0.5);
        let (rail_boot, dock_boot) = stack_children(&node);
        assert_eq!(dock_boot.bounds().size(), iced::Size::ZERO);
        assert!(rail_boot.bounds().width >= 44.0);
        let rgba_boot = render_frame(&element, &tree, &node, &mut renderer);
        let rail_px = count_dark_pixels(&rgba_boot, rail_boot.bounds());
        assert!(
            rail_px > 200,
            "compact rail buttons must be rendered (got {rail_px} px)"
        );

        let expand_pt = expand_btn_center(&node);
        assert_eq!(
            element.as_widget().mouse_interaction(
                &tree,
                Layout::new(&node),
                iced::mouse::Cursor::Available(expand_pt),
                &viewport,
                &renderer,
            ),
            iced::mouse::Interaction::Pointer
        );
        let msgs = click_at(
            &mut element,
            &mut tree,
            &node,
            expand_pt,
            &renderer,
            &mut clipboard,
        );
        assert_eq!(msgs.len(), 1);
        assert!(
            is_toggle_sidebar(&msgs[0]),
            "expected ToggleSidebarOpen, got {msgs:?}"
        );
        drop(element);
        for m in msgs {
            let _ = app.update(m);
        }
        assert!(app.layouts.root.ui.sidebar_open);

        // 2. Re-view + diff preserves MotionController state, springs 48 -> 224, unmounts Rail, and settles.
        let mut element = app.view();
        tree.diff(element.as_widget());
        node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let (expand_widths, expand_settled) = advance_until_settled(
            &mut element,
            &mut tree,
            &mut node,
            &mut now,
            120,
            &renderer,
            &mut clipboard,
        );
        assert!(
            expand_settled,
            "expand animation must settle to RedrawRequest::Wait"
        );
        assert!(
            expand_widths.iter().any(|&w| w > 70.0 && w < 200.0),
            "sidebar must animate smoothly through intermediate widths: {expand_widths:?}"
        );
        assert!(
            (*expand_widths.last().unwrap() - 224.0).abs() < 0.5,
            "expanded dock must settle at 224px (got {})",
            expand_widths.last().unwrap()
        );
        let (rail_open, dock_open) = stack_children(&node);
        assert_eq!(rail_open.bounds().size(), iced::Size::ZERO);
        assert!(dock_open.bounds().width >= 220.0);
        let rgba_open = render_frame(&element, &tree, &node, &mut renderer);
        let dock_px = count_dark_pixels(&rgba_open, dock_open.bounds());
        assert!(
            dock_px > 1000,
            "expanded studio dock content must be rendered (got {dock_px} px)"
        );

        let collapse_pt = collapse_btn_center(&node);
        let close_msgs = click_at(
            &mut element,
            &mut tree,
            &node,
            collapse_pt,
            &renderer,
            &mut clipboard,
        );
        assert_eq!(close_msgs.len(), 1);
        assert!(
            is_toggle_sidebar(&close_msgs[0]),
            "expected ToggleSidebarOpen, got {close_msgs:?}"
        );
        drop(element);
        for m in close_msgs {
            let _ = app.update(m);
        }
        assert!(!app.layouts.root.ui.sidebar_open);

        // 3. Collapses smoothly 224 -> 48, unmounts Dock, settles, and restores clickable rail buttons.
        let mut element = app.view();
        tree.diff(element.as_widget());
        node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let (collapse_widths, collapse_settled) = advance_until_settled(
            &mut element,
            &mut tree,
            &mut node,
            &mut now,
            120,
            &renderer,
            &mut clipboard,
        );
        assert!(
            collapse_settled,
            "collapse animation must settle to RedrawRequest::Wait"
        );
        assert!(
            collapse_widths.iter().any(|&w| w > 70.0 && w < 200.0),
            "sidebar must animate smoothly back to 48px: {collapse_widths:?}"
        );
        assert!(
            (*collapse_widths.last().unwrap() - 48.0).abs() < 0.5,
            "collapsed rail must settle back at 48px (got {})",
            collapse_widths.last().unwrap()
        );
        let (rail_closed, dock_closed) = stack_children(&node);
        assert_eq!(dock_closed.bounds().size(), iced::Size::ZERO);
        assert!(rail_closed.bounds().width >= 44.0);
        let rgba_closed = render_frame(&element, &tree, &node, &mut renderer);
        let rail_px_after = count_dark_pixels(&rgba_closed, rail_closed.bounds());
        assert!(
            rail_px_after > 200,
            "rail buttons must re-appear after collapsing (got {rail_px_after} px)"
        );

        let reopen_msgs = click_at(
            &mut element,
            &mut tree,
            &node,
            expand_btn_center(&node),
            &renderer,
            &mut clipboard,
        );
        assert_eq!(reopen_msgs.len(), 1);
        assert!(
            is_toggle_sidebar(&reopen_msgs[0]),
            "expected ToggleSidebarOpen, got {reopen_msgs:?}"
        );
        drop(element);
        for m in reopen_msgs {
            let _ = app.update(m);
        }
        assert!(app.layouts.root.ui.sidebar_open);
    }
}
