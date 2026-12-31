//! Theme bridge between target-agnostic [`draki_runtime::ThemeMode`] and `gpui-component`.

use std::sync::atomic::{AtomicU8, Ordering};

use draki_runtime::{ThemeMessage, ThemeMode, ThemePreference};
use gpui::{App, Window, WindowAppearance};
use gpui_component::{Theme, ThemeMode as GpuiThemeMode};

const THEME_PREF_UNSET: u8 = 0;
const THEME_PREF_SYSTEM: u8 = 1;
const THEME_PREF_LIGHT: u8 = 2;
const THEME_PREF_DARK: u8 = 3;

static PROCESS_THEME_PREFERENCE: AtomicU8 = AtomicU8::new(THEME_PREF_UNSET);

/// Returns the process-wide theme preference, if any window has set one.
///
/// Newly opened windows should inherit this value instead of restarting from the
/// config default. `None` means no window has chosen a preference yet.
pub fn current_theme_preference() -> Option<ThemePreference> {
    match PROCESS_THEME_PREFERENCE.load(Ordering::Acquire) {
        THEME_PREF_SYSTEM => Some(ThemePreference::System),
        THEME_PREF_LIGHT => Some(ThemePreference::Light),
        THEME_PREF_DARK => Some(ThemePreference::Dark),
        _ => None,
    }
}

/// Remembers `preference` for every window subsequently created in this process.
pub fn set_current_theme_preference(preference: ThemePreference) {
    let tag = match preference {
        ThemePreference::System => THEME_PREF_SYSTEM,
        ThemePreference::Light => THEME_PREF_LIGHT,
        ThemePreference::Dark => THEME_PREF_DARK,
    };
    PROCESS_THEME_PREFERENCE.store(tag, Ordering::Release);
}

/// Clears the process-wide theme preference so the next window uses its config default.
pub fn reset_current_theme_preference() {
    PROCESS_THEME_PREFERENCE.store(THEME_PREF_UNSET, Ordering::Release);
}

/// Maps a handled [`ThemeMessage`] to the preference that should be shared process-wide.
///
/// `resolved_mode` is the mode after the message is applied. Toggle becomes an explicit
/// Light or Dark preference so a later window does not fall back to System.
pub fn theme_preference_from_message(
    msg: ThemeMessage,
    resolved_mode: ThemeMode,
) -> ThemePreference {
    match msg {
        ThemeMessage::SetLight => ThemePreference::Light,
        ThemeMessage::SetDark => ThemePreference::Dark,
        ThemeMessage::SetSystem => ThemePreference::System,
        ThemeMessage::Toggle => {
            if resolved_mode.is_dark() {
                ThemePreference::Dark
            } else {
                ThemePreference::Light
            }
        }
    }
}

/// Converts a Draki [`ThemeMode`] into `gpui_component::ThemeMode`.
#[inline]
pub fn to_gpui_theme_mode(mode: ThemeMode) -> GpuiThemeMode {
    match mode {
        ThemeMode::Light => GpuiThemeMode::Light,
        ThemeMode::Dark => GpuiThemeMode::Dark,
    }
}

/// Converts a `gpui_component::ThemeMode` into Draki [`ThemeMode`].
#[inline]
pub fn from_gpui_theme_mode(mode: GpuiThemeMode) -> ThemeMode {
    match mode {
        GpuiThemeMode::Light => ThemeMode::Light,
        GpuiThemeMode::Dark => ThemeMode::Dark,
    }
}

/// Maps a GPUI [`WindowAppearance`] into a Draki [`ThemeMode`].
#[inline]
pub fn from_window_appearance(appearance: WindowAppearance) -> ThemeMode {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
    }
}

