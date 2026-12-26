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
pub fn apply_theme(mode: ThemeMode, window: Option<&mut Window>, cx: &mut App) {
    Theme::change(to_gpui_theme_mode(mode), window, cx);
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
