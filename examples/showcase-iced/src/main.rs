mod generated;

use draki_plugin_notification::NotificationPlugin;
use generated::App;

pub fn main() -> iced::Result {
    App::builder()
        .plugin_if_supported(NotificationPlugin::new())
        .expect("register notification plugin")
        .run()
}
