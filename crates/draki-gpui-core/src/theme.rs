//! Theme bridge between target-agnostic [`draki_runtime::ThemeMode`] and `gpui-component`.

use draki_runtime::ThemeMode;
use gpui::{App, Window, WindowAppearance};
use gpui_component::{Theme, ThemeMode as GpuiThemeMode};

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
    use super::*;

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
