//! GPUI 0.3 keyboard event bridge for Draki in-app shortcuts.

use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutKeyEvent, ShortcutModifiers};

/// Converts a GPUI [`gpui::Keystroke`] into a normalized [`ShortcutKeyEvent`].
///
/// Standalone modifier keystrokes (such as `"shift"`, `"control"`, `"alt"`, `"platform"`)
/// return `None` because every Draki shortcut requires a non-modifier main key.
pub fn keystroke_to_shortcut_event(
    keystroke: &gpui::Keystroke,
    repeat: bool,
) -> Option<ShortcutKeyEvent> {
    let modifiers = map_gpui_modifiers(&keystroke.modifiers);
    let key = map_gpui_key(keystroke, modifiers)?;
    Some(ShortcutKeyEvent::new(
        Shortcut::new(modifiers, key),
        repeat,
        false,
    ))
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

fn map_gpui_key(keystroke: &gpui::Keystroke, modifiers: ShortcutModifiers) -> Option<KeyCode> {
    let raw_key = keystroke.key.as_str();
    if let Some(code) = KeyCode::parse_token(raw_key) {
        return Some(code);
    }
    if modifiers.contains(ShortcutModifiers::SHIFT)
        && let Some(code) = KeyCode::from_shifted_symbol(raw_key)
    {
        return Some(code);
    }
    if let Some(ch) = keystroke.key_char.as_deref() {
        if let Some(code) = KeyCode::parse_token(ch) {
            return Some(code);
        }
        if modifiers.contains(ShortcutModifiers::SHIFT)
            && let Some(code) = KeyCode::from_shifted_symbol(ch)
        {
            return Some(code);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_keystroke(key: &str, key_char: Option<&str>, modifiers: gpui::Modifiers) -> gpui::Keystroke {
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

        let shifted_question = make_keystroke(
            "?",
            None,
            gpui::Modifiers {
                shift: true,
                ..gpui::Modifiers::none()
            },
        );
        let q_ev = keystroke_to_shortcut_event(&shifted_question, true).expect("shift+? must map");
        assert_eq!(
            q_ev,
            ShortcutKeyEvent::new(
                Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Slash),
                true,
                false
            )
        );

        // Shifted symbol without Shift active must not match.
        let unshifted_question = make_keystroke("?", None, gpui::Modifiers::none());
        assert!(keystroke_to_shortcut_event(&unshifted_question, false).is_none());

        // Exercise key_char fallback (both unshifted and shifted) when raw key is unrecognized.
        let char_fallback = make_keystroke("unidentified", Some("/"), gpui::Modifiers::none());
        assert_eq!(
            keystroke_to_shortcut_event(&char_fallback, false).unwrap().shortcut,
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Slash)
        );

        let shifted_char_fallback = make_keystroke(
            "unidentified",
            Some("?"),
            gpui::Modifiers {
                shift: true,
                ..gpui::Modifiers::none()
            },
        );
        assert_eq!(
            keystroke_to_shortcut_event(&shifted_char_fallback, true).unwrap(),
            ShortcutKeyEvent::new(
                Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Slash),
                true,
                false
            )
        );

        let nav = make_keystroke("escape", None, gpui::Modifiers::none());
        assert_eq!(
            keystroke_to_shortcut_event(&nav, false).unwrap().shortcut,
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape)
        );

        // Standalone modifiers (including with active modifier flags) and empty keys return None.
        for (key, mods) in [
            ("shift", gpui::Modifiers { shift: true, ..gpui::Modifiers::none() }),
            ("control", gpui::Modifiers { control: true, ..gpui::Modifiers::none() }),
            ("alt", gpui::Modifiers { alt: true, ..gpui::Modifiers::none() }),
            ("platform", gpui::Modifiers { platform: true, ..gpui::Modifiers::none() }),
            ("", gpui::Modifiers::none()),
        ] {
            let ks = make_keystroke(key, None, mods);
            assert!(
                keystroke_to_shortcut_event(&ks, false).is_none(),
                "expected None for `{key}`"
            );
        }
    }
}