/// Applies the given Draki [`ThemeMode`] to `gpui-component`'s global [`Theme`].
///
/// On `wasm32`, `gpui_platform_web` begins with an empty font database and has no OS
/// `.SystemUIFont`, so any embedded fonts loaded into `cx.text_system()` are also bound as
/// the active theme's `font_family` and `mono_font_family`.
pub fn apply_theme(mode: ThemeMode, window: Option<&mut Window>, cx: &mut App) {
    Theme::change(to_gpui_theme_mode(mode), window, cx);
    #[cfg(target_family = "wasm")]
    apply_wasm_embedded_fonts(cx);
}

#[cfg(target_family = "wasm")]
fn apply_wasm_embedded_fonts(cx: &mut App) {
    let loaded = cx.text_system().all_font_names();
    if loaded.is_empty() {
        return;
    }
    let sans = loaded
        .iter()
        .find(|name| !name.to_ascii_lowercase().contains("mono"))
        .or_else(|| loaded.first())
        .cloned();
    let mono = loaded
        .iter()
        .find(|name| name.to_ascii_lowercase().contains("mono"))
        .cloned()
        .or_else(|| sans.clone());
    if let (Some(sans_family), Some(mono_family)) = (sans, mono) {
        let theme = Theme::global_mut(cx);
        theme.font_family = sans_family.into();
        theme.mono_font_family = mono_family.into();
    }
}

/// Synchronizes `gpui-component`'s theme with the OS window appearance and returns the resolved [`ThemeMode`].
pub fn sync_system_theme(window: Option<&mut Window>, cx: &mut App) -> ThemeMode {
    let appearance = window
        .as_ref()
        .map(|w| w.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    let mode = from_window_appearance(appearance);
    apply_theme(mode, window, cx);
    mode
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static THEME_PREF_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn theme_mode_roundtrips_between_draki_and_gpui_component() {
        assert_eq!(
            from_gpui_theme_mode(to_gpui_theme_mode(ThemeMode::Light)),
            ThemeMode::Light
        );
        assert_eq!(
            from_gpui_theme_mode(to_gpui_theme_mode(ThemeMode::Dark)),
            ThemeMode::Dark
        );
        assert!(!to_gpui_theme_mode(ThemeMode::Light).is_dark());
        assert!(to_gpui_theme_mode(ThemeMode::Dark).is_dark());
    }

    #[test]
    fn process_theme_preference_is_unset_until_a_window_chooses_one() {
        let _guard = THEME_PREF_TEST_LOCK
            .lock()
            .expect("theme preference test lock poisoned");
        reset_current_theme_preference();
        assert_eq!(current_theme_preference(), None);

        set_current_theme_preference(ThemePreference::Dark);
        assert_eq!(current_theme_preference(), Some(ThemePreference::Dark));
        // A new window's config default (System) must not win once a preference exists.
        let inherited = current_theme_preference().unwrap_or(ThemePreference::System);
        assert_eq!(inherited, ThemePreference::Dark);

        set_current_theme_preference(ThemePreference::Light);
        assert_eq!(
            current_theme_preference().unwrap_or(ThemePreference::System),
            ThemePreference::Light
        );
        set_current_theme_preference(theme_preference_from_message(
            ThemeMessage::SetSystem,
            ThemeMode::Light,
        ));
        assert_eq!(current_theme_preference(), Some(ThemePreference::System));
        set_current_theme_preference(theme_preference_from_message(
            ThemeMessage::Toggle,
            ThemeMode::Dark,
        ));
        assert_eq!(current_theme_preference(), Some(ThemePreference::Dark));
        reset_current_theme_preference();
        assert_eq!(current_theme_preference(), None);
    }

    #[test]
    fn window_appearance_maps_vibrant_and_standard_modes() {
        assert_eq!(
            from_window_appearance(WindowAppearance::Light),
            ThemeMode::Light
        );
        assert_eq!(
            from_window_appearance(WindowAppearance::VibrantLight),
            ThemeMode::Light
        );
        assert_eq!(
            from_window_appearance(WindowAppearance::Dark),
            ThemeMode::Dark
        );
        assert_eq!(
            from_window_appearance(WindowAppearance::VibrantDark),
            ThemeMode::Dark
        );
    }
}
