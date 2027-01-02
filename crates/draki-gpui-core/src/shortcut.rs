//! GPUI 0.3 keyboard event bridge for Draki in-app shortcuts.

use draki_runtime::TargetPlatform;
use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutKeyEvent, ShortcutModifiers};

fn is_dead_key(key: &str) -> bool {
    key.eq_ignore_ascii_case("dead")
        || key
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("dead_"))
}

fn is_standalone_modifier_key(key: &str) -> bool {
    key.eq_ignore_ascii_case("shift")
        || key.eq_ignore_ascii_case("control")
        || key.eq_ignore_ascii_case("alt")
        || key.eq_ignore_ascii_case("platform")
        || key.eq_ignore_ascii_case("function")
}

/// Exempts control keys that GPUI 0.3 desktop backends legitimately emit with `key_char: None`
/// (bare Enter/Tab on Linux/Windows and Shift+Tab on macOS), which `Keystroke::is_ime_in_progress()`
/// otherwise misclassifies as active IME composition.
fn is_control_key_without_char(key: &str) -> bool {
    key.eq_ignore_ascii_case("enter")
        || key.eq_ignore_ascii_case("return")
        || key.eq_ignore_ascii_case("tab")
}

/// Detects Windows AltGr printable text generation (`Ctrl+Alt` without `Meta` producing printable
/// characters such as `@`, `€`, `{`, `\`), which must not misfire `Ctrl+Alt+<Key>` shortcuts.
fn is_windows_altgr_printable(keystroke: &gpui::Keystroke, platform: TargetPlatform) -> bool {
    platform == TargetPlatform::Windows
        && keystroke.modifiers.control
        && keystroke.modifiers.alt
        && !keystroke.modifiers.platform
        && keystroke
            .key_char
            .as_deref()
            .is_some_and(|t| t.chars().any(|c| !c.is_control()))
}

/// Converts a GPUI [`gpui::Keystroke`] into a normalized [`ShortcutKeyEvent`] for the current
/// target platform.
///
/// Standalone modifier keystrokes (`"shift"`, `"control"`, `"alt"`, `"platform"`, `"function"`),
/// dead-key events (`"dead"` and Linux XKB `"dead_*"`), active IME composition keystrokes, and
/// Windows AltGr printable character combinations return `None`. Shifted punctuation/digit symbols
/// (such as `"?"` where GPUI 0.3 backends clear `modifiers.shift`) automatically restore
/// `ShortcutModifiers::SHIFT`.
pub fn keystroke_to_shortcut_event(
    keystroke: &gpui::Keystroke,
    is_repeat: bool,
) -> Option<ShortcutKeyEvent> {
    keystroke_to_shortcut_event_for_platform(keystroke, is_repeat, TargetPlatform::current())
}

/// Platform-explicit counterpart to [`keystroke_to_shortcut_event`] for deterministic testing.
pub fn keystroke_to_shortcut_event_for_platform(
    keystroke: &gpui::Keystroke,
    is_repeat: bool,
    platform: TargetPlatform,
) -> Option<ShortcutKeyEvent> {
    if is_dead_key(&keystroke.key) || is_standalone_modifier_key(&keystroke.key) {
        return None;
    }
    if is_windows_altgr_printable(keystroke, platform) {
        return None;
    }
    let ime_in_progress =
        keystroke.is_ime_in_progress() && !is_control_key_without_char(&keystroke.key);
    if ime_in_progress {
        return None;
    }
    let mut modifiers = map_gpui_modifiers(&keystroke.modifiers);
    let (key, implied_shift) = map_gpui_key(keystroke)?;
    if implied_shift {
        modifiers = modifiers.union(ShortcutModifiers::SHIFT);
    }
    Some(ShortcutKeyEvent::new(
        Shortcut::new(modifiers, key),
        is_repeat,
        false,
    ))
}

/// Extracts the physical/logical [`KeyCode`] for a GPUI [`gpui::Keystroke`] (e.g. on key release).
pub fn keystroke_shortcut_key(keystroke: &gpui::Keystroke) -> Option<KeyCode> {
    if is_dead_key(&keystroke.key) || is_standalone_modifier_key(&keystroke.key) {
        return None;
    }
    map_gpui_key(keystroke).map(|(code, _)| code)
}

