mod generated;

use generated::App;

pub fn main() -> iced::Result {
    iced::application(App::boot, App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((640.0, 420.0))
        .run()
}

#[cfg(test)]
mod tests {
    use crate::generated::*;

    #[test]
    fn state_updates_and_generated_view_renders_both_branches() {
        let (mut app, _boot) = App::boot();
        let _ = app.view();

        let _ = app.update(AppMessage::PageHome(page_home_combined::Message::Ui(
            page_home_ui::UiMessage::ToggleEditing,
        )));
        match &app.page {
            PageState::Home(s) => assert!(s.ui.editing),
        }
        let _ = app.view();

        let _ = app.update(AppMessage::PageHome(page_home_combined::Message::Batch(
            vec![
                page_home_combined::Message::Data(page_home_msg::Message::Save),
                page_home_combined::Message::Ui(page_home_ui::UiMessage::SetEditing),
            ],
        )));
        match &app.page {
            PageState::Home(s) => {
                assert!(!s.ui.editing);
                assert_eq!(s.data.save_count, 1);
            }
        }

        let _ = app.update(AppMessage::PageHome(page_home_combined::Message::Data(
            page_home_msg::Message::CycleUser,
        )));
        match &app.page {
            PageState::Home(s) => assert_eq!(s.data.username, "Grace Hopper"),
        }
        let _ = app.view();
    }
}
