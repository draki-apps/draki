mod actions;
mod generated;

use generated::App;

pub fn main() -> iced::Result {
    iced::application(App::boot, App::update, App::view)
        .title(App::title)
        .settings(App::settings())
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((1120.0, 680.0))
        .run()
}

#[cfg(test)]
mod tests {
    use crate::generated::*;

    #[test]
    fn url_router_back_forward_query_and_parallel_routes_with_default_fallback() {
        let (mut app, _boot_task) = App::boot();
        assert_eq!(app.router.pathname(), "/");
        assert_eq!(app.title(), "Draki — /");
        assert_eq!(app.router.depth(), 1);
        assert!(!app.router.can_go_back());
        assert!(!app.router.can_go_forward());

        // Parallel route `@inspector` mounts Home on `/`.
        assert!(matches!(
            app.slots.root_inspector,
            RootInspectorSlotState::Home(_)
        ));
        let _ = app.view();

        // Update root layout state, home page state, and parallel `@inspector` slot state.
        let _ = app.update(AppMessage::LayoutRoot(layout_root::Message::IncPinCount));
        let _ = app.update(AppMessage::PageHome(page_home::Message::IncVisitsClicked));
        let _ = app.update(AppMessage::SlotRootInspectorHome(
            slot_root_inspector_home::Message::IncPingCount,
        ));
        assert_eq!(app.layouts.root.pin_count, 1);
        match &app.slots.root_inspector {
            RootInspectorSlotState::Home(s) => assert_eq!(s.ping_count, 1),
            other => panic!("expected @inspector Home, got {other:?}"),
        }

        // Push full URL with query + hash: `/settings/general?tab=workspace#top`.
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings/general?tab=workspace#top",
        ))));
        assert_eq!(app.router.pathname(), "/settings/general");
        assert_eq!(app.title(), "Settings · general");
        assert_eq!(app.router.query("tab"), Some("workspace"));
        assert_eq!(app.router.hash(), Some("top"));
        assert_eq!(app.router.depth(), 2);
        assert!(app.router.can_go_back());
        assert!(!app.router.can_go_forward());
        assert_eq!(app.layouts.root.pin_count, 1);

        // `@inspector` has no `/settings/general` page -> automatically falls back to `default.tsx`!
        assert!(matches!(
            app.slots.root_inspector,
            RootInspectorSlotState::Default
        ));
        let _ = app.view();

        // Toggle page-local UI flag & simulate async SectionInfo contract callback, then do a query-only update on the SAME pathname.
        let _ = app.update(AppMessage::PageSettingsSection(
            page_settings_section_combined::Message::Ui(
                page_settings_section_ui::UiMessage::ToggleEnabled,
            ),
        ));
        let _ = app.update(AppMessage::PageSettingsSection(
            page_settings_section_combined::Message::Data(
                page_settings_section_msg::Message::OnLoaded(Ok(crate::actions::SectionInfo {
                    description: "Workspace settings loaded".to_string(),
                    badge: "Core Workspace".to_string(),
                })),
            ),
        ));
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings/general?tab=advanced",
        ))));
        assert_eq!(app.router.query("tab"), Some("advanced"));
        // Query-only change preserves active PageState!
        match &app.page {
            PageState::SettingsSection { state, section } => {
                assert_eq!(section, "general");
                assert!(!state.ui.enabled);
                assert!(!state.data.loading);
                assert_eq!(state.data.badge, "Core Workspace");
            }
            other => panic!("expected SettingsSection, got {other:?}"),
        }

        // Mutate nested settings layout state, then replace route to `/settings/appearance?tab=theme`.
        let _ = app.update(AppMessage::LayoutSettings(
            layout_settings::Message::IncDirtyChanges,
        ));
        let _ = app.update(AppMessage::Router(RouterMessage::Replace(Location::parse(
            "/settings/appearance?tab=theme",
        ))));
        assert_eq!(app.router.pathname(), "/settings/appearance");
        assert_eq!(app.router.query("tab"), Some("theme"));
        assert_eq!(app.layouts.root.pin_count, 1);
        assert_eq!(app.layouts.settings.dirty_changes, 1);
        assert!(matches!(
            app.slots.root_inspector,
            RootInspectorSlotState::Default
        ));
        let _ = app.view();

        // Back pops to `/settings/general?tab=workspace#top`, enabling Forward!
        let _ = app.update(AppMessage::Router(RouterMessage::Back));
        assert_eq!(app.router.pathname(), "/settings/general");
        assert_eq!(app.title(), "Settings · general");
        assert_eq!(app.router.query("tab"), Some("workspace"));
        assert!(app.router.can_go_forward());
        let _ = app.view();

        // Forward restores `/settings/appearance?tab=theme`!
        let _ = app.update(AppMessage::Router(RouterMessage::Forward));
        assert_eq!(app.router.pathname(), "/settings/appearance");
        assert_eq!(app.router.query("tab"), Some("theme"));
        assert!(!app.router.can_go_forward());

        // Back twice returns to `/` and re-mounts `@inspector/page.tsx`!
        let _ = app.update(AppMessage::Router(RouterMessage::Back));
        let _ = app.update(AppMessage::Router(RouterMessage::Back));
        assert_eq!(app.router.pathname(), "/");
        assert_eq!(app.router.depth(), 1);
        assert!(app.router.can_go_forward());
        assert!(matches!(
            app.slots.root_inspector,
            RootInspectorSlotState::Home(_)
        ));
        assert_eq!(app.layouts.root.pin_count, 1);
        let _ = app.view();
    }

    #[test]
    fn theme_mode_toggle_and_set_light_dark() {
        let mut app = App::default();
        assert_eq!(app.theme, ThemeMode::Dark);
        assert!(app.theme.is_dark());
        assert!(!app.theme.is_light());
        assert_eq!(app.theme.as_str(), "dark");
        assert_eq!(app.theme(), iced::Theme::Dark);

        let _ = app.update(AppMessage::Theme(ThemeMessage::Toggle));
        assert_eq!(app.theme, ThemeMode::Light);
        assert!(app.theme.is_light());
        assert_eq!(app.theme.as_str(), "light");
        assert_eq!(app.theme(), iced::Theme::Light);
        let _ = app.view();

        let _ = app.update(AppMessage::Theme(ThemeMessage::SetDark));
        assert_eq!(app.theme, ThemeMode::Dark);
        assert_eq!(app.theme(), iced::Theme::Dark);

        let _ = app.update(AppMessage::Theme(ThemeMessage::SetLight));
        assert_eq!(app.theme, ThemeMode::Light);
        assert_eq!(app.theme(), iced::Theme::Light);
        assert_eq!(app.theme_preference, ThemePreference::Light);

        // Follow System mode + OS theme changes via SystemThemeChanged.
        let _ = app.update(AppMessage::Theme(ThemeMessage::SetSystem));
        assert_eq!(app.theme_preference, ThemePreference::System);
        assert!(app.theme_context().is_system());

        let _ = app.update(AppMessage::SystemThemeChanged(iced::theme::Mode::Light));
        assert_eq!(app.theme, ThemeMode::Light);
        assert_eq!(app.theme(), iced::Theme::Light);

        let _ = app.update(AppMessage::SystemThemeChanged(iced::theme::Mode::Dark));
        assert_eq!(app.theme, ThemeMode::Dark);
        assert_eq!(app.theme(), iced::Theme::Dark);
        let _ = app.view();
    }

    #[test]
    fn on_demand_animation_subscription_and_clock() {
        let mut app = App::default();
        // Home page (`/`) contains animate-spin / animate-pulse / animate-bounce -> active subscription!
        assert!(app.has_active_animation());

        // Advance animation clock via Tick message.
        let future = iced::time::Instant::now() + iced::time::Duration::from_millis(500);
        let _ = app.update(AppMessage::Tick(future));
        let clock = app.anim_clock();
        assert!(clock.elapsed >= 0.45);
        assert!(clock.pulse() >= 0.5 && clock.pulse() <= 1.0);
        let _ = app.view();

        // Navigate to `/settings/general` which has NO continuous animations -> zero idle wakeups!
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/settings/general",
        ))));
        assert!(!app.has_active_animation());

        // Toggling theme starts a 200ms transition -> temporarily activates animation subscription!
        let _ = app.update(AppMessage::Theme(ThemeMessage::Toggle));
        let mid = iced::time::Instant::now() + iced::time::Duration::from_millis(50);
        let _ = app.update(AppMessage::Tick(mid));
        assert!(app.has_active_animation());
        let mid_t = app.anim_clock().dark_t;
        assert!(mid_t > 0.0 && mid_t < 1.0);

        // After transition completes (> 200ms), subscription automatically turns back off!
        let done = iced::time::Instant::now() + iced::time::Duration::from_millis(400);
        let _ = app.update(AppMessage::Tick(done));
        assert!(!app.has_active_animation());
        assert_eq!(app.anim_clock().dark_t, 0.0);
    }

    #[test]
    fn embedded_fontsource_assets_are_valid_sfnt_ttf() {
        let fonts = App::fonts();
        assert_eq!(fonts.len(), 11);
        for bytes in &fonts {
            assert!(bytes.len() > 1024);
            let magic = &bytes[0..4];
            assert!(
                magic == [0x00, 0x01, 0x00, 0x00] || magic == b"OTTO",
                "expected valid SFNT TrueType/OpenType header, got {magic:?}",
            );
        }
        let settings = App::settings();
        assert_eq!(settings.fonts.len(), 11);
    }

    #[test]
    fn motion_playground_route_and_interactions() {
        let mut app = App::default();
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/motion",
        ))));
        assert_eq!(app.router.pathname(), "/motion");
        assert!(app.has_active_animation());
        let _ = app.view();

        let _ = app.update(AppMessage::PageMotion(page_motion::Message::ToggleShifted));
        let _ = app.update(AppMessage::PageMotion(page_motion::Message::TogglePopped));
        let _ = app.update(AppMessage::PageMotion(page_motion::Message::IncTaps));
        let _ = app.update(AppMessage::PageMotion(
            page_motion::Message::ToggleShowStagger,
        ));

        match &app.page {
            PageState::Motion(s) => {
                assert!(s.shifted);
                assert!(s.popped);
                assert!(!s.show_stagger);
                assert_eq!(s.taps, 1);
            }
            other => panic!("expected PageState::Motion, got {other:?}"),
        }
        let _ = app.view();
    }

    #[test]
    fn fonts_and_icons_showcase_routes() {
        let mut app = App::default();

        // /fonts route
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/fonts",
        ))));
        assert_eq!(app.router.pathname(), "/fonts");
        let _ = app.view();

        let _ = app.update(AppMessage::PageFonts(
            page_fonts::Message::CycleSampleText,
        ));
        let _ = app.update(AppMessage::PageFonts(
            page_fonts::Message::ToggleItalicPreview,
        ));
        match &app.page {
            PageState::Fonts(s) => {
                assert!(s.sample_text.contains("zero JS runtime"));
                assert!(s.italic_preview);
            }
            other => panic!("expected PageState::Fonts, got {other:?}"),
        }
        let _ = app.view();

        // /icons route
        let _ = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/icons",
        ))));
        assert_eq!(app.router.pathname(), "/icons");
        assert!(app.has_active_animation());
        let _ = app.view();

        let _ = app.update(AppMessage::PageIcons(page_icons::Message::BatchClicks4));
        match &app.page {
            PageState::Icons(s) => {
                assert_eq!(s.clicks, 1);
                assert!(s.selected_icon.contains("Font Awesome"));
            }
            other => panic!("expected PageState::Icons, got {other:?}"),
        }
        let _ = app.view();
    }

    #[test]
    fn native_widgets_showcase_route_and_async_actions() {
        let mut app = App::default();
        // Entering `/widgets` triggers `on_mount()` for `#[draki(on_mount, then = "on_runtime_loaded")]`.
        let _mount_task = app.update(AppMessage::Router(RouterMessage::Push(Location::parse(
            "/widgets",
        ))));
        assert_eq!(app.router.pathname(), "/widgets");
        assert_eq!(app.title(), "Widgets · Native Iced 0.14");
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::ToggleModalOpen,
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::FocusDraftItem,
        )));
        match &app.page {
            PageState::Widgets(s) => assert!(s.ui.modal_open),
            other => panic!("expected PageState::Widgets, got {other:?}"),
        }
        let _ = app.view();

        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::SetDraftItem("New Item".to_string()),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::BatchItems,
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::RemoveItems(0),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::SetVolume(88.0),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::SetLanguage("Zig".to_string()),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::SetDensity("compact".to_string()),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::SetAgreeTerms(false),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::SetVerticalLevel(42.0),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::SetSelectedFramework("GPUI (Rust)".to_string()),
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::BatchMouseClicks,
        )));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::FormatLastLink(
                "https://github.com/draki-apps/draki".to_string(),
            ),
        )));

        // Trigger async contract action + simulate async completion (Ok & Err) & clipboard read.
        let _save_task = app.update(AppMessage::PageWidgets(
            page_widgets_combined::Message::Data(page_widgets_msg::Message::SaveNote(
                "Draki Architecture".to_string(),
                "Zig".to_string(),
            )),
        ));
        match &app.page {
            PageState::Widgets(s) => assert!(s.data.save_pending),
            other => panic!("expected PageState::Widgets, got {other:?}"),
        }
        let _ = app.update(AppMessage::PageWidgets(
            page_widgets_combined::Message::Data(page_widgets_msg::Message::OnSaved(Ok(
                "Saved OK".to_string(),
            ))),
        ));
        let _ = app.update(AppMessage::PageWidgets(
            page_widgets_combined::Message::Data(page_widgets_msg::Message::OnRuntimeLoaded(
                "linux/x86_64 ready".to_string(),
            )),
        ));
        let _ = app.update(AppMessage::PageWidgets(page_widgets_combined::Message::Ui(
            page_widgets_ui::UiMessage::ClipboardClipPreview(Some("Pasted text".to_string())),
        )));

        match &app.page {
            PageState::Widgets(s) => {
                assert!(s.ui.draft_item.is_empty());
                assert_eq!(s.ui.items.len(), 4);
                assert_eq!(s.ui.items.last().map(String::as_str), Some("New Item"));
                assert_eq!(s.ui.volume, 88.0);
                assert_eq!(s.ui.vertical_level, 42.0);
                assert_eq!(s.ui.language, "Zig");
                assert_eq!(s.ui.density, "compact");
                assert!(!s.ui.agree_terms);
                assert_eq!(s.ui.selected_framework, "GPUI (Rust)");
                assert_eq!(s.ui.mouse_clicks, 1);
                assert!(s.ui.last_link.contains("draki-apps/draki"));
                assert!(!s.data.save_pending);
                assert!(!s.data.save_has_error);
                assert_eq!(s.data.save_data, "Saved OK");
                assert!(!s.data.runtime_loading);
                assert_eq!(s.data.runtime_data, "linux/x86_64 ready");
                assert_eq!(s.ui.clip_preview, "Pasted text");
            }
            other => panic!("expected PageState::Widgets, got {other:?}"),
        }

        // Verify Err branch of async contract callback sets error + has_error cleanly.
        let _ = app.update(AppMessage::PageWidgets(
            page_widgets_combined::Message::Data(page_widgets_msg::Message::OnSaved(Err(
                "Empty title".to_string(),
            ))),
        ));
        match &app.page {
            PageState::Widgets(s) => {
                assert!(s.data.save_has_error);
                assert_eq!(s.data.save_error, "Empty title");
            }
            other => panic!("expected PageState::Widgets, got {other:?}"),
        }
        let _ = app.view();
    }
}