/// Converts GPUI [`gpui::Modifiers`] into [`ShortcutModifiers`].
pub const fn map_gpui_modifiers(modifiers: &gpui::Modifiers) -> ShortcutModifiers {
    let mut out = ShortcutModifiers::NONE;
    if modifiers.control {
        out = out.union(ShortcutModifiers::CONTROL);
    }
    if modifiers.shift {
        out = out.union(ShortcutModifiers::SHIFT);
    }
    if modifiers.alt {
        out = out.union(ShortcutModifiers::ALT);
    }
    if modifiers.platform {
        out = out.union(ShortcutModifiers::META);
    }
    out
}

fn map_gpui_key(keystroke: &gpui::Keystroke) -> Option<(KeyCode, bool)> {
    let raw_key = keystroke.key.as_str();
    if let Some(code) = KeyCode::parse_token(raw_key) {
        return Some((code, false));
    }
    if let Some(code) = KeyCode::from_shifted_symbol(raw_key) {
        return Some((code, true));
    }
    if let Some(ch) = keystroke.key_char.as_deref() {
        if let Some(code) = KeyCode::parse_token(ch) {
            return Some((code, false));
        }
        if let Some(code) = KeyCode::from_shifted_symbol(ch) {
            return Some((code, true));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_keystroke(
        key: &str,
        key_char: Option<&str>,
        modifiers: gpui::Modifiers,
    ) -> gpui::Keystroke {
        gpui::Keystroke {
            modifiers,
            key: key.to_string(),
            key_char: key_char.map(str::to_string),
        }
    }

    #[test]
    fn maps_gpui_keystrokes_modifiers_and_shifted_symbols() {
        let ks = make_keystroke(
            "k",
            None,
            gpui::Modifiers {
                control: true,
                shift: true,
                ..gpui::Modifiers::none()
            },
        );
        let ev = keystroke_to_shortcut_event(&ks, false).expect("ctrl+shift+k must map");
        assert_eq!(
            ev.shortcut,
            Shortcut::new(
                ShortcutModifiers::CONTROL.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyK
            )
        );
        assert!(!ev.repeat);
        assert!(!ev.captured);

        // Platform (Cmd) + Alt mapping, ignoring GPUI's function modifier.
        let mac_alt = make_keystroke(
            "p",
            None,
            gpui::Modifiers {
                platform: true,
                alt: true,
                function: true,
                ..gpui::Modifiers::none()
            },
        );
        let mac_ev = keystroke_to_shortcut_event(&mac_alt, false).expect("platform+alt+p must map");
        assert_eq!(
            mac_ev.shortcut,
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::ALT),
                KeyCode::KeyP
            )
        );

        // Real GPUI 0.3 backends clear `modifiers.shift` for shifted punctuation (`?`) and
        // report the shifted symbol in `key`.
        let real_shift_slash = make_keystroke("?", Some("?"), gpui::Modifiers::none());
        assert_eq!(
            keystroke_to_shortcut_event(&real_shift_slash, false).expect("real Shift+/ must map"),
            ShortcutKeyEvent::new(
                Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Slash),
                false,
                false
            )
        );

        let real_cmd_shift_slash = make_keystroke("?", None, gpui::Modifiers::command());
        assert_eq!(
            keystroke_to_shortcut_event(&real_cmd_shift_slash, false)
                .expect("real Cmd+Shift+/ must map"),
            ShortcutKeyEvent::new(
                Shortcut::new(
                    ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
                    KeyCode::Slash
                ),
                false,
                false
            )
        );

        // Defensive handling when a synthetic source keeps `shift: true` alongside `"?"`.
        let synthetic_shift_slash = make_keystroke("?", Some("?"), gpui::Modifiers::shift());
        assert_eq!(
            keystroke_to_shortcut_event(&synthetic_shift_slash, true)
                .expect("synthetic shift+? must map"),
            ShortcutKeyEvent::new(
                Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Slash),
                true,
                false
            )
        );

        // Modified keys with populated `key_char` must prioritize `key` over `key_char`.
        let option_p = make_keystroke("p", Some("π"), gpui::Modifiers::alt());
        assert_eq!(
            keystroke_to_shortcut_event(&option_p, false)
                .unwrap()
                .shortcut,
            Shortcut::new(ShortcutModifiers::ALT, KeyCode::KeyP)
        );
        let shift_k = make_keystroke("k", Some("K"), gpui::Modifiers::shift());
        assert_eq!(
            keystroke_to_shortcut_event(&shift_k, false)
                .unwrap()
                .shortcut,
            Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::KeyK)
        );

        // Exercise key_char fallback (both unshifted and shifted) when raw key is unrecognized.
        let char_fallback = make_keystroke("unidentified", Some("/"), gpui::Modifiers::none());
        assert_eq!(
            keystroke_to_shortcut_event(&char_fallback, false)
                .unwrap()
                .shortcut,
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Slash)
        );

        let shifted_char_fallback =
            make_keystroke("unidentified", Some("?"), gpui::Modifiers::none());
        assert_eq!(
            keystroke_to_shortcut_event(&shifted_char_fallback, true).unwrap(),
            ShortcutKeyEvent::new(
                Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Slash),
                true,
                false
            )
        );

        // Bare and shifted Enter/Tab map cleanly both with `key_char: None` (Linux/Windows/macOS
        // Shift+Tab) and with populated `key_char`.
        for (key, key_char, mods, expected) in [
            (
                "enter",
                None,
                gpui::Modifiers::none(),
                Shortcut::new(ShortcutModifiers::NONE, KeyCode::Enter),
            ),
            (
                "enter",
                Some("\n"),
                gpui::Modifiers::none(),
                Shortcut::new(ShortcutModifiers::NONE, KeyCode::Enter),
            ),
            (
                "enter",
                None,
                gpui::Modifiers::shift(),
                Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Enter),
            ),
            (
                "return",
                None,
                gpui::Modifiers::none(),
                Shortcut::new(ShortcutModifiers::NONE, KeyCode::Enter),
            ),
            (
                "tab",
                None,
                gpui::Modifiers::none(),
                Shortcut::new(ShortcutModifiers::NONE, KeyCode::Tab),
            ),
            (
                "tab",
                Some("\t"),
                gpui::Modifiers::none(),
                Shortcut::new(ShortcutModifiers::NONE, KeyCode::Tab),
            ),
            (
                "tab",
                None,
                gpui::Modifiers::shift(),
                Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Tab),
            ),
        ] {
            let ks = make_keystroke(key, key_char, mods);
            assert_eq!(
                keystroke_to_shortcut_event(&ks, false)
                    .unwrap_or_else(|| panic!("expected Some for {ks:?}"))
                    .shortcut,
                expected
            );
        }

        let nav = make_keystroke("escape", None, gpui::Modifiers::none());
        assert_eq!(
            keystroke_to_shortcut_event(&nav, false).unwrap().shortcut,
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape)
        );

        // Non-IME bare printable key with key_char populated maps normally.
        let slash = make_keystroke("/", Some("/"), gpui::Modifiers::none());
        assert!(!slash.is_ime_in_progress());
        assert_eq!(
            keystroke_to_shortcut_event(&slash, false).unwrap().shortcut,
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Slash)
        );

        // Standalone modifiers (both held and released with Modifiers::none()) and empty keys
        // return None.
        for key in ["shift", "control", "alt", "platform", "function", ""] {
            let released = make_keystroke(key, None, gpui::Modifiers::none());
            assert!(
                keystroke_to_shortcut_event(&released, false).is_none(),
                "expected None for released `{key}`"
            );
        }
        for (key, mods) in [
            ("shift", gpui::Modifiers::shift()),
            ("control", gpui::Modifiers::control()),
            ("alt", gpui::Modifiers::alt()),
            ("platform", gpui::Modifiers::command()),
            ("function", gpui::Modifiers::function()),
        ] {
            let held = make_keystroke(key, None, mods);
            assert!(
                keystroke_to_shortcut_event(&held, false).is_none(),
                "expected None for held `{key}`"
            );
        }
    }

    #[test]
    fn rejects_dead_keys_and_active_ime_composition() {
        let dead_cases = [
            make_keystroke("dead", Some("/"), gpui::Modifiers::control()),
            make_keystroke("Dead", Some("!"), gpui::Modifiers::shift()),
            make_keystroke("DEAD", Some("`"), gpui::Modifiers::none()),
            make_keystroke("dead", None, gpui::Modifiers::none()),
            make_keystroke("dead_grave", Some("`"), gpui::Modifiers::none()),
            make_keystroke("dead_acute", Some("´"), gpui::Modifiers::control()),
            make_keystroke("dead_tilde", Some("~"), gpui::Modifiers::shift()),
            make_keystroke("DEAD_CIRCUMFLEX", Some("^"), gpui::Modifiers::none()),
        ];
        for ks in &dead_cases {
            assert!(
                keystroke_to_shortcut_event(ks, false).is_none(),
                "dead keystroke {ks:?} must return None"
            );
            assert!(
                keystroke_to_shortcut_event(ks, true).is_none(),
                "repeated dead keystroke {ks:?} must return None"
            );
        }

        // True active IME composition: printable keys arriving with `key_char: None` and no
        // ctrl/alt/platform/function modifiers.
        let ime_cases = [
            make_keystroke("a", None, gpui::Modifiers::none()),
            make_keystroke("?", None, gpui::Modifiers::none()),
            make_keystroke("/", None, gpui::Modifiers::none()),
            make_keystroke("space", None, gpui::Modifiers::none()),
        ];
        for ks in &ime_cases {
            assert!(
                ks.is_ime_in_progress(),
                "expected gpui::Keystroke::is_ime_in_progress() for {ks:?}"
            );
            assert!(
                keystroke_to_shortcut_event(ks, false).is_none(),
                "IME-in-progress keystroke {ks:?} must return None"
            );
            assert!(
                keystroke_to_shortcut_event(ks, true).is_none(),
                "repeated IME-in-progress keystroke {ks:?} must return None"
            );
        }
    }

    #[test]
    fn suppresses_windows_altgr_printable_text_while_allowing_non_altgr_chords_and_key_release_lookup()
     {
        let ctrl_alt = gpui::Modifiers {
            control: true,
            alt: true,
            ..gpui::Modifiers::none()
        };
        let altgr_at = make_keystroke("q", Some("@"), ctrl_alt);
        let altgr_euro = make_keystroke("e", Some("€"), ctrl_alt);
        let altgr_shifted = make_keystroke(
            "bracketleft",
            Some("{"),
            gpui::Modifiers {
                shift: true,
                ..ctrl_alt
            },
        );

        for ks in [&altgr_at, &altgr_euro, &altgr_shifted] {
            assert!(
                keystroke_to_shortcut_event_for_platform(ks, false, TargetPlatform::Windows)
                    .is_none(),
                "Windows AltGr printable keystroke {ks:?} must be suppressed"
            );
        }

        // Non-Windows Ctrl+Alt chords and Windows Ctrl+Alt without printable text (or with Meta) still map.
        for platform in [TargetPlatform::Macos, TargetPlatform::Linux] {
            assert_eq!(
                keystroke_to_shortcut_event_for_platform(&altgr_at, false, platform)
                    .unwrap_or_else(|| panic!("{platform:?} Ctrl+Alt+Q must map"))
                    .shortcut,
                Shortcut::new(
                    ShortcutModifiers::CONTROL.union(ShortcutModifiers::ALT),
                    KeyCode::KeyQ
                )
            );
        }

        let win_meta_ctrl_alt_q = make_keystroke(
            "q",
            Some("@"),
            gpui::Modifiers {
                platform: true,
                ..ctrl_alt
            },
        );
        assert_eq!(
            keystroke_to_shortcut_event_for_platform(
                &win_meta_ctrl_alt_q,
                false,
                TargetPlatform::Windows
            )
            .expect("Windows Meta+Ctrl+Alt+Q must not be treated as AltGr")
            .shortcut,
            Shortcut::new(
                ShortcutModifiers::META
                    .union(ShortcutModifiers::CONTROL)
                    .union(ShortcutModifiers::ALT),
                KeyCode::KeyQ
            )
        );

        for non_printable in [Some("\u{0011}"), Some("")] {
            let win_ctrl_char = make_keystroke("q", non_printable, ctrl_alt);
            assert_eq!(
                keystroke_to_shortcut_event_for_platform(
                    &win_ctrl_char,
                    false,
                    TargetPlatform::Windows
                )
                .expect("Windows Ctrl+Alt with non-printable or empty key_char must map")
                .shortcut,
                Shortcut::new(
                    ShortcutModifiers::CONTROL.union(ShortcutModifiers::ALT),
                    KeyCode::KeyQ
                )
            );
        }

        let win_ctrl_alt_del = make_keystroke("delete", None, ctrl_alt);
        assert_eq!(
            keystroke_to_shortcut_event_for_platform(
                &win_ctrl_alt_del,
                false,
                TargetPlatform::Windows
            )
            .expect("Windows Ctrl+Alt+Delete must map")
            .shortcut,
            Shortcut::new(
                ShortcutModifiers::CONTROL.union(ShortcutModifiers::ALT),
                KeyCode::Delete
            )
        );

        assert_eq!(keystroke_shortcut_key(&altgr_at), Some(KeyCode::KeyQ));
        assert_eq!(
            keystroke_shortcut_key(&make_keystroke("?", Some("?"), gpui::Modifiers::none())),
            Some(KeyCode::Slash)
        );
        for non_key in ["shift", "dead", "dead_acute", ""] {
            assert_eq!(
                keystroke_shortcut_key(&make_keystroke(non_key, None, gpui::Modifiers::none())),
                None,
                "expected None for keystroke_shortcut_key(`{non_key}`)"
            );
        }
    }
}
